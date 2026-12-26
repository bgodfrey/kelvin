// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) common/multiboard/mb_occt.cpp (RunPartLevelOcctCollisions), on the surfaces
// of Kelvin's own 3D export: boards have their outline and holes, and parts all their models.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rayon::prelude::*;

use super::assembly::{Assembly, Collision, Transform, engaged, part_box, rotate_xyz, seen_from, transform_point};
use super::discovery::{PcbGeometry, pcb_geometry};
use crate::geom::V2;
use crate::geom::xyz::{cross, dot, sub};
use crate::jobs::{Export3dFormat, ExportPcb3d};
use crate::pcb::export::jobs::get_board_in;
use crate::pcb::export::step::GENERATOR;
use crate::pcb::export::step::collect::build_board_3d_shapes;
use crate::pcb::export::step::mesh::{Point, Triangle, solid_faces};
use crate::pcb::export::step::model::Body;
use crate::pcb::export::step::step_writer::{StepBoard, StepNames, write_step_assembly};
use crate::pcb::export::vrml::loaded_board_owned;
use crate::pcb::export::{Reporter, Severity};
use crate::pcb::model3d::cache::ModelCache;
use crate::project::Project;

const TOUCH_MM: f64 = 0.05;
const CROSSING_MM: f64 = 1e-3;
const INSIDE_SAMPLES: usize = 8;

pub struct Piece {
    pub reference: String,
    pub triangles: Vec<Triangle>,
    pub colors: Vec<(usize, [f32; 4])>,
    min: Point,
    max: Point,
}

pub struct BoardShape {
    pub geometry: PcbGeometry,
    pub pieces: Vec<Piece>,
}

pub type Shapes = BTreeMap<PathBuf, Result<Arc<BoardShape>, String>>;

struct Solid<'a> {
    reference: &'a str,
    is_connector: bool,
    from_box: bool,
    triangles: Cow<'a, [Triangle]>,
    min: Point,
    max: Point,
}

fn board_bodies(pcb: &Path, format: Export3dFormat) -> Result<(Vec<Body>, Vec<String>), String> {
    let filename = pcb.to_string_lossy().into_owned();
    let mut reporter = Reporter::default();
    let Some((board, file)) = get_board_in(None, &filename, &mut reporter) else {
        return Err(reporter.messages.into_iter().map(|(_, message)| message).next().unwrap_or_else(|| format!("Unable to read {filename}")));
    };
    let project = Project::open(&pcb.with_extension("kicad_pro")).ok();
    let (board, connectivity) = loaded_board_owned(board, project.as_ref().map(|project| &project.file));
    let mut cache = ModelCache::new(project.as_ref(), pcb.parent().unwrap_or(Path::new(""))).substituting_missing_wrl().with_text_vars(project.as_ref(), &BTreeMap::new());
    let mesh_format = format == Export3dFormat::Glb;
    let job = ExportPcb3d { filename, format, include_dnp: false, ..ExportPcb3d::default() };
    let built = build_board_3d_shapes(&board, &connectivity, &job, &file.name(), &mut cache, mesh_format).map_err(|error| error.message)?;
    let problems = built.messages.into_iter().filter(|(severity, _)| matches!(severity, Severity::Warning | Severity::Error)).map(|(_, message)| message.trim().replace('\n', " "));
    Ok((built.bodies, problems.collect()))
}

fn bounds(triangles: &[Triangle]) -> (Point, Point) {
    let corners = triangles.iter().flatten();
    corners.fold(([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]), |(min, max), corner| ([0, 1, 2].map(|axis| corner[axis].min(min[axis])), [0, 1, 2].map(|axis| corner[axis].max(max[axis]))))
}

fn box_corners(min: Point, max: Point) -> [Point; 8] {
    std::array::from_fn(|corner| [0, 1, 2].map(|axis| if corner >> axis & 1 == 1 { max[axis] } else { min[axis] }))
}

