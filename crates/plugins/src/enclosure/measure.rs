use std::collections::BTreeSet;

use kelvin_engine::assembly::mounting_hole;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::board_outline::board_polygon_outlines;
use kelvin_engine::pcb::footprint::Footprint;
use kelvin_engine::pcb::item::Drawing;
use kelvin_engine::pcb::item_bbox::drawing_bbox;
use kelvin_engine::pcb::layer::{B_CRTYD, B_CU, B_FAB, F_CRTYD, F_FAB};
use kelvin_engine::pcb::model3d::cache::ModelCache;
use kelvin_engine::pcb::model3d::placement::model_instances;
use kelvin_engine::pcb::pad::{PadAttrib, PadProp};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

const TOLERANCE: f64 = 0.03;
const AT_EDGE: f64 = -1.0;
const FACING_EDGE: f64 = -3.0;
const PAST_EDGE: f64 = 0.3;
const GUESSED: f64 = 3.0;
const MOVED: f64 = 0.05;
const SMALLEST_HOLE: i32 = 1_700_000;

#[derive(Debug, Clone, PartialEq)]
pub struct Dimensions {
    pub center: [f64; 2],
    pub width: f64,
    pub depth: f64,
    pub thickness: f64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Form {
    Rect([f64; 3]),
    Circle(f64),
    Points(Vec<[f64; 2]>),
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Outline {
    #[serde(flatten)]
    pub form: Form,
    #[serde(rename = "box")]
    pub bounds: [f64; 4],
}

#[derive(Debug, Clone)]
pub struct Hole {
    pub x: f64,
    pub y: f64,
    pub diameter: f64,
}

#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    #[serde(rename = "left")]
    MinX,
    #[serde(rename = "right")]
    MaxX,
    #[serde(rename = "front")]
    MinY,
    #[serde(rename = "back")]
    MaxY,
    #[serde(rename = "top")]
    Top,
}

impl Edge {
    const SIDES: [Edge; 4] = [Edge::MinX, Edge::MaxX, Edge::MinY, Edge::MaxY];

