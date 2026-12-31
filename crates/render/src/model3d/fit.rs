use kelvin_engine::geom::{
    V2,
    shape::{ARC_LOW_DEF, ErrorLoc},
    shape_poly_set::ShapePolySet,
};
use kelvin_engine::pcb::{
    board::Board,
    board_outline::board_polygon_outlines,
    footprint_hull::transform_hole_to_polygon,
    model3d::{
        cache::ModelCache,
        placement::{ModelInstance, model_instances},
        s3d_model::S3dModel,
        step::{StepError, load_step},
    },
};
use std::{collections::BTreeSet, path::Path};

const SEATED: f64 = 0.05;

type Point = [f64; 3];
type Triangle = [Point; 3];

#[derive(Debug)]
pub struct HeightRegion {
    pub min_mm: [f64; 2],
    pub max_mm: [f64; 2],
    pub bottom: bool,
    pub limit_mm: f64,
}

#[derive(Debug, Default)]
pub struct Report {
    pub collisions: Vec<(String, String)>,
    pub case_hits: Vec<String>,
    pub missing_models: Vec<String>,
    pub height_violations: Vec<(String, usize, f64)>,
    pub invalid_case: bool,
}

pub fn load_case(path: &Path) -> Result<S3dModel, StepError> {
    load_step(path)?.get_model().ok_or(StepError::NoGeometry)
}

pub fn stale_openings(before: &Board, after: &Board, references: &[String]) -> Vec<String> {
    let placement = |board: &Board, name: &str| {
        board
            .footprints
            .iter()
            .find(|fp| fp.reference() == name)
            .map(|fp| (fp.pos, fp.orient, fp.layer))
    };
    references
        .iter()
        .filter(|name| {
            let old = placement(before, name);
            old.is_none() || old != placement(after, name)
        })
        .cloned()
        .collect()
}

pub fn place(model: &mut S3dModel, shift: [f64; 3], turn: f64) {
    let (s, c) = turn.to_radians().sin_cos();
    for p in model.meshes.iter_mut().flat_map(|mesh| &mut mesh.positions) {
        let [x, y, z] = p.map(f64::from);
        *p = [x * c - y * s + shift[0], x * s + y * c + shift[1], z + shift[2]].map(|v| v as f32);
    }
}

pub fn bounds(model: &S3dModel) -> [Point; 2] {
    model.meshes.iter().flat_map(|mesh| &mesh.positions).fold([[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]], |[low, high], p| {
        [std::array::from_fn(|i| low[i].min(f64::from(p[i]))), std::array::from_fn(|i| high[i].max(f64::from(p[i])))]
    })
}

fn board_plate(board: &Board) -> Option<Solid> {
    plate(board, SEATED)
}

pub(super) fn plate(board: &Board, seat: f64) -> Option<Solid> {
    let (ok, mut poly) = board_polygon_outlines(board, false);
    if !ok { return None; }
    let mut drilled = ShapePolySet::new();
    for pad in board.footprints.iter().flat_map(|fp| &fp.pads) {
        transform_hole_to_polygon(pad, &mut drilled, (seat * 1e6) as i32, ARC_LOW_DEF, ErrorLoc::Outside);
    }
    poly.boolean_subtract(&drilled);
    poly.cache_triangulation(false, false);
    let poly = &poly;
    let half = f64::from(board.design.board_thickness) / 2e6 - seat;
    let place = |p: V2| [f64::from(p.x) / 1e6, -f64::from(p.y) / 1e6];
    let mut tris = Vec::new();
    for index in 0..poly.triangulated_poly_count() {
        let flat = poly.triangulated_polygon(index as i32);
        for triangle in 0..flat.get_triangle_count() {
            let (a, b, c) = flat.get_triangle(triangle);
            for z in [-half, half] { tris.push([a, b, c].map(|p| { let [x, y] = place(p); [x, y, z] })); }
        }
    }
    let rings = (0..poly.outline_count()).flat_map(|outline| std::iter::once(poly.coutline(outline)).chain((0..poly.hole_count(outline)).map(move |hole| poly.chole(outline, hole))));
    for ring in rings {
        let points: Vec<_> = ring.cpoints().iter().map(|&p| place(p)).collect();
        for (i, a) in points.iter().enumerate() {
            let b = points[(i + 1) % points.len()];
            let [p, q, r, s] = [[a[0], a[1], -half], [b[0], b[1], -half], [b[0], b[1], half], [a[0], a[1], half]];
            if *a != b { tris.extend([[p, q, r], [p, r, s]]); }
        }
    }
    (!tris.is_empty()).then(|| { let tree = Tree::build(&mut tris); Solid { tris, tree } })
}

