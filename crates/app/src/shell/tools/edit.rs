// Port of KiCad 10.0.8 pcbnew/tools/edit_tool_move_fct.cpp: EDIT_TOOL::doMoveSelection (the selection follows the
// snapped cursor from the drag origin of PCB_GRID_HELPER::BestDragOrigin; a click, or the release of the drag that
// started it, commits one move; cancel and undo put the items back), with the hover selection of RequestSelection and
// PCB_SELECTION_TOOL::selectionContains for a drag that starts on the selection.

use std::collections::HashSet;

use kelvin_app::canvas::guides::Guided;
use kelvin_engine::core::{Call, PlacementHistory};
use kelvin_engine::geom::{V2, box2::Box2I};
use kelvin_engine::geom::point_types::{PT_END, PT_ON_ELEMENT};
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::board::Board;
use kelvin_render::Handle;
use rune::{Drag, El, LineCap, Mods, Phase, Shape, canvas};
use serde_json::json;

use super::super::engine_away::Preview;
use super::super::palette::form::sheet_of;
use super::super::{SHEET, State, View};
use super::grid::{self, Anchor, Snapper};
use super::select::{self, Modifiers};
use super::smart_guides;
use super::{Active, editor, on_top, per_point, pick, revision, screen, world};
use crate::shell::feedback::Kind;

mod carry;
mod readout;
mod scenes;
mod wired;

pub use carry::{delete, turn};
pub use scenes::{bench_drag_scene, reference_scene, tracks_stay_scene};

const GRIP_MARGIN: f64 = 20.0;

pub struct Move {
    pub(super) ids: Vec<Kiid>,
    moving: HashSet<Kiid>,
    handles: Vec<Handle>,
    origin: V2,
    grip: V2,
    shown: V2,
    eat_first_up: bool,
    button_down: bool,
    patterned: bool,
    pub(super) pattern_preview: Option<super::meander::MovedPattern>,
    hover: bool,
    pub(super) snapper: Snapper,
    cursor: Option<(V2, Option<Anchor>)>,
    keep_connections: bool,
    wired_move: bool,
    placing: Option<Placing>,
    drop: Option<(Kiid, [V2; 2])>,
    individually: Option<Individually>,
    pub(super) shades: Vec<Vec<V2>>,
    pub(super) shade_label: String,
    pub(super) dynamic_ratsnest: super::inline_drag::Lines,
    axis: AxisLock,
    keyboard: Option<V2>,
    api_client: Option<String>,
    api_connection: u64,
    pub(super) net_collision: super::net_collision::NetCollision,
    leaves_tracks: bool,
    pub(super) boxes: Option<grid::PartBoxes>,
    guides: Guides,
    preview: Option<Box<wired::DragPreview>>,
    pivot: Option<V2>,
    held: Option<u64>,
    history: Option<PlacementHistory>,
    turns: Vec<Call>,
}

#[derive(Default)]
struct Guides {
    smart: Option<Box<smart_guides::Smart>>,
    shown: Guided,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Axis {
    #[default]
    Free,
    Horizontal,
    Vertical,
}

#[derive(Clone, Copy, Default)]
struct AxisLock {
    axis: Axis,
    last: Option<(i8, i8, bool)>,
}

impl AxisLock {
    fn constrain(&self, previous: V2, free: V2) -> V2 {
        match self.axis {
            Axis::Free => free,
            Axis::Horizontal => V2::new(free.x, previous.y),
            Axis::Vertical => V2::new(previous.x, free.y),
        }
    }

