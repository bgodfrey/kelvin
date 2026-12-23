// Port of KiCad 10.0.8 pcbnew/tools/board_inspection_tool.cpp (BOARD_INSPECTION_TOOL::pickItemForInspection and the picker mode of InspectClearance and InspectConstraints: one click picks the item under the pointer, the first item of a clearance resolution stays highlighted while the second is picked).

use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::expr::item;
use kelvin_engine::pcb::track::BoardTrack;
use kelvin_engine::pcb::item::{PCB_ARC_T, PCB_FIELD_T, PCB_FOOTPRINT_T, PCB_GROUP_T, PCB_PAD_T, PCB_SHAPE_T, PCB_TEXTBOX_T, PCB_TEXT_T, PCB_TRACE_T, PCB_VIA_T, PCB_ZONE_T};
use rune::{Drag, Phase};

use super::select::{self, ACCURACY_PIXELS, Modifiers};
use super::{Active, editor, per_point, world};
use crate::shell::State;
use crate::shell::feedback::Kind;

pub struct InspectPick {
    clearance: bool,
    first: Option<Kiid>,
    pub hover: Option<Kiid>,
}

pub fn start(s: &mut State, clearance: bool, first: Option<Kiid>) {
    if s.tools.active.as_ref().is_some_and(|active| super::same_tool(active, "inspect")) {
        return;
    }
    super::end_active(s);
    s.tools.select.cancel();
    s.tools.active = Some(Active::InspectPick(InspectPick { clearance, first, hover: None }));
    s.set_selection(first.into_iter().collect());
}

pub fn hint(pick: &InspectPick) -> &'static str {
    match (pick.clearance, pick.first) {
        (false, _) => "Select item for constraints resolution\u{2026} · Esc cancels",
        (true, None) => "Select first item for clearance resolution\u{2026} · Esc cancels",
        (true, Some(_)) => "Select second item for clearance resolution\u{2026} · Esc cancels",
    }
}

pub fn primary(s: &mut State, d: &Drag) {
    if matches!(d.phase, Phase::Up) && !d.cancelled() && d.dx.hypot(d.dy) <= select::DRAG_SLOP {
        click(s, [d.x, d.y]);
    }
}

const CLEARANCE_TYPES: [i32; 8] = [PCB_PAD_T, PCB_VIA_T, PCB_TRACE_T, PCB_ARC_T, PCB_ZONE_T, PCB_SHAPE_T, PCB_FOOTPRINT_T, PCB_GROUP_T];
const CONSTRAINT_TYPES: [i32; 11] = [PCB_PAD_T, PCB_VIA_T, PCB_TRACE_T, PCB_ARC_T, PCB_ZONE_T, PCB_SHAPE_T, PCB_FOOTPRINT_T, PCB_FIELD_T, PCB_TEXT_T, PCB_TEXTBOX_T, PCB_GROUP_T];

fn first_for_inspection(clearance: bool, candidates: &[(Kiid, i32)]) -> Option<Kiid> {
    let types: &[i32] = if clearance { &CLEARANCE_TYPES } else { &CONSTRAINT_TYPES };
    let allowed: Vec<(Kiid, i32)> = candidates.iter().copied().filter(|(_, kind)| types.contains(kind)).collect();
    let has_pad_or_track = allowed.iter().any(|(_, kind)| [PCB_PAD_T, PCB_VIA_T, PCB_TRACE_T, PCB_ARC_T, PCB_ZONE_T].contains(kind));
    allowed.into_iter().find(|&(_, kind)| kind != PCB_GROUP_T && !(has_pad_or_track && kind == PCB_FOOTPRINT_T)).map(|(id, _)| id)
}

fn kinds_of(s: &State, ids: impl Iterator<Item = Kiid>) -> Vec<(Kiid, i32)> {
    let Some((_, board)) = s.engine.as_ref().and_then(|engine| engine.design().board.as_ref()) else { return Vec::new() };
    let items = item::all_items(board);
    ids.filter_map(|id| items.iter().find(|item| item.uuid(board) == id).map(|item| (id, item.kicad_type(board)))).collect()
}