pub(super) fn bare(name: &str) -> bool {
    ["MountingHole", "TestPoint", "Fiducial", "Jumper", "TestPad"].iter().any(|s| name.contains(s))
}

type Bodies<'a> = Vec<(&'a str, Vec<Solid>, bool)>;

fn bodies<'a>(board: &'a Board, cache: &mut ModelCache) -> Bodies<'a> {
    let mut instances = model_instances(board, (0., 0.)).into_iter().peekable();
    let mut parts = Vec::new();
    for (index, fp) in board.footprints.iter().enumerate() {
        let origin = cache.origin(board, fp);
        let mut bodies = Vec::new();
        let mut missing = false;
        while let Some(instance) = instances.next_if(|m| m.footprint == index) {
            if instance.dnp { continue; }
            match cache.get_model(&instance.filename, &origin).and_then(|m| solid(m, Some(&instance))) {
                Some(body) => bodies.push(body),
                None => missing = true,
            }
        }
        if fp.is_dnp() || bodies.is_empty() && bare(&fp.fpid.format()) { continue; }
        missing |= bodies.is_empty();
        parts.push((fp.reference(), bodies, missing));
    }
    parts
}

fn hitting(plate: Option<&Solid>, parts: &Bodies, enclosure: &Solid) -> Vec<String> {
    let board = plate.filter(|plate| intersects(plate, enclosure)).map(|_| "The board".to_owned());
    board.into_iter().chain(parts.iter().filter(|(_, bodies, _)| bodies.iter().any(|body| intersects(body, enclosure))).map(|(name, ..)| (*name).to_owned())).collect()
}

pub(super) fn block([low, high]: [Point; 2]) -> Solid {
    let mut tris: Vec<Triangle> = (0..3).flat_map(|axis| [low, high].map(|end| {
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        let corner = |a: Point, b: Point| { let mut p = end; (p[u], p[v]) = (a[u], b[v]); p };
        let [p, q, r, s] = [corner(low, low), corner(high, low), corner(high, high), corner(low, high)];
        [[p, q, r], [p, r, s]]
    })).flatten().collect();
    let tree = Tree::build(&mut tris);
    Solid { tris, tree }
}

pub fn case_hits(board: &Board, cache: &mut ModelCache, cases: &[&S3dModel], boxes: &[(String, [Point; 2])]) -> Option<Vec<Vec<String>>> {
    let mut parts = bodies(board, cache);
    for (name, bodies, _) in &mut parts {
        bodies.extend(boxes.iter().filter(|(boxed, _)| boxed == name).map(|(_, bounds)| block(*bounds)));
    }
    let plate = board_plate(board);
    cases.iter().map(|case| solid(case, None).map(|enclosure| hitting(plate.as_ref(), &parts, &enclosure))).collect()
}

pub fn check(
    board: &Board,
    cache: &mut ModelCache,
    case: Option<&S3dModel>,
    regions: &[HeightRegion],
) -> Report {
    let enclosure = case.and_then(|model| solid(model, None));
    let mut report = Report {
        invalid_case: case.is_some() && enclosure.is_none(),
        ..Report::default()
    };
    let parts = bodies(board, cache);
    let half = f64::from(board.design.board_thickness) / 2e6;
    if let Some(enclosure) = &enclosure { report.case_hits = hitting(board_plate(board).as_ref(), &parts, enclosure); }
    for (name, bodies, missing) in &parts {
        if *missing { report.missing_models.push((*name).to_owned()); }
        for (i, region) in regions.iter().enumerate() {
            if let Some(height) = bodies.iter().flat_map(|body| &body.tris)
                .filter_map(|t| excess_height(*t, region, half)).max_by(f64::total_cmp) {
                report.height_violations.push(((*name).to_owned(), i, height));
            }
        }
    }
    for (i, (a, left, _)) in parts.iter().enumerate() {
        for (b, right, _) in &parts[i + 1..] {
            if left.iter().any(|l| right.iter().any(|r| intersects(l, r))) {
                report.collisions.push((a.to_string(), b.to_string()));
            }
        }
    }
    report
}

