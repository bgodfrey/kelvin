// Port of KiCad 10.0.8 plugins/3d/oce/loadmodel.cpp (LoadModel, processSolidOrShell, processFace and DATA::GetColor), with
// truck-stepio and truck-meshalgo in place of OpenCASCADE.

mod assembly;
mod clamp;
mod colours;
mod extremes;
mod fill;
mod guard;
mod model;
mod records;
mod trimmed;
mod unroll;
mod write;

use std::collections::BTreeMap;
use std::io::Read;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;

use rayon::prelude::*;
use truck_meshalgo::prelude::*;
use truck_stepio::r#in::alias::{Curve3D, ElementarySurface, Surface};
use truck_stepio::r#in::ruststep::{
    self,
    ast::{EntityInstance, Exchange, Name, Parameter},
    parser::exchange::entity_instance_list,
    tables::PlaceHolder,
};
use truck_stepio::r#in::{ShellHolder, Table};
use truck_topology::compress::{CompressedEdgeIndex, CompressedShell};

use super::sg::{calc_triangle_normals, Appearance, FaceSet, Link, Scene, Shape, Transform};
use assembly::{apply, Placements};
use clamp::{clamp_curve, trim_curve};
pub(in crate::pcb::model3d) use clamp::clamp_surface;
use colours::Colours;
pub(in crate::pcb::model3d) use colours::Rgb;
use fill::{fill, whole_sphere};
use unroll::{round_in_v, straight_in_v, unroll, unroll_sheet, winds_round};
use guard::Guard;
use trimmed::{sag, trimmed};
pub use model::{load_model, Box3, Placement, SaveError, StepModel, SHAPE_TOLERANCE};

#[derive(Debug, PartialEq, Eq)]
pub enum StepError {
    Unreadable,
    Syntax,
    NonFinite,
    Geometry,
    NoGeometry,
}

const TOLERANCE_PER_DIAMETER: f64 = 0.001;
const MINIMUM_TOLERANCE: f64 = 1e-4;
const RANGE_SLACK: f64 = 4.0;
const BOUNDARY_LIMIT_PER_TOLERANCE: f64 = 10.0;
const SEARCH_ITERATIONS: usize = 100;
const BLOW_UP_DIAMETERS: f64 = 1.0;
const WRAPPED_LIMIT_PER_TOLERANCE: f64 = 20.0;
const WRAPPED_SHARE: f64 = 0.02;
const FLATTENED_LIMIT_PER_TOLERANCE: f64 = 1.5;
const MINIMUM_WRAPPED_TRIANGLES: usize = 3;
const EDGE_SAMPLES: u32 = 16;
const CASE_FINENESS: f64 = 0.2;
const FACE_REACH_RATIO: f64 = 1.2;
const ROUGH_PER_TOLERANCE: f64 = 2.0;
const BETTER_FIT: f64 = 0.5;
const MAX_EXPANDED_BYTES: u64 = 1_000_000_000;

fn is_compressed(path: &Path) -> bool {
    path.extension().is_some_and(|ext| matches!(ext.to_string_lossy().to_lowercase().as_str(), "stpz" | "gz"))
}