    fn arrow(&mut self, dx: i8, dy: i8, fast: bool) {
        let (wanted, opposite) = if dy == 0 { (Axis::Horizontal, (-dx, 0)) } else { (Axis::Vertical, (0, -dy)) };
        if !fast {
            self.axis = match (self.axis == wanted, self.last) {
                (true, Some((last_dx, last_dy, false))) if (last_dx, last_dy) == opposite => Axis::Free,
                _ => wanted,
            };
        }
        self.last = Some((dx, dy, fast));
    }
}

pub fn arrow(s: &mut State, dx: i8, dy: i8, fast: bool, step: V2) -> Option<V2> {
    let exact = matches!(s.ui.view, View::Board | View::Footprint);
    let Some(Active::Move(m)) = &mut s.tools.active else { return None };
    m.axis.arrow(dx, dy, fast);
    if !exact {
        return None;
    }
    let from = m.origin + m.shown;
    let target = m.axis.constrain(from, from + step);
    m.keyboard = Some(target);
    Some(target - m.grip)
}

fn keyed(s: &State, point: [f32; 2]) -> bool {
    s.tools.keyed.is_some_and(|[keyed_x, keyed_y]| (keyed_x - point[0]).abs() < 0.5 && (keyed_y - point[1]).abs() < 0.5)
}

enum Placing {
    Footprint(super::footprint_place::Placement),
    Command(Call),
    Paste(Call),
    Duplicate(Call, Vec<Kiid>, String),
    Symbol(Call),
    PinWire(Call),
}

struct Individually {
    items: Vec<Kiid>,
    index: usize,
}

pub fn grips(s: &State, point: [f32; 2]) -> bool {
    let moving: HashSet<Handle> = editor(s).moving(s).handles.into_iter().collect();
    let margin = (GRIP_MARGIN * per_point(s)).round() as i32;
    s.canvases[editor(s).canvas()].scene.hit_test(world(s, point), margin).iter().any(|(h, _)| moving.contains(h))
}

const TRACK_DRAG_MOVE: i32 = 0;
const TRACK_DRAG_FREE_ANGLE: i32 = 2;

pub fn drag_candidate(s: &State, c: &select::Candidate) -> bool {
    !s.board().is_some_and(|b| b.zones.iter().any(|z| z.uuid == c.id))
}

pub fn hovers(s: &State, point: [f32; 2]) -> bool {
    s.shown_selection().is_empty()
        && editor(s)
            .point(s, world(s, point), select::ACCURACY_PIXELS * per_point(s), Modifiers::default())
            .kept
            .iter()
            .any(|c| drag_candidate(s, c))
}

pub fn unselected_under(s: &State, point: [f32; 2]) -> Option<Kiid> {
    if s.shown_selection().is_empty() {
        return None;
    }
    let found = editor(s).point(s, world(s, point), select::ACCURACY_PIXELS * per_point(s), Modifiers::default());
    found.kept.iter().find(|c| drag_candidate(s, c)).map(|c| c.id).filter(|id| !s.selected.contains(id))
}

pub fn start(s: &mut State, point: [f32; 2], from_drag: bool) {
    begin(s, point, from_drag, None);
}

pub fn start_with_reference(s: &mut State, point: [f32; 2], reference: V2, hover: bool) {
    begin(s, point, false, Some(reference));
    if let Some(Active::Move(m)) = &mut s.tools.active {
        m.hover = hover;
    }
}

pub fn start_individually(s: &mut State, point: [f32; 2]) {
    let items = editor(s).moving(s).ids;
    if items.len() < 2 {
        return;
    }
    s.set_selection([items[0]].into_iter().collect());
    begin(s, point, false, None);
    if let Some(Active::Move(m)) = &mut s.tools.active {
        m.individually = Some(Individually { items, index: 0 });
    }
}

fn begin(s: &mut State, point: [f32; 2], from_drag: bool, reference: Option<V2>) {
    if s.refused_while_autorouting() {
        return;
    }
    let hover = s.shown_selection().is_empty();
    if hover {
        select::select_point_where(s, point, Modifiers::default(), |s, c| !from_drag || drag_candidate(s, c));
        if s.tools.select.clarify.is_some() {
            return;
        }
    }
    let ed = editor(s);
    let moving = ed.moving(s);
    let drag_action = s.ui.pcbnew.editing_track_drag_action;
    if from_drag && s.ui.view == View::Board && drag_action != TRACK_DRAG_MOVE && super::route::routable(s, &moving.ids) {
        if hover {
            s.set_selection(HashSet::new());
        }
        super::route::drag(s, point, drag_action == TRACK_DRAG_FREE_ANGLE);
        return;
    }
    if moving.locked > 0 {
        s.say(Kind::Refusal { near: None }, "Locked items", "Selection contains locked items.");
    }
    if moving.ids.is_empty() {
        return;
    }
    s.set_selection(moving.ids.iter().copied().collect());
    let mouse = world(s, point);
    let set: HashSet<Kiid> = moving.ids.iter().copied().collect();
    let origin = reference.unwrap_or_else(|| drag_origin(s, &moving.handles, &set, mouse));
    let leaves_tracks = s.ui.view == View::Board && s.board().is_some_and(|board| has_tracks(board, &set));
    s.tools.active = Some(Active::Move(Move {
        leaves_tracks,
        grip: if s.ui.view == View::Schematic { V2::ZERO } else { origin - mouse },
        eat_first_up: !from_drag,
        button_down: from_drag,
        hover,
        keep_connections: from_drag && s.ui.view == View::Schematic && !s.ui.eeschema.input_drag_is_move,
        ..Move::new(moving.ids, moving.handles, origin)
    }));
    super::courtyard::warm(s);
    if s.ui.view == View::Board
        && let Some(engine) = &s.engine
    {
        engine.prepare_board_lookups();
    }
}

fn has_tracks(board: &Board, moving: &HashSet<Kiid>) -> bool {
    !super::route::measure::contacts(board, moving).is_empty()
}

pub(super) fn release_for_drag(s: &mut State) -> Option<V2> {
    if s.ui.view != View::Board {
        return None;
    }
    let Some(Active::Move(m)) = &s.tools.active else { return None };
    if !m.can_switch_to_drag() {
        return None;
    }
    let (origin, ids) = (m.origin, m.ids.clone());
    let draggable = super::route::routable(s, &ids) || s.board().is_some_and(|b| ids.iter().all(|id| b.footprints.iter().any(|f| f.uuid == *id)));
    if !draggable {
        return None;
    }
    cancel(s);
    s.set_selection(ids.into_iter().collect());
    Some(origin)
}

pub(super) fn start_placing(s: &mut State, placement: super::footprint_place::Placement, at: V2) -> bool {
    let Some(engine) = s.engine.as_mut() else { return false };
    let history = engine.hold_redo_for_placement();
    if let Err(error) = s.engine_apply(placement.call.clone()) {
        if let Some(engine) = &mut s.engine {
            engine.restore_cancelled_placement(history);
        }
        s.say(Kind::Refusal { near: None }, "Couldn’t place footprint", error);
        return false;
    }
    let added: HashSet<Kiid> = std::mem::take(&mut s.last_added).into_iter().collect();
    if added.is_empty() {
        if let Some(engine) = &mut s.engine {
            engine.restore_cancelled_placement(history);
        }
        return false;
    }
    s.set_selection(added);
    let moving = editor(s).moving(s);
    s.tools.active = Some(Active::Move(Move {
        placing: Some(Placing::Footprint(placement)),
        held: revision(s),
        history: Some(history),
        ..Move::new(moving.ids, moving.handles, at)
    }));
    true
}

pub fn carry_placed(s: &mut State, call: Call) {
    let at = call.args["at"].as_array().and_then(|point| Some(V2::new(i32::try_from(point.first()?.as_i64()?).ok()?, i32::try_from(point.get(1)?.as_i64()?).ok()?))).unwrap_or(V2::ZERO);
    carry(s, Placing::Command(call), at);
}

pub fn carry_pasted(s: &mut State, call: Call, at: V2) {
    carry(s, Placing::Paste(call), at);
}

pub(super) fn pick_point(s: &State) -> Option<[f32; 2]> {
    s.ui.pointer.or_else(|| s.selection_bounds().map(|(lo, hi)| screen(s, Box2I::by_corners(lo, hi).center())))
}

pub fn duplicate(s: &mut State) {
    if s.tools.active.as_ref().is_some_and(|active| super::same_tool(active, "move")) || !matches!(s.ui.view, View::Board | View::Footprint | View::Schematic) {
        return;
    }
    super::end_active(s);
    let originals = s.shown_selection();
    if originals.is_empty() {
        return;
    }
    let Some(point) = pick_point(s) else { return };
    let at = super::pick::snapped(s, world(s, point), Mods::default());
    let command = match s.ui.view {
        View::Footprint => "footprint_item.duplicate",
        View::Schematic => "item.duplicate",
        _ => "board_item.duplicate",
    };
    let call = Call { command: command.into(), args: json!({ "ids": originals.iter().map(Kiid::to_string).collect::<Vec<_>>() }) };
    let reference = readout::duplicate_reference(s, &originals);
    let Some(engine) = s.engine.as_mut() else { return };
    let history = engine.hold_redo_for_placement();
    s.engine_send(call.clone(), Preview::None, move |s| {
        let added: HashSet<Kiid> = std::mem::take(&mut s.last_added).into_iter().collect();
        if !added.is_empty() {
            s.set_selection(added);
            carry(s, Placing::Duplicate(call, originals.clone(), reference), at);
            if let Some(Active::Move(m)) = &mut s.tools.active {
                m.history = Some(history);
                return;
            }
            s.put_back();
            s.set_selection(originals.into_iter().collect());
        }
        if let Some(engine) = &mut s.engine {
            engine.restore_cancelled_placement(history);
            s.mark_the_window_unsaved_or_saved();
        }
    });
}

pub fn carry_pin_wires(s: &mut State, call: Call, at: V2) {
    carry(s, Placing::PinWire(call), at);
    if let Some(Active::Move(m)) = &mut s.tools.active {
        m.keep_connections = true;
    }
    s.ui.pointer = Some(screen(s, at));
}

pub fn carry_symbol_item(s: &mut State, call: Call, at: V2) {
    carry(s, Placing::Symbol(call), at);
}

fn carry(s: &mut State, placing: Placing, at: V2) {
    if s.ui.view == View::Board {
        s.finish_board_rebuild();
    }
    let moving = editor(s).moving(s);
    if moving.ids.is_empty() {
        return;
    }
    let pivot = match &placing {
        Placing::Duplicate(..) => Some(drag_origin(s, &moving.handles, &moving.ids.iter().copied().collect(), at)),
        _ => Some(at),
    };
    s.tools.active = Some(Active::Move(Move {
        placing: Some(placing),
        pivot,
        held: revision(s),
        ..Move::new(moving.ids, moving.handles, at)
    }));
}

pub fn carry_by_origin(s: &mut State) {
    if let Some(Active::Move(m)) = &mut s.tools.active {
        m.grip = V2::ZERO;
    }
}

impl Move {
    fn new(ids: Vec<Kiid>, handles: Vec<Handle>, origin: V2) -> Move {
        Move {
            moving: ids.iter().copied().collect(),
            ids,
            handles,
            origin,
            grip: V2::ZERO,
            shown: V2::ZERO,
            eat_first_up: false,
            button_down: false,
            patterned: false,
            pattern_preview: None,
            hover: false,
            snapper: Snapper::default(),
            cursor: None,
            keep_connections: false,
            wired_move: false,
            placing: None,
            drop: None,
            individually: None,
            shades: Vec::new(),
            shade_label: String::new(),
            dynamic_ratsnest: Vec::new(),
            axis: AxisLock::default(),
            keyboard: None,
            api_client: None,
            api_connection: 0,
            net_collision: Default::default(),
            leaves_tracks: false,
            boxes: None,
            guides: Guides::default(),
            preview: None,
            pivot: Some(origin),
            held: None,
            history: None,
            turns: Vec::new(),
        }
    }

