// Port of KiCad 10.0.8 pcbnew/exporters/step/step_pcb_model.cpp (MakeShapes: the faces of BRepPrimAPI_MakePrism of a polygon set; the contour arcs are those of approximateLineChainWithArcs).

use super::arc_approx::approximate_line_chain_with_arcs;
use super::cuts::slab_parts;
use super::mesh::{contour_points, signed_area, to_mm, Point, Triangle};
use super::model::Solid;
use super::wire_check::arcs_valid;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::xyz::{cross, length, sub};
use crate::geom::V2;

#[derive(Clone, Copy)]
pub struct ArcEdge {
    pub center: [f64; 2],
    pub radius: f64,
    pub ccw: bool,
}

#[derive(Clone, Copy)]
pub struct Corner {
    pub point: Point,
    pub arc: Option<ArcEdge>,
}

pub struct Cylinder {
    pub center: [f64; 2],
    pub radius: f64,
    pub outward: bool,
}

pub struct FaceSpec {
    pub loops: Vec<Vec<Corner>>,
    pub normal: Point,
    pub reference: Point,
    pub cylinder: Option<Cylinder>,
}

impl FaceSpec {
    pub fn point_loops(&self) -> Vec<Vec<Point>> {
        self.loops.iter().map(|corners| corners.iter().map(|corner| corner.point).collect()).collect()
    }
}

#[derive(Clone, Copy)]
struct Vertex {
    xy: [f64; 2],
    arc: Option<ArcEdge>,
}

fn flipped(arc: ArcEdge) -> ArcEdge {
    ArcEdge { ccw: !arc.ccw, ..arc }
}

fn reversed(vertices: &[Vertex]) -> Vec<Vertex> {
    let count = vertices.len();
    (0..count).map(|index| Vertex { xy: vertices[count - 1 - index].xy, arc: vertices[(2 * count - 2 - index) % count].arc.map(flipped) }).collect()
}

