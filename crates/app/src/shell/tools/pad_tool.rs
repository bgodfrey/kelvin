// Port of KiCad 10.0.8 pcbnew/tools/pad_tool.cpp PAD_TOOL::PlacePad (a pad that copies the master pad follows the cursor and a click places it, repeating) and PAD_TOOL::EnumeratePads (a click numbers a pad, a second click gives the number back, a double click finishes, Esc cancels all).

use std::collections::{HashMap, VecDeque};

use kelvin_engine::core::{Call, Engine};
use kelvin_engine::geom::V2;
use kelvin_engine::geom::shape::ErrorLoc;
use kelvin_engine::geom::shape_poly_set::ShapePolySet;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::layer::F_CU;
use kelvin_engine::pcb::pad::Pad;
use kelvin_engine::pcb::padstack::PadShape;
use rune::{Drag, El, LineCap, Mods, Phase, Shape, canvas, row, text};
use serde_json::{Value, json};

use super::super::keymap::Action;
use super::super::{State, View};
use super::grid::{self, Snapper};
use super::select::DRAG_SLOP;
use super::{Active, editor, per_point, screen, world};
use crate::dialogs::pcb::RENUMBER_PADS;
use crate::shell::palette::form::Creating;
use crate::theme::{radius, text as ty};

const GHOST_ERROR: i32 = 5_000;
const PICK_SLOP: f64 = 2.0;

struct Numbering {
    prefix: String,
    start: i64,
    step: i64,
}

enum Mode {
    Place { last: String },
    Renumber(Numbering),
    Anchor,
}

struct Ghost {
    outlines: Vec<Vec<V2>>,
    number: String,
}

pub struct PadTool {
    mode: Mode,
    cursor: V2,
    snapper: Snapper,
    hover: Option<Kiid>,
    ghost: Option<Ghost>,
    clicks: Vec<Kiid>,
}

fn state_of(s: &mut State) -> Option<&mut PadTool> {
    match &mut s.tools.active {
        Some(Active::Pad(tool)) => Some(tool),
        _ => None,
    }
}

fn footprint_pads(s: &State) -> Vec<&Pad> {
    s.footprint_editor.board.as_ref().and_then(|board| board.footprints.first()).map(|footprint| footprint.pads.iter().collect()).unwrap_or_default()
}

fn outlines(pad: &Pad) -> Vec<Vec<V2>> {
    let mut poly = ShapePolySet::new();
    pad.transform_shape_to_polygon(&mut poly, F_CU, 0, GHOST_ERROR, ErrorLoc::Inside, GHOST_ERROR);
    (0..poly.outline_count()).map(|index| poly.coutline(index).cpoints().to_vec()).collect()
}

pub fn action(s: &mut State, a: Action) -> bool {
    match a {
        Action::PlacePad => start_place(s),
        Action::PlaceAnchor => start_anchor(s),
        Action::EnumeratePads => open_numbering(s),
        Action::ExplodePad => explode(s),
        Action::RecombinePad => recombine(s),
        Action::RouteContinueFromEnd => toggle_edit(s),
        _ => return false,
    }
    true
}

pub fn entered_pad(s: &State) -> Option<Kiid> {
    footprint_pads(s).into_iter().find(|pad| pad.entered).map(|pad| pad.uuid)
}

pub fn editable_pad(s: &State) -> Option<Kiid> {
    let pads = footprint_pads(s);
    let mut chosen = pads.iter().filter(|pad| s.selected.contains(&pad.uuid));
    let pad = chosen.next().filter(|_| chosen.next().is_none())?;
    (!pad.entered && pad.shape(F_CU) == PadShape::Custom).then_some(pad.uuid)
}

fn pad_edit_call(command: &str, id: Kiid) -> Call {
    Call { command: command.into(), args: json!({ "id": id.to_string() }) }
}

fn explode(s: &mut State) {
    if let (true, Some(id)) = (ready(s), editable_pad(s)) {
        s.engine_call(pad_edit_call("footprint.explode_pad", id));
    }
}

fn recombine(s: &mut State) {
    if let (true, Some(id)) = (ready(s), entered_pad(s)) {
        s.engine_call(pad_edit_call("footprint.recombine_pad", id));
    }
}

fn toggle_edit(s: &mut State) {
    if entered_pad(s).is_some() {
        recombine(s);
    } else {
        explode(s);
    }
}