    pub(super) fn axis(self) -> (usize, f64) {
        match self {
            Edge::MinX => (0, -1.0),
            Edge::MaxX => (0, 1.0),
            Edge::MinY => (1, -1.0),
            Edge::MaxY => (1, 1.0),
            Edge::Top => (2, 1.0),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Part {
    pub reference: String,
    pub low: [f64; 3],
    pub high: [f64; 3],
    pub plug: Option<[f64; 2]>,
    pub upright: bool,
    pub single: bool,
    pub faces: Option<Edge>,
}

impl Part {
    fn row(&self) -> Value {
        json!([self.reference, short(self.low[0]), short(self.low[1]), short(self.low[2]), short(self.high[0]), short(self.high[1]), short(self.high[2])])
    }
}

#[derive(Debug, Clone)]
pub struct Candidate {
    pub reference: String,
    pub edge: Edge,
    pub overhang: f64,
}

#[derive(Debug, Clone)]
pub struct Measurements {
    pub board: Option<Dimensions>,
    pub outline: Option<Outline>,
    pub(super) pads: Vec<[f64; 4]>,
    pub(super) hole_names: Vec<String>,
    pub holes: Vec<Hole>,
    pub parts: Vec<Part>,
    pub candidates: Vec<Candidate>,
    pub missing_models: Vec<String>,
    pub above: f64,
    pub below: f64,
}

pub(super) fn short(value: f64) -> f64 {
    (value * 100.0).round() / 100.0 + 0.0
}

fn plug(footprint: &str) -> Option<[f64; 2]> {
    [("USB_C", [12.4, 6.5]), ("USB_Micro", [10.6, 8.5]), ("USB_Mini", [12.0, 9.0]), ("USB_A", [16.0, 8.0]), ("USB3_A", [16.0, 8.0])]
        .into_iter().find(|(word, _)| footprint.contains(word)).map(|(_, size)| size)
}

pub(super) fn polygon(board: &Board) -> Option<Vec<[f64; 2]>> {
    let (ok, poly) = board_polygon_outlines(board, false);
    if !ok || poly.outline_count() != 1 {
        return None;
    }
    let mut points: Vec<[f64; 2]> = poly.coutline(0).cpoints().iter().map(|p| [f64::from(p.x) / 1e6, -f64::from(p.y) / 1e6]).collect();
    points.dedup();
    (points.len() >= 3).then_some(points)
}

pub(super) fn bounds(points: &[[f64; 2]]) -> [f64; 4] {
    points.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |b, p| [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])])
}

fn extent(points: &[[f64; 2]], board: &Board) -> Dimensions {
    let [x0, y0, x1, y1] = bounds(points);
    Dimensions { center: [(x0 + x1) / 2.0, (y0 + y1) / 2.0], width: x1 - x0, depth: y1 - y0, thickness: f64::from(board.design.board_thickness) / 1e6 }
}

pub fn dimensions(board: &Board) -> Option<Dimensions> {
    let points = polygon(board)?;
    let square = points.len() == 4 && (0..4).all(|i| {
        let (a, b) = (points[i], points[(i + 1) % 4]);
        (a[0] == b[0]) != (a[1] == b[1])
    });
    square.then(|| extent(&points, board))
}

fn off_rounded(p: [f64; 2], half: [f64; 2], r: f64) -> f64 {
    let q = [p[0].abs() - half[0] + r, p[1].abs() - half[1] + r];
    (q[0].max(0.0).hypot(q[1].max(0.0)) + q[0].max(q[1]).min(0.0) - r).abs()
}

fn off_line(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let length = dx.hypot(dy);
    if length < 1e-9 { return (p[0] - a[0]).hypot(p[1] - a[1]); }
    let along = (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / length).clamp(0.0, length);
    (p[0] - a[0] - dx * along / length).hypot(p[1] - a[1] - dy * along / length)
}

fn simpler(points: &[[f64; 2]], kept: &mut Vec<[f64; 2]>) {
    let (first, last) = (points[0], points[points.len() - 1]);
    let far = (1..points.len() - 1).map(|i| (i, off_line(points[i], first, last))).max_by(|a, b| a.1.total_cmp(&b.1));
    match far {
        Some((i, distance)) if distance > TOLERANCE => {
            simpler(&points[..=i], kept);
            simpler(&points[i..], kept);
        }
        _ => kept.push(first),
    }
}

fn outline(points: &[[f64; 2]], center: [f64; 2]) -> Outline {
    let local: Vec<[f64; 2]> = points.iter().map(|p| [p[0] - center[0], p[1] - center[1]]).collect();
    let bounds = bounds(&local);
    let half = [bounds[2], bounds[3]];
    let radius = half[0];
    let form = if points.len() >= 12 && local.iter().all(|p| (p[0].hypot(p[1]) - radius).abs() < TOLERANCE) {
        Form::Circle(2.0 * radius)
    } else {
        let corner = local.iter().filter(|p| half[1] - p[1] < 1e-3).map(|p| p[0] + half[0]).fold(f64::INFINITY, f64::min).clamp(0.0, half[0].min(half[1]));
        if local.iter().all(|p| off_rounded(*p, half, corner) < TOLERANCE) {
            Form::Rect([2.0 * half[0], 2.0 * half[1], if corner < TOLERANCE { 0.0 } else { corner }])
        } else {
            let start = local.iter().enumerate().max_by(|a, b| (a.1[0] + a.1[1]).total_cmp(&(b.1[0] + b.1[1]))).map_or(0, |(i, _)| i);
            let mut turned = local.clone();
            turned.rotate_left(start);
            let middle = turned.iter().enumerate().max_by(|a, b| off_line(*a.1, turned[0], turned[0]).total_cmp(&off_line(*b.1, turned[0], turned[0]))).map_or(1, |(i, _)| i);
            let mut kept = Vec::new();
            simpler(&turned[..=middle], &mut kept);
            turned.push(turned[0]);
            simpler(&turned[middle..], &mut kept);
            Form::Points(kept)
        }
    };
    Outline { form, bounds }
}

fn edge_distance(points: &[[f64; 2]], from: [f64; 2], edge: Edge) -> Option<f64> {
    let (axis, sign) = edge.axis();
    let across = 1 - axis;
    (0..points.len()).filter_map(|i| {
        let (a, b) = (points[i], points[(i + 1) % points.len()]);
        if (a[across] > from[across]) == (b[across] > from[across]) { return None; }
        let share = (from[across] - a[across]) / (b[across] - a[across]);
        Some((a[axis] + share * (b[axis] - a[axis]) - from[axis]) * sign)
    }).filter(|distance| *distance >= 0.0).min_by(f64::total_cmp)
}

fn drawn_box(board: &Board, fp: &Footprint, center: [f64; 2], thickness: f64) -> Option<([f64; 3], [f64; 3])> {
    let mut low = [f64::INFINITY; 2];
    let mut high = [f64::NEG_INFINITY; 2];
    for pad in &fp.pads {
        let at = [f64::from(pad.pos.x) / 1e6 - center[0], -f64::from(pad.pos.y) / 1e6 - center[1]];
        for i in 0..2 {
            low[i] = low[i].min(at[i] - 0.5);
            high[i] = high[i].max(at[i] + 0.5);
        }
    }
    let bottom = fp.layer == B_CU;
    let drawn = |layer| fp.drawings.iter().filter(|one| matches!(one, Drawing::Shape(_)) && one.layer() == layer).filter_map(|one| drawing_bbox(board, Some(fp), one)).reduce(|mut all, one| { all.merge(&one); all });
    let [body, courtyard] = if bottom { [B_FAB, B_CRTYD] } else { [F_FAB, F_CRTYD] };
    if let Some(rect) = drawn(body).or_else(|| drawn(courtyard)) {
        let corner = |x: i32, y: i32| [f64::from(x) / 1e6 - center[0], -f64::from(y) / 1e6 - center[1]];
        for at in [corner(rect.left(), rect.top()), corner(rect.right(), rect.bottom())] {
            for i in 0..2 {
                low[i] = low[i].min(at[i]);
                high[i] = high[i].max(at[i]);
            }
        }
    }
    let z = if bottom { [-thickness - GUESSED, -thickness] } else { [0.0, GUESSED] };
    low[0].is_finite().then(|| ([low[0], low[1], z[0]], [high[0], high[1], z[1]]))
}

fn faces(fp: &Footprint, center: [f64; 2], low: [f64; 3], high: [f64; 3]) -> Option<Edge> {
    const LEAN: f64 = 0.1;
    if fp.pads.len() < 2 { return None; }
    let count = fp.pads.len() as f64;
    let pads = fp.pads.iter().fold([0.0; 2], |sum, pad| [sum[0] + f64::from(pad.pos.x) / 1e6 / count, sum[1] - f64::from(pad.pos.y) / 1e6 / count]);
    let lean = |axis: usize| ((low[axis] + high[axis]) / 2.0 + center[axis] - pads[axis]) / (high[axis] - low[axis]);
    Edge::SIDES.into_iter().map(|edge| { let (axis, sign) = edge.axis(); (edge, lean(axis) * sign) }).filter(|(_, lean)| *lean > LEAN).max_by(|a, b| a.1.total_cmp(&b.1)).map(|(edge, _)| edge)
}

pub fn measure(board: &Board, cache: &mut ModelCache) -> Measurements {
    let points = polygon(board);
    let size = points.as_ref().map(|points| extent(points, board));
    let center = size.as_ref().map_or([0.0; 2], |size| size.center);
    let thickness = f64::from(board.design.board_thickness) / 1e6;
    let mut result = Measurements {
        outline: points.as_ref().map(|points| outline(points, center)),
        board: size,
        pads: vec![],
        hole_names: vec![],
        holes: vec![],
        parts: vec![],
        candidates: vec![],
        missing_models: vec![],
        above: 0.,
        below: 0.,
    };
    let mut instances = model_instances(board, (0., 0.)).into_iter().peekable();
    for (i, fp) in board.footprints.iter().enumerate() {
        for pad in &fp.pads {
            let d = pad.padstack.drill.size;
            if d.x >= SMALLEST_HOLE
                && d.x == d.y
                && matches!(pad.attribute, PadAttrib::Pth | PadAttrib::Npth)
                && (mounting_hole(fp).is_some()
                    || pad.property == PadProp::Mechanical
                    || (pad.attribute == PadAttrib::Npth && fp.pads.len() == 1))
            {
                result.hole_names.push(fp.reference().to_owned());
                result.holes.push(Hole { x: f64::from(pad.pos.x) / 1e6 - center[0], y: -f64::from(pad.pos.y) / 1e6 - center[1], diameter: f64::from(d.x) / 1e6 });
            } else {
                let b = kelvin_engine::pcb::item_bbox::pad_bbox(pad, board.design.max_error);
                let x = |v| f64::from(v) / 1e6 - center[0];
                let y = |v| -f64::from(v) / 1e6 - center[1];
                result.pads.push([x(b.left()), y(b.bottom()), x(b.right()), y(b.top())]);
            }
        }
        let name = fp.fpid.format();
        if fp.models.is_empty() && name.starts_with("MountingHole:MountingHole_") { continue; }
        let origin = cache.origin(board, fp);
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        let mut missing = false;
        while let Some(m) = instances.next_if(|m| m.footprint == i) {
            let Some(model) = cache.get_model(&m.filename, &origin) else {
                missing = true;
                continue;
            };
            let (s, c) = m.rotation_angle.sin_cos();
            let a = m.rotation_axis;
            let mut any = false;
            for v in model.meshes.iter().flat_map(|mesh| &mesh.positions) {
                let p: [f64; 3] = std::array::from_fn(|j| f64::from(v[j]) * m.scale[j]);
                let dot = (0..3).map(|j| p[j] * a[j]).sum::<f64>();
                for j in 0..3 {
                    let k = (j + 1) % 3;
                    let l = (j + 2) % 3;
                    let t = m.translation[j] + p[j] * c + (a[k] * p[l] - a[l] * p[k]) * s + a[j] * dot * (1. - c);
                    missing |= !t.is_finite();
                    lo[j] = lo[j].min(t);
                    hi[j] = hi[j].max(t);
                }
                any = true;
            }
            missing |= !any || m.scale.contains(&0.);
        }
        let shift = [center[0], center[1], thickness / 2.0];
        let mut boxed = lo[0].is_finite().then(|| (std::array::from_fn(|j| lo[j] - shift[j]), std::array::from_fn(|j| hi[j] - shift[j])));
        if missing || boxed.is_none() {
            if fp.pads.is_empty() { continue; }
            result.missing_models.push(fp.reference().to_owned());
            boxed = boxed.or_else(|| drawn_box(board, fp, center, thickness));
        }
        let Some((low, high)) = boxed else { continue };
        result.above = result.above.max(high[2]);
        result.below = result.below.max(-low[2] - thickness);
        let part = Part { reference: fp.reference().to_owned(), low, high, plug: plug(&name), upright: ["Vertical", "U.FL", "PinHeader", "PinSocket"].iter().any(|word| name.contains(word)) && !name.contains("Horizontal"), single: fp.pads.len() < 2, faces: faces(fp, center, low, high) };
        if let Some(points) = &points {
            let middle = [(low[0] + high[0]) / 2.0 + center[0], (low[1] + high[1]) / 2.0 + center[1]];
            for edge in Edge::SIDES {
                let (axis, sign) = edge.axis();
                let face = if sign > 0.0 { high[axis] - (middle[axis] - center[axis]) } else { middle[axis] - center[axis] - low[axis] };
                if let Some(distance) = edge_distance(points, middle, edge) && face - distance >= if part.faces == Some(edge) && is_connector(&part.reference) { FACING_EDGE } else { AT_EDGE } {
                    result.candidates.push(Candidate { reference: part.reference.clone(), edge, overhang: face - distance });
                }
            }
        }
        result.parts.push(part);
    }
    result
}

fn is_connector(reference: &str) -> bool {
    let reference = reference.rsplit_once(':').map_or(reference, |(_, name)| name);
    let numbered = |word: &str| reference.strip_prefix(word).is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()));
    ["J", "P", "CON"].into_iter().any(numbered) || reference.starts_with("USB") || reference.starts_with("CN")
}

