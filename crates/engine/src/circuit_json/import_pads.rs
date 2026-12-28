use crate::geom::V2;
use crate::pcb::footprint::FP_BOARD_ONLY;
use crate::pcb::layer::*;
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::padstack::{DrillShape, PadShape, Primitive};
use crate::pcb::polyline::LineChain;
use crate::pcb::shape::{FillType, Shape};
use crate::pcb::trigo::{EdaAngle, rotate_point};
use crate::pcb::units::mm_to_iu;

use super::import::{Import, new_footprint, point};
use super::import_art::{circle_shape, poly_shape, rectangle_corners, segment_shape};
use super::reader::Element;
use super::report::Report;

pub(super) const ANCHOR: i32 = 1000;
const MATCH: i32 = 1000;

#[derive(Clone, Copy, PartialEq)]
enum Outline {
    Circle,
    Rect,
    Pill,
}

struct Paste {
    element: String,
    pad: Option<String>,
    component: Option<String>,
    layer: PcbLayerId,
    outline: Option<Outline>,
    center: V2,
    size: V2,
    radius: i32,
    angle: f64,
    points: Vec<V2>,
}

struct Land {
    attribute: PadAttrib,
    pos: V2,
    shape: PadShape,
    size: V2,
    radius: i32,
    angle: f64,
    offset: V2,
    drill: Option<(DrillShape, V2)>,
    polygon: Vec<V2>,
}

impl Land {
    fn new(attribute: PadAttrib, pos: V2, shape: PadShape, size: V2) -> Land {
        Land { attribute, pos, shape, size, radius: 0, angle: 0.0, offset: V2::default(), drill: None, polygon: Vec::new() }
    }

    fn rect(attribute: PadAttrib, pos: V2, size: V2, radius: i32) -> Land {
        let shape = if radius > 0 { PadShape::RoundRect } else { PadShape::Rectangle };
        Land { radius, ..Land::new(attribute, pos, shape, size) }
    }

    fn pill(attribute: PadAttrib, pos: V2, size: V2, radius: i32) -> Land {
        if 2 * radius + MATCH >= size.x.min(size.y) { Land::new(attribute, pos, PadShape::Oval, size) } else { Land::rect(attribute, pos, size, radius) }
    }

    fn pad(&self, copper: i32) -> Pad {
        let mut pad = Pad::new(self.pos, copper);
        pad.attribute = self.attribute;
        pad.padstack.orientation = EdaAngle(self.angle).normalized();
        let props = &mut pad.padstack.copper_layer_mut(F_CU).shape;
        props.shape = self.shape;
        props.size = self.size;
        props.offset = self.offset;
        if self.shape == PadShape::RoundRect {
            props.round_rect_radius_ratio = (f64::from(self.radius) / f64::from(self.size.x.min(self.size.y).max(1))).min(0.5);
        }
        if !self.polygon.is_empty() {
            props.shape = PadShape::Custom;
            props.anchor_shape = PadShape::Circle;
            props.size = V2 { x: anchor_size(&self.polygon, self.pos), y: anchor_size(&self.polygon, self.pos) };
            let relative: Vec<V2> = self.polygon.iter().map(|p| *p - self.pos).collect();
            pad.padstack.copper_layer_mut(F_CU).custom_shapes = vec![Primitive { shape: poly_shape(F_CU, &relative, 0), proxy: false }];
        }
        match self.drill {
            Some((shape, size)) => {
                pad.padstack.drill.shape = shape;
                pad.padstack.drill.size = size;
            }
            None => pad.padstack.drill.size = V2::default(),
        }
        pad
    }
}

fn contains(polygon: &[V2], p: V2) -> bool {
    let mut chain = LineChain::default();
    polygon.iter().for_each(|point| chain.append(*point));
    let mut inside = false;
    for (index, a) in polygon.iter().enumerate() {
        let b = polygon[(index + 1) % polygon.len()];
        if (a.y > p.y) != (b.y > p.y) && f64::from(p.x) < f64::from(b.x - a.x) * f64::from(p.y - a.y) / f64::from(b.y - a.y) + f64::from(a.x) {
            inside = !inside;
        }
    }
    inside
}

