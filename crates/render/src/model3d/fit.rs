use kelvin_engine::pcb::{
    board::Board,
    model3d::{
        cache::ModelCache,
        placement::{ModelInstance, model_instances},
        s3d_model::S3dModel,
        step::{StepError, load_step},
    },
};
use std::{collections::BTreeSet, path::Path};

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
    pub height_violations: Vec<(String, usize)>,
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
    let mut parts = Vec::new();
    let mut instances = model_instances(board, (0., 0.)).into_iter().peekable();
    let half = f64::from(board.design.board_thickness) / 2e6;
    for (index, fp) in board.footprints.iter().enumerate() {
        if fp.models.is_empty() && fp.fpid.format().starts_with("MountingHole:MountingHole_") { continue; }
        let origin = cache.origin(board, fp);
        let mut bodies = Vec::new();
        let mut missing = false;
        while let Some(instance) = instances.next_if(|m| m.footprint == index) {
            if let Some(body) = cache
                .get_model(&instance.filename, &origin)
                .and_then(|m| solid(m, Some(&instance)))
            {
                bodies.push(body);
            } else {
                missing = true;
            }
        }
        let name = fp.reference();
        if missing || bodies.is_empty() {
            report.missing_models.push(name.to_owned());
        }
        if enclosure
            .as_ref()
            .is_some_and(|c| bodies.iter().any(|b| intersects(b, c)))
        {
            report.case_hits.push(name.to_owned());
        }
        for (i, region) in regions.iter().enumerate() {
            if bodies
                .iter()
                .any(|body| body.tris.iter().any(|t| exceeds(*t, region, half)))
            {
                report.height_violations.push((name.to_owned(), i));
            }
        }
        parts.push((name, bodies));
    }
    for (i, (a, left)) in parts.iter().enumerate() {
        for (b, right) in &parts[i + 1..] {
            if left.iter().any(|l| right.iter().any(|r| intersects(l, r))) {
                report.collisions.push((a.to_string(), b.to_string()));
            }
        }
    }
    report
}

fn sub(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] - b[i])
}

fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross([x, y, z]: Point, [u, v, w]: Point) -> Point {
    [y * w - z * v, z * u - x * w, x * v - y * u]
}

fn solid(model: &S3dModel, instance: Option<&ModelInstance>) -> Option<Solid> {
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

struct Solid {
    tris: Vec<Triangle>,
    tree: Tree,
}

struct Tree {
    low: Point,
    high: Point,
    children: Option<Box<[Tree; 2]>>,
}

impl Tree {
    fn build(tris: &mut [Triangle]) -> Self {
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
    }) || contained(a, b)
        || contained(b, a)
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

fn contained(a: &Solid, b: &Solid) -> bool {
    let mut seen = BTreeSet::new();
    a.tris.iter().any(|t| {
        let p = t[0];
        if (0..3).any(|i| p[i] <= b.tree.low[i] || p[i] >= b.tree.high[i])
            || !seen.insert(p.map(f64::to_bits))
        {
            return false;
        }
        let mut odd = false;
        b.tree.visit(
            &b.tris,
            &|lo, hi| hi[0] > p[0] && (1..3).all(|i| lo[i] <= p[i] && hi[i] >= p[i]),
            &mut |tri| {
                let [a, b, c] = tri.map(|q| sub(q, p));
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
    })
}

fn exceeds(t: Triangle, region: &HeightRegion, half: f64) -> bool {
    let above = |p: &Point| (if region.bottom { -p[2] } else { p[2] }) > half + region.limit_mm;
    if !t.iter().any(above) {
        return false;
    }
    let mut polygon = t.to_vec();
    for i in 0..2 {
        for (edge, sign) in [(region.min_mm[i], 1.), (region.max_mm[i], -1.)] {
            let Some(mut prev) = polygon.last().copied() else {
                return false;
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
    polygon.iter().any(above)
}