impl Measurements {
    pub fn part(&self, reference: &str) -> Option<&Part> {
        self.parts.iter().find(|part| part.reference == reference)
    }

    pub(super) fn exit(&self, reference: &str) -> Option<&Candidate> {
        const FACING: f64 = 2.0;
        const LEVEL: f64 = 0.5;
        let part = self.part(reference)?;
        let bounds = self.outline.as_ref()?.bounds;
        let weight = |one: &Candidate| one.overhang + if part.faces == Some(one.edge) { FACING } else { 0.0 };
        let past = |one: &Candidate| {
            let (axis, sign) = one.edge.axis();
            if sign > 0.0 { part.high[axis] - bounds[axis + 2] } else { bounds[axis] - part.low[axis] }
        };
        let own = || self.candidates.iter().filter(|one| one.reference == reference);
        let best = own().map(weight).fold(f64::NEG_INFINITY, f64::max);
        own().filter(|one| weight(one) >= best - LEVEL).max_by(|a, b| past(a).total_cmp(&past(b)))
    }

    pub fn connectors(&self) -> Vec<usize> {
        self.candidates.iter().enumerate().filter(|(_, one)| {
            is_connector(&one.reference) && self.part(&one.reference).is_some_and(|part| !part.upright && !part.single)
                && self.exit(&one.reference).is_some_and(|best| best.edge == one.edge)
        }).map(|(i, _)| i).collect()
    }