pub(in crate::pcb) fn read_step_text(path: &Path) -> std::io::Result<String> {
    let mut bytes = std::fs::read(path)?;
    if is_compressed(path) {
        let mut expanded = Vec::new();
        flate2::read::MultiGzDecoder::new(bytes.as_slice()).take(MAX_EXPANDED_BYTES + 1).read_to_end(&mut expanded)?;
        if expanded.len() as u64 > MAX_EXPANDED_BYTES {
            return Err(std::io::ErrorKind::FileTooLarge.into());
        }
        bytes = expanded;
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

pub fn load_step(path: &Path) -> Result<Scene, StepError> {
    let text = read_step_text(path).map_err(|_| StepError::Unreadable)?;
    let fineness = if path.with_file_name("case.json").is_file() { CASE_FINENESS } else { 1.0 };
    catch_unwind(AssertUnwindSafe(|| build(&text, fineness))).unwrap_or(Err(StepError::Geometry))
}

pub fn load_text(text: &str) -> Result<Scene, StepError> {
    catch_unwind(AssertUnwindSafe(|| build(text, 1.0))).unwrap_or(Err(StepError::Geometry))
}

fn build(text: &str, fineness: f64) -> Result<Scene, StepError> {
    build_meshes(text, false, fineness)?.into_scene()
}

fn build_meshes(text: &str, measure_edges: bool, fineness: f64) -> Result<Meshes, StepError> {
    let mut exchange = parse_exchange(text)?;
    let section = exchange.data.first_mut().ok_or(StepError::Syntax)?;
    prefer_curves_in_space(&mut section.entities);
    let table = Table::from_data_section(section);
    let colours = Colours::read(&section.entities);
    let placements = Placements::read(&section.entities);
    let guard = Guard::read(&section.entities);
    let scale = length_unit_scale(&section.entities);
    let mut shells: Vec<(&u64, &ShellHolder)> = table.shell.iter().collect();
    shells.sort_by_key(|(id, _)| **id);
    let mut meshes = Meshes { measure_edges, fineness, ..Meshes::default() };
    for (id, shell) in shells {
        add_shell(&table, &colours, &placements, &guard, *id, shell, scale, &mut meshes)?;
    }
    Ok(meshes)
}

fn parse_exchange(text: &str) -> Result<Exchange, StepError> {
    match parse_in_chunks(text) {
        Some(exchange) => Ok(exchange),
        None => ruststep::parser::parse(text).map_err(|_| StepError::Syntax),
    }
}

// Forced by truck-stepio: it rebuilds an edge from its curve on a surface, and there it loses an edge that ends at the pole of a
// sphere and follows an arc of a cylinder the long way round.
fn prefer_curves_in_space(entities: &mut [EntityInstance]) {
    for instance in entities {
        let EntityInstance::Simple { record, .. } = instance else { continue };
        if !matches!(record.name.as_str(), "SURFACE_CURVE" | "SEAM_CURVE") {
            continue;
        }
        let Parameter::List(arguments) = &mut record.parameter else { continue };
        if let Some(Parameter::Enumeration(representation)) = arguments.last_mut() {
            *representation = "CURVE_3D".to_string();
        }
    }
}

const QUOTE: u8 = b'\'';

fn is_step_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\r' | b'\n')
}

fn statement_ends(text: &str) -> Vec<usize> {
    let bytes = text.as_bytes();
    let mut ends = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            QUOTE => {
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == QUOTE {
                        if bytes.get(i + 1) == Some(&QUOTE) {
                            i += 2;
                            continue;
                        }
                        break;
                    }
                    i += 1;
                }
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                i += 2;
                while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i += 1;
            }
            b';' => ends.push(i + 1),
            _ => {}
        }
        i += 1;
    }
    ends
}

fn parse_in_chunks(text: &str) -> Option<Exchange> {
    let mut start = 0;
    let statements: Vec<(usize, usize)> = statement_ends(text)
        .into_iter()
        .map(|end| {
            let skipped = text.as_bytes()[start..end].iter().take_while(|byte| is_step_space(**byte)).count();
            let statement = (start + skipped, end);
            start = end;
            statement
        })
        .collect();
    let data = statements.iter().position(|&(first, end)| &text[first..end] == "DATA;")?;
    let count = statements[data + 1..].iter().position(|&(first, end)| &text[first..end] == "ENDSEC;")?;
    let entities = &statements[data + 1..data + 1 + count];
    let (first, last) = (entities.first()?.0, entities.last()?.1);
    let reduced = format!("{}{}", &text[..first], &text[last..]);
    let mut exchange = ruststep::parser::parse(&reduced).ok()?;
    if !exchange.data.first()?.entities.is_empty() {
        return None;
    }
    let chunk_len = count.div_ceil(rayon::current_num_threads() * 4);
    let parsed: Vec<Option<Vec<EntityInstance>>> = entities
        .par_chunks(chunk_len)
        .map(|chunk| {
            let source = &text[chunk[0].0..chunk[chunk.len() - 1].1];
            let (residual, list) = entity_instance_list(source).ok()?;
            (residual.bytes().all(is_step_space) && list.len() == chunk.len()).then_some(list)
        })
        .collect();
    let mut all = Vec::with_capacity(count);
    for list in parsed {
        all.extend(list?);
    }
    exchange.data[0].entities = all;
    Some(exchange)
}