pub fn edit_status(s: &State) -> Option<String> {
    let pad = footprint_pads(s).into_iter().find(|pad| pad.entered)?;
    let name = s.keymap.binding(Action::RecombinePad).name.clone();
    Some(format!("Pad {} open as graphic shapes · {name} regroups them", pad.number))
}

fn ready(s: &State) -> bool {
    s.ui.view == View::Footprint && s.footprint_editor.open.is_some() && s.engine.is_some()
}

fn begin(s: &mut State, mode: Mode) {
    super::end_active(s);
    s.tools.select.cancel();
    s.set_selection(Default::default());
    s.tools.active = Some(Active::Pad(PadTool { mode, cursor: V2::ZERO, snapper: Snapper::default(), hover: None, ghost: None, clicks: Vec::new() }));
    if let Some(point) = s.ui.pointer {
        moved(s, point, Mods::default());
    }
}

pub fn start_place(s: &mut State) {
    if ready(s) {
        begin(s, Mode::Place { last: "1".into() });
    }
}

pub fn start_anchor(s: &mut State) {
    if ready(s) {
        begin(s, Mode::Anchor);
    }
}

pub fn open_numbering(s: &mut State) {
    if !ready(s) {
        return;
    }
    let Some(first) = footprint_pads(s).first().map(|pad| pad.uuid) else { return };
    let creating = Creating { command: "footprint.renumber_pads", base: json!({ "ids": [first.to_string()] }), layer: kelvin_engine::pcb::layer::PcbLayerId(0), net: 0, flat: true };
    crate::dialogs::open_new(s, &RENUMBER_PADS, creating);
}

pub fn settled(s: &mut State, settings: Value) {
    let number = |name: &str, default: i64| settings[name].as_i64().unwrap_or(default);
    let numbering = Numbering { prefix: settings["prefix"].as_str().unwrap_or_default().to_owned(), start: number("start", 1), step: number("step", 1) };
    begin(s, Mode::Renumber(numbering));
}

pub fn cancel(s: &mut State) {
    s.tools.active = None;
}

fn snap(s: &mut State, point: [f32; 2], mods: Mods) -> V2 {
    let at = world(s, point);
    let Some(tool) = state_of(s) else { return at };
    let mut snapper = tool.snapper.clone();
    let (pos, _) = grid::best_snap(s, at, mods, &mut snapper, &|_| true);
    if let Some(tool) = state_of(s) {
        tool.snapper = snapper;
    }
    pos
}

fn place_call(document: &str, at: V2, last: &str) -> Call {
    Call { command: "footprint.place_pad".into(), args: json!({ "document": document, "at": [at.x, at.y], "last_pad_number": last }) }
}

fn ghost(engine: &mut Engine, document: &str, at: V2, last: &str) -> Option<Ghost> {
    let call = place_call(document, at, last);
    engine
        .preview_batch_with(&[call], |design, _| {
            let doc = design.document(document).ok()?;
            let pad = design.footprint(doc).pads.last()?;
            Some(Ghost { outlines: outlines(pad), number: pad.number.clone() })
        })
        .ok()
        .and_then(|(_, ghost)| ghost)
}

fn pad_at(s: &State, at: V2) -> Option<Kiid> {
    let accuracy = (per_point(s) * PICK_SLOP) as i32;
    let max_error = s.footprint_editor.board.as_ref().map_or(GHOST_ERROR, |board| board.design.max_error);
    footprint_pads(s).into_iter().find(|pad| pad.can_have_number() && pad.hit_test(at, accuracy, max_error)).map(|pad| pad.uuid)
}

pub fn moved(s: &mut State, point: [f32; 2], mods: Mods) -> bool {
    let at = snap(s, point, mods);
    let hover = pad_at(s, at);
    let document = s.footprint_editor.open.clone().unwrap_or_default();
    let Some(tool) = state_of(s) else { return false };
    tool.cursor = at;
    tool.hover = hover;
    if let Mode::Place { last } = &tool.mode {
        let last = last.clone();
        let found = s.engine.as_mut().and_then(|engine| ghost(engine, &document, at, &last));
        if let Some(tool) = state_of(s) {
            tool.ghost = found;
        }
    }
    true
}

