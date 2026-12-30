use kelvin_engine::core::Stamp;
use kelvin_engine::geom::trigo::is_point_on_segment;
use kelvin_engine::sch::items::LineLayer;
use kelvin_engine::sch::lib_symbol::PinType;
use kelvin_engine::sch::screen::{Screen, SchItem};
use kelvin_engine::sch::wires::{connection_path, is_connected, line_hit_test, symbol_pins};
use crate::shell::chrome::{self, Weight};
use crate::theme::{motion, space};

use super::*;

const REACH: i32 = 12_700;
const RING: f32 = 6.0;
const PAD: f32 = 12.0;

impl Draw {
    pub(in crate::shell::tools) fn wire_feedback(&self, s: &State) -> bool {
        self.kind == Kind::Wire && (self.drawing() || current(s, self).is_some())
    }
}

struct Miss {
    from: V2,
    pin: V2,
    number: String,
    path: Vec<V2>,
}

pub(super) struct Offer {
    gap: Miss,
    sheet: usize,
    stamp: Stamp,
    drawing: bool,
}

fn apart(a: V2, b: V2) -> i128 {
    (i128::from(a.x) - i128::from(b.x)).pow(2) + (i128::from(a.y) - i128::from(b.y)).pow(2)
}

fn loose_end(screen: &Screen, at: V2) -> bool {
    let mut hits = screen.items.iter().filter(|item| match item {
        SchItem::Line(line) => line.layer != LineLayer::Notes && line_hit_test(line, at, 0),
        _ => is_connected(item, &screen.lib_symbols, at),
    });
    matches!(hits.next(), Some(SchItem::Line(line)) if line.layer == LineLayer::Wire && (line.start == at || line.end == at)) && hits.next().is_none()
}

fn miss(screen: &Screen, from: V2, start: Option<V2>) -> Option<Miss> {
    let near = |p: V2| Some(p) != start && p != from && apart(p, from) <= i128::from(REACH).pow(2);
    let mut found = None;
    for item in &screen.items {
        let SchItem::Symbol(symbol) = item else { continue };
        let lib = screen.lib_symbols.get(&symbol.sch_symbol_library_name());
        for pin in symbol_pins(symbol, lib) {
            if !near(pin.position) || !pin.visible || pin.kind == PinType::Nc {
                continue;
            }
            if found.is_some() {
                return None;
            }
            found = Some((symbol.uuid, pin));
        }
    }
    let (owner, target) = found?;
    let pin = target.position;
    let path = connection_path(screen, from, pin, pin.x.abs_diff(from.x) >= pin.y.abs_diff(from.y))?;
    for item in &screen.items {
        match item {
            SchItem::Symbol(symbol) if symbol.uuid == owner => {}
            SchItem::Line(line) if line.layer != LineLayer::Notes => {
                if line_hit_test(line, pin, 0) || path.windows(2).any(|p| cues::crossing((p[0], p[1]), (line.start, line.end)).is_some()) {
                    return None;
                }
                if [line.start, line.end].into_iter().any(|end| near(end) && loose_end(screen, end)) {
                    return None;
                }
            }
            _ if is_connected(item, &screen.lib_symbols, pin) => return None,
            _ => {}
        }
    }
    Some(Miss { from, pin, number: target.number, path })
}

fn find(s: &State, d: &Draw, stopped: Option<V2>) -> Option<Offer> {
    if d.kind != Kind::Wire || d.unfold.is_some() {
        return None;
    }
    let engine = s.engine.as_ref()?;
    let design = engine.design();
    let screen = design.screen(design.document(&sheet_of(s).0?).ok()?);
    let drawing = d.drawing();
    let from = if drawing {
        let (at, anchored) = d.cursor?;
        if anchored || terminal(s, "wire", at) || d.first_point() == Some(at) {
            return None;
        }
        at
    } else {
        stopped.filter(|&at| loose_end(screen, at))?
    };
    let gap = miss(screen, from, d.first_point())?;
    if !terminal(s, "wire", gap.pin) || gap.path.windows(2).any(|p| d.segments.iter().any(|&segment| cues::crossing((p[0], p[1]), segment).is_some())) {
        return None;
    }
    Some(Offer { gap, sheet: s.sheets.as_ref()?.current, stamp: engine.stamp(), drawing })
}