fn box_triangles(min: Point, max: Point) -> Vec<Triangle> {
    let corners = box_corners(min, max);
    let sides = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
    sides.iter().flat_map(|side| [[side[0], side[1], side[2]], [side[0], side[2], side[3]]]).map(|face| face.map(|corner| corners[corner])).collect()
}

impl Piece {
    fn solid(&self, is_connector: bool) -> Solid<'_> {
        Solid { reference: &self.reference, is_connector, from_box: false, triangles: Cow::Borrowed(&self.triangles), min: self.min, max: self.max }
    }
}

impl BoardShape {
    fn load(pcb: &Path) -> Result<BoardShape, String> {
        let geometry = pcb_geometry(pcb).ok_or_else(String::new)?;
        let (bodies, _) = board_bodies(pcb, Export3dFormat::Glb)?;
        let mut found: BTreeMap<&str, Piece> = BTreeMap::new();
        for body in &bodies {
            let name = if body.label == "Component" { body.name.as_str() } else { "BOARD" };
            let blank = || Piece { reference: name.to_owned(), triangles: Vec::new(), colors: Vec::new(), min: [0.0; 3], max: [0.0; 3] };
            let piece = found.entry(name).or_insert_with(blank);
            if !body.solids.is_empty() {
                piece.colors.push((piece.triangles.len(), body.material.color));
                piece.triangles.extend(body.solids.iter().flat_map(|solid| solid_faces(solid, V2::new(0, 0))).flat_map(|face| face.triangles));
            }
            for part in &body.parts {
                piece.colors.push((piece.triangles.len(), part.material.color));
                piece.triangles.extend_from_slice(&part.triangles);
            }
        }
        let mut pieces: Vec<Piece> = found.into_values().collect();
        for piece in &mut pieces {
            (piece.min, piece.max) = bounds(&piece.triangles);
        }
        Ok(BoardShape { geometry, pieces })
    }

    fn piece(&self, reference: &str) -> Option<&Piece> {
        self.pieces.iter().find(|piece| piece.reference == reference)
    }

    fn solids(&self, assembly: &Assembly, instance: &str) -> Vec<Solid<'_>> {
        let mut out: Vec<Solid> = self.piece("BOARD").map(|piece| piece.solid(false)).into_iter().collect();
        let mut taken = HashSet::from(["BOARD"]);
        for part in &self.geometry.components {
            let modelled = self.piece(&part.reference).filter(|piece| !taken.contains(piece.reference.as_str()));
            if let Some(piece) = modelled {
                taken.insert(&piece.reference);
                out.push(piece.solid(part.is_connector));
            } else if part.is_fitted {
                let (min, max) = part_box(assembly, instance, &self.geometry, part);
                out.push(Solid { reference: &part.reference, is_connector: part.is_connector, from_box: true, triangles: Cow::Owned(box_triangles(min, max)), min, max });
            }
        }
        out
    }

    pub fn boxes(&self, assembly: &Assembly, instance: &str) -> Vec<(String, Vec<Triangle>)> {
        let boxed = self.solids(assembly, instance).into_iter().filter(|solid| solid.from_box);
        boxed.map(|solid| (solid.reference.to_owned(), solid.triangles.into_owned())).collect()
    }
}

pub fn load_shapes(assembly: &Assembly, known: &Shapes) -> Shapes {
    let mut shapes = Shapes::new();
    for instance in &assembly.instances {
        let pcb = assembly.resolve_path(&instance.pcb_path);
        if !shapes.contains_key(&pcb) {
            let shape = match known.get(&pcb) {
                Some(Ok(shape)) => Ok(shape.clone()),
                _ => BoardShape::load(&pcb).map(Arc::new),
            };
            shapes.insert(pcb, shape);
        }
    }
    shapes
}

fn relative(point: Point, of: &Transform, by: &Transform) -> Point {
    seen_from(transform_point(point, of), by)
}

