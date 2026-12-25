use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use serde_json::{json, Value};

use crate::gerber::{read_gerber, Geo, GerberImage};
use crate::geom::shape::ErrorLoc;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::V2;
use crate::jobs::Job;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::item::Drawing;
use crate::pcb::footprint::Footprint;
use crate::pcb::item_bbox::{drawing_bbox, pad_bbox};
use crate::pcb::layer::*;
use crate::pcb::pad::Pad;
use crate::pcb::padstack::PadShape;
use crate::pcb::track::BoardTrack;
use crate::pcb::trigo::EdaAngle;

use super::super::preflight::file_function;
use super::super::{FabError, Staging};

const PIN_ONE: [&str; 4] = ["1", "A1", "P1", "PAD1"];
const ARC_STEPS: u32 = 16;

fn um(value: i32) -> i64 {
    (i64::from(value) + 500).div_euclid(1000)
}

fn turned(point: (f64, f64), around: V2, degrees: f64) -> (f64, f64) {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let (x, y) = (point.0 - f64::from(around.x), point.1 - f64::from(around.y));
    (f64::from(around.x) + x * cos + y * sin, f64::from(around.y) - x * sin + y * cos)
}

pub fn outline_box(board: &Board, footprint: &Footprint) -> [i64; 8] {
    let max_error = board.design.max_error;
    let angle = footprint.orient.degrees();
    let mut upright = footprint.clone();
    let rotated = angle != 0.0 && crate::pcb::footprint_rotate::set_footprint_orientation(&mut upright, EdaAngle(0.0), max_error);
    let shapes = upright.drawings.iter().filter(|drawing| matches!(drawing, Drawing::Shape(_))).filter_map(|drawing| drawing_bbox(board, Some(&upright), drawing));
    let bounds = upright.pads.iter().map(|pad| pad_bbox(pad, max_error)).chain(shapes).reduce(|mut all, next| {
        all.merge(&next);
        all
    });
    let (left, top, right, bottom) = match bounds {
        Some(bounds) => (bounds.x() as f64, bounds.y() as f64, bounds.x() as f64 + bounds.width() as f64, bounds.y() as f64 + bounds.height() as f64),
        None => {
            let (x, y) = (f64::from(footprint.pos.x), f64::from(footprint.pos.y));
            (x - 5e5, y - 5e5, x + 5e5, y + 5e5)
        }
    };
    let mut corners = [0i64; 8];
    for (index, corner) in [(left, top), (right, top), (right, bottom), (left, bottom)].into_iter().enumerate() {
        let (x, y) = if rotated { turned(corner, footprint.pos, angle) } else { corner };
        corners[index * 2] = (x / 1000.0).round() as i64;
        corners[index * 2 + 1] = (y / 1000.0).round() as i64;
    }
    corners
}

pub fn footprint_bounds(board: &Board) -> [i64; 4] {
    let mut bounds = [i64::MAX, i64::MAX, i64::MIN, i64::MIN];
    for footprint in &board.footprints {
        for pair in outline_box(board, footprint).chunks(2) {
            bounds = [bounds[0].min(pair[0]), bounds[1].min(pair[1]), bounds[2].max(pair[0]), bounds[3].max(pair[1])];
        }
    }
    if bounds[0] > bounds[2] { [0, 0, 100_000, 100_000] } else { bounds }
}

fn outlines(pad: &Pad, layer: PcbLayerId, max_error: i32) -> Vec<Vec<i64>> {
    let mut set = ShapePolySet::new();
    pad.transform_shape_to_polygon(&mut set, layer, 0, max_error, ErrorLoc::Inside, max_error);
    (0..set.outline_count()).map(|index| set.coutline(index).cpoints().iter().flat_map(|point| [um(point.x), um(point.y)]).collect()).collect()
}