fn length_unit_scale(entities: &[EntityInstance]) -> f64 {
    let mut si = None;
    for instance in entities {
        let EntityInstance::Complex { subsuper, .. } = instance else { continue };
        if !subsuper.0.iter().any(|record| record.name == "LENGTH_UNIT") {
            continue;
        }
        for record in &subsuper.0 {
            let Parameter::List(arguments) = &record.parameter else { continue };
            match (record.name.as_str(), arguments.as_slice()) {
                ("CONVERSION_BASED_UNIT", [Parameter::String(name), ..]) if name.eq_ignore_ascii_case("inch") => return 25.4,
                ("SI_UNIT", [prefix, _]) if si.is_none() => {
                    si = Some(match prefix {
                        Parameter::Enumeration(prefix) => match prefix.as_str() {
                            "CENTI" => 10.0,
                            "DECI" => 100.0,
                            "MICRO" => 1e-3,
                            "KILO" => 1e6,
                            _ => 1.0,
                        },
                        _ => 1000.0,
                    });
                }
                _ => {}
            }
        }
    }
    si.unwrap_or(1.0)
}

#[derive(Default)]
pub(in crate::pcb::model3d) struct Meshes {
    by_colour: BTreeMap<Option<[u32; 3]>, Mesh>,
    measure_edges: bool,
    fineness: f64,
    edge_extremes: Vec<[f64; 3]>,
}

struct Mesh {
    colour: Option<[f32; 3]>,
    coords: Vec<[f64; 3]>,
    index: Vec<i32>,
}

impl Meshes {
    pub(in crate::pcb::model3d) fn push(&mut self, colour: Option<Rgb>, positions: &[[f64; 3]], triangles: &[[usize; 3]], both_sides: bool) {
        let mesh = self.mesh(colour);
        let first = mesh.coords.len() as i32;
        mesh.coords.extend(positions);
        for [a, b, c] in triangles {
            mesh.index.extend([first + *a as i32, first + *b as i32, first + *c as i32]);
        }
        if both_sides {
            let second = mesh.coords.len() as i32;
            mesh.coords.extend(positions);
            for [a, b, c] in triangles {
                mesh.index.extend([second + *b as i32, second + *a as i32, second + *c as i32]);
            }
        }
    }

    fn mesh(&mut self, colour: Option<Rgb>) -> &mut Mesh {
        let colour = colour.map(|rgb| rgb.map(|channel| channel as f32));
        self.by_colour.entry(colour.map(|rgb| rgb.map(f32::to_bits))).or_insert_with(|| Mesh { colour, coords: Vec::new(), index: Vec::new() })
    }

    pub(in crate::pcb::model3d) fn into_scene(self) -> Result<Scene, StepError> {
        let mut scene = Scene { transforms: vec![Transform::default()], ..Scene::default() };
        for mesh in self.by_colour.into_values() {
            let Some(normals) = calc_triangle_normals(&mesh.coords, &mesh.index) else { continue };
            let n = scene.shapes.len();
            let appearance = match mesh.colour {
                None => Appearance { shininess: 0.05, specular: [0.04; 3], ambient: [0.1; 3], diffuse: [0.6; 3], ..Appearance::default() },
                Some(diffuse) => Appearance { shininess: 0.1, specular: [0.12; 3], ambient: [0.1; 3], diffuse, transparency: 0.0, ..Appearance::default() },
            };
            scene.appearances.push(appearance);
            scene.coords.push(mesh.coords);
            scene.coord_indices.push(mesh.index);
            scene.normals.push(normals);
            scene.face_sets.push(FaceSet { coords: Some(Link::Child(n)), coord_index: Some(n), normals: Some(Link::Child(n)), colors: None });
            scene.shapes.push(Shape { appearance: Some(Link::Child(n)), face_set: Some(Link::Child(n)) });
            scene.transforms[0].shapes.push(Link::Child(n));
        }
        if scene.shapes.is_empty() {
            return Err(StepError::NoGeometry);
        }
        Ok(scene)
    }
}

pub(in crate::pcb::model3d) type Compressed = CompressedShell<Point3, Curve3D, Surface>;

fn finite(point: Point3) -> bool {
    point.x.is_finite() && point.y.is_finite() && point.z.is_finite()
}

pub(in crate::pcb::model3d) fn clamp_edges(shell: &mut Compressed) {
    for edge in &mut shell.edges {
        clamp_curve(&mut edge.curve);
        if edge.vertices.0 != edge.vertices.1 {
            trim_curve(&mut edge.curve, shell.vertices[edge.vertices.0], shell.vertices[edge.vertices.1]);
        }
    }
}

