use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::kiid::Kiid;
use crate::sch::bounding_box::{label_bbox, shape_bbox, symbol_body_bbox, symbol_field_bbox, text_bbox};
use crate::sch::connectivity::items::is_point_on_segment;
use crate::sch::field::FieldId;
use crate::sch::items::LineLayer;
use crate::sch::lib_symbol::{LibItem, PowerKind};
use crate::sch::shape::ShapeKind;
use crate::sch::common::FillType;
use crate::sch::screen::{SchItem, Screen};
use crate::sch::symbol::Symbol;
use crate::sch::wires;

use super::layout::{self, Drawing, Net, Part};
use super::shapes::rect_of;
use super::world::{Pt, Rect};
use super::{GRID, PAPERS, cells_of_mm};
use crate::core::CommandError;
use crate::core::design::{Design, DocId};
use crate::core::sch_create::{pin_outward, shown_reference};

#[derive(Debug, Clone)]
pub(super) struct FixedPin {
    pub net: usize,
    pub at: Pt,
    pub outward: Pt,
}

#[derive(Debug, Clone, Default)]
pub(super) struct Surroundings {
    pub solids: Vec<Rect>,
    pub wires: Vec<(usize, Pt, Pt)>,
    pub junctions: BTreeSet<Pt>,
    pub pins: Vec<FixedPin>,
    pub taken: Vec<(Pt, usize)>,
    pub named: BTreeSet<Pt>,
    pub lost: BTreeSet<Pt>,
    pub anchors: BTreeMap<usize, Vec<Pt>>,
    pub frame: Option<Rect>,
}

const OTHER: usize = usize::MAX / 2;

pub(super) fn cell(at: V2) -> Option<Pt> {
    (at.x % GRID == 0 && at.y % GRID == 0).then_some((at.x / GRID, at.y / GRID))
}

fn thin(a: V2, b: V2) -> Rect {
    let spread = V2::new(GRID / 2, GRID / 2);
    rect_of(Box2I::by_corners(V2::new(a.x.min(b.x), a.y.min(b.y)) - spread, V2::new(a.x.max(b.x), a.y.max(b.y)) + spread))
}

pub(super) struct Read<'a> {
    pub design: &'a Design,
    pub doc: DocId,
    pub screen: &'a Screen,
    pub gone: &'a BTreeSet<Kiid>,
    pub index_of: &'a BTreeMap<String, usize>,
    pub net_of: &'a HashMap<(Kiid, &'a str), &'a str>,
    pub names: BTreeSet<(u8, &'a str)>,
}