pub fn primary(s: &mut State, d: &Drag, mods: Mods) {
    let at = snap(s, [d.x, d.y], mods);
    if !matches!(d.phase, Phase::Up) || d.cancelled() || d.dx.hypot(d.dy) > DRAG_SLOP {
        return;
    }
    let document = s.footprint_editor.open.clone().unwrap_or_default();
    let picked = pad_at(s, at);
    let Some(tool) = state_of(s) else { return };
    tool.cursor = at;
    let placing = match &tool.mode {
        Mode::Place { last } => Some((place_call(&document, at, last), tool.ghost.as_ref().map(|ghost| ghost.number.clone()))),
        Mode::Renumber(_) | Mode::Anchor => None,
    };
    if let Some((call, used)) = placing {
        s.engine_call(call);
        if let (Some(number), Some(tool)) = (used, state_of(s))
            && let Mode::Place { last } = &mut tool.mode
        {
            *last = number;
        }
        moved(s, [d.x, d.y], mods);
        return;
    }
    if matches!(state_of(s).map(|tool| &tool.mode), Some(Mode::Anchor)) {
        s.tools.active = None;
        s.engine_call(Call { command: "footprint.set_anchor".into(), args: json!({ "document": document, "at": [at.x, at.y] }) });
        return;
    }
    if d.clicks >= 2 {
        finish(s);
    } else if let (Some(pad), Some(tool)) = (picked, state_of(s)) {
        tool.clicks.push(pad);
    }
}

fn finish(s: &mut State) {
    let Some(tool) = state_of(s) else { return };
    let Mode::Renumber(numbering) = &tool.mode else { return };
    let (ids, prefix, start, step) = (tool.clicks.iter().map(ToString::to_string).collect::<Vec<_>>(), numbering.prefix.clone(), numbering.start, numbering.step);
    s.tools.active = None;
    if !ids.is_empty() {
        s.engine_call(Call { command: "footprint.renumber_pads".into(), args: json!({ "ids": ids, "start": start, "step": step, "prefix": prefix }) });
    }
}

struct Sequence {
    labels: HashMap<Kiid, String>,
    next: String,
}

fn sequence(numbering: &Numbering, clicks: &[Kiid]) -> Sequence {
    let label = |value: i64| format!("{}{value}", numbering.prefix);
    let mut seq = numbering.start;
    let mut stored: VecDeque<i64> = VecDeque::new();
    let mut assigned: HashMap<Kiid, i64> = HashMap::new();
    for pad in clicks {
        match assigned.remove(pad) {
            None => {
                let value = stored.pop_front().unwrap_or_else(|| {
                    let value = seq;
                    seq += numbering.step;
                    value
                });
                assigned.insert(*pad, value);
            }
            Some(value) => stored.push_back(value),
        }
    }
    let next = stored.front().copied().unwrap_or(seq);
    Sequence { labels: assigned.into_iter().map(|(pad, value)| (pad, label(value))).collect(), next: label(next) }
}

pub fn overlay(s: &State, tool: &PadTool) -> Vec<El> {
    let c = &s.theme.c;
    let scale = super::canvas(s).points_per_nm as f32;
    let to_screen = |p: V2| screen(s, editor(s).mirror(s, p));
    let mut shape = Shape::new();
    let mut labels = Vec::new();
    let draw = |shape: Shape, polygon: &[V2], fill: rune::Color, ink: rune::Color| {
        let points: Vec<[f32; 2]> = polygon.iter().map(|&p| to_screen(p)).collect();
        shape.fill(points.clone(), fill).stroke_with(points, true, (80_000.0 * scale).clamp(1.0, 2.0), LineCap::Round, ink)
    };
    match &tool.mode {
        Mode::Anchor => labels.push(grid::marker(s, grid::Anchor { pos: tool.cursor, types: kelvin_engine::geom::point_types::PT_END })),
        Mode::Place { .. } => {
            if let Some(ghost) = &tool.ghost {
                for polygon in &ghost.outlines {
                    shape = draw(shape, polygon, rune::Color { a: 0.35, ..c.accent }, c.accent);
                }
            }
        }
        Mode::Renumber(numbering) => {
            let sequence = sequence(numbering, &tool.clicks);
            for pad in footprint_pads(s) {
                let numbered = sequence.labels.get(&pad.uuid);
                if numbered.is_none() && tool.hover != Some(pad.uuid) {
                    continue;
                }
                let (fill, ink) = if numbered.is_some() { (rune::Color { a: 0.45, ..c.accent }, c.accent) } else { (rune::Color { a: 0.2, ..c.accent }, c.ink_muted) };
                for polygon in outlines(pad) {
                    shape = draw(shape, &polygon, fill, ink);
                }
                if let Some(label) = numbered {
                    let at = to_screen(pad.pos);
                    labels.push(row().key(format!("pad-label-{}", pad.uuid)).px(5.0).h(16.0).items_center().radius(radius::KEYCAP).fill(c.accent).pin(Some(at[0] - 10.0), Some(at[1] - 30.0), None, None).child(text(label.clone()).font(ty::LABEL_STRONG).color(c.accent_ink)));
                }
            }
        }
    }
    let mut out = vec![canvas(shape).key("pad-tool").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))];
    out.extend(grid::guides(s, &tool.snapper));
    out.extend(labels);
    out
}