pub(in crate::pcb::model3d) fn check_finite(shell: &Compressed) -> Result<(), StepError> {
    if !shell.vertices.iter().all(|vertex| finite(*vertex)) {
        return Err(StepError::NonFinite);
    }
    for edge in &shell.edges {
        let (start, end) = edge.curve.range_tuple();
        if ![start, end, (start + end) / 2.0].into_iter().all(|t| finite(edge.curve.subs(t))) {
            return Err(StepError::NonFinite);
        }
    }
    Ok(())
}

pub(in crate::pcb::model3d) struct Extent {
    low: [f64; 3],
    high: [f64; 3],
    reach_low: [f64; 3],
    reach_high: [f64; 3],
}

fn widen(low: &mut [f64; 3], high: &mut [f64; 3], point: [f64; 3]) {
    for axis in 0..3 {
        low[axis] = low[axis].min(point[axis]);
        high[axis] = high[axis].max(point[axis]);
    }
}

impl Extent {
    pub(in crate::pcb::model3d) fn of(shell: &Compressed, every_edge: bool) -> Extent {
        let mut low = [f64::MAX; 3];
        let mut high = [f64::MIN; 3];
        for vertex in &shell.vertices {
            widen(&mut low, &mut high, [vertex.x, vertex.y, vertex.z]);
        }
        let (mut reach_low, mut reach_high) = (low, high);
        for edge in shell.edges.iter().filter(|edge| every_edge || edge.vertices.0 == edge.vertices.1) {
            let (start, end) = edge.curve.range_tuple();
            for step in 0..=EDGE_SAMPLES {
                let point = edge.curve.subs(start + (end - start) * f64::from(step) / f64::from(EDGE_SAMPLES));
                widen(&mut reach_low, &mut reach_high, [point.x, point.y, point.z]);
            }
        }
        Extent { low, high, reach_low, reach_high }
    }

    fn diameter(&self) -> f64 {
        (0..3).map(|axis| (self.high[axis] - self.low[axis]).powi(2)).sum::<f64>().sqrt()
    }

    pub(in crate::pcb::model3d) fn tolerance(&self) -> f64 {
        (self.diameter() * TOLERANCE_PER_DIAMETER).max(MINIMUM_TOLERANCE)
    }

    fn reach(&self) -> f64 {
        (0..3).map(|axis| (self.reach_high[axis] - self.reach_low[axis]).powi(2)).sum::<f64>().sqrt()
    }

    fn encloses(&self, positions: &[[f64; 3]], slack: f64) -> bool {
        let (mut low, mut high) = ([f64::MAX; 3], [f64::MIN; 3]);
        for position in positions {
            widen(&mut low, &mut high, *position);
        }
        let mesh = (0..3).map(|axis| (high[axis] - low[axis]).powi(2)).sum::<f64>().sqrt();
        mesh <= self.reach() * FACE_REACH_RATIO + slack
    }

    fn holds(&self, positions: &[[f64; 3]]) -> bool {
        let margin = self.reach() * BLOW_UP_DIAMETERS;
        positions.iter().all(|position| (0..3).all(|axis| position[axis] >= self.reach_low[axis] - margin && position[axis] <= self.reach_high[axis] + margin))
    }
}

fn project(surface: &Surface, point: Point3, hint: Option<(f64, f64)>) -> Option<(f64, f64)> {
    surface
        .search_parameter(point, hint, SEARCH_ITERATIONS)
        .or_else(|| surface.search_parameter(point, None, SEARCH_ITERATIONS))
        .or_else(|| surface.search_nearest_parameter(point, hint, SEARCH_ITERATIONS))
        .or_else(|| surface.search_nearest_parameter(point, None, SEARCH_ITERATIONS))
}

fn in_range(value: f64, range: Option<(f64, f64)>, period: Option<f64>) -> bool {
    match (range, period) {
        (Some((low, high)), None) => {
            let slack = (high - low) * RANGE_SLACK;
            (low - slack..=high + slack).contains(&value)
        }
        _ => true,
    }
}

fn boundary_points(piece: &Compressed, tolerance: f64, wire: &[CompressedEdgeIndex]) -> Option<Vec<Point3>> {
    let mut points = Vec::new();
    for index in wire {
        let curve = &piece.edges.get(index.index)?.curve;
        let mut positions: Vec<Point3> = PolylineCurve::from_curve(curve, curve.range_tuple(), tolerance).into_iter().collect();
        if !index.orientation {
            positions.reverse();
        }
        positions.pop();
        points.extend(positions);
    }
    Some(points)
}