fn overlap(a: (Point, Point), b: (Point, Point)) -> Option<(Point, Point)> {
    let (min, max) = ([0, 1, 2].map(|axis| a.0[axis].max(b.0[axis])), [0, 1, 2].map(|axis| a.1[axis].min(b.1[axis])));
    (0..3).all(|axis| max[axis] - min[axis] > TOUCH_MM).then_some((min, max))
}

fn pierces(from: Point, to: Point, [a, b, c]: &Triangle, margin: f64) -> bool {
    let normal = cross(sub(*b, *a), sub(*c, *a));
    let size = dot(normal, normal).sqrt();
    if size < 1e-12 {
        return false;
    }
    let (start, end) = (dot(normal, sub(from, *a)) / size, dot(normal, sub(to, *a)) / size);
    if start.min(end) > -margin || start.max(end) < margin {
        return false;
    }
    let at = start / (start - end);
    let point = [0, 1, 2].map(|axis| from[axis] + at * (to[axis] - from[axis]));
    [(a, b), (b, c), (c, a)].iter().all(|(p, q)| dot(cross(sub(**q, **p), sub(point, **p)), normal) >= 0.0)
}

fn cross_each_other(a: &Triangle, b: &Triangle) -> bool {
    let edges = |t: &Triangle| [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])];
    edges(a).iter().any(|(from, to)| pierces(*from, *to, b, CROSSING_MM)) || edges(b).iter().any(|(from, to)| pierces(*from, *to, a, CROSSING_MM))
}

fn holds(shell: &[Triangle], point: Point) -> bool {
    let far = [[1e4, 137.0, 71.0], [-83.0, 1e4, 191.0], [59.0, -157.0, 1e4]];
    far.iter().all(|way| {
        let end = [0, 1, 2].map(|axis| point[axis] + way[axis]);
        shell.iter().filter(|triangle| pierces(point, end, triangle, 0.0)).count() % 2 == 1
    })
}

fn within(triangles: &[Triangle], (min, max): &(Point, Point)) -> Vec<Triangle> {
    let mut near: Vec<Triangle> = triangles.iter().filter(|triangle| {
        (0..3).all(|axis| triangle.iter().any(|corner| corner[axis] >= min[axis]) && triangle.iter().any(|corner| corner[axis] <= max[axis]))
    }).copied().collect();
    near.sort_by(|a, b| low_x(a).total_cmp(&low_x(b)));
    near
}

fn low_x(triangle: &Triangle) -> f64 {
    triangle.iter().map(|corner| corner[0]).fold(f64::INFINITY, f64::min)
}

fn surfaces_cross(a: &[Triangle], b: &[Triangle]) -> bool {
    let reach = |triangles: &[Triangle]| triangles.iter().map(|triangle| bounds(std::slice::from_ref(triangle))).map(|(min, max)| max[0] - min[0]).fold(0.0, f64::max);
    let widest = reach(a);
    b.iter().any(|second| {
        let (min, max) = bounds(std::slice::from_ref(second));
        let first = a.partition_point(|triangle| low_x(triangle) < min[0] - widest);
        a[first..].iter().take_while(|triangle| low_x(triangle) <= max[0]).any(|triangle| {
            let (low, high) = bounds(std::slice::from_ref(triangle));
            (0..3).all(|axis| low[axis] <= max[axis] && high[axis] >= min[axis]) && cross_each_other(triangle, second)
        })
    })
}

fn sunk_into(inner: &[Triangle], shell: &[Triangle], (min, max): &(Point, Point)) -> bool {
    let inside = |corner: &&Point| (0..3).all(|axis| corner[axis] > min[axis] && corner[axis] < max[axis]);
    let corners: Vec<&Point> = inner.iter().flatten().filter(inside).collect();
    let step = corners.len().div_ceil(INSIDE_SAMPLES).max(1);
    corners.into_iter().step_by(step).any(|corner| holds(shell, *corner))
}