pub(super) fn reach_inside(polygon: &[V2], p: V2) -> i32 {
    if !contains(polygon, p) {
        return 0;
    }
    let edges = polygon.iter().zip(polygon.iter().cycle().skip(1));
    let nearest = edges.fold(f64::MAX, |nearest, (a, b)| {
        let (dx, dy) = (f64::from(b.x - a.x), f64::from(b.y - a.y));
        let (px, py) = (f64::from(p.x - a.x), f64::from(p.y - a.y));
        let along = ((px * dx + py * dy) / (dx * dx + dy * dy).max(1.0)).clamp(0.0, 1.0);
        nearest.min((px - along * dx).hypot(py - along * dy))
    });
    nearest as i32
}

fn anchor_size(polygon: &[V2], at: V2) -> i32 {
    (2 * reach_inside(polygon, at) - 2).max(ANCHOR)
}

fn anchor_of(polygon: &[V2]) -> V2 {
    let count = polygon.len() as i64;
    let sum = polygon.iter().fold((0i64, 0i64), |sum, p| (sum.0 + i64::from(p.x), sum.1 + i64::from(p.y)));
    let centre = V2 { x: (sum.0 / count) as i32, y: (sum.1 / count) as i32 };
    if contains(polygon, centre) { centre } else { polygon[0] }
}

pub(super) fn size_of(element: &mut Element, width: &str, height: &str) -> Option<V2> {
    let (w, h) = (element.mm(width), element.mm(height));
    let size = V2 { x: mm_to_iu(w?), y: mm_to_iu(h?) };
    (size.x > 0 && size.y > 0).then_some(size)
}

pub(super) fn position(element: &mut Element) -> Option<V2> {
    let (x, y) = (element.mm("x"), element.mm("y"));
    Some(point(x?, y?))
}

fn radius_of(element: &mut Element, keys: &[&str]) -> i32 {
    mm_to_iu(keys.iter().filter_map(|key| element.mm(key)).fold(0.0, f64::max))
}

fn smt_land(element: &mut Element, report: &mut Report) -> Option<Land> {
    let shape = element.text("shape")?;
    if shape == "polygon" {
        let points: Vec<V2> = element.points("points", report)?.into_iter().map(|(x, y)| point(x, y)).collect();
        if points.len() < 3 {
            return None;
        }
        let mut land = Land::new(PadAttrib::Smd, anchor_of(&points), PadShape::Custom, V2 { x: ANCHOR, y: ANCHOR });
        land.polygon = points;
        return Some(land);
    }
    let pos = position(element)?;
    let mut land = match shape.as_str() {
        "circle" => {
            let diameter = 2 * mm_to_iu(element.mm("radius")?);
            Land::new(PadAttrib::Smd, pos, PadShape::Circle, V2 { x: diameter, y: diameter })
        }
        "rect" | "rotated_rect" => {
            let size = size_of(element, "width", "height")?;
            Land::rect(PadAttrib::Smd, pos, size, radius_of(element, &["corner_radius", "rect_border_radius"]))
        }
        "pill" | "rotated_pill" => {
            let size = size_of(element, "width", "height")?;
            let radius = mm_to_iu(element.mm("radius")?);
            Land::pill(PadAttrib::Smd, pos, size, radius)
        }
        _ => return None,
    };
    if shape.starts_with("rotated") {
        land.angle = element.degrees("ccw_rotation").unwrap_or(0.0);
    }
    Some(land)
}

fn offset_land(element: &mut Element, land: &mut Land, pad_angle: f64) {
    let (ox, oy) = (element.mm("hole_offset_x").unwrap_or(0.0), element.mm("hole_offset_y").unwrap_or(0.0));
    let centre = land.pos;
    land.pos = centre + V2 { x: mm_to_iu(ox), y: -mm_to_iu(oy) };
    land.offset = rotate_point(centre - land.pos, -EdaAngle(pad_angle));
}