pub fn status(s: &State, tool: &PadTool) -> String {
    match &tool.mode {
        Mode::Place { .. } => {
            let name = s.keymap.binding(Action::PlacePad).name.trim_end_matches("...").to_owned();
            match &tool.ghost {
                Some(ghost) if !ghost.number.is_empty() => format!("{name} · pad {} · click to place · Esc ends", ghost.number),
                _ => format!("{name} · click to place · Esc ends"),
            }
        }
        Mode::Anchor => {
            let name = s.keymap.binding(Action::PlaceAnchor).name.trim_end_matches("...").to_owned();
            format!("{name} · click the new anchor · Esc ends")
        }
        Mode::Renumber(numbering) => {
            let name = s.keymap.binding(Action::EnumeratePads).name.trim_end_matches("...").to_owned();
            format!("{name} · click pad {} · double-click finishes · Esc cancels all", sequence(numbering, &tool.clicks).next)
        }
    }
}

pub fn scene(s: &mut State, state: &str) {
    match state {
        "dialog" => open_numbering(s),
        "anchor" => {
            start_anchor(s);
            let point = screen(s, V2::new(1_000_000, 1_000_000));
            moved(s, point, Mods::default());
        }
        "renumber" => {
            settled(s, json!({ "prefix": "", "start": 1, "step": 1 }));
            let pads: Vec<(Kiid, V2)> = footprint_pads(s).iter().map(|pad| (pad.uuid, pad.pos)).collect();
            if let (Some(tool), true) = (state_of(s), pads.len() > 3) {
                tool.clicks = vec![pads[0].0, pads[1].0, pads[2].0, pads[1].0];
                tool.cursor = pads[3].1;
                tool.hover = Some(pads[3].0);
            }
        }
        "edit" => {
            let Some(first) = footprint_pads(s).first().map(|pad| pad.uuid) else { return };
            s.engine_call(Call { command: "footprint.set_pad_properties".into(), args: json!({ "selection": [first.to_string()], "shape": "custom_rectangle" }) });
            s.set_selection([first].into_iter().collect());
            explode(s);
            s.set_selection(Default::default());
        }
        _ => {
            start_place(s);
            let at = V2::ZERO;
            let point = screen(s, at);
            moved(s, point, Mods::default());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn footprint_editor_state() -> State {
        let path = std::path::Path::new(crate::test_ref::demo("pic_programmer/pic_programmer.kicad_pro"));
        let mut s = State::blank();
        s.install(crate::shell::open::open(path, s.look(), None).unwrap());
        crate::shell::footprint_editor::scene(&mut s, "open");
        s.footprint_editor.open.as_ref().unwrap();
        s
    }

    fn pads(s: &State) -> Vec<(String, Kiid)> {
        footprint_pads(s).iter().map(|pad| (pad.number.clone(), pad.uuid)).collect()
    }

    #[test]
    fn finishing_the_numbering_sets_the_numbers_in_one_undo_step() {
        let mut s = footprint_editor_state();
        let first = pads(&s);
        settled(&mut s, json!({ "prefix": "", "start": 11, "step": 1 }));
        let tool = state_of(&mut s).unwrap();
        tool.clicks = vec![first[3].1, first[0].1];
        finish(&mut s);
        let after = pads(&s);
        assert_eq!((after[3].0.as_str(), after[0].0.as_str()), ("11", "12"));
        assert!(s.tools.active.is_none());
        s.history_apply(false).unwrap();
        assert_eq!((pads(&s)[3].0.as_str(), pads(&s)[0].0.as_str()), (first[3].0.as_str(), first[0].0.as_str()));
    }

}