    pub fn placing(&self) -> bool {
        self.placing.is_some()
    }

    pub fn placed_command(&self) -> Option<&str> {
        match &self.placing {
            Some(Placing::Command(call) | Placing::Symbol(call)) => Some(&call.command),
            _ => None,
        }
    }

    pub fn pasting(&self) -> bool {
        matches!(self.placing, Some(Placing::Paste(_)))
    }

    pub fn pin_wiring(&self) -> bool {
        matches!(self.placing, Some(Placing::PinWire(_)))
    }

    pub fn duplicating(&self) -> bool {
        matches!(self.placing, Some(Placing::Duplicate(..)))
    }

    pub fn keeps_connections(&self) -> bool {
        self.keep_connections
    }

    fn can_switch_to_drag(&self) -> bool {
        self.placing.is_none() && self.individually.is_none() && self.held.is_none() && self.drop.is_none() && !self.patterned
    }

    pub fn leaves_tracks(&self) -> bool {
        self.leaves_tracks
    }

    pub fn moves_with_wires(&self) -> bool {
        self.wired_move
    }

    pub fn restarts_as(&self, keep_connections: bool) -> bool {
        self.keep_connections != keep_connections && self.placing.is_none()
    }

    pub fn individually(&self) -> bool {
        self.individually.is_some()
    }
}

pub fn individual_status(s: &State, m: &Move) -> String {
    let Some(each) = &m.individually else { return String::new() };
    format!(
        "{} · item {} of {} · click to place it and take the next · {} skips it · Esc puts every item back",
        s.keymap.binding(crate::shell::keymap::Action::MoveIndividually).name,
        each.index + 1,
        each.items.len(),
        s.keymap.binding(crate::shell::keymap::Action::Skip).name,
    )
}

pub fn skip(s: &mut State) {
    if !matches!(&s.tools.active, Some(Active::Move(m)) if m.individually()) {
        return;
    }
    let Some(Active::Move(mut m)) = s.tools.active.take() else { return };
    m.boxes = None;
    restore(s, &m);
    next_item(s, m);
}

fn next_item(s: &mut State, m: Move) {
    let (cursor, held, axis, Some(mut each)) = (m.cursor, m.held, m.axis, m.individually) else { return };
    each.index += 1;
    let Some(&item) = each.items.get(each.index) else { return };
    s.set_selection([item].into_iter().collect());
    let moving = editor(s).moving(s);
    let Some(origin) = pick::position_of(s, item).or(cursor.map(|(at, _)| at)) else { return };
    s.tools.active = Some(Active::Move(Move {
        individually: Some(each),
        held,
        axis,
        ..Move::new(moving.ids, moving.handles, origin)
    }));
    if let Some(point) = s.ui.pointer.or(cursor.map(|(at, _)| screen(s, at))) {
        moved(s, point, Mods::default());
    }
}

fn commit_individually(s: &mut State, mut m: Move) {
    if m.shown != V2::ZERO {
        let (dx, dy) = offset(s, &m);
        let ids: Vec<String> = m.ids.iter().map(Kiid::to_string).collect();
        let command = if s.ui.view == View::Footprint { "footprint_item.move" } else { "item.move" };
        let append = on_top(s, m.held);
        match s.engine_apply_with(Call { command: command.into(), args: json!({ "ids": ids, "dx": dx, "dy": dy }) }, append) {
            Ok(Some(_)) => m.held = revision(s),
            Ok(None) => {}
            Err(error) => s.say(Kind::Refusal { near: None }, "Not done", error),
        }
    }
    next_item(s, m);
}

pub fn keep_connections(s: &mut State) {
    if let Some(Active::Move(m)) = &mut s.tools.active {
        m.keep_connections = true;
        m.wired_move = false;
    }
}

pub fn move_with_wires(s: &mut State) {
    if let Some(Active::Move(m)) = &mut s.tools.active {
        m.keep_connections = true;
        m.wired_move = true;
    }
}

fn sheet_snap(s: &State, at: V2, mods: Mods, moving: &HashSet<Kiid>) -> Option<(V2, Option<Anchor>)> {
    let (Some(engine), (Some(document), _)) = (s.engine.as_ref(), sheet_of(s)) else { return None };
    let skip: Vec<String> = moving.iter().map(Kiid::to_string).collect();
    let args = grid::with_sheet_grids(s, json!({ "document": document, "at": [i64::from(at.x) * 100, i64::from(at.y) * 100], "snap_to_grid": !mods.cmd && super::grid_snapping(s), "skip": skip }));
    let reply = engine.query("grid.snap", &args).ok()?;
    let [x, y] = [0, 1].map(|k| reply["at"][k].as_i64().unwrap_or(0) as i32 / 100);
    let pos = V2::new(x, y);
    Some((pos, (reply["snapped_to"] == "anchor").then_some(Anchor { pos, types: PT_END })))
}

fn drag_origin(s: &State, handles: &[Handle], moving: &HashSet<Kiid>, mouse: V2) -> V2 {
    if s.ui.view == View::Schematic {
        return sheet_snap(s, mouse, Mods::default(), moving).map_or(mouse, |(pos, _)| pos);
    }
    let scene = &s.canvases[editor(s).canvas()].scene;
    let Some((lo, hi)) = super::super::sheets::box_of(scene, handles) else { return mouse };
    let anchors = editor(s).anchors(s, lo, hi, &|id| moving.contains(&id));
    let distance = |a: &Anchor| f64::from(a.pos.x - mouse.x).hypot(f64::from(a.pos.y - mouse.y));
    anchors.iter().min_by(|a, b| distance(a).total_cmp(&distance(b))).map_or(mouse, |a| a.pos)
}

pub fn moved(s: &mut State, point: [f32; 2], mods: Mods) -> bool {
    let Some(Active::Move(m)) = &mut s.tools.active else { return false };
    let kept = m.boxes.take();
    let boxes = grid::PartBoxes::current(s, kept);
    let Some(Active::Move(m)) = &mut s.tools.active else { return false };
    m.boxes = boxes;
    let Some(Active::Move(m)) = &s.tools.active else { return false };
    let at = world(s, point) + m.grip;
    let mut snapper = m.snapper.clone();
    let moving = m.moving.clone();
    let kind = grid::selection_grid(s, &m.ids);
    if s.ui.view != View::Schematic {
        snapper.lines.set_directions(grid::snap_line_directions(s.angle_snap_mode()));
        if snapper.lines.get_snap_line_origin().is_none() {
            snapper.lines.set_snap_line_origin(m.origin);
        }
    }
    let keyboard = m.keyboard.filter(|_| keyed(s, point));
    let sheet = if s.ui.view == View::Schematic { sheet_snap(s, at, mods, &moving) } else { None };
    let (cursor, anchor) = keyboard.map(|at| (at, None)).or(sheet).unwrap_or_else(|| grid::best_snap_on(s, at, mods, &mut snapper, &|id| !moving.contains(&id), kind));
    let Some(Active::Move(m)) = &mut s.tools.active else { return false };
    let previous = m.origin + m.shown;
    let (cursor, raw) = (m.axis.constrain(previous, cursor), m.axis.constrain(previous, at));
    let line_snapped = s.ui.view != View::Schematic && keyboard.is_none() && snapper.lines.get_snap_line_end().is_some();
    m.snapper = snapper;
    let (cursor, anchor) = guide(s, point, mods, raw, cursor, anchor, line_snapped);
    let Some(Active::Move(m)) = &mut s.tools.active else { return false };
    m.cursor = Some((cursor, anchor));
    m.eat_first_up = false;
    let movement = cursor - m.origin;
    let by = movement - m.shown;
    m.shown = movement;
    let (keep_connections, ids, handles) = (m.keep_connections, m.ids.clone(), m.handles.clone());
    if by != V2::ZERO && keep_connections {
        wired::preview_drag(s);
    } else if by != V2::ZERO {
        match lone_pattern(s, &ids) {
            Some(generator) => preview_pattern(s, generator),
            None => {
                let index = editor(s).canvas();
                s.canvases[index].scene.translate_all(&handles, by);
            }
        }
    }
    if by != V2::ZERO {
        refresh_shades(s);
    }
    let drop = drop_target(s, mods.cmd);
    if let Some(Active::Move(m)) = &mut s.tools.active {
        m.drop = drop;
    }
    true
}

fn guide(s: &mut State, point: [f32; 2], mods: Mods, raw: V2, snapped: V2, anchor: Option<Anchor>, line_snapped: bool) -> (V2, Option<Anchor>) {
    let keyed = keyed(s, point);
    let Some(Active::Move(m)) = &mut s.tools.active else { return (snapped, anchor) };
    m.guides.shown = Guided::default();
    if !mods.alt && let Some(smart) = &mut m.guides.smart {
        smart_guides::unpin(smart);
    }
    if mods.shift || mods.cmd || m.keep_connections {
        return (snapped, anchor);
    }
    let kept = m.guides.smart.take();
    let (ids, origin, axis) = (m.ids.clone(), m.origin, m.axis.axis);
    let Some(smart) = smart_guides::prepare(s, &ids, kept) else { return (snapped, anchor) };
    let held_by_kicad = line_snapped || anchor.is_some_and(|anchor| anchor.types & PT_ON_ELEMENT == 0);
    let free = !keyed && !held_by_kicad;
    let magnet = [free && axis != Axis::Vertical, free && axis != Axis::Horizontal];
    let guided = smart_guides::solve(s, &smart, raw - origin, snapped - origin, magnet, mods.alt);
    let held = guided.held != [false; 2];
    let cursor = origin + guided.by;
    let Some(Active::Move(m)) = &mut s.tools.active else { return (snapped, anchor) };
    m.guides = Guides { smart: Some(smart), shown: guided };
    (cursor, anchor.filter(|_| !held))
}

fn drop_target(s: &State, ctrl: bool) -> Option<(Kiid, [V2; 2])> {
    let Some(Active::Move(m)) = &s.tools.active else { return None };
    let (View::Schematic, false, Some((cursor, _)), Some(engine)) = (s.ui.view, m.keep_connections, m.cursor, s.engine.as_ref()) else { return None };
    let (dx, dy) = offset(s, m);
    let ids: Vec<String> = m.ids.iter().map(Kiid::to_string).collect();
    let args = json!({ "ids": ids, "dx": dx, "dy": dy, "x": i64::from(cursor.x) * 100, "y": i64::from(cursor.y) * 100, "ctrl": ctrl });
    let reply = engine.query("sheet.drop_target", &args).ok()?;
    let sheet = Kiid::parse(reply["sheet"].as_str()?)?;
    let [left, top, right, bottom] = [0, 1, 2, 3].map(|k| reply["body"][k].as_i64().unwrap_or(0) as i32);
    Some((sheet, [V2::new(left, top), V2::new(right, bottom)]))
}

pub(super) fn refresh_shades(s: &mut State) {
    let Some(Active::Move(m)) = &s.tools.active else { return };
    let (ids, shown) = (m.ids.clone(), editor(s).mirror(s, m.shown));
    let (shades, shade_label) = super::courtyard::shades_and_label(s, &ids, offset(s, m), true);
    let shade_label = shade_label.unwrap_or_default();
    let ratsnest = super::inline_drag::move_lines(s, &ids, shown);
    let Some(Active::Move(m)) = &mut s.tools.active else { return };
    m.shades = shades;
    m.shade_label = shade_label;
    m.dynamic_ratsnest = ratsnest;
}

pub fn primary(s: &mut State, d: &Drag, mods: Mods) {
    match d.phase {
        Phase::Down => {
            if let Some(Active::Move(m)) = &mut s.tools.active {
                m.button_down = true;
            }
        }
        Phase::Move => {
            moved(s, [d.x, d.y], mods);
        }
        Phase::Up if d.cancelled() => {
            if matches!(&s.tools.active, Some(Active::Move(m)) if m.button_down) {
                cancel(s);
            }
        }
        Phase::Up => {
            let Some(Active::Move(m)) = &mut s.tools.active else { return };
            m.button_down = false;
            if m.eat_first_up {
                m.eat_first_up = false;
                return;
            }
            if mods.alt && pin_under(s, [d.x, d.y]) {
                moved(s, [d.x, d.y], mods);
                return;
            }
            commit(s);
        }
    }
}

fn pin_under(s: &mut State, point: [f32; 2]) -> bool {
    let at = world(s, point);
    let Some(Active::Move(m)) = &mut s.tools.active else { return false };
    m.guides.smart.as_mut().is_some_and(|smart| smart_guides::pin(smart, at))
}

pub(in crate::shell) fn set_api_client(s: &mut State, client: String, connection: u64) {
    if let Some(Active::Move(m)) = &mut s.tools.active {
        m.api_client = Some(client);
        m.api_connection = connection;
    }
}

pub fn cancel(s: &mut State) {
    let Some(Active::Move(mut m)) = s.tools.active.take() else { return };
    m.boxes = None;
    if let Some(placing) = &m.placing {
        let history = m.history.take();
        carry::take_back(s, &m, history);
        if let Placing::Duplicate(_, originals, _) = placing {
            s.set_selection(originals.iter().copied().collect());
        }
        if matches!(placing, Placing::Footprint(placement) if !placement.repeat) {
            super::footprint_place::wait(s);
        }
        if matches!(placing, Placing::Symbol(call) if call.command == "lib_text.add") {
            super::symbol_draw::start(s, super::symbol_draw::Kind::Text);
        }
        return;
    }
    restore(s, &m);
    if on_top(s, m.held) {
        let _ = s.history_apply(false);
    }
    if m.hover {
        s.set_selection(HashSet::new());
    }
}

pub(crate) fn carried_offset(s: &State) -> Option<[f64; 2]> {
    let Some(Active::Move(m)) = &s.tools.active else { return None };
    if m.ids.len() != 1 || !s.selected.contains(&m.ids[0]) {
        return None;
    }
    if s.ui.view == View::Schematic {
        return Some([f64::from(m.shown.x), f64::from(m.shown.y)]);
    }
    if s.ui.view != View::Board {
        return None;
    }
    let (x, y) = offset(s, m);
    Some(s.display_origin_transforms().to_display_rel([x as f64, y as f64]))
}

fn offset(s: &State, m: &Move) -> (i64, i64) {
    let moved = editor(s).mirror(s, m.shown);
    let nm = editor(s).nm_per_iu();
    ((f64::from(moved.x) * nm).round() as i64, (f64::from(moved.y) * nm).round() as i64)
}

pub fn warns(s: &State) -> bool {
    matches!(&s.tools.active, Some(Active::Move(m)) if m.net_collision.warns())
}

fn preview_pattern(s: &mut State, generator: Kiid) {
    let Some(Active::Move(m)) = &s.tools.active else { return };
    let (dx, dy) = offset(s, m);
    let shown = s.engine.as_mut().and_then(|engine| super::meander::moved_pattern(engine, generator, dx, dy));
    if let Some(Active::Move(m)) = &mut s.tools.active {
        m.patterned = true;
        m.pattern_preview = shown;
    }
}

fn restore(s: &mut State, m: &Move) {
    if m.patterned {
        return;
    }
    if m.keep_connections {
        s.rebuild_sheet();
        return;
    }
    let index = editor(s).canvas();
    s.canvases[index].scene.translate_all(&m.handles, -m.shown);
}

fn lone_pattern(s: &State, ids: &[Kiid]) -> Option<Kiid> {
    if s.ui.view != View::Board || ids.is_empty() {
        return None;
    }
    let generators = &s.engine.as_ref()?.design().pcb().generators;
    generators.iter().find(|generator| ids.iter().all(|id| *id == generator.uuid || generator.members.contains(id))).map(|generator| generator.uuid)
}

pub(in crate::shell) fn commit(s: &mut State) {
    let Some(Active::Move(mut m)) = s.tools.active.take() else { return };
    m.boxes = None;
    if let Some(preview) = m.preview.take() {
        preview.withdraw(s);
    }
    if let Some(placing) = m.placing.take() {
        return carry::place(s, m, placing);
    }
    let staged_for = m.api_client.clone().filter(|_| s.ui.view == View::Board && m.shown != V2::ZERO && m.drop.is_none() && m.individually.is_none()).map(|client| (m.api_connection, client));
    let away = m.shown != V2::ZERO && staged_for.is_none() && m.drop.is_none() && m.individually.is_none() && !m.keep_connections && !m.patterned && m.held.is_none() && s.may_go_away() && lone_pattern(s, &m.ids).is_none();
    if away {
        let (dx, dy) = offset(s, &m);
        let ids: Vec<String> = m.ids.iter().map(Kiid::to_string).collect();
        let preview = Preview::Moved { canvas: editor(s).canvas(), handles: std::mem::take(&mut m.handles), by: m.shown };
        let hover = m.hover;
        s.engine_send(Call { command: "item.move".into(), args: json!({ "ids": ids, "dx": dx, "dy": dy }) }, preview, move |s| {
            if hover {
                s.set_selection(HashSet::new());
            }
            super::inline_drag::sync_block(s);
        });
        return;
    }
    if !m.keep_connections && staged_for.is_none() {
        restore(s, &m);
    }
    if m.individually.is_some() {
        commit_individually(s, m);
        return;
    }
    if m.shown != V2::ZERO {
        let (dx, dy) = offset(s, &m);
        if s.ui.view == View::Symbol {
            match s.symbol_parts_call("lib_item.move", &m.ids, json!({ "dx": dx, "dy": dy })).filter(|_| m.held.is_some()) {
                Some(call) => {
                    carry::apply_move(s, call, m.held);
                    s.refresh(super::super::BoardChange::None);
                }
                None => drop(s.symbol_edit_parts("lib_item.move", &m.ids, json!({ "dx": dx, "dy": dy }))),
            }
        } else {
            let ids: Vec<String> = m.ids.iter().map(Kiid::to_string).collect();
            let pattern = lone_pattern(s, &m.ids);
            let command = match (s.ui.view, m.keep_connections) {
                _ if pattern.is_some() => "board.move_tuning_pattern",
                (View::Footprint, _) => "footprint_item.move",
                (View::Schematic, true) => "item.drag",
                _ => "item.move",
            };
            let move_args = match pattern {
                Some(id) => json!({ "id": id.to_string(), "dx": dx, "dy": dy }),
                None => json!({ "ids": ids, "dx": dx, "dy": dy }),
            };
            match m.drop {
                Some((sheet, _)) => {
                    carry::apply_move(s, Call { command: "item.move_to_sheet".into(), args: json!({ "ids": ids, "sheet": sheet.to_string(), "dx": dx, "dy": dy }) }, m.held);
                    s.set_selection(HashSet::new());
                }
                None => {
                    let call = Call { command: command.into(), args: move_args };
                    match staged_for {
                        Some((connection, client)) => s.stage_api_call(connection, &client, call),
                        None => carry::apply_move(s, call, m.held),
                    }
                }
            }
        }
    }
    if m.hover {
        s.set_selection(HashSet::new());
    }
}

pub(super) fn duplicate_outside(s: &State, m: &Move) -> bool {
    if s.ui.view != View::Board || !matches!(m.placing, Some(Placing::Duplicate(..))) {
        return false;
    }
    let Some((lo, hi)) = s.selection_bounds() else { return false };
    let Some(board) = s.board() else { return false };
    let outline = kelvin_engine::pcb::board_bbox::board_edges_bbox(board);
    if outline.width() == 0 || outline.height() == 0 {
        return false;
    }
    lo.x < outline.left() || lo.y < outline.top() || hi.x > outline.right() || hi.y > outline.bottom()
}

pub(super) fn duplicating_status(s: &State, m: &Move) -> String {
    let warn = if duplicate_outside(s, m) { " · outside the board outline" } else { "" };
    format!("Duplicate · click to place the copy{warn} · Esc cancels the duplicate")
}

pub fn overlay(s: &State, m: &Move) -> Vec<El> {
    let mut out = readout::outline(s, m);
    out.extend(super::courtyard::overlay(s, &m.shades));
    out.extend(super::inline_drag::overlay(s, &m.dynamic_ratsnest));
    out.extend(m.pattern_preview.iter().map(|moved| super::meander::moved_overlay(s, moved)));
    out.extend(super::net_collision::overlay(s, &m.net_collision));
    out.extend(grid::guides(s, &m.snapper));
    out.extend(smart_guides::overlay(s, &m.guides.shown));
    if let Some((_, Some(anchor))) = m.cursor {
        out.push(grid::marker(s, anchor));
    }
    if let Some((_, [lo, hi])) = m.drop {
        let [a, b] = [lo, hi].map(|corner| screen(s, corner));
        let ring = vec![a, [b[0], a[1]], b, [a[0], b[1]]];
        let color = s.theme.c.accent;
        out.push(canvas(Shape::new().stroke_with(ring, true, 3.0, LineCap::Butt, color)).key("drop-sheet").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)));
    }
    out.extend(readout::details(s, m));
    out
}