fn item_at(s: &State, point: [f32; 2], clearance: bool) -> Option<Kiid> {
    let picked = editor(s).point(s, world(s, point), ACCURACY_PIXELS * per_point(s), Modifiers::default());
    let found = kinds_of(s, picked.kept.iter().chain(&picked.more).map(|candidate| candidate.id));
    first_for_inspection(clearance, &found)
}

pub fn moved(s: &mut State, point: [f32; 2]) -> bool {
    let Some(Active::InspectPick(pick)) = &s.tools.active else { return false };
    let hovered = item_at(s, point, pick.clearance).filter(|id| Some(*id) != pick.first);
    if hovered == pick.hover {
        return false;
    }
    if let Some(Active::InspectPick(pick)) = &mut s.tools.active {
        pick.hover = hovered;
    }
    s.emphasize();
    true
}

pub fn click(s: &mut State, point: [f32; 2]) {
    let Some(Active::InspectPick(pick)) = &s.tools.active else { return };
    let (clearance, first) = (pick.clearance, pick.first);
    let Some(id) = item_at(s, point, clearance) else { return };
    match (clearance, first) {
        (true, None) => {
            s.tools.active = Some(Active::InspectPick(InspectPick { clearance, first: Some(id), hover: None }));
            s.set_selection([id].into_iter().collect());
        }
        (true, Some(first)) if first == id => {
            end(s);
            s.say(Kind::Refusal { near: None }, "Clearance resolution", "Select two different items for clearance resolution.");
        }
        (true, Some(first)) => {
            end(s);
            s.inspect_clearance_of(first, id);
        }
        (false, _) => {
            end(s);
            s.inspect_constraints_of(id);
        }
    }
}

pub fn scene(s: &mut State) {
    s.ui.view = crate::shell::View::Board;
    let first = super::route::first_long_track(s);
    start(s, true, first);
    let hover = s.engine.as_ref().and_then(|engine| engine.design().board.as_ref()).and_then(|(_, board)| {
        board.tracks.iter().skip(40).find_map(|track| match track {
            BoardTrack::Track(track) if track.mid.is_none() && Some(track.uuid) != first && (track.end.x - track.start.x).abs() > 4_000_000 => Some(track.uuid),
            _ => None,
        })
    });
    if let Some(Active::InspectPick(pick)) = &mut s.tools.active {
        pick.hover = hover;
    }
    s.emphasize();
    let bounds = s.engine.as_ref().and_then(|engine| engine.design().board.as_ref()).and_then(|(_, board)| {
        let mut lo = kelvin_engine::geom::V2::new(i32::MAX, i32::MAX);
        let mut hi = kelvin_engine::geom::V2::new(i32::MIN, i32::MIN);
        for id in [first, hover].into_iter().flatten() {
            let Some(BoardTrack::Track(track)) = board.tracks.iter().find(|track| track.uuid() == id) else { continue };
            for point in [track.start, track.end] {
                lo.x = lo.x.min(point.x);
                lo.y = lo.y.min(point.y);
                hi.x = hi.x.max(point.x);
                hi.y = hi.y.max(point.y);
            }
        }
        (lo.x < hi.x).then_some((kelvin_engine::geom::V2::new(lo.x - 8_000_000, lo.y - 8_000_000), kelvin_engine::geom::V2::new(hi.x + 8_000_000, hi.y + 8_000_000)))
    });
    if let Some((lo, hi)) = bounds {
        s.probe_to(lo, hi, false);
    }
}

pub fn cancel(s: &mut State) {
    end(s);
}

fn end(s: &mut State) {
    s.tools.active = None;
    s.set_selection(Default::default());
}

pub fn inspect_emphasis(s: &State) -> (Option<Kiid>, bool) {
    match &s.tools.active {
        Some(Active::InspectPick(pick)) => (pick.hover, pick.first.is_some()),
        _ => (None, true),
    }
}