fn boundary_projects_onto_surface(piece: &Compressed, tolerance: f64, limit: f64) -> bool {
    let face = &piece.faces[0];
    let surface = &face.surface;
    let bounded = matches!(surface, Surface::BSplineSurface(_) | Surface::NurbsSurface(_));
    let (u_range, v_range) = surface.try_range_tuple();
    face.boundaries.iter().all(|wire| {
        let Some(mut points) = boundary_points(piece, tolerance, wire) else { return false };
        if let Some(&first) = points.first() {
            points.push(first);
        }
        let mut previous = None;
        for point in points {
            let Some((u, v)) = project(surface, point, previous) else { return false };
            let outside = bounded && !(in_range(u, u_range, surface.u_period()) && in_range(v, v_range, surface.v_period()));
            if outside || surface.subs(u, v).distance(point) > limit {
                return false;
            }
            previous = Some((u, v));
        }
        true
    })
}

fn is_flattened(surface: &Surface, polygon: &PolygonMesh, limit: f64) -> bool {
    let (positions, uvs) = (polygon.positions(), polygon.uv_coords());
    straight_in_v(surface) && polygon.faces().triangle_iter().any(|triangle| (0..3).any(|corner| {
        let (a, b) = (triangle[corner], triangle[(corner + 1) % 3]);
        let (Some(first), Some(second)) = (a.uv, b.uv) else { return false };
        let uv = (uvs[first] + uvs[second]) / 2.0;
        surface.subs(uv.x, uv.y).distance(positions[a.pos].midpoint(positions[b.pos])) > limit
    }))
}

fn is_wrapped(surface: &Surface, polygon: &PolygonMesh, limit: f64) -> bool {
    if matches!(surface, Surface::ElementarySurface(kind) if matches!(**kind, ElementarySurface::Plane(_))) {
        return false;
    }
    let (positions, uvs) = (polygon.positions(), polygon.uv_coords());
    let (mut wrapped, mut total) = (0usize, 0usize);
    for triangle in polygon.faces().triangle_iter() {
        total += 1;
        let cuts = (0..3).any(|corner| {
            let (a, b) = (triangle[corner], triangle[(corner + 1) % 3]);
            let (Some(first), Some(second)) = (a.uv, b.uv) else { return false };
            let uv = (uvs[first] + uvs[second]) / 2.0;
            let deviation = surface.subs(uv.x, uv.y).distance(positions[a.pos].midpoint(positions[b.pos]));
            deviation > limit && deviation > positions[a.pos].distance(positions[b.pos])
        });
        wrapped += usize::from(cuts);
    }
    wrapped >= MINIMUM_WRAPPED_TRIANGLES && wrapped as f64 > total as f64 * WRAPPED_SHARE
}

fn face_entity(table: &Table, entry: &PlaceHolder<truck_stepio::r#in::FaceAnyHolder>) -> Option<u64> {
    let PlaceHolder::Ref(Name::Entity(id)) = entry else { return None };
    match table.oriented_face.get(id) {
        Some(oriented) => match &oriented.face_element {
            PlaceHolder::Ref(Name::Entity(face)) => Some(*face),
            _ => None,
        },
        None => Some(*id),
    }
}

type FaceMesh = (Vec<[f64; 3]>, Vec<[usize; 3]>);