fn drill_in_pad(size: V2, hole_angle: f64, pad_angle: f64, report: &mut Report, id: &str) -> (DrillShape, V2) {
    let turn = (hole_angle - pad_angle).rem_euclid(180.0);
    let size = if (turn - 90.0).abs() < 1e-6 {
        V2 { x: size.y, y: size.x }
    } else {
        if turn > 1e-6 && 180.0 - turn > 1e-6 {
            report.changed("plated slot turned against its pad: KiCad turns the slot with the pad", id);
        }
        size
    };
    (DrillShape::Oblong, size)
}

fn plated_land(element: &mut Element, report: &mut Report) -> Option<Land> {
    let shape = element.text("shape")?;
    let pos = position(element)?;
    element.text("hole_shape");
    element.text("pad_shape");
    let id = element.id.clone();
    let round = |d: i32| V2 { x: d, y: d };
    let land = match shape.as_str() {
        "circle" => {
            let outer = mm_to_iu(element.mm("outer_diameter")?);
            let mut land = Land::new(PadAttrib::Pth, pos, PadShape::Circle, round(outer));
            land.drill = Some((DrillShape::Circle, round(mm_to_iu(element.mm("hole_diameter")?))));
            land
        }
        "oval" | "pill" => {
            let outer = size_of(element, "outer_width", "outer_height")?;
            let mut land = Land::new(PadAttrib::Pth, pos, PadShape::Oval, outer);
            land.angle = element.degrees("ccw_rotation").unwrap_or(0.0);
            land.drill = Some((DrillShape::Oblong, size_of(element, "hole_width", "hole_height")?));
            if shape == "oval" {
                report.changed("oval plated hole drawn as KiCad's stadium-shaped oval", id);
            }
            land
        }
        "circular_hole_with_rect_pad" | "pill_hole_with_rect_pad" | "rotated_pill_hole_with_rect_pad" => {
            let size = size_of(element, "rect_pad_width", "rect_pad_height")?;
            let mut land = Land::rect(PadAttrib::Pth, pos, size, radius_of(element, &["rect_border_radius"]));
            land.angle = element.degrees("rect_ccw_rotation").unwrap_or(0.0);
            land.drill = Some(if shape.starts_with("circular") {
                (DrillShape::Circle, round(mm_to_iu(element.mm("hole_diameter")?)))
            } else {
                let hole = size_of(element, "hole_width", "hole_height")?;
                let hole_angle = element.degrees("hole_ccw_rotation").unwrap_or(0.0);
                drill_in_pad(hole, hole_angle, land.angle, report, &id)
            });
            let angle = land.angle;
            offset_land(element, &mut land, angle);
            land
        }
        "hole_with_polygon_pad" => {
            let outline = element.points("pad_outline", report)?;
            if outline.len() < 3 {
                return None;
            }
            let mut land = Land::new(PadAttrib::Pth, pos, PadShape::Custom, round(ANCHOR));
            land.polygon = outline.into_iter().map(|(x, y)| pos + V2 { x: mm_to_iu(x), y: -mm_to_iu(y) }).collect();
            let angle = element.degrees("ccw_rotation").unwrap_or(0.0);
            land.drill = Some(match element.mm("hole_diameter") {
                Some(d) => (DrillShape::Circle, round(mm_to_iu(d))),
                None => drill_in_pad(size_of(element, "hole_width", "hole_height")?, angle, 0.0, report, &id),
            });
            offset_land(element, &mut land, 0.0);
            land.offset = V2::default();
            if 2 * reach_inside(&land.polygon, land.pos) < ANCHOR {
                report.changed("polygon pad does not surround its drill", id);
            }
            land
        }
        _ => return None,
    };
    Some(land)
}