pub(super) fn refresh(s: &mut State, stopped: Option<V2>) {
    let Some(Active::SheetDraw(d)) = &s.tools.active else { return };
    if d.kind != Kind::Wire || (!d.drawing() && stopped.is_none()) {
        return;
    }
    let offer = find(s, d, stopped);
    if let Some(d) = draw(s) {
        d.offer = offer;
    }
}

fn current<'a>(s: &State, d: &'a Draw) -> Option<&'a Miss> {
    let offer = d.offer.as_ref()?;
    if s.ui.view != View::Schematic || s.sheets.as_ref()?.current != offer.sheet || s.engine.as_ref()?.stamp() != offer.stamp || d.drawing() != offer.drawing {
        return None;
    }
    if offer.drawing && (d.cursor?.0 != offer.gap.from || d.cursor?.1) {
        return None;
    }
    Some(&offer.gap)
}

pub(super) fn snap_to_pin(s: &mut State) -> bool {
    let Some(Active::SheetDraw(d)) = &s.tools.active else { return false };
    let Some(shown) = current(s, d).filter(|miss| layout(s, miss).is_some()) else { return false };
    let Some(offer) = find(s, d, Some(shown.from)).filter(|new| new.gap.path == shown.path) else { return false };
    let Some(d) = draw(s) else { return false };
    d.offer = None;
    let Miss { pin, path, .. } = offer.gap;
    d.cursor = Some((pin, true));
    for pair in path.windows(2) {
        let (mut from, to) = (pair[0], pair[1]);
        while let Some(&(start, end)) = d.segments.last() {
            if end != from || !(start == end || is_point_on_segment(start, end, to) || is_point_on_segment(end, to, start)) {
                break;
            }
            d.segments.pop();
            from = start;
            if from == to {
                break;
            }
        }
        if from != to {
            d.segments.push((from, to));
        }
    }
    finish(s);
    true
}

pub(super) fn ring(at: [f32; 2]) -> Vec<[f32; 2]> {
    (0..24)
        .map(|k| {
            let t = std::f32::consts::TAU * k as f32 / 24.0;
            [at[0] + RING * t.cos(), at[1] + RING * t.sin()]
        })
        .collect()
}

fn layout(s: &State, miss: &Miss) -> Option<[f32; 4]> {
    let [x, y] = screen(s, miss.from);
    let [px, py] = screen(s, miss.pin);
    let [w, h] = super::super::canvas(s).viewport().map(|f| f as f32);
    let floor = h - crate::shell::frame::ABOVE_PALETTE;
    let edge = space::EDGE;
    if x < 0.0 || x > w || y < 0.0 || y > h || floor < 2.0 * edge + space::CONTROL || w < 2.0 * edge + 90.0 {
        return None;
    }
    let width = (228.0 + 7.0 * miss.number.len() as f32).min(w - 2.0 * edge);
    let height = space::CONTROL;
    let above = [x - width + 62.0, y - PAD - height];
    let below = [x - width + 62.0, y + PAD];
    let right = [x + PAD, y - height / 2.0];
    let left = [x - PAD - width, y - height / 2.0];
    let choices = if (x - px).abs() < (y - py).abs() { [right, left, above, below] } else { [above, below, right, left] };
    for [a, b] in choices {
        let u = a.clamp(edge, w - width - edge);
        let v = b.clamp(edge, floor - height - edge);
        let clear = |x: f32, y: f32| x < u - RING || x > u + width + RING || y < v - RING || y > v + height + RING;
        if clear(x, y) && clear(px, py) {
            return Some([u, v, width, height]);
        }
    }
    None
}

pub(super) fn toward_button(s: &State, [x, y]: [f32; 2]) -> bool {
    let Some(Active::SheetDraw(d)) = &s.tools.active else { return false };
    let Some(gap) = current(s, d).filter(|_| d.drawing()) else { return false };
    let Some([left, top, width, height]) = layout(s, gap) else { return false };
    let [px, py] = screen(s, gap.pin);
    let [fx, fy] = screen(s, gap.from);
    let distance = |x: f32, y: f32| (x - x.clamp(left, left + width)).hypot(y - y.clamp(top, top + height));
    (px - x).hypot(py - y) > RING && distance(x, y) < distance(fx, fy) && distance(x, y) <= PAD
}