pub(in crate::pcb::model3d) fn mesh_piece(piece: &mut Compressed, extent: &Extent, tolerance: f64) -> Option<FaceMesh> {
    clamp_edges(piece);
    clamp_surface(&mut piece.faces[0].surface);
    if let Some(sphere) = whole_sphere(piece) {
        return Some((sphere.positions, sphere.triangles));
    }
    let allowed = extent.tolerance().max(tolerance);
    let boundary_limit = allowed * BOUNDARY_LIMIT_PER_TOLERANCE;
    if tolerance < allowed && let Some(sheet) = unroll_sheet(&*piece, tolerance) && extent.holds(&sheet.positions) {
        return Some((sheet.positions, sheet.triangles));
    }
    let general = || trimmed(&*piece, tolerance, boundary_limit).map(|mesh| (mesh.positions, mesh.triangles));
    let spline = matches!(piece.faces[0].surface, Surface::BSplineSurface(_) | Surface::NurbsSurface(_));
    if let Some(mesh) = spline.then(general).flatten() {
        return Some(mesh);
    }
    let meshed = (!winds_round(&*piece, tolerance, boundary_limit) && boundary_projects_onto_surface(&*piece, tolerance, boundary_limit)).then(|| {
        let polygon = piece.robust_triangulation(tolerance).to_polygon();
        (!is_wrapped(&piece.faces[0].surface, &polygon, allowed * WRAPPED_LIMIT_PER_TOLERANCE)).then_some(polygon)
    });
    let meshed = meshed.flatten();
    let flattened = meshed.as_ref().is_some_and(|polygon| is_flattened(&piece.faces[0].surface, polygon, tolerance * FLATTENED_LIMIT_PER_TOLERANCE));
    let meshed = meshed.map(|polygon| {
        let triangles: Vec<[usize; 3]> = polygon.faces().triangle_iter().map(|triangle| triangle.map(|vertex| vertex.pos)).collect();
        (polygon.positions().iter().map(|p| [p.x, p.y, p.z]).collect::<Vec<_>>(), triangles)
    });
    let face_extent = Extent::of(&*piece, true);
    let inside = |(positions, _): &FaceMesh| extent.holds(positions) && face_extent.encloses(positions, boundary_limit);
    let bulges = round_in_v(&piece.faces[0].surface);
    let unrolled_inside = |(positions, triangles): &FaceMesh| extent.holds(positions) && (bulges || face_extent.encloses(positions, boundary_limit)) && !triangles.is_empty();
    let unrolled = || unroll(&*piece, tolerance, boundary_limit).map(|unrolled| (unrolled.positions, unrolled.triangles));
    let filled = || fill(&*piece, tolerance).map(|filled| (filled.positions, filled.triangles));
    if let Some(round) = flattened.then(unrolled).flatten().filter(unrolled_inside) {
        return Some(round);
    }
    let fit = |(positions, triangles): &FaceMesh| sag(&piece.faces[0].surface, positions, triangles);
    let general = || if spline { None } else { general() };
    let smooth = match meshed.filter(inside) {
        Some(mesh) if spline => Some(mesh),
        Some(mesh) => {
            let rough = fit(&mesh);
            let better = (rough > tolerance * ROUGH_PER_TOLERANCE).then(general).flatten().filter(|general| fit(general) < rough * BETTER_FIT);
            better.or(Some(mesh))
        }
        None => general(),
    };
    smooth.or_else(|| unrolled().filter(unrolled_inside)).or_else(|| filled().filter(inside))
}

fn add_shell(table: &Table, colours: &Colours, placements: &Placements, guard: &Guard, shell_id: u64, shell: &ShellHolder, scale: f64, meshes: &mut Meshes) -> Result<(), StepError> {
    let kept = shell.cfs_faces.iter().filter(|entry| !face_entity(table, entry).is_some_and(|face| guard.drops(face))).cloned().collect();
    let shell = &ShellHolder { label: shell.label.clone(), cfs_faces: kept };
    let Ok(mut whole) = table.to_compressed_shell(shell) else { return Ok(()) };
    clamp_edges(&mut whole);
    check_finite(&whole)?;
    let extent = Extent::of(&whole, false);
    let tolerance = extent.tolerance() * meshes.fineness;
    let both_sides = !colours.is_solid(shell_id);
    let matrices = placements.of_shell(shell_id);
    if meshes.measure_edges {
        let extremes: Vec<[f64; 3]> = whole.edges.iter().flat_map(|edge| extremes::of_curve(&edge.curve)).collect();
        for matrix in &matrices {
            meshes.edge_extremes.extend(extremes.iter().map(|p| apply(matrix, *p).map(|c| c * scale)));
        }
    }
    let faces: Vec<_> = shell
        .cfs_faces
        .par_iter()
        .map(|entry| {
            let one = ShellHolder { label: shell.label.clone(), cfs_faces: vec![entry.clone()] };
            let mut piece = table.to_compressed_shell(&one).ok().filter(|piece| piece.faces.len() == 1)?;
            mesh_piece(&mut piece, &extent, tolerance).map(|mesh| (entry, mesh))
        })
        .collect();
    for (entry, (corners, triangles)) in faces.into_iter().flatten() {
        let colour = face_entity(table, entry).and_then(|face| colours.of_face(face, shell_id));
        for matrix in &matrices {
            let positions: Vec<[f64; 3]> = corners.iter().map(|p| apply(matrix, *p).map(|c| c * scale)).collect();
            meshes.push(colour, &positions, &triangles, both_sides);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