fn depth(a: &Solid, b: &Solid, poses: (&Transform, &Transform)) -> Option<f64> {
    let placed = b.triangles.iter().map(|triangle| triangle.map(|corner| relative(corner, poses.1, poses.0))).collect::<Vec<Triangle>>();
    let shared = overlap((a.min, a.max), bounds(&placed))?;
    let (near_a, near_b) = (within(&a.triangles, &shared), within(&placed, &shared));
    let hit = surfaces_cross(&near_a, &near_b) || sunk_into(&near_b, &a.triangles, &shared) || sunk_into(&near_a, &placed, &shared);
    hit.then(|| (0..3).map(|axis| shared.1[axis] - shared.0[axis]).fold(f64::INFINITY, f64::min))
}

pub fn solid_collisions(assembly: &Assembly) -> Result<Vec<Collision>, String> {
    collisions_of(assembly, &load_shapes(assembly, &Shapes::new()))
}

pub fn collisions_of(assembly: &Assembly, shapes: &Shapes) -> Result<Vec<Collision>, String> {
    let mut boards = Vec::new();
    for instance in &assembly.instances {
        let shape = shapes.get(&assembly.resolve_path(&instance.pcb_path)).map_or(Err(""), |shape| shape.as_deref().map_err(String::as_str));
        let incomplete = |error: &str| format!("Collision check incomplete for {}{}{error}", instance.id, if error.is_empty() { "" } else { ": " });
        boards.push((instance, shape.map_err(incomplete)?.solids(assembly, &instance.id)));
    }
    let mut pairs = Vec::new();
    for (index, (first, parts)) in boards.iter().enumerate() {
        for (second, others) in &boards[index + 1..] {
            for other in others {
                let corners = box_corners(other.min, other.max).map(|corner| relative(corner, &second.transform, &first.transform));
                let around = bounds(&[[corners[0], corners[1], corners[2]], [corners[3], corners[4], corners[5]], [corners[6], corners[7], corners[0]]]);
                let near = parts.iter().filter(|part| overlap((part.min, part.max), around).is_some());
                let free = near.filter(|part| !(part.is_connector && other.is_connector && engaged(assembly, (&first.id, part.reference), (&second.id, other.reference))));
                pairs.extend(free.map(|part| (*first, part, *second, other)));
            }
        }
    }
    let found: Vec<Option<Collision>> = pairs.par_iter().map(|(first, part, second, other)| {
        depth(part, other, (&first.transform, &second.transform)).map(|depth| Collision {
            first: (first.id.clone(), part.reference.to_owned()),
            second: (second.id.clone(), other.reference.to_owned()),
            clearance_mm: -depth,
            from_box: part.from_box || other.from_box,
        })
    }).collect();
    Ok(found.into_iter().flatten().collect())
}

pub fn assembly_step(assembly: &Assembly, file_name: &str) -> Result<(Vec<u8>, Vec<String>), String> {
    let (mut boards, mut problems) = (Vec::new(), Vec::new());
    for instance in &assembly.instances {
        let (bodies, missing) = board_bodies(&assembly.resolve_path(&instance.pcb_path), Export3dFormat::Step)?;
        problems.extend(missing.into_iter().map(|message| format!("{}: {message}", instance.id)));
        let [x, y, z] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]].map(|axis| rotate_xyz(axis, instance.transform.rotation_deg));
        let pose = [0, 1, 2].map(|row| [x[row], y[row], z[row], instance.transform.translation_mm[row]]);
        boards.push(StepBoard { name: instance.id.clone(), bodies, pose });
    }
    let product_name = if assembly.name.is_empty() { "multiboard_assembly" } else { &assembly.name };
    Ok((write_step_assembly(&boards, V2::new(0, 0), &StepNames { file_name, product_name }, GENERATOR), problems))
}