fn marked_numbers<'a>(numbers: &BTreeSet<&'a str>) -> Vec<&'a str> {
    let numbers: BTreeSet<&'a str> = numbers.iter().copied().filter(|number| !number.is_empty()).collect();
    if let Some(cathode) = numbers.get("K") {
        return vec![*cathode];
    }
    if let (2, true, Some(cathode)) = (numbers.len(), numbers.contains("A"), numbers.get("C")) {
        return vec![*cathode];
    }
    if numbers.contains("A") && numbers.iter().any(|number| number.contains('K')) {
        return Vec::new();
    }
    let listed: Vec<&str> = numbers.iter().copied().filter(|number| PIN_ONE.contains(number)).collect();
    if listed.is_empty() { numbers.get("A").copied().into_iter().collect() } else { listed }
}

fn pad(pad: &Pad, marked: &[&str], max_error: i32) -> Option<Value> {
    let (front, back) = (pad.padstack.layer_set.contains(F_CU), pad.padstack.layer_set.contains(B_CU));
    if !front && !back {
        return None;
    }
    let layer = if front { F_CU } else { B_CU };
    let shape = &pad.padstack.copper_layer(layer).shape;
    let center = pad.shape_pos(layer);
    let angle = pad.padstack.orientation.degrees();
    let rounded = |radius: i32| json!([1, um(center.x), um(center.y), um(shape.size.x), um(shape.size.y), angle, um(radius)]);
    let geometry = match shape.shape {
        PadShape::Circle => json!([0, um(center.x), um(center.y), um(shape.size.x / 2)]),
        PadShape::Oval => rounded(shape.size.x.min(shape.size.y) / 2),
        PadShape::Rectangle => rounded(0),
        PadShape::RoundRect => rounded(pad.padstack.round_rect_radius(layer)),
        PadShape::Trapezoid | PadShape::ChamferedRect | PadShape::Custom => json!([2, outlines(pad, layer, max_error)]),
    };
    let mut value = json!({ "s": u8::from(front) | u8::from(back) << 1, "g": geometry, "n": pad.net });
    if marked.contains(&pad.number.as_str()) {
        value["one"] = Value::Bool(true);
    }
    let drill = pad.padstack.drill.size;
    if drill.x > 0 {
        value["h"] = json!([um(pad.pos.x), um(pad.pos.y), um(drill.x), um(if drill.y > 0 { drill.y } else { drill.x }), angle]);
    }
    Some(value)
}

fn marked_pads(footprint: &Footprint) -> Vec<&str> {
    let numbers: BTreeSet<&str> = footprint.pads.iter().map(|item| item.number.as_str()).collect();
    if footprint.pads.len() > 1 { marked_numbers(&numbers) } else { Vec::new() }
}

pub fn pin_one(footprint: &Footprint) -> Vec<V2> {
    let marked = marked_pads(footprint);
    footprint.pads.iter().filter(|pad| marked.contains(&pad.number.as_str())).map(|pad| pad.pos).collect()
}

pub fn pads(board: &Board, footprint: &Footprint) -> Vec<Value> {
    let marked = marked_pads(footprint);
    footprint.pads.iter().filter_map(|item| pad(item, &marked, board.design.max_error)).collect()
}

fn arc_points(start: V2, mid: V2, end: V2) -> Vec<(f64, f64)> {
    let (ax, ay) = (f64::from(start.x), f64::from(start.y));
    let (bx, by) = (f64::from(mid.x) - ax, f64::from(mid.y) - ay);
    let (cx, cy) = (f64::from(end.x) - ax, f64::from(end.y) - ay);
    let twice = 2.0 * (bx * cy - by * cx);
    if twice.abs() < 1.0 {
        return vec![(ax, ay), (ax + cx, ay + cy)];
    }
    let ux = (cy * (bx * bx + by * by) - by * (cx * cx + cy * cy)) / twice;
    let uy = (bx * (cx * cx + cy * cy) - cx * (bx * bx + by * by)) / twice;
    let radius = ux.hypot(uy);
    let (center_x, center_y) = (ax + ux, ay + uy);
    let angle = |x: f64, y: f64| (y - uy).atan2(x - ux);
    let from = angle(0.0, 0.0);
    let turn = std::f64::consts::TAU;
    let mut sweep = (angle(cx, cy) - from).rem_euclid(turn);
    if (angle(bx, by) - from).rem_euclid(turn) > sweep {
        sweep -= turn;
    }
    (0..=ARC_STEPS)
        .map(|step| {
            let a = from + sweep * f64::from(step) / f64::from(ARC_STEPS);
            (center_x + radius * a.cos(), center_y + radius * a.sin())
        })
        .collect()
}