    pub fn closed(&self, opened: &BTreeSet<String>) -> Vec<String> {
        self.parts.iter().filter(|part| is_connector(&part.reference) && !opened.contains(&part.reference)).map(|part| part.reference.clone()).collect()
    }

    pub(super) fn state(&self) -> Value {
        let parts: Map<String, Value> = self.parts.iter().map(|part| {
            let row = part.row();
            (part.reference.clone(), json!(row.as_array().map(|row| &row[1..])))
        }).collect();
        json!({ "outline": self.outline, "holes": self.hole_rows(), "parts": parts })
    }

    fn hole_rows(&self) -> Vec<[f64; 3]> {
        self.holes.iter().map(|hole| [short(hole.x), short(hole.y), short(hole.diameter)]).collect()
    }

    pub fn changed(&self, before: &Value) -> Vec<String> {
        let now = self.state();
        let mut said = Vec::new();
        for (key, words) in [("outline", "the board outline changed"), ("holes", "the mounting holes changed")] {
            if before[key] != json!(now[key]) { said.push(words.to_owned()); }
        }
        let (Some(old), Some(new)) = (before["parts"].as_object(), now["parts"].as_object()) else { return said };
        for (name, place) in new {
            let Some(was) = old.get(name) else {
                said.push(format!("{name} is new"));
                continue;
            };
            let numbers = |value: &Value| -> Vec<f64> { value.as_array().into_iter().flatten().filter_map(Value::as_f64).collect() };
            let (a, b) = (numbers(was), numbers(place));
            if a.len() == 6 && b.len() == 6 && a.iter().zip(&b).any(|(a, b)| (a - b).abs() > MOVED) {
                said.push(format!("{name} moved by [{}, {}] mm", short(b[0] - a[0]), short(b[1] - a[1])));
            }
        }
        said.extend(old.keys().filter(|name| !new.contains_key(*name)).map(|name| format!("{name} is gone")));
        said
    }