fn hole_land(element: &mut Element, report: &mut Report) -> Option<Land> {
    let shape = element.text("hole_shape")?;
    let pos = position(element)?;
    let (pad_shape, size, drill) = match shape.as_str() {
        "circle" | "square" => {
            let d = mm_to_iu(element.mm("hole_diameter")?);
            if shape == "square" {
                report.changed("square hole drilled as a round hole of the same width", element.id.clone());
            }
            (PadShape::Circle, V2 { x: d, y: d }, DrillShape::Circle)
        }
        "rect" | "oval" | "pill" | "rotated_pill" => {
            if shape == "rect" || shape == "oval" {
                report.changed(format!("{shape} hole drilled as a slot with round ends"), element.id.clone());
            }
            (PadShape::Oval, size_of(element, "hole_width", "hole_height")?, DrillShape::Oblong)
        }
        _ => return None,
    };
    let mut land = Land::new(PadAttrib::Npth, pos, pad_shape, size);
    land.angle = element.degrees("ccw_rotation").unwrap_or(0.0);
    land.drill = Some((drill, size));
    Some(land)
}

fn conforming_margin(land: &Land, paste: &Paste) -> Option<(i32, f64)> {
    let outline = match land.shape {
        PadShape::Circle => Outline::Circle,
        PadShape::Rectangle | PadShape::RoundRect => Outline::Rect,
        PadShape::Oval => Outline::Pill,
        _ => return None,
    };
    let turn = (land.angle - paste.angle).rem_euclid(180.0);
    let aligned = outline == Outline::Circle || !(1e-6..=180.0 - 1e-6).contains(&turn);
    let centred = (paste.center.x - land.pos.x).abs() <= MATCH && (paste.center.y - land.pos.y).abs() <= MATCH;
    if paste.outline != Some(outline) || !aligned || !centred || paste.points.len() > 2 {
        return None;
    }
    let (dx, dy) = ((paste.size.x - land.size.x) / 2, (paste.size.y - land.size.y) / 2);
    let expected = match land.shape {
        PadShape::RoundRect => (f64::from(land.radius) * f64::from(paste.size.x.min(paste.size.y)) / f64::from(land.size.x.min(land.size.y))) as i32,
        _ => 0,
    };
    if outline == Outline::Rect && (paste.radius - expected).abs() > 20 * MATCH {
        return None;
    }
    if (dx - dy).abs() <= MATCH {
        return Some((dx, 0.0));
    }
    let (rx, ry) = (f64::from(dx) / f64::from(land.size.x), f64::from(dy) / f64::from(land.size.y));
    ((rx - ry).abs() < 1e-4).then_some((0, rx))
}

fn paste_shapes(paste: &Paste) -> Vec<Shape> {
    let filled = |mut shape: Shape| {
        shape.base.fill = FillType::FilledShape;
        shape
    };
    let (size, at) = (paste.size, paste.center);
    match paste.outline {
        Some(Outline::Circle) => vec![filled(circle_shape(paste.layer, at, size.x / 2, 0))],
        Some(Outline::Rect) => vec![poly_shape(paste.layer, &rectangle_corners(at, size, paste.angle), 0)],
        Some(Outline::Pill) => {
            let width = size.x.min(size.y);
            let half = rotate_point(V2 { x: (size.x - width) / 2, y: (size.y - width) / 2 }, EdaAngle(paste.angle));
            if half == V2::default() {
                vec![filled(circle_shape(paste.layer, at, width / 2, 0))]
            } else {
                vec![segment_shape(paste.layer, at - half, at + half, width)]
            }
        }
        None => vec![poly_shape(paste.layer, &paste.points, 0)],
    }
}