pub fn stay_words(s: &State) -> String {
    let caps = s.keymap.caps(crate::shell::keymap::Action::DragTrack45);
    if caps.is_empty() || !matches!(&s.tools.active, Some(Active::Move(m)) if m.can_switch_to_drag()) { "Tracks stay here".to_owned() } else { format!("Tracks stay here \u{b7} {} drags them", caps.join("+")) }
}

pub fn drop_scene(s: &mut State) {
    use kelvin_engine::sch::items::LineLayer;
    use kelvin_engine::sch::screen::SchItem;
    s.set_view(View::Schematic);
    let Some(document) = sheet_of(s).0 else { return };
    let Some(engine) = s.engine.as_ref() else { return };
    let design = engine.design();
    let Ok(doc) = design.document(&document) else { return };
    let items = &design.screen(doc).items;
    let Some(body) = items.iter().find_map(|item| match item {
        SchItem::Sheet(sheet) => Some([sheet.position, sheet.position + sheet.size]),
        _ => None,
    }) else { return };
    let Some(wire) = items.iter().filter_map(|item| match item {
        SchItem::Line(line) if line.layer == LineLayer::Wire => Some(line),
        _ => None,
    }).min_by_key(|line| (line.end.x - line.start.x).abs() + (line.end.y - line.start.y).abs()) else { return };
    let (id, start) = (wire.uuid, wire.start);
    s.set_selection([id].into_iter().collect());
    s.ui.pointer = Some(screen(s, start));
    s.run(crate::shell::keymap::Action::Move);
    moved(s, screen(s, V2::new((body[0].x + body[1].x) / 2, (body[0].y + body[1].y) / 2)), Mods::default());
}