pub(super) fn sub(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] - b[i])
}

pub(super) fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(super) fn cross([x, y, z]: Point, [u, v, w]: Point) -> Point {
    [y * w - z * v, z * u - x * w, x * v - y * u]
}

pub(super) fn solid(model: &S3dModel, instance: Option<&ModelInstance>) -> Option<Solid> {
    let mut tris = Vec::new();
    for mesh in &model.meshes {
        let mut points = Vec::with_capacity(mesh.positions.len());
        for p in &mesh.positions {
            let mut p = p.map(f64::from);
            if let Some(m) = instance {
                if m.scale.contains(&0.) {
                    return None;
                }
                p = std::array::from_fn(|i| p[i] * m.scale[i]);
                let axis = m.rotation_axis;
                let (s, c) = m.rotation_angle.sin_cos();
                let normal = cross(axis, p);
                let axial = dot(axis, p) * (1. - c);
                p = std::array::from_fn(|i| {
                    m.translation[i] + p[i] * c + normal[i] * s + axis[i] * axial
                });
            }
            if !p.into_iter().all(f64::is_finite) {
                return None;
            }
            points.push(p);
        }
        if mesh.face_idx.is_empty() || mesh.face_idx.len() % 3 != 0 {
            return None;
        }
        let start = tris.len();
        for f in mesh.face_idx.chunks_exact(3) {
            let [a, b, c] = [
                *points.get(f[0] as usize)?,
                *points.get(f[1] as usize)?,
                *points.get(f[2] as usize)?,
            ];
            if cross(sub(b, a), sub(c, a)) != [0.; 3] {
                tris.push([a, b, c]);
            }
        }
        if start == tris.len() {
            return None;
        }
    }
    if tris.is_empty() {
        return None;
    }
    let tree = Tree::build(&mut tris);
    Some(Solid { tris, tree })
}

pub(super) struct Solid {
    pub(super) tris: Vec<Triangle>,
    pub(super) tree: Tree,
}

pub(super) struct Tree {
    pub(super) low: Point,
    pub(super) high: Point,
    pub(super) children: Option<Box<[Tree; 2]>>,
}

impl Tree {
    pub(super) fn build(tris: &mut [Triangle]) -> Self {
        let mut low = [f64::INFINITY; 3];
        let mut high = [f64::NEG_INFINITY; 3];
        for p in tris.iter().flatten() {
            for i in 0..3 {
                low[i] = low[i].min(p[i]);
                high[i] = high[i].max(p[i]);
            }
        }
        let children = (tris.len() > 8).then(|| {
            let size = sub(high, low);
            let axis = (0..3).max_by(|&i, &j| size[i].total_cmp(&size[j])).unwrap();
            let mid = tris.len() / 2;
            let center = |t: &Triangle| t[0][axis] + t[1][axis] + t[2][axis];
            tris.select_nth_unstable_by(mid, |a, b| center(a).total_cmp(&center(b)));
            let (a, b) = tris.split_at_mut(mid);
            Box::new([Self::build(a), Self::build(b)])
        });
        Self {
            low,
            high,
            children,
        }
    }

    fn visit(
        &self,
        tris: &[Triangle],
        bounds: &impl Fn(Point, Point) -> bool,
        test: &mut impl FnMut(&Triangle) -> bool,
    ) -> bool {
        if !bounds(self.low, self.high) {
            return false;
        }
        if let Some(nodes) = &self.children {
            let (a, b) = tris.split_at(tris.len() / 2);
            nodes[0].visit(a, bounds, test) || nodes[1].visit(b, bounds, test)
        } else {
            tris.iter().any(test)
        }
    }
}

fn intersects(a: &Solid, b: &Solid) -> bool {
    (0..3).all(|i| a.tree.high[i] >= b.tree.low[i] && b.tree.high[i] >= a.tree.low[i])
        && (touches(a, b) || contained(a, b) || contained(b, a))
}

