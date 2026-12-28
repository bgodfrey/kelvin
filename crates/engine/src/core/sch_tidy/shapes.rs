use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::sch::bounding_box::{label_bbox, symbol_body_bbox, symbol_field_bbox};
use crate::sch::field::FieldId;
use crate::sch::label::{Label, LabelKind, LabelShape, SpinStyle, set_spin_style};
use crate::sch::lib_symbol::{LibItem, LibSymbol, PowerKind};
use crate::sch::symbol::Symbol;
use crate::sch::wires;

use super::GRID;
use super::layout::{Mark, NetKind, Shape};
use super::world::{DIRS, DOWN, LEFT, Pt, RIGHT, Rect, UP, add, back, dir_index, times};
use crate::core::design::{Design, DocId};
use crate::core::sch_create::{orientation, pin_outward};
use crate::core::sch_edit::{autoplace_placed_label, autoplace_placed_symbol};
use crate::core::sch_pin_connect::{power_template, seat_power_text};

const HALF: i32 = GRID / 2;
const SLACK: i32 = 2000;
const WORDS: i32 = 7000;

fn halves(low: V2, high: V2) -> Rect {
    Rect { x0: (low.x + SLACK).div_euclid(HALF), y0: (low.y + SLACK).div_euclid(HALF), x1: (high.x - SLACK + HALF - 1).div_euclid(HALF), y1: (high.y - SLACK + HALF - 1).div_euclid(HALF) }
}

pub(super) fn rect_of(bbox: Box2I) -> Rect {
    let (origin, end) = (bbox.origin(), bbox.end());
    halves(V2::new(origin.x.min(end.x), origin.y.min(end.y)), V2::new(origin.x.max(end.x), origin.y.max(end.y)))
}

fn open_before(rect: Rect, pin: Pt, outward: Pt) -> Vec<Rect> {
    let (x, y) = times(pin, 2);
    if !rect.holds((x, y)) {
        return vec![rect];
    }
    let (inner, left, right) = match outward {
        LEFT => (Rect { x0: x + 1, ..rect }, Rect { x1: x + 1, y1: y, ..rect }, Rect { x1: x + 1, y0: y, ..rect }),
        RIGHT => (Rect { x1: x - 1, ..rect }, Rect { x0: x - 1, y1: y, ..rect }, Rect { x0: x - 1, y0: y, ..rect }),
        UP => (Rect { y0: y + 1, ..rect }, Rect { y1: y + 1, x1: x, ..rect }, Rect { y1: y + 1, x0: x, ..rect }),
        _ => (Rect { y1: y - 1, ..rect }, Rect { y0: y - 1, x1: x, ..rect }, Rect { y0: y - 1, x0: x, ..rect }),
    };
    [inner, left, right].into_iter().filter(|rect| rect.x0 < rect.x1 && rect.y0 < rect.y1).collect()
}

fn cell(at: V2) -> Option<Pt> {
    (at.x % GRID == 0 && at.y % GRID == 0).then_some((at.x / GRID, at.y / GRID))
}

fn direction(of: V2) -> Pt {
    (of.x.signum(), of.y.signum())
}

#[derive(Debug, Clone)]
pub(super) struct Turned {
    pub symbol: Symbol,
    pub shape: Shape,
    pub open: Vec<usize>,
}

pub(super) struct Turner<'a> {
    pub design: &'a Design,
    pub doc: DocId,
}