pub fn free_pad_scene(s: &mut State) {
    s.set_view(View::Board);
    s.ui.pcbnew.editing_allow_free_pads = true;
    let Some((footprint, pad)) = s.board().and_then(|b| b.footprints.iter().find(|f| f.pads.len() >= 6).map(|f| (f.pos, f.pads[0].clone()))) else { return };
    let viewport = s.canvases[crate::shell::BOARD].viewport();
    let zoom = if viewport[0] > 0.0 { viewport[0] / 12_000_000.0 } else { 1.2e-4 };
    s.canvases[crate::shell::BOARD].jump_to(([f64::from(footprint.x), f64::from(footprint.y)], zoom));
    s.set_selection([pad.uuid].into_iter().collect());
    let from = screen(s, pad.pos);
    s.ui.pointer = Some(from);
    s.run(crate::shell::keymap::Action::Move);
    moved(s, screen(s, V2::new(pad.pos.x + 4_000_000, pad.pos.y - 3_000_000)), Mods::default());
}

pub fn individually_scene(s: &mut State) {
    s.set_view(View::Board);
    let Some((mut footprints, pads)) = s.board().map(|b| {
        (b.footprints.iter().filter(|f| f.pads.len() == 2).map(|f| (f.uuid, f.pos)).collect::<Vec<_>>(), b.footprints.iter().flat_map(|f| f.pads.iter().map(|pad| pad.pos)).collect::<Vec<_>>())
    }) else { return };
    footprints.truncate(3);
    let (low, high) = pads.iter().fold((V2::new(i32::MAX, i32::MAX), V2::new(i32::MIN, i32::MIN)), |(low, high), p| (V2::new(low.x.min(p.x), low.y.min(p.y)), V2::new(high.x.max(p.x), high.y.max(p.y))));
    let spots: Vec<V2> = (0..footprints.len() as i32).map(|row| V2::new(high.x + 12_000_000, low.y + 12_000_000 + row * 12_000_000)).collect();
    s.set_selection(footprints.iter().map(|&(id, _)| id).collect());
    let Some(&(_, at)) = footprints.first() else { return };
    start_individually(s, screen(s, at));
    for (index, spot) in spots.iter().enumerate().take(2) {
        moved(s, screen(s, *spot), Mods::default());
        if index == 0 {
            commit(s);
        }
    }
}