fn touches(a: &Solid, b: &Solid) -> bool {
    if (0..3).any(|i| a.tree.high[i] < b.tree.low[i] || b.tree.high[i] < a.tree.low[i]) {
        return false;
    }
    let (a, b) = if a.tris.len() <= b.tris.len() {
        (a, b)
    } else {
        (b, a)
    };
    a.tris.iter().any(|t| {
        b.tree.visit(
            &b.tris,
            &|lo, hi| {
                (0..3).all(|i| t.iter().any(|p| p[i] >= lo[i]) && t.iter().any(|p| p[i] <= hi[i]))
            },
            &mut |u| overlap(*t, *u),
        )
    })
}

fn overlap(a: Triangle, b: Triangle) -> bool {
    let edges = |[p, q, r]: Triangle| [sub(q, p), sub(r, q), sub(p, r)];
    let e = edges(a);
    let f = edges(b);
    let n = cross(e[0], e[1]);
    let m = cross(f[0], f[1]);
    let axes = [n, m]
        .into_iter()
        .chain(e.map(|v| cross(n, v)))
        .chain(f.map(|v| cross(m, v)))
        .chain(e.into_iter().flat_map(|v| f.map(|w| cross(v, w))));
    let range = |t: Triangle, axis| {
        let [x, y, z] = t.map(|p| dot(sub(p, a[0]), axis));
        (x.min(y).min(z), x.max(y).max(z))
    };
    axes.into_iter().all(|axis| {
        let (l, h) = range(a, axis);
        let (u, v) = range(b, axis);
        let eps = 1e-9 * dot(axis, axis).sqrt();
        h + eps >= u && v + eps >= l
    })
}

pub(super) fn leaves(b: &Solid, p: Point, axis: usize, side: f64) -> bool {
    let (across, up) = ((axis + 1) % 3, (axis + 2) % 3);
    let mut odd = false;
    b.tree.visit(
        &b.tris,
        &|lo, hi| (if side > 0. { hi[axis] > p[axis] } else { lo[axis] < p[axis] }) && [across, up].iter().all(|&i| lo[i] <= p[i] && hi[i] >= p[i]),
        &mut |tri| {
            let [a, b, c] = tri.map(|q| [(q[axis] - p[axis]) * side, q[across] - p[across], q[up] - p[up]]);
            let n = cross(sub(b, a), sub(c, a));
            if n[0] != 0. && dot(n, a) / n[0] > 0. {
                let mut inside = false;
                for (u, v) in [(a, b), (b, c), (c, a)] {
                    if (u[2] > 0.) != (v[2] > 0.)
                        && (u[1] * v[2] - v[1] * u[2]) / (v[2] - u[2]) > 0.
                    {
                        inside = !inside;
                    }
                }
                odd ^= inside;
            }
            false
        },
    );
    odd
}

fn contained(a: &Solid, b: &Solid) -> bool {
    let mut seen = BTreeSet::new();
    a.tris.iter().any(|t| {
        let p = t[0];
        (0..3).all(|i| p[i] > b.tree.low[i] && p[i] < b.tree.high[i])
            && seen.insert(p.map(f64::to_bits))
            && [(0, 1.), (0, -1.), (1, 1.), (2, 1.)].into_iter().all(|(axis, side)| leaves(b, p, axis, side))
    })
}

fn excess_height(t: Triangle, region: &HeightRegion, half: f64) -> Option<f64> {
    let above = |p: &Point| (if region.bottom { -p[2] } else { p[2] }) > half + region.limit_mm;
    if !t.iter().any(above) {
        return None;
    }
    let mut polygon = t.to_vec();
    for i in 0..2 {
        for (edge, sign) in [(region.min_mm[i], 1.), (region.max_mm[i], -1.)] {
            let Some(mut prev) = polygon.last().copied() else {
                return None;
            };
            let mut clipped = Vec::new();
            for p in polygon {
                let inside = |q: Point| (q[i] - edge) * sign >= 0.;
                if inside(p) != inside(prev) {
                    let k = (edge - prev[i]) / (p[i] - prev[i]);
                    clipped.push(std::array::from_fn(|j| prev[j] + k * (p[j] - prev[j])));
                }
                if inside(p) {
                    clipped.push(p);
                }
                prev = p;
            }
            polygon = clipped;
        }
    }
    polygon.iter().filter(|p| above(p)).map(|p| (if region.bottom { -p[2] } else { p[2] }) - half).max_by(f64::total_cmp)
}