fn read_paste(mut element: Element, report: &mut Report) -> Option<Paste> {
    let id = element.id.clone();
    let shape = element.text("shape").unwrap_or_default();
    let layer = match element.layer("layer").as_deref() {
        Some("top") => F_PASTE,
        Some("bottom") => B_PASTE,
        _ => {
            report.dropped("pcb_solder_paste: not on top or bottom", id);
            return None;
        }
    };
    let mut paste = Paste { element: id.clone(), pad: element.text("pcb_smtpad_id"), component: element.text("pcb_component_id"), layer, outline: None, center: V2::default(), size: V2::default(), radius: 0, angle: element.degrees("ccw_rotation").unwrap_or(0.0), points: Vec::new() };
    let read = match shape.as_str() {
        "polygon" => {
            paste.points = element.points("points", report).unwrap_or_default().into_iter().map(|(x, y)| point(x, y)).collect();
            (paste.points.len() > 2).then_some(())
        }
        "circle" => position(&mut element).zip(element.mm("radius")).map(|(center, r)| {
            let diameter = 2 * mm_to_iu(r);
            (paste.outline, paste.center, paste.size) = (Some(Outline::Circle), center, V2 { x: diameter, y: diameter });
        }),
        "rect" | "rotated_rect" | "pill" | "rotated_pill" | "oval" => position(&mut element).zip(size_of(&mut element, "width", "height")).map(|(center, size)| {
            let rect = shape.ends_with("rect");
            paste.radius = radius_of(&mut element, &["corner_radius", "radius"]);
            (paste.center, paste.size) = (center, size);
            paste.outline = Some(if rect { Outline::Rect } else { Outline::Pill });
            if shape == "oval" {
                report.changed("oval paste opening drawn with round ends", id.clone());
            }
            if rect && paste.radius > 0 {
                paste.points = vec![center];
            }
        }),
        _ => None,
    };
    if read.is_none() {
        report.dropped(format!("pcb_solder_paste: unusable {shape} geometry"), id);
    }
    element.finish(report);
    read.map(|()| paste)
}

struct Facts {
    component: Option<String>,
    port: Option<String>,
    hints: Vec<String>,
    mask_margin: Option<i32>,
    paste_margin: Option<i32>,
    covered: bool,
}

fn facts(element: &mut Element) -> Facts {
    let mask = element.mm("soldermask_margin").map(mm_to_iu);
    Facts {
        component: element.text("pcb_component_id"),
        port: element.text("pcb_port_id"),
        hints: element.strings("port_hints").unwrap_or_default(),
        mask_margin: mask,
        paste_margin: element.mm("solderpaste_margin").map(mm_to_iu),
        covered: element.flag("is_covered_with_solder_mask").unwrap_or(false),
    }
}

impl Import {
    fn connect(&mut self, pad: &mut Pad, facts: &Facts, id: &str) {
        let port = facts.port.as_ref().and_then(|port| self.ports.get(port));
        if facts.port.is_some() && port.is_none() {
            self.report.changed("pad names a pcb_port that does not exist", id);
        }
        let fallback = facts.hints.iter().find(|hint| hint.parse::<u32>().is_ok()).or(facts.hints.first()).cloned();
        let number = port.and_then(|port| port.number.clone()).or(fallback).unwrap_or_default();
        let function = port.map(|port| port.name.clone()).unwrap_or_default();
        if facts.hints.iter().any(|hint| *hint != number && *hint != function && *hint != format!("pin{number}")) {
            self.report.dropped("port_hints: extra pin aliases", id);
        }
        pad.net = port.and_then(|port| self.nets.code("p", Some(&port.source_id))).unwrap_or(0);
        if function != number {
            pad.pin_function = function;
        }
        pad.number = number;
    }

    fn attach(&mut self, pad: Pad, facts: &Facts, element: &Element, layer: PcbLayerId) {
        match self.footprint_of(facts.component.as_deref(), element) {
            Some(index) => self.footprints[index].pads.push(pad),
            None => {
                let reference = format!("PAD{}", self.footprints.len() + 1);
                let mut footprint = new_footprint(&reference, "", &element.kind, pad.pos, layer);
                footprint.attributes |= FP_BOARD_ONLY;
                footprint.pads.push(pad);
                self.footprints.push(footprint);
                self.report.changed(format!("{} outside a component was wrapped in its own footprint", element.kind), element.id.clone());
            }
        }
    }