impl Read<'_> {
    fn symbol(&self, symbol: &Symbol, around: &mut Surroundings) {
        let Some(lib) = self.screen.lib_symbols.get(&symbol.sch_symbol_library_name()) else {
            around.solids.push(rect_of(symbol_body_bbox(symbol, None, true, self.design.drawing.max_error)));
            return;
        };
        let body = symbol_body_bbox(symbol, Some(lib), false, self.design.drawing.max_error);
        if body.width() > 0 && body.height() > 0 {
            around.solids.push(rect_of(body));
        }
        let shown = shown_reference(self.design, self.doc, symbol);
        for field in symbol.fields.iter().filter(|field| field.text.visible && !field.text.text.is_empty()) {
            let text = if field.id == FieldId::Reference { shown.as_str() } else { field.text.text.as_str() };
            around.solids.push(rect_of(symbol_field_bbox(symbol, field, text)));
        }
        let power = lib.power != PowerKind::Normal;
        for pin in wires::symbol_pins(symbol, Some(lib)) {
            let Some(at) = cell(pin.position) else { continue };
            let net = self.net_of.get(&(symbol.uuid, pin.number.as_str())).and_then(|net| self.index_of.get(*net)).copied();
            let value = symbol.fields.iter().find(|field| field.id == FieldId::Value).map(|field| field.text.text.as_str());
            let net = net.or_else(|| value.filter(|_| power).and_then(|value| self.index_of.get(value)).copied());
            let outward = pin_outward(symbol, Some(lib), pin.uuid);
            let outward = (outward.x.signum(), outward.y.signum());
            let length = symbol.pins.iter().find(|one| one.uuid == pin.uuid).and_then(|one| one.lib_pin).and_then(|index| match lib.items.get(index) {
                Some(LibItem::Pin(held)) if held.visible => Some(held.length),
                _ => None,
            });
            if let Some(length) = length.filter(|length| *length > GRID) {
                let inward = V2::new(outward.0 * -GRID, outward.1 * -GRID);
                let far = V2::new(outward.0 * -length, outward.1 * -length);
                around.solids.push(thin(pin.position + inward, pin.position + far));
            }
            around.taken.push((at, net.unwrap_or(OTHER)));
            let Some(net) = net else { continue };
            if power {
                around.named.insert(at);
                around.anchors.entry(net).or_default().push(at);
            } else {
                around.pins.push(FixedPin { net, at, outward });
            }
        }
    }

    fn wire_nets(&self, around: &Surroundings) -> Vec<(V2, V2, usize)> {
        let lines: Vec<(V2, V2)> = self.screen.items.iter().filter_map(|item| match item {
            SchItem::Line(line) if line.layer == LineLayer::Wire && !self.gone.contains(&line.uuid) => Some((line.start, line.end)),
            _ => None,
        }).collect();
        let junctions: Vec<V2> = self.screen.items.iter().filter_map(|item| match item {
            SchItem::Junction(junction) if !self.gone.contains(&junction.uuid) => Some(junction.position),
            _ => None,
        }).collect();
        let pins: HashMap<Pt, usize> = around.taken.iter().copied().collect();
        let mut nets: Vec<usize> = lines.iter().enumerate().map(|(index, &(a, b))| {
            [a, b].iter().filter_map(|end| cell(*end).and_then(|cell| pins.get(&cell))).copied().find(|net| *net < OTHER).unwrap_or(OTHER + 1 + index)
        }).collect();
        let joined = |one: usize, other: usize| {
            let ((a, b), (c, d)) = (lines[one], lines[other]);
            a == c || a == d || b == c || b == d || junctions.iter().any(|&at| is_point_on_segment(a, b, at) && is_point_on_segment(c, d, at))
        };
        let mut changed = true;
        while changed {
            changed = false;
            for one in 0..lines.len() {
                for other in 0..lines.len() {
                    let (from, to) = (nets[one], nets[other]);
                    if from < to && joined(one, other) {
                        nets[other] = from;
                        changed = true;
                    }
                }
            }
        }
        lines.into_iter().zip(nets).map(|((a, b), net)| (a, b, net)).collect()
    }

    pub(super) fn surroundings(&self) -> Surroundings {
        let mut around = Surroundings::default();
        let drawing = &self.design.drawing;
        for item in self.screen.items.iter().filter(|item| !self.gone.contains(&item.uuid())) {
            match item {
                SchItem::Symbol(symbol) => self.symbol(symbol, &mut around),
                SchItem::Label(label) => {
                    around.solids.push(rect_of(label_bbox(label, &label.text.text, drawing, &|_| String::new())));
                    if let Some(at) = cell(label.text.pos).filter(|_| self.names.contains(&(label.kind as u8, label.text.text.as_str()))) {
                        around.named.insert(at);
                    }
                }
                SchItem::Text(text) => around.solids.push(rect_of(text_bbox(&text.text, &text.text.text))),
                SchItem::TextBox(held) => around.solids.push(thin(held.start, held.end)),
                SchItem::Shape(shape) if shape.kind == ShapeKind::Rectangle && shape.fill.kind == FillType::None => {
                    let (a, b) = (shape.start, shape.end);
                    around.solids.extend([(a, V2::new(b.x, a.y)), (V2::new(a.x, b.y), b), (a, V2::new(a.x, b.y)), (V2::new(b.x, a.y), b)].map(|(from, to)| thin(from, to)));
                }
                SchItem::Shape(shape) => around.solids.push(rect_of(shape_bbox(shape, drawing.max_error))),
                SchItem::Sheet(sheet) => around.solids.push(thin(sheet.position, sheet.position + sheet.size)),
                SchItem::Line(line) if line.layer != LineLayer::Wire => around.solids.push(thin(line.start, line.end)),
                SchItem::Junction(junction) => around.junctions.extend(cell(junction.position)),
                SchItem::NoConnect(flag) => around.taken.extend(cell(flag.position).map(|at| (at, OTHER))),
                _ => {}
            }
        }
        for (a, b, net) in self.wire_nets(&around) {
            match (cell(a), cell(b)) {
                (Some(from), Some(to)) if from.0 == to.0 || from.1 == to.1 => around.wires.push((net, from, to)),
                _ => around.solids.push(thin(a, b)),
            }
        }
        around
    }
}

fn frame(width: i32, height: i32) -> (Rect, Rect) {
    let (width, height, margin) = (cells_of_mm(width), cells_of_mm(height), cells_of_mm(12));
    let inside = Rect { x0: 2 * margin, y0: 2 * margin, x1: 2 * (width - margin), y1: 2 * (height - margin) };
    let title = Rect { x0: 2 * (width - cells_of_mm(122)), y0: 2 * (height - cells_of_mm(45)), x1: 2 * width, y1: 2 * height };
    (inside, title)
}

pub(super) fn place(parts: &[Part], nets: &[Net], around: &Surroundings, current: Option<usize>, grow: bool) -> Result<(usize, Vec<Drawing>), CommandError> {
    let first = current.unwrap_or(0);
    for (index, &(_, width, height)) in PAPERS.iter().enumerate().skip(first).take(if grow { PAPERS.len() } else { 1 }) {
        let (inside, title) = frame(width, height);
        let mut around = around.clone();
        around.frame = Some(inside);
        around.solids.push(title);
        if let Some(drawing) = layout::beside(parts, nets, &around) {
            return Ok((index, vec![drawing]));
        }
    }
    Err(CommandError::Refused("there is no free room on the sheet for the new parts".to_owned()))
}