pub fn tracks(board: &Board) -> Value {
    let mut segments = Vec::new();
    let mut vias = Vec::new();
    let side = |layer: PcbLayerId| match layer {
        F_CU => Some(0),
        B_CU => Some(1),
        _ => None,
    };
    for item in board.tracks.iter() {
        match item {
            BoardTrack::Track(track) => {
                let Some(side) = side(track.layer) else { continue };
                let points = match track.mid {
                    Some(mid) => arc_points(track.start, mid, track.end),
                    None => vec![(f64::from(track.start.x), f64::from(track.start.y)), (f64::from(track.end.x), f64::from(track.end.y))],
                };
                for pair in points.windows(2) {
                    let at = |value: f64| (value / 1000.0).round() as i64;
                    segments.push(json!([side, track.net, um(track.width), at(pair[0].0), at(pair[0].1), at(pair[1].0), at(pair[1].1)]));
                }
            }
            BoardTrack::Via(via) => vias.push(json!([um(via.pos.x), um(via.pos.y), um(via.padstack.copper_layer(F_CU).shape.size.x), um(via.padstack.drill.size.x), via.net])),
        }
    }
    json!({ "segments": segments, "vias": vias })
}

#[derive(Default)]
struct Shapes {
    lines: BTreeMap<i64, Vec<i64>>,
    arcs: Vec<[i64; 6]>,
    polygons: Vec<Vec<i64>>,
    discs: Vec<[i64; 3]>,
}

fn steps(points: &[i64]) -> Vec<i64> {
    points.iter().enumerate().map(|(index, value)| value - if index >= 2 { points[index - 2] } else { 0 }).collect()
}

impl Shapes {
    fn value(&self) -> Value {
        let lines: Vec<Value> = self.lines.iter().map(|(width, points)| json!([width, steps(points)])).collect();
        let polygons: Vec<Vec<i64>> = self.polygons.iter().map(|points| steps(points)).collect();
        json!({ "l": lines, "a": self.arcs, "p": polygons, "c": self.discs })
    }
}

#[derive(Default)]
struct Layer {
    dark: Shapes,
    clear: Shapes,
}

impl Layer {
    fn add(&mut self, geo: &Geo, clear: bool) {
        let at = |value: f64| (value / 100.0).round() as i64;
        let degrees = |value: f64| (value * 10.0).round() as i64;
        let shapes = if clear { &mut self.clear } else { &mut self.dark };
        match geo {
            Geo::Disc { c, r } => shapes.discs.push([at(c[0]), at(c[1]), at(*r)]),
            Geo::Capsule { a, b, r } => shapes.lines.entry(at(r * 2.0)).or_default().extend([at(a[0]), at(a[1]), at(b[0]), at(b[1])]),
            Geo::Polygon(points) => shapes.polygons.push(points.iter().flat_map(|point| [at(point[0]), at(point[1])]).collect()),
            Geo::Arc { c, r, half_width, start, sweep } => shapes.arcs.push([at(c[0]), at(c[1]), at(*r), at(half_width * 2.0), degrees(*start), degrees(*sweep)]),
            Geo::Annulus { c, inner, outer } => shapes.arcs.push([at(c[0]), at(c[1]), at((inner + outer) / 2.0), at(outer - inner), 0, 3600]),
            Geo::Holed(outer, hole) => {
                self.add(outer, clear);
                self.add(hole, !clear);
            }
            Geo::Compound(parts) => {
                for (exposed, part) in parts {
                    self.add(part, clear == *exposed);
                }
            }
        }
    }