impl Turner<'_> {
    pub(super) fn turned(&self, symbol: &Symbol, lib: &LibSymbol, angle: i64, mirror: &str) -> Symbol {
        let mut turned = symbol.clone();
        let moved = V2::ZERO - turned.position;
        turned.position = V2::ZERO;
        for field in &mut turned.fields {
            field.text.pos += moved;
        }
        turned.transform.set_orientation(orientation(angle, mirror));
        if lib.power == PowerKind::Normal {
            autoplace_placed_symbol(self.design, self.doc, &mut turned);
            self.lift(&mut turned, lib);
        } else {
            seat_power_text(self.design, self.doc, &mut turned, lib);
        }
        turned
    }

    fn lift(&self, symbol: &mut Symbol, lib: &LibSymbol) {
        let body = self.body(symbol, lib);
        let top = body.origin().y.min(body.end().y);
        let low = symbol.fields.iter().filter(|field| field.text.visible && !field.text.text.is_empty()).map(|field| symbol_field_bbox(symbol, field, &field.text.text)).filter(|held| held.origin().y.min(held.end().y) < top).map(|held| held.origin().y.max(held.end().y)).max();
        let Some(over) = low.map(|low| low - top).filter(|over| (1..GRID).contains(over)) else { return };
        for field in symbol.fields.iter_mut().filter(|field| field.text.visible) {
            field.text.pos.y -= (over + HALF - 1).div_euclid(HALF) * HALF;
        }
    }

    fn body(&self, symbol: &Symbol, lib: &LibSymbol) -> Box2I {
        symbol_body_bbox(symbol, Some(lib), false, self.design.drawing.max_error)
    }

    fn fields(&self, symbol: &Symbol, shown: &str) -> Vec<Rect> {
        symbol
            .fields
            .iter()
            .filter(|field| field.text.visible && !field.text.text.is_empty())
            .map(|field| {
                let text = if field.id == FieldId::Reference { shown } else { field.text.text.as_str() };
                let held = symbol_field_bbox(symbol, field, text);
                let (origin, end) = (held.origin(), held.end());
                halves(V2::new(origin.x.min(end.x) - WORDS, origin.y.min(end.y)), V2::new(origin.x.max(end.x) + WORDS, origin.y.max(end.y)))
            })
            .collect()
    }

    pub(super) fn shape(&self, symbol: &Symbol, lib: &LibSymbol, angle: i64, mirror: &str, reference: &str, order: &[crate::kiid::Kiid], penalty: i32) -> Option<Turned> {
        let turned = self.turned(symbol, lib, angle, mirror);
        let placed = wires::symbol_pins(&turned, Some(lib));
        let mut pins = Vec::new();
        let mut solids = Vec::new();
        for uuid in order {
            let pin = placed.iter().find(|pin| pin.uuid == *uuid)?;
            let at = cell(pin.position)?;
            let outward = direction(pin_outward(&turned, Some(lib), *uuid));
            pins.push((at, outward));
        }
        for pin in &placed {
            let Some(index) = turned.pins.iter().find(|one| one.uuid == pin.uuid).and_then(|one| one.lib_pin) else { continue };
            let Some(LibItem::Pin(lib_pin)) = lib.items.get(index) else { continue };
            if !lib_pin.visible || lib_pin.length == 0 {
                continue;
            }
            let outward = pin_outward(&turned, Some(lib), pin.uuid);
            let inward = V2::new(-outward.x.signum() * lib_pin.length, -outward.y.signum() * lib_pin.length);
            let root = pin.position + inward;
            let spread = if outward.x == 0 { V2::new(HALF, 0) } else { V2::new(0, HALF) };
            let low = V2::new(pin.position.x.min(root.x), pin.position.y.min(root.y)) - spread;
            let high = V2::new(pin.position.x.max(root.x), pin.position.y.max(root.y)) + spread;
            let rect = halves(low, high);
            if !solids.contains(&rect) {
                solids.push(rect);
            }
        }
        let body = self.body(&turned, lib);
        if body.width() > 0 && body.height() > 0 {
            let held = rect_of(body);
            let whole = Rect { x0: held.x0 - 1, y0: held.y0 - 1, x1: held.x1 + 1, y1: held.y1 + 1 };
            solids.extend(pins.iter().fold(vec![whole], |rects, &(at, outward)| rects.into_iter().flat_map(|rect| open_before(rect, at, outward)).collect()));
        }
        let texts = solids.len();
        solids.extend(self.fields(&turned, reference));
        let open = Vec::new();
        Some(Turned { symbol: turned, shape: Shape { pins, solids, texts, penalty }, open })
    }

    pub(super) fn label(&self, kind: LabelKind, text: &str, shape: LabelShape, spin: usize, at: V2) -> Label {
        let mut label = Label::new(kind);
        label.text.pos = at;
        let size = self.design.drawing.default_text_size;
        label.text.size = V2::new(size, size);
        label.text.text = text.to_owned();
        label.shape = shape;
        let show = self.design.drawing.intersheets_ref_show;
        for field in label.fields.iter_mut().filter(|field| field.id == FieldId::IntersheetRefs) {
            field.text.visible = show;
        }
        let style = [SpinStyle::Right, SpinStyle::Bottom, SpinStyle::Left, SpinStyle::Up][spin];
        let centers = label.centers_vertically();
        set_spin_style(&mut label.text, style, centers);
        autoplace_placed_label(self.design, self.doc, &mut label);
        label
    }

    pub(super) fn label_marks(&self, kind: LabelKind, text: &str, shape: LabelShape) -> [Vec<Mark>; 4] {
        let drawn: Vec<Rect> = (0..4)
            .map(|spin| {
                let label = self.label(kind, text, shape, spin, V2::ZERO);
                let held = rect_of(label_bbox(&label, text, &self.design.drawing, &|_| String::new()));
                if spin % 2 == 0 && (held.y0, held.y1) == (-3, 3) { Rect { y0: -2, y1: 2, ..held } } else { held }
            })
            .collect();
        let mark = |path: Vec<Pt>, spin: usize| {
            let end = path.last().copied().unwrap_or((0, 0));
            Mark { path, solids: vec![drawn[spin].shift(end)], symbol: spin }
        };
        std::array::from_fn(|index| {
            let outward = DIRS[index];
            if outward == LEFT || outward == RIGHT {
                let other = DOWN;
                [2, 4, 0, 6]
                    .iter()
                    .map(|&stub| mark(if stub == 0 { Vec::new() } else { vec![times(outward, stub)] }, index))
                    .chain([-2, 2].iter().map(|&turn| mark(vec![times(outward, 2), add(times(outward, 2), times(other, turn))], index)))
                    .chain([8, 12].iter().map(|&stub| mark(vec![times(outward, stub)], index)))
                    .collect()
            } else {
                let mut list = Vec::new();
                for stub in [2, 4, 6] {
                    let end = times(outward, stub);
                    for side in [(1, 0), (-1, 0)] {
                        list.push(mark(vec![end, add(end, times(side, 2))], dir_index(side)));
                    }
                }
                list.push(mark(Vec::new(), index));
                list.push(mark(vec![times(outward, 2)], index));
                list
            }
        })
    }

    pub(super) fn power_marks(&self, power: &Symbol, lib: &LibSymbol, kind: NetKind, value: &str) -> ([Vec<Mark>; 4], [i64; 4]) {
        let natural = if kind == NetKind::Ground { DOWN } else { UP };
        let mut symbol = power_template(power, lib, V2::ZERO, value);
        symbol.transform = power.transform;
        let mut boxes: [Vec<Rect>; 4] = Default::default();
        let mut angles = [0i64; 4];
        let mut found = [false; 4];
        for angle in [0, 90, 180, 270] {
            let turned = self.turned(&symbol, lib, angle, "");
            let body = self.body(&turned, lib);
            let middle = V2::new(body.origin().x / 2 + body.end().x / 2, body.origin().y / 2 + body.end().y / 2);
            let toward = if middle.x.abs() > middle.y.abs() { (middle.x.signum(), 0) } else { (0, middle.y.signum()) };
            let at = dir_index(toward);
            if !found[at] {
                found[at] = true;
                angles[at] = angle;
                let mut solids = vec![rect_of(body)];
                solids.extend(self.fields(&turned, ""));
                boxes[at] = solids;
            }
        }
        let mark = |path: Vec<Pt>, facing: Pt| {
            let end = path.last().copied().unwrap_or((0, 0));
            let side = dir_index(facing);
            Mark { path, solids: boxes[side].iter().map(|rect| rect.shift(end)).collect(), symbol: side }
        };
        let marks = std::array::from_fn(|index| {
            let outward = DIRS[index];
            let mut list = Vec::new();
            if outward == natural {
                list.push(mark(Vec::new(), natural));
                list.push(mark(vec![times(outward, 2)], natural));
                for side in [(1, 0), (-1, 0)] {
                    list.push(mark(vec![outward, add(outward, times(side, 3))], natural));
                }
            } else if outward == LEFT || outward == RIGHT {
                list.push(mark(vec![times(outward, 2)], natural));
                list.push(mark(vec![times(outward, 2), add(times(outward, 2), times(natural, 2))], natural));
                list.push(mark(vec![times(outward, 4)], natural));
                list.push(mark(vec![times(outward, 4), add(times(outward, 4), times(natural, 3))], natural));
                list.push(mark(vec![times(outward, 6)], natural));
                list.push(mark(vec![times(outward, 2), add(times(outward, 2), times(natural, 5))], natural));
                list.push(mark(vec![times(outward, 8), add(times(outward, 8), times(natural, 2))], natural));
                list.push(mark(Vec::new(), outward));
                list.push(mark(vec![times(outward, 2)], outward));
                for reach in [10, 12, 14, 16, 20] {
                    list.push(mark(vec![times(outward, reach), add(times(outward, reach), times(natural, 2))], natural));
                }
            } else {
                for side in [(1, 0), (-1, 0)] {
                    let turn = add(times(outward, 2), times(side, 4));
                    list.push(mark(vec![times(outward, 2), turn], natural));
                }
                list.push(mark(Vec::new(), back(natural)));
            }
            list.retain(|mark| !mark.solids.is_empty());
            list
        });
        (marks, angles)
    }
}