pub(super) fn cue(s: &State, d: &Draw) -> Vec<El> {
    let Some(miss) = current(s, d) else { return Vec::new() };
    let c = &s.theme.c;
    let (from, pin) = (screen(s, miss.from), screen(s, miss.pin));
    let shape = Shape::new().stroke_with(ring(from), true, 2.0, LineCap::Round, c.warning).stroke_with(ring(pin), true, 1.5, LineCap::Round, c.accent);
    let points: Vec<_> = miss.path.iter().map(|&point| screen(s, point)).collect();
    let shape = draw_marks::dashed(shape, &points, false, 1.5, c.warning);
    let mut out = vec![canvas(shape).key("near-miss").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).inert()];
    let Some([x, y, width, _]) = layout(s, miss) else { return out };
    let distance = (apart(miss.from, miss.pin) as f64).sqrt() * super::super::editor(s).nm_per_iu();
    let gap = super::super::measure::dimension_label("", distance, super::super::measure::units(s), true);
    let words = format!("Pin {} is {gap} away", miss.number);
    let action = format!("Snap wire to pin {}, {gap} away", miss.number);
    let expected = (miss.from, miss.pin);
    let label = if width >= 215.0 { format!("{words}   Snap") } else { format!("Snap to pin {}", miss.number) };
    out.push(chrome::button_caps(&s.theme.kit, c, "wire-snap", &label, vec!["Tab".to_owned()], Weight::Secondary)
        .label(action)
        .pin(Some(x.round()), Some(y.round()), None, None)
        .w(width)
        .transition(motion::at_once())
        .instant_changes()
        .on_press_tx(move |s: &mut State, tx| {
            if let Some(Active::SheetDraw(d)) = &s.tools.active
                && current(s, d).is_some_and(|gap| (gap.from, gap.pin) == expected)
                && snap_to_pin(s)
                && let Some(key) = crate::shell::canvas_key(s)
            {
                tx.focus(key, tx.focus_visible());
            }
        }));
    out
}

fn freed(screen: &Screen) -> Option<(Kiid, V2, V2)> {
    screen.items.iter().find_map(|item| {
        let SchItem::Symbol(symbol) = item else { return None };
        let lib = screen.lib_symbols.get(&symbol.sch_symbol_library_name());
        symbol_pins(symbol, lib).into_iter().find_map(|pin| {
            let wire = screen.items.iter().find_map(|item| match item {
                SchItem::Line(line) if line.layer == LineLayer::Wire && (line.start == pin.position || line.end == pin.position) => Some(line.uuid),
                _ => None,
            })?;
            let mut without = screen.clone();
            without.items.retain(|item| item.uuid() != wire);
            let from = pin.position - V2::new(6_350, 0);
            miss(&without, from, None).filter(|miss| miss.pin == pin.position).map(|miss| (wire, miss.from, miss.pin))
        })
    })
}

pub fn scene(s: &mut State) {
    s.set_view(View::Schematic);
    let Some(document) = sheet_of(s).0 else { return };
    let found = s.engine.as_ref().and_then(|engine| {
        let design = engine.design();
        freed(design.screen(design.document(&document).ok()?))
    });
    let Some((wire, cursor, pin)) = found else { return };
    s.run_command("item.delete", json!({ "ids": [wire.to_string()] }));
    let scale = f64::from(s.canvases[SHEET].viewport()[0].max(1440.0)) / 400_000.0;
    s.canvases[SHEET].jump_to(([f64::from(pin.x), f64::from(pin.y)], scale));
    let start = cursor - V2::new(101_600, 0);
    s.ui.pointer = Some(screen(s, cursor));
    s.tools.active = Some(Active::SheetDraw(Draw::rigged(Kind::Wire, &[start], cursor, false, s.ui.eeschema.drawing_line_mode)));
    refresh(s, None);
}