    fn of(image: &GerberImage) -> Layer {
        let mut layer = Layer::default();
        for item in &image.items {
            if let Some(geo) = image.prepare(item) {
                layer.add(&geo, image.is_clear(item));
            }
        }
        layer
    }

    fn value(&self) -> Value {
        json!({ "dark": self.dark.value(), "clear": self.clear.value() })
    }
}

pub struct Layers {
    pub bounds: Option<[i64; 4]>,
    pub edges: Value,
    pub front_silk: Value,
    pub back_silk: Value,
    pub front_fab: Value,
    pub back_fab: Value,
}

pub fn plotted(board: &Board, path: &Path) -> Result<Layers, FabError> {
    let staging = Staging::create(std::env::temp_dir().join(format!("kelvin-ibom-{}", Kiid::random())))?;
    let wanted: Vec<PcbLayerId> = [EDGE_CUTS, F_SILKS, B_SILKS, F_FAB, B_FAB].into_iter().filter(|&layer| board.enabled_layers.contains(layer)).collect();
    let job = super::super::house::plain_gerber_job(path, &wanted, staging.path(), false);
    let outcome = crate::pcb::plot::jobs::run(&Job::ExportPcbGerbers(job)).filter(|outcome| outcome.code == 0);
    if outcome.is_none() {
        return Err(FabError::Export("plotting the silkscreen and outline layers failed".to_string()));
    }
    let empty = Layer::default().value();
    let mut layers = Layers { bounds: None, edges: empty.clone(), front_silk: empty.clone(), back_silk: empty.clone(), front_fab: empty.clone(), back_fab: empty };
    let unreadable = |error| FabError::Io(staging.path().to_path_buf(), error);
    for entry in fs::read_dir(staging.path()).map_err(unreadable)? {
        let file = entry.map_err(unreadable)?.path();
        if file.extension().is_some_and(|extension| extension == "gbrjob") {
            continue;
        }
        let bytes = fs::read(&file).map_err(|error| FabError::Io(file.clone(), error))?;
        let function = file_function(&String::from_utf8_lossy(&bytes)).to_string();
        let image = read_gerber(&bytes);
        let slot = match function.as_str() {
            "Profile,NP" => {
                let bounds = image.scene().bounds();
                if !bounds.is_empty() {
                    layers.bounds = Some([bounds.min_x, bounds.min_y, bounds.max_x, bounds.max_y].map(|value| (value / 100.0).round() as i64));
                }
                &mut layers.edges
            }
            "Legend,Top" => &mut layers.front_silk,
            "Legend,Bot" => &mut layers.back_silk,
            "AssemblyDrawing,Top" => &mut layers.front_fab,
            "AssemblyDrawing,Bot" => &mut layers.back_fab,
            _ => continue,
        };
        *slot = Layer::of(&image).value();
    }
    Ok(layers)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_diode_is_marked_at_its_cathode_or_not_at_all() {
        let marked = |numbers: &[&'static str]| marked_numbers(&numbers.iter().copied().collect()).join(" ");
        assert_eq!(marked(&["A", "K"]), "K");
        assert_eq!(marked(&["A1", "A2", "K"]), "K");
        assert_eq!(marked(&["A", "C"]), "C");
        assert_eq!(marked(&["", "A", "C"]), "C");
        assert_eq!(marked(&["A", "K1", "K2"]), "");
        assert_eq!(marked(&["A", "RK", "GK", "BK"]), "");
        assert_eq!(marked(&["1", "2"]), "1");
        assert_eq!(marked(&["A1", "A2", "B1", "K1"]), "A1");
        assert_eq!(marked(&["A", "B", "C"]), "A");
        assert_eq!(marked(&["2", "3"]), "");
    }

    #[test]
    fn an_arc_goes_through_its_middle_point() {
        let points = arc_points(V2::new(1000, 0), V2::new(0, -1000), V2::new(-1000, 0));
        let middle = points[points.len() / 2];
        assert!(middle.0.abs() < 1.0 && (middle.1 + 1000.0).abs() < 1.0, "{middle:?}");
        assert!(points.iter().all(|point| point.1 <= 1.0));
    }
}