    pub(super) fn guessed(&self) -> Value {
        const NAMED: usize = 16;
        let flat = |name: &str| ["R", "C", "L", "TP", "JP", "FB", "H", "FID"].iter().any(|word| name.strip_prefix(word).is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit())));
        let named: Vec<&str> = self.missing_models.iter().map(String::as_str).filter(|name| !flat(name)).take(NAMED).collect();
        json!({ "parts": named, "more": self.missing_models.len() - named.len(), "height_guess": GUESSED })
    }

    pub fn told(&self, asked: Option<&[String]>) -> Value {
        const TALL: usize = 10;
        let mut shown: Vec<&Part> = match asked {
            Some(names) => self.parts.iter().filter(|part| names.contains(&part.reference)).collect(),
            None => {
                let mut rest: Vec<&Part> = self.parts.iter().collect();
                rest.sort_by(|a, b| b.high[2].total_cmp(&a.high[2]));
                let tall: BTreeSet<&str> = rest.iter().take(TALL).map(|part| part.reference.as_str()).collect();
                let touched = |name: &str| is_connector(name) || ["D", "LED", "SW", "S", "BT", "LS", "MK", "DS", "RV", "ENC"].iter().any(|word| name.strip_prefix(word).is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit())));
                self.parts.iter().filter(|part| touched(&part.reference) || tall.contains(part.reference.as_str()) || self.candidates.iter().any(|one| one.reference == part.reference && one.overhang > PAST_EDGE)).take(60).collect()
            }
        };
        shown.sort_by(|a, b| a.reference.cmp(&b.reference));
        let edges: Vec<Value> = self.connectors().into_iter().map(|i| {
            let one = &self.candidates[i];
            let mut row = json!({ "part": one.reference, "side": one.edge, "sticks_out": short(one.overhang) });
            if let Some(plug) = self.part(&one.reference).and_then(|part| part.plug) { row["plug"] = json!(plug); }
            row
        }).collect();
        let mut reply = json!({
            "size": self.board.as_ref().map(|size| [short(size.width), short(size.depth), short(size.thickness)]),
            "outline": self.outline.as_ref().map(|outline| match &outline.form {
                Form::Rect([.., r]) if *r == 0.0 => json!("rectangle"),
                Form::Rect([.., r]) => json!(format!("rectangle with {} mm corners", short(*r))),
                Form::Circle(_) => json!("circle"),
                Form::Points(points) => json!(points.iter().take(40).map(|p| [short(p[0]), short(p[1])]).collect::<Vec<_>>()),
            }),
            "holes": self.hole_rows(), "above": short(self.above), "below": short(self.below),
            "connectors": edges, "parts": shown.iter().map(|part| part.row()).collect::<Vec<_>>(),
        });
        let past: Vec<&str> = self.candidates.iter().filter(|one| one.overhang > PAST_EDGE && !is_connector(&one.reference)).map(|one| one.reference.as_str()).collect();
        if !past.is_empty() { reply["past_edge"] = json!(past); }
        if shown.len() < self.parts.len() && asked.is_none() { reply["more_parts"] = json!(self.parts.len() - shown.len()); }
        if !self.missing_models.is_empty() { reply["no_model"] = self.guessed(); }
        reply
    }
}
