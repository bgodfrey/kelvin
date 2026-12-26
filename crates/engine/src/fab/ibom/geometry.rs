use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use rayon::prelude::*;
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

pub fn outline_box(board: &Board, footprint: &Footprint) -> [[i64; 2]; 4] {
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
        Some(bounds) => (f64::from(bounds.x()), f64::from(bounds.y()), f64::from(bounds.x()) + bounds.width() as f64, f64::from(bounds.y()) + bounds.height() as f64),
        None => {
            let (x, y) = (f64::from(footprint.pos.x), f64::from(footprint.pos.y));
            (x - 5e5, y - 5e5, x + 5e5, y + 5e5)
        }
    };
    [(left, top), (right, top), (right, bottom), (left, bottom)].map(|corner| {
        let (x, y) = if rotated { turned(corner, footprint.pos, angle) } else { corner };
        [x, y].map(|value| (value / 1000.0).round() as i64)
    })
}

pub fn footprint_bounds(board: &Board) -> [i64; 4] {
    board
        .footprints
        .iter()
        .flat_map(|footprint| outline_box(board, footprint))
        .map(|[x, y]| [x, y, x, y])
        .reduce(|[left, top, right, bottom], [x, y, ..]| [left.min(x), top.min(y), right.max(x), bottom.max(y)])
        .unwrap_or([0, 0, 100_000, 100_000])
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
    for item in &board.tracks {
        match item {
            BoardTrack::Track(track) => {
                let Some(side) = side(track.layer) else { continue };
                let points = match track.mid {
                    Some(mid) => arc_points(track.start, mid, track.end),
                    None => vec![(f64::from(track.start.x), f64::from(track.start.y)), (f64::from(track.end.x), f64::from(track.end.y))],
                };
                for [a, b] in points.array_windows() {
                    let at = |value: f64| (value / 1000.0).round() as i64;
                    segments.push(json!([side, track.net, um(track.width), at(a.0), at(a.1), at(b.0), at(b.1)]));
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
    let mut job = super::super::house::plain_gerber_job(path, &wanted, staging.path(), false);
    job.create_jobs_file = false;
    let outcome = crate::pcb::plot::jobs::run(&Job::ExportPcbGerbers(job)).filter(|outcome| outcome.code == 0);
    if outcome.is_none() {
        return Err(FabError::Export("plotting the silkscreen and outline layers failed".to_string()));
    }
    let empty = Layer::default().value();
    let mut layers = Layers { bounds: None, edges: empty.clone(), front_silk: empty.clone(), back_silk: empty.clone(), front_fab: empty.clone(), back_fab: empty };
    let unreadable = |error| FabError::Io(staging.path().to_path_buf(), error);
    let files = fs::read_dir(staging.path()).map_err(unreadable)?.map(|entry| entry.map(|entry| entry.path())).collect::<Result<Vec<_>, _>>().map_err(unreadable)?;
    let read: Vec<Result<(String, GerberImage), FabError>> = files
        .par_iter()
        .map(|file| {
            let bytes = fs::read(file).map_err(|error| FabError::Io(file.clone(), error))?;
            let function = file_function(&String::from_utf8_lossy(&bytes)).to_string();
            let image = read_gerber(&bytes).map_err(|error| FabError::Io(file.clone(), std::io::Error::other(error)))?;
            Ok((function, image))
        })
        .collect();
    for file in read {
        let (function, image) = file?;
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

}