fn circle_through(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> Option<([f64; 2], f64)> {
    let d = 2.0 * (a[0] * (b[1] - c[1]) + b[0] * (c[1] - a[1]) + c[0] * (a[1] - b[1]));
    if d.abs() < 1e-12 {
        return None;
    }
    let (sa, sb, sc) = (a[0] * a[0] + a[1] * a[1], b[0] * b[0] + b[1] * b[1], c[0] * c[0] + c[1] * c[1]);
    let center = [(sa * (b[1] - c[1]) + sb * (c[1] - a[1]) + sc * (a[1] - b[1])) / d, (sa * (c[0] - b[0]) + sb * (a[0] - c[0]) + sc * (b[0] - a[0])) / d];
    Some((center, (a[0] - center[0]).hypot(a[1] - center[1])))
}

fn contour_with_arcs(chain: &ShapeLineChain, origin: V2, ccw: bool) -> Option<Vec<Vertex>> {
    let approximated = approximate_line_chain_with_arcs(chain);
    if approximated.carcs().is_empty() || !arcs_valid(&approximated) {
        return None;
    }
    let count = approximated.segment_count() as usize;
    let point = |index: usize| to_mm(approximated.cpoint((index % count) as i32), origin);
    let arc_of = |index: usize| if approximated.is_arc_segment(index % count) { approximated.arc_index(index % count) } else { -1 };
    let Some(first) = (0..count).find(|&index| arc_of(index) != arc_of(index + count - 1)) else {
        let arc = approximated.arc(usize::try_from(arc_of(0)).ok()?);
        let (start, center) = (point(0), to_mm(arc.center(), origin));
        return Some(vec![Vertex { xy: start, arc: Some(ArcEdge { center, radius: (start[0] - center[0]).hypot(start[1] - center[1]), ccw }) }]);
    };
    let mut vertices = Vec::new();
    let mut walked = 0;
    while walked < count {
        let at = first + walked;
        let Ok(arc_index) = usize::try_from(arc_of(at)) else {
            vertices.push(Vertex { xy: point(at), arc: None });
            walked += 1;
            continue;
        };
        let run = (1..count - walked).find(|&step| arc_of(at + step) != arc_of(at)).unwrap_or(count - walked);
        let (start, end) = (point(at), point(at + run));
        let mid = to_mm(approximated.arc(arc_index).arc_mid(), origin);
        match circle_through(start, mid, end).filter(|_| start != end) {
            Some((center, radius)) => {
                let turn = (mid[0] - start[0]) * (end[1] - mid[1]) - (mid[1] - start[1]) * (end[0] - mid[0]);
                vertices.push(Vertex { xy: start, arc: Some(ArcEdge { center, radius, ccw: turn > 0.0 }) });
            }
            None => vertices.extend((0..run).map(|step| Vertex { xy: point(at + step), arc: None })),
        }
        walked += run;
    }
    Some(vertices)
}

fn polygon_loops(polygon: &[ShapeLineChain], origin: V2, exact: bool) -> Vec<Vec<Vertex>> {
    let mut traversals = Vec::new();
    for (index, chain) in polygon.iter().enumerate() {
        let points = contour_points(chain, origin);
        if points.len() < 3 {
            if index == 0 {
                break;
            }
            continue;
        }
        let counter_clockwise = signed_area(&points) > 0.0;
        let vertices = exact.then(|| contour_with_arcs(chain, origin, counter_clockwise)).flatten().unwrap_or_else(|| points.iter().map(|&xy| Vertex { xy, arc: None }).collect());
        traversals.push(if counter_clockwise != (index == 0) { reversed(&vertices) } else { vertices });
    }
    traversals
}

fn ring(vertices: &[Vertex], z: f64) -> Vec<Corner> {
    vertices.iter().map(|vertex| Corner { point: [vertex.xy[0], vertex.xy[1], z], arc: vertex.arc }).collect()
}

fn plane(loops: Vec<Vec<Corner>>, normal: Point, reference: Point) -> FaceSpec {
    FaceSpec { loops, normal, reference, cylinder: None }
}

fn wall_specs(traversals: &[Vec<Vertex>], low: f64, high: f64) -> Vec<FaceSpec> {
    let mut faces = Vec::new();
    for vertices in traversals {
        for (index, a) in vertices.iter().enumerate() {
            let b = vertices[(index + 1) % vertices.len()];
            let at = |vertex: [f64; 2], z: f64, arc: Option<ArcEdge>| Corner { point: [vertex[0], vertex[1], z], arc };
            if let Some(arc) = a.arc {
                let quad = vec![at(a.xy, low, Some(arc)), at(b.xy, low, None), at(b.xy, high, Some(flipped(arc))), at(a.xy, high, None)];
                faces.push(FaceSpec { loops: vec![quad], normal: [0.0, 0.0, 0.0], reference: [1.0, 0.0, 0.0], cylinder: Some(Cylinder { center: arc.center, radius: arc.radius, outward: arc.ccw }) });
                continue;
            }
            let (dx, dy) = (b.xy[0] - a.xy[0], b.xy[1] - a.xy[1]);
            let length = (dx * dx + dy * dy).sqrt();
            if length == 0.0 {
                continue;
            }
            let quad = vec![at(a.xy, low, None), at(b.xy, low, None), at(b.xy, high, None), at(a.xy, high, None)];
            faces.push(plane(vec![quad], [dy / length, -dx / length, 0.0], [dx / length, dy / length, 0.0]));
        }
    }
    faces
}

fn cap_specs(polygons: &ShapePolySet, origin: V2, z: f64, up: bool, exact: bool) -> Vec<FaceSpec> {
    let mut faces = Vec::new();
    for polygon in polygons.cpolygons() {
        let traversals = polygon_loops(polygon, origin, exact);
        if traversals.is_empty() {
            continue;
        }
        let loops: Vec<Vec<Corner>> = traversals.iter().map(|vertices| if up { ring(vertices, z) } else { ring(&reversed(vertices), z) }).collect();
        faces.push(plane(loops, [0.0, 0.0, if up { 1.0 } else { -1.0 }], [1.0, 0.0, 0.0]));
    }
    faces
}

fn layered_faces(solid: &Solid, origin: V2, exact: bool) -> Vec<FaceSpec> {
    let mut faces = Vec::new();
    for slab in slab_parts(solid) {
        faces.extend(cap_specs(slab.top.as_ref().unwrap_or(&slab.polygons), origin, slab.high, true, exact));
        faces.extend(cap_specs(slab.bottom.as_ref().unwrap_or(&slab.polygons), origin, slab.low, false, exact));
        for polygon in slab.polygons.cpolygons() {
            faces.extend(wall_specs(&polygon_loops(polygon, origin, exact), slab.low, slab.high));
        }
    }
    faces
}

pub fn prism_faces(solid: &Solid, origin: V2, exact: bool) -> (Vec<FaceSpec>, bool) {
    let flat = solid.thickness == 0.0;
    if !flat && !solid.cuts.is_empty() {
        return (layered_faces(solid, origin, exact), false);
    }
    let (low, high) = (solid.z.min(solid.z + solid.thickness), solid.z.max(solid.z + solid.thickness));
    let mut faces = Vec::new();
    for polygon in solid.polygons.cpolygons() {
        let traversals = polygon_loops(polygon, origin, exact);
        if traversals.is_empty() {
            continue;
        }
        let top: Vec<Vec<Corner>> = traversals.iter().map(|vertices| ring(vertices, high)).collect();
        if flat {
            if !solid.thickness.is_sign_negative() {
                faces.push(plane(top, [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]));
            } else {
                let reversed_top: Vec<Vec<Corner>> = traversals.iter().map(|vertices| ring(&reversed(vertices), high)).collect();
                faces.push(plane(reversed_top, [0.0, 0.0, -1.0], [1.0, 0.0, 0.0]));
            }
            continue;
        }
        faces.push(plane(top, [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]));
        let bottom: Vec<Vec<Corner>> = traversals.iter().map(|vertices| ring(&reversed(vertices), low)).collect();
        faces.push(plane(bottom, [0.0, 0.0, -1.0], [1.0, 0.0, 0.0]));
        faces.extend(wall_specs(&traversals, low, high));
    }
    (faces, flat)
}

pub fn triangle_specs(triangles: &[Triangle]) -> Vec<FaceSpec> {
    let key = |point: Point| point.map(|value| (value * 1e6).round() as i64);
    let mut specs = Vec::new();
    for triangle in triangles {
        let [a, b, c] = *triangle;
        let u = sub(b, a);
        let normal = cross(u, sub(c, a));
        let area = length(normal);
        if area < 1e-9 || key(a) == key(b) || key(b) == key(c) || key(a) == key(c) {
            continue;
        }
        let edge_length = length(u);
        let corner = |point: Point| Corner { point, arc: None };
        specs.push(plane(vec![vec![corner(a), corner(b), corner(c)]], normal.map(|value| value / area), u.map(|value| value / edge_length)));
    }
    specs
}
