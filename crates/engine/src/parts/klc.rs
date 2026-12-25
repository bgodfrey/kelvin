use std::collections::{BTreeMap, BTreeSet};

use super::create::paste_windows;
use super::footprint::{numbered_pads, pad_bounds};
use crate::geom::V2;
use crate::pcb::footprint::Footprint;
use crate::pcb::footprint_rotate::rotate_footprint;
use crate::pcb::item::Drawing;
use crate::pcb::layer::{B_CU, B_PASTE, F_CU, F_PASTE, Lset};
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::polyline::LineChain;
use crate::pcb::padstack::PadShape;
use crate::pcb::shape::{Shape, ShapeType};
use crate::pcb::trigo::{ANGLE_0, EdaAngle};
use crate::pcb::units::mm_to_iu;

const SNAP_GRID: f64 = 5000.0;
const SNAP_REACH: f64 = 600.0;
const COLUMN_MM: f64 = 0.3;
const ANCHOR_NOISE_MM: f64 = 0.05;
const EXPOSED_SIDE_MM: f64 = 2.0;
const EXPOSED_OFF_CENTRE_MM: f64 = 0.5;
const EXPOSED_FEWEST_PADS: usize = 5;
pub const HOLE_CLEARANCE_MM: f64 = 0.25;
const HOLE_SPARE_MM: f64 = 0.002;
const MOST_TRIMMED: f64 = 0.45;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    ByPinOne,
    Crystal,
    Header,
    AsDrawn,
}