    fn smt_pad(&mut self, mut element: Element, pastes: &mut Vec<Paste>, explicit_paste: bool) {
        let Some(layer) = element.layer("layer").and_then(|name| self.copper_layer(&name)) else {
            return self.skip(&element, "layer is missing or not on this board");
        };
        let Some(mut land) = smt_land(&mut element, &mut self.report) else { return self.skip(&element, "unusable geometry") };
        let facts = facts(&mut element);
        if !land.polygon.is_empty() {
            let port = facts.port.as_ref().and_then(|port| self.ports.get(port)).and_then(|port| port.at);
            if let Some(at) = port.filter(|at| 2 * reach_inside(&land.polygon, *at) >= ANCHOR) {
                land.pos = at;
            }
            if 2 * reach_inside(&land.polygon, land.pos) < ANCHOR {
                self.report.changed("polygon pad: the anchor circle KiCad needs reaches outside the polygon", element.id.clone());
            }
        }
        let mut pad = land.pad(self.copper);
        let back = layer == B_CU;
        let (mask, paste_layer) = if back { (B_MASK, B_PASTE) } else { (F_MASK, F_PASTE) };
        let mut layers = vec![layer];
        let outer = layer == F_CU || back;
        if outer && !facts.covered {
            layers.push(mask);
        }
        if outer {
            let id = element.id.clone();
            let mine: Vec<usize> = pastes
                .iter()
                .enumerate()
                .filter(|(_, p)| p.layer == paste_layer && match &p.pad {
                    Some(pad) => *pad == id,
                    None => (p.center.x - land.pos.x).abs() <= MATCH && (p.center.y - land.pos.y).abs() <= MATCH,
                })
                .map(|(index, _)| index)
                .collect();
            let margin = match mine.as_slice() {
                [only] => conforming_margin(&land, &pastes[*only]),
                _ => None,
            };
            if let Some((margin, ratio)) = margin {
                pastes.remove(mine[0]);
                layers.push(paste_layer);
                pad.padstack.solder_paste_margin = (margin != 0).then_some(margin);
                pad.padstack.solder_paste_margin_ratio = (ratio != 0.0).then_some(ratio);
            } else if !explicit_paste && !facts.covered {
                layers.push(paste_layer);
            }
        }
        pad.padstack.layer_set = Lset::of(&layers);
        pad.padstack.solder_mask_margin = facts.mask_margin;
        if let Some(margin) = facts.paste_margin {
            pad.padstack.solder_paste_margin = Some(margin);
        }
        self.connect(&mut pad, &facts, &element.id);
        self.attach(pad, &facts, &element, if back { B_CU } else { F_CU });
        element.finish(&mut self.report);
    }

    fn drilled_pad(&mut self, mut element: Element, plated: bool) {
        let land = if plated { plated_land(&mut element, &mut self.report) } else { hole_land(&mut element, &mut self.report) };
        let Some(land) = land else { return self.skip(&element, "unusable geometry") };
        if land.drill.is_some_and(|(_, size)| size.x <= 0 || size.y <= 0) {
            return self.skip(&element, "hole without a size");
        }
        let facts = facts(&mut element);
        let mut pad = land.pad(self.copper);
        if let Some(layers) = element.layers("layers")
            && !(layers.iter().any(|l| l == "top") && layers.iter().any(|l| l == "bottom"))
        {
            self.report.changed("plated hole layers: a KiCad through hole spans every copper layer", element.id.clone());
        }
        pad.padstack.layer_set = if facts.covered { Lset::all_cu() } else { Pad::pth_mask() };
        pad.padstack.solder_mask_margin = facts.mask_margin;
        if plated {
            self.connect(&mut pad, &facts, &element.id);
        }
        self.attach(pad, &facts, &element, F_CU);
        element.finish(&mut self.report);
    }

    pub fn pads(&mut self) {
        let mut pastes: Vec<Paste> = self.all("pcb_solder_paste").into_iter().filter_map(|element| read_paste(element, &mut self.report)).collect();
        let explicit_paste = !pastes.is_empty();
        for element in self.all("pcb_smtpad") {
            self.smt_pad(element, &mut pastes, explicit_paste);
        }
        for element in self.all("pcb_plated_hole") {
            self.drilled_pad(element, true);
        }
        for element in self.all("pcb_hole") {
            self.drilled_pad(element, false);
        }
        for paste in pastes {
            let component = paste.component.clone().and_then(|c| self.components.get(&c).copied());
            for shape in paste_shapes(&paste) {
                self.draw(component, shape);
            }
            self.report.changed("pcb_solder_paste without a matching pad shape kept as a filled drawing on the paste layer", paste.element);
        }
    }
}