impl Layout {
    pub fn of(prefix: &str, category: &str) -> Layout {
        match prefix {
            "J" if category.to_ascii_lowercase().contains("header") => Layout::Header,
            "J" | "SW" => Layout::AsDrawn,
            "Y" => Layout::Crystal,
            _ => Layout::ByPinOne,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Motion {
    pub quarters: u8,
    pub shift: V2,
}

impl Motion {
    pub fn degrees(self) -> f64 {
        f64::from(self.quarters) * 90.0
    }
}

fn snapped(value: i32) -> i32 {
    let value = f64::from(value);
    let grid = (value / SNAP_GRID).round() * SNAP_GRID;
    if (value - grid).abs() <= SNAP_REACH { grid as i32 } else { ((value / 100.0).round() * 100.0) as i32 }
}

fn snapped_point(point: V2) -> V2 {
    V2::new(snapped(point.x), snapped(point.y))
}

fn snap_shape(shape: &mut Shape) {
    let base = &mut shape.base;
    for point in [&mut base.start, &mut base.end] {
        *point = snapped_point(*point);
    }
    if !base.extra.is_allocated() {
        return;
    }
    base.bezier_c1 = snapped_point(base.bezier_c1);
    base.bezier_c2 = snapped_point(base.bezier_c2);
    for chain in base.poly.iter_mut().flatten().filter(|chain| chain.arcs.is_empty()) {
        let mut moved = LineChain { closed: chain.closed, ..LineChain::default() };
        for point in &chain.points {
            moved.append(snapped_point(*point));
        }
        if moved.closed && moved.points.len() > 1 && moved.points.first() == moved.points.last() {
            moved.points.pop();
            moved.shapes.pop();
        }
        *chain = moved;
    }
}

pub fn snap(footprint: &mut Footprint) {
    for pad in &mut footprint.pads {
        pad.pos = snapped_point(pad.pos);
        if pad.shape(F_CU) != PadShape::Custom {
            let size = pad.size(F_CU);
            pad.padstack.set_size(snapped_point(size), F_CU);
        }
        pad.padstack.drill.size = snapped_point(pad.padstack.drill.size);
    }
    for drawing in &mut footprint.drawings {
        match drawing {
            Drawing::Shape(shape) if shape.base.shape != ShapeType::Arc => snap_shape(shape),
            Drawing::Text(text) => text.base.pos = snapped_point(text.base.pos),
            _ => {}
        }
    }
}

fn turned(point: V2, quarters: u8) -> V2 {
    match quarters % 4 {
        0 => point,
        1 => V2::new(point.y, -point.x),
        2 => V2::new(-point.x, -point.y),
        _ => V2::new(-point.y, point.x),
    }
}

fn places(footprint: &Footprint) -> BTreeMap<String, V2> {
    let mut sums: BTreeMap<String, (i64, i64, i64)> = BTreeMap::new();
    for pad in numbered_pads(footprint) {
        let sum = sums.entry(pad.number.clone()).or_default();
        *sum = (sum.0 + i64::from(pad.pos.x), sum.1 + i64::from(pad.pos.y), sum.2 + 1);
    }
    sums.into_iter().map(|(number, (x, y, count))| (number, V2::new((x / count) as i32, (y / count) as i32))).collect()
}

fn ball(number: &str) -> Option<(&str, u32)> {
    let digits = number.find(|c: char| c.is_ascii_digit())?;
    let (row, column) = number.split_at(digits);
    if row.is_empty() || !row.bytes().all(|byte| byte.is_ascii_uppercase()) {
        return None;
    }
    column.parse().ok().map(|column| (row, column))
}

fn fits(pads: &BTreeMap<String, V2>, layout: Layout) -> bool {
    let column = mm_to_iu(COLUMN_MM);
    let low = V2::new(pads.values().map(|p| p.x).min().unwrap_or(0), pads.values().map(|p| p.y).min().unwrap_or(0));
    let high = V2::new(pads.values().map(|p| p.x).max().unwrap_or(0), pads.values().map(|p| p.y).max().unwrap_or(0));
    let centre = V2::new((low.x + high.x) / 2, (low.y + high.y) / 2);
    if pads.len() >= 4 && pads.keys().all(|number| ball(number).is_some()) {
        let Some(first) = pads.get("A1") else { return false };
        let next = pads.get("A2").is_none_or(|second| second.x > first.x && (second.y - first.y).abs() <= column);
        return next && first.x - low.x <= column && first.y - low.y <= column;
    }
    if layout == Layout::Header {
        let (Some(one), Some(two)) = (pads.get("1"), pads.get("2")) else { return false };
        let second = if two.x - one.x > column { (two.y - one.y).abs() <= column } else { two.y > one.y };
        return one.x - low.x <= column && one.y - low.y <= column && high.x - low.x <= high.y - low.y + column && second;
    }
    if pads.len() == 2 {
        let mut ordered: Vec<(&String, &V2)> = pads.iter().collect();
        ordered.sort_by(|a, b| crate::sch::lib_symbol::str_num_cmp(a.0, b.0));
        let (first, second) = (ordered[0].1, ordered[1].1);
        return second.x - first.x > (second.y - first.y).abs();
    }
    let (Some(one), Some(two)) = (pads.get("1"), pads.get("2")) else { return false };
    if layout == Layout::Crystal && pads.len() == 4 {
        return one.x < centre.x && one.y > centre.y && two.x > centre.x && (two.y - one.y).abs() <= column;
    }
    if high.y - low.y <= column {
        return one.x - low.x <= column && two.x > one.x;
    }
    let left: Vec<(&String, &V2)> = pads.iter().filter(|(_, p)| p.x - low.x <= column).collect();
    let top = left.iter().map(|(_, p)| p.y).min().unwrap_or(0);
    let below = left.iter().filter(|(number, _)| number.as_str() != "1").min_by(|a, b| crate::sch::lib_symbol::str_num_cmp(a.0, b.0));
    one.x - low.x <= column && one.y - top <= column && one.y <= centre.y + column && below.is_none_or(|(_, p)| p.y > one.y)
}

fn quarters_for(footprint: &Footprint, layout: Layout) -> Option<u8> {
    if layout == Layout::AsDrawn {
        return Some(0);
    }
    let pads = places(footprint);
    if pads.len() < 2 {
        return Some(0);
    }
    [0, 1, 3, 2].into_iter().find(|&quarters| {
        let moved: BTreeMap<String, V2> = pads.iter().map(|(number, point)| (number.clone(), turned(*point, quarters))).collect();
        fits(&moved, layout)
    })
}

fn translate(footprint: &mut Footprint, shift: V2) {
    for pad in &mut footprint.pads {
        pad.pos += shift;
    }
    for zone in &mut footprint.zones {
        for chain in &mut zone.outline {
            chain.translate(shift);
        }
        for fill in zone.fills.values_mut() {
            for chain in &mut fill.outlines {
                chain.translate(shift);
            }
        }
    }
    for drawing in &mut footprint.drawings {
        match drawing {
            Drawing::Shape(shape) => shape.base.move_by(shift),
            Drawing::Text(text) => text.base.pos += shift,
            _ => {}
        }
    }
}

pub fn mostly_surface(footprint: &Footprint) -> bool {
    let numbered: Vec<&Pad> = numbered_pads(footprint).collect();
    let surface = numbered.iter().filter(|pad| pad.attribute == PadAttrib::Smd).count();
    surface * 2 > numbered.len()
}

fn anchor_shift(footprint: &Footprint) -> V2 {
    if !mostly_surface(footprint) {
        return numbered_pads(footprint).find(|pad| pad.number == "1" || pad.number == "A1").map_or(V2::default(), |pad| V2::new(-pad.pos.x, -pad.pos.y));
    }
    let mut bounds: Option<crate::geom::box2::Box2I> = None;
    for pad in &footprint.pads {
        match &mut bounds {
            Some(bounds) => {
                bounds.merge(&pad_bounds(pad));
            }
            None => bounds = Some(pad_bounds(pad)),
        }
    }
    let Some(bounds) = bounds else { return V2::default() };
    let centre = snapped_point(V2::new((bounds.left() + bounds.right()) / 2, (bounds.top() + bounds.bottom()) / 2));
    let noise = mm_to_iu(ANCHOR_NOISE_MM);
    if centre.x.abs() <= noise && centre.y.abs() <= noise { V2::new(-centre.x, -centre.y) } else { V2::default() }
}

pub fn orient(footprint: &mut Footprint, layout: Layout, notes: &mut Vec<String>) -> Motion {
    let quarters = quarters_for(footprint, layout).unwrap_or_else(|| {
        notes.push("no quarter turn puts pin 1 where KiCad's libraries have it; the footprint keeps the source's orientation".to_string());
        0
    });
    if quarters != 0 {
        let turn = EdaAngle(f64::from(quarters) * 90.0);
        if rotate_footprint(footprint, turn, super::footprint::MAX_ERROR) {
            footprint.orient = ANGLE_0;
        }
    }
    let shift = anchor_shift(footprint);
    translate(footprint, shift);
    Motion { quarters, shift }
}

fn world_size(pad: &Pad) -> Option<V2> {
    let size = pad.size(F_CU);
    let angle = pad.padstack.orientation.normalized().degrees();
    if (angle % 180.0).abs() < 1e-6 {
        Some(size)
    } else if ((angle - 90.0) % 180.0).abs() < 1e-6 {
        Some(V2::new(size.y, size.x))
    } else {
        None
    }
}

fn boxed(shape: PadShape) -> bool {
    matches!(shape, PadShape::Rectangle | PadShape::RoundRect | PadShape::Oval | PadShape::Circle)
}

pub fn window_exposed_pads(footprint: &mut Footprint, notes: &mut Vec<String>) {
    let pads = places(footprint);
    if pads.len() < EXPOSED_FEWEST_PADS {
        return;
    }
    let middle = |pick: fn(&V2) -> i32| (pads.values().map(pick).min().unwrap_or(0) + pads.values().map(pick).max().unwrap_or(0)) / 2;
    let centre = V2::new(middle(|p| p.x), middle(|p| p.y));
    let (side, off) = (mm_to_iu(EXPOSED_SIDE_MM), mm_to_iu(EXPOSED_OFF_CENTRE_MM));
    let mut windows = Vec::new();
    let mut numbers = BTreeSet::new();
    for pad in &mut footprint.pads {
        let exposed = pad.attribute == PadAttrib::Smd
            && !pad.number.is_empty()
            && boxed(pad.shape(F_CU))
            && pad.padstack.layer_set.contains(F_PASTE)
            && (pad.pos.x - centre.x).abs() <= off
            && (pad.pos.y - centre.y).abs() <= off;
        let Some(size) = world_size(pad).filter(|size| exposed && size.x >= side && size.y >= side) else { continue };
        pad.padstack.layer_set = pad.padstack.layer_set.without(Lset::of(&[F_PASTE, B_PASTE]));
        pad.padstack.solder_paste_margin = None;
        numbers.insert(pad.number.clone());
        windows.extend(paste_windows(pad.pos, [f64::from(size.x) / 1e6, f64::from(size.y) / 1e6]));
    }
    if !windows.is_empty() {
        footprint.pads.extend(windows);
        let numbers: Vec<String> = numbers.into_iter().collect();
        notes.push(format!("the paste of the exposed pad {} is split into windows, as KiCad's libraries do", numbers.join(", ")));
    }
}

fn hole_samples(pad: &Pad) -> Vec<(f64, f64, f64)> {
    let drill = pad.padstack.drill.size;
    let size = if drill.x > 0 { drill } else { pad.size(F_CU) };
    let angle = pad.padstack.orientation.normalized().degrees().to_radians();
    let (long, short) = (f64::from(size.x.max(size.y)), f64::from(size.x.min(size.y)));
    let along = if size.x >= size.y { (angle.cos(), -angle.sin()) } else { (angle.sin(), angle.cos()) };
    let reach = (long - short) / 2.0;
    let steps = if reach > 0.0 { 8 } else { 0 };
    (0..=steps)
        .map(|step| {
            let t = if steps == 0 { 0.0 } else { reach * (f64::from(step) / f64::from(steps) * 2.0 - 1.0) };
            (f64::from(pad.pos.x) + along.0 * t, f64::from(pad.pos.y) + along.1 * t, short / 2.0)
        })
        .collect()
}

#[derive(Debug, Clone, Copy)]
struct Rect {
    low: (f64, f64),
    high: (f64, f64),
}

impl Rect {
    fn gap(self, (x, y, radius): (f64, f64, f64)) -> f64 {
        let dx = (self.low.0 - x).max(x - self.high.0).max(0.0);
        let dy = (self.low.1 - y).max(y - self.high.1).max(0.0);
        dx.hypot(dy) - radius
    }

    fn pulled(self, side: usize, holes: &[(f64, f64, f64)], need: f64) -> Rect {
        let axis_gap = |value: f64, low: f64, high: f64| (low - value).max(value - high).max(0.0);
        let mut moved = self;
        for &(x, y, radius) in holes {
            let total = radius + need;
            let across = if side < 2 { axis_gap(y, self.low.1, self.high.1) } else { axis_gap(x, self.low.0, self.high.0) };
            if across >= total || self.gap((x, y, radius)) >= need {
                continue;
            }
            let back = (total * total - across * across).sqrt();
            match side {
                0 => moved.low.0 = moved.low.0.max(x + back),
                1 => moved.high.0 = moved.high.0.min(x - back),
                2 => moved.low.1 = moved.low.1.max(y + back),
                _ => moved.high.1 = moved.high.1.min(y - back),
            }
        }
        moved
    }
}

pub fn clear_holes(footprint: &mut Footprint, notes: &mut Vec<String>) {
    let holes: Vec<(f64, f64, f64)> = footprint.pads.iter().filter(|pad| pad.attribute == PadAttrib::Npth).flat_map(hole_samples).collect();
    if holes.is_empty() {
        return;
    }
    let need = f64::from(mm_to_iu(HOLE_CLEARANCE_MM + HOLE_SPARE_MM));
    let mut shortened = BTreeSet::new();
    let mut left = BTreeSet::new();
    for pad in &mut footprint.pads {
        if pad.attribute == PadAttrib::Npth || !pad.padstack.layer_set.and(Lset::of(&[F_CU, B_CU])).any() {
            continue;
        }
        let bounds = pad_bounds(pad);
        let rect = Rect { low: (f64::from(bounds.left()), f64::from(bounds.top())), high: (f64::from(bounds.right()), f64::from(bounds.bottom())) };
        if holes.iter().all(|&hole| rect.gap(hole) >= f64::from(mm_to_iu(HOLE_CLEARANCE_MM))) {
            continue;
        }
        let size = world_size(pad).filter(|_| pad.attribute == PadAttrib::Smd && boxed(pad.shape(F_CU)) && pad.shape(F_CU) != PadShape::Circle);
        let cut = size.and_then(|_| {
            (0..4)
                .filter_map(|side| {
                    let moved = rect.pulled(side, &holes, need);
                    let (width, height) = (moved.high.0 - moved.low.0, moved.high.1 - moved.low.1);
                    let (whole_width, whole_height) = (rect.high.0 - rect.low.0, rect.high.1 - rect.low.1);
                    let kept = width >= whole_width * (1.0 - MOST_TRIMMED) && height >= whole_height * (1.0 - MOST_TRIMMED);
                    (kept && holes.iter().all(|&hole| moved.gap(hole) >= f64::from(mm_to_iu(HOLE_CLEARANCE_MM)))).then_some((whole_width * whole_height - width * height, moved))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0))
        });
        let Some((_, moved)) = cut else {
            left.insert(pad.number.clone());
            continue;
        };
        let round = |value: f64| ((value / 1000.0).round() * 1000.0) as i32;
        let world = V2::new(round(moved.high.0 - moved.low.0), round(moved.high.1 - moved.low.1));
        let swapped = world_size(pad) != Some(pad.size(F_CU));
        pad.padstack.set_size(if swapped { V2::new(world.y, world.x) } else { world }, F_CU);
        let tenth = |value: f64| ((value / 100.0).round() * 100.0) as i32;
        pad.pos = V2::new(tenth((moved.low.0 + moved.high.0) / 2.0), tenth((moved.low.1 + moved.high.1) / 2.0));
        shortened.insert(pad.number.clone());
    }
    let listed = |set: BTreeSet<String>| set.into_iter().collect::<Vec<_>>().join(", ");
    if !shortened.is_empty() {
        notes.push(format!("pads {} are shortened to keep {HOLE_CLEARANCE_MM} mm from the holes, which the source's land does not", listed(shortened)));
    }
    if !left.is_empty() {
        notes.push(format!("pads {} are closer than {HOLE_CLEARANCE_MM} mm to a hole; check them against the datasheet before DRC", listed(left)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ball_grid_drawn_upside_down_gets_a1_top_left() {
        let pad = |number: &str, x: f64, y: f64| format!(r#"(pad "{number}" smd circle (at {x} {y}) (size 0.4 0.4) (layers "F.Cu" "F.Paste" "F.Mask"))"#);
        let text = format!(r#"(footprint "B" (layer "F.Cu") {} {} {} {})"#, pad("A1", 0.5, 0.5), pad("A2", -0.5, 0.5), pad("B1", 0.5, -0.5), pad("B2", -0.5, -0.5));
        let mut footprint = crate::pcb::parse_footprint(&text).unwrap();
        let motion = orient(&mut footprint, Layout::ByPinOne, &mut Vec::new());
        assert_eq!(motion.quarters, 2);
        let at: Vec<V2> = footprint.pads.iter().map(|pad| pad.pos).collect();
        assert_eq!(at, [V2::new(-500_000, -500_000), V2::new(500_000, -500_000), V2::new(-500_000, 500_000), V2::new(500_000, 500_000)]);
    }
}
