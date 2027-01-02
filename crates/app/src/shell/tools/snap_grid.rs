use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use kelvin_engine::action::grid_helper::{GridHelper, GridHelperGrids};
use kelvin_engine::core::checks::DrcInput;
use kelvin_engine::core::{Call, DocId, Engine, Stamp};
use kelvin_engine::geom::box2::Box2I;
use kelvin_engine::geom::V2;
use kelvin_engine::geom::vector2d::V2D;
use kelvin_engine::kicad11::incomplete_check;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::libeval::{drc_rule::Severity, units::EdaUnits};
use kelvin_engine::pcb::board_connected_item::ItemRef;
use kelvin_engine::pcb::connectivity::ConnectivityData;
use kelvin_engine::pcb::footprint::Footprint;
use kelvin_engine::pcb::drc::code::DrcCode;
use kelvin_engine::pcb::drc::incremental::{Checked, Refused, Wanted};
use kelvin_engine::progress_reporter::ProgressReporter;
use kelvin_engine::sch::lib_symbol::str_num_cmp;
use rune::{El, Key, KeyEvent, Color, Cursor, Shape, Tx, canvas, col, row, spacer, text};
use serde_json::json;

use super::super::chrome::{self, Cut, Weight};
use super::super::feedback::Kind;
use super::super::ghost_diff::{self, Piece};
use super::super::{State, View};
use super::super::model::field_length;
use super::super::{dock, frame};
use kelvin_engine::pcb::item_bbox::footprint_bbox;
use crate::theme::{motion, radius, space, step, text as ty};

#[derive(Clone, PartialEq)]
struct PreviewKey {
    stamp: Stamp,
    selected: Arc<HashSet<Kiid>>,
    grid: i64,
    origin: V2,
}

struct Move {
    id: Kiid,
    extent: Box2I,
    delta: V2,
    was: Piece,
    now: Piece,
}

struct Plan {
    moves: Vec<Move>,
    skipped: Vec<(Kiid, String, String)>,
    on_grid: Vec<(Kiid, String)>,
}

enum Preview {
    Checking { done: Receiver<Plan>, progress: Arc<ProgressReporter>, ready: f64 },
    Ready(Plan),
}

pub(super) struct SnapGrid {
    key: PreviewKey,
    preview: Preview,
    count: usize,
    focused: Option<Kiid>,
}

impl Drop for SnapGrid {
    fn drop(&mut self) {
        if let Preview::Checking { progress, .. } = &self.preview {
            progress.cancel();
        }
    }
}

fn current_key(s: &State) -> Option<PreviewKey> {
    let engine = s.engine.as_ref()?;
    let origin = engine.design().board.as_ref()?.1.design.grid_origin;
    let grid = super::grid::grid_size(s, GridHelperGrids::Connectable);
    Some(PreviewKey { stamp: engine.stamp(), selected: s.selected.clone(), grid, origin })
}

fn move_call(id: Kiid, delta: V2) -> Call {
    Call { command: "item.move".into(), args: json!({ "ids": [id.to_string()], "dx": delta.x, "dy": delta.y }) }
}

fn selected_footprints<'a>(engine: &'a Engine, selected: &HashSet<Kiid>) -> Vec<(u32, &'a Footprint)> {
    let Some((_, board)) = engine.design().board.as_ref() else { return Vec::new() };
    let mut found: Vec<(u32, &Footprint)> = (0u32..).zip(board.footprints.iter()).filter(|(_, footprint)| selected.contains(&footprint.uuid)).map(|(at, footprint)| (at, &**footprint)).collect();
    found.sort_by(|a, b| str_num_cmp(a.1.reference(), b.1.reference()));
    found
}

fn group_lock(engine: &Engine, id: Kiid) -> Option<bool> {
    let board = &engine.design().board.as_ref()?.1;
    let mut parent = engine.design().parent_group(DocId::Board, id)?;
    for _ in 0..board.groups.len() {
        if board.groups.iter().any(|group| group.uuid == parent && group.locked) {
            return Some(true);
        }
        match engine.design().parent_group(DocId::Board, parent) {
            Some(next) => parent = next,
            None => return Some(false),
        }
    }
    Some(true)
}

type Findings = BTreeMap<(DrcCode, Vec<Kiid>), usize>;

fn violations(input: DrcInput, base: Option<&Checked>, progress: &ProgressReporter) -> Result<(Findings, Option<Checked>), String> {
    let wanted = Wanted { units: EdaUnits::Mm, report_all_track_errors: true, refill: true, parity: false, every: true };
    let result = input.check_after_edit(base, wanted, Some(progress), |context, _, issues| {
        let mut counts = Findings::new();
        for issue in issues {
            if issue.severity(context.board.design) != Severity::Error
                && (issue.code != DrcCode::UnconnectedItems || issue.excluded) {
                continue;
            }
            let mut ids = issue.items.clone();
            ids.sort_unstable();
            *counts.entry((issue.code, ids)).or_default() += 1;
        }
        counts
    }).map_err(|error| match error {
        Refused::Rules(_) => "Check the board rules".to_owned(),
        Refused::Cancelled => "Check cancelled".to_owned(),
    })?;
    if let Some((_, fill)) = result.filled
        && (!fill.refill_converged || !fill.refused.is_empty() || fill.rules_error.is_some()) {
        return Err("Zone fill incomplete".to_owned());
    }
    Ok((result.result, result.checked))
}

fn owned_ids(footprint: &Footprint) -> impl Iterator<Item = Kiid> + '_ {
    std::iter::once(footprint.uuid)
        .chain(footprint.pads.iter().map(|pad| pad.uuid))
        .chain(footprint.fields.iter().map(|field| field.text.uuid))
        .chain(footprint.drawings.iter().map(|drawing| drawing.uuid()))
        .chain(footprint.zones.iter().map(|zone| zone.uuid))
}

fn verified_moves(
    engine: &mut Engine,
    candidates: &mut Vec<(Kiid, V2)>,
    skipped: &mut Vec<(Kiid, String)>,
    progress: &ProgressReporter,
) -> Result<(), String> {
    if candidates.is_empty() {
        return Ok(());
    }
    let board = engine.design().pcb();
    if let Some(why) = incomplete_check(&board.unread()) {
        return Err(why);
    }
    let selected: HashSet<_> = candidates.iter().map(|&(id, _)| id).collect();
    let owners: HashMap<Kiid, Kiid> = board.footprints.iter().filter(|fp| selected.contains(&fp.uuid))
        .flat_map(|fp| owned_ids(fp).map(move |child| (child, fp.uuid))).collect();
    let before = DrcInput::new(engine).map_err(|e| e.to_string())?;
    let (known, baseline) = violations(before, None, progress)?;
    while !candidates.is_empty() {
        if progress.is_cancelled() {
            return Err("Check cancelled".to_owned());
        }
        let calls: Vec<Call> = candidates.iter().map(|&(id, delta)| move_call(id, delta)).collect();
        let (_, trial) = engine.preview_batch_with(&calls, |design, _| design.pcb().clone()).map_err(|e| e.error.to_string())?;
        let input = DrcInput::with_board(engine, trial).map_err(|e| e.to_string())?;
        let (after, _) = violations(input, baseline.as_ref(), progress)?;
        let mut held = BTreeMap::new();
        let mut first = None;
        for (issue, count) in &after {
            if *count <= known.get(issue).copied().unwrap_or_default() {
                continue;
            }
            let (code, ids) = issue;
            first.get_or_insert(code);
            for id in ids.iter().filter_map(|id| owners.get(id)) {
                held.entry(*id).or_insert(code);
            }
        }
        let Some(code) = first else { break };
        let count = candidates.len();
        candidates.retain(|&(id, _)| {
            let Some(why) = held.get(&id) else { return true };
            let reason = if **why == DrcCode::AllowedItems { "Blocked by board rules" } else { why.title() };
            skipped.push((id, reason.to_owned()));
            false
        });
        if count == candidates.len() {
            return Err(code.title().to_owned());
        }
    }
    Ok(())
}

fn plan(engine: &mut Engine, key: &PreviewKey, progress: &ProgressReporter) -> Plan {
    let grid = key.grid as f64;
    let helper = GridHelper { manual_grid: V2D::new(grid, grid), manual_origin: key.origin, ..GridHelper::default() };
    let mut names = BTreeMap::new();
    let mut held: Vec<(Kiid, String)> = Vec::new();
    let mut on_grid = Vec::new();
    let mut candidates = Vec::new();
    let found = selected_footprints(engine, &key.selected);
    let mut connectivity = None;
    for (at, footprint) in found {
        if progress.is_cancelled() {
            break;
        }
        names.insert(footprint.uuid, (at, footprint.reference().to_owned()));
        let target = helper.align(footprint.pos);
        if target == footprint.pos {
            on_grid.push((footprint.uuid, footprint.reference().to_owned()));
            continue;
        }
        let grouped = group_lock(engine, footprint.uuid);
        let why = if footprint.locked || grouped == Some(true) {
            Some("Locked")
        } else if grouped.is_some() {
            Some("In a group")
        } else {
            let data = connectivity.get_or_insert_with(|| ConnectivityData::build(&mut engine.design().pcb().clone()));
            (0..footprint.pads.len() as u32).find_map(|pad| {
                let item = ItemRef::Pad { footprint: at, pad };
                if !data.connected_tracks(item).is_empty() {
                    return Some("Attached tracks or vias");
                }
                data.connected_pads(item).iter().any(|other| matches!(*other, ItemRef::Pad { footprint, .. } if footprint != at)).then_some("Touches another pad")
            })
        };
        match why {
            Some(why) => held.push((footprint.uuid, why.to_owned())),
            None => candidates.push((footprint.uuid, target - footprint.pos)),
        }
    }
    if let Err(why) = verified_moves(engine, &mut candidates, &mut held, progress) {
        held.extend(candidates.drain(..).map(|(id, _)| (id, why.clone())));
    }
    let ids: HashSet<Kiid> = candidates.iter().map(|&(id, _)| id).collect();
    let mut moves = Vec::new();
    if !ids.is_empty() {
        let mut was = ghost_diff::pieces(engine.design().pcb(), &ids);
        let calls: Vec<Call> = candidates.iter().map(|&(id, delta)| move_call(id, delta)).collect();
        match engine.preview_batch_with(&calls, |design, _| ghost_diff::pieces(design.pcb(), &ids)) {
            Ok((_, mut now)) => {
                for &(id, delta) in &candidates {
                    if let (Some(was), Some(now)) = (was.remove(&id), now.remove(&id)) {
                        let board = engine.design().pcb();
                        let footprint = &board.footprints[names[&id].0 as usize];
                        let mut extent = footprint_bbox(board, footprint, true).unwrap_or(was.frame);
                        let original = extent;
                        extent.move_by(delta);
                        extent.merge(&original);
                        moves.push(Move { id, extent, delta, was, now });
                    }
                }
                if moves.len() != candidates.len() {
                    moves.clear();
                    held.extend(candidates.iter().map(|&(id, _)| (id, "Preview unavailable".to_owned())));
                }
            }
            Err(error) => held.extend(candidates.iter().map(|&(id, _)| (id, error.error.to_string()))),
        }
    }
    let mut skipped: Vec<_> = held.into_iter().map(|(id, why)| (id, names[&id].1.clone(), why)).collect();
    skipped.sort_by(|a, b| str_num_cmp(&a.1, &b.1));
    Plan { moves, skipped, on_grid }
}

fn refresh(s: &mut State) {
    cancel(s);
    let Some(key) = current_key(s) else { return };
    let Some(engine) = s.engine.as_ref() else { return };
    if key.grid <= 0 {
        return s.say(Kind::Info, "Choose a grid size", "Set a positive grid spacing before snapping parts.");
    }
    let count = engine.design().pcb().footprints.iter().filter(|fp| key.selected.contains(&fp.uuid)).count();
    if count == 0 {
        return s.say(Kind::Info, "Select footprints to snap", "Click a footprint or drag over several, then choose Snap to grid.");
    }
    let mut aside = engine.aside();
    let (send, done) = channel();
    let waker = s.waker.clone();
    let progress = Arc::new(ProgressReporter::new(0));
    let reporter = progress.clone();
    let work = key.clone();
    let started = std::thread::Builder::new().name("kelvin-grid-check".into()).stack_size(8 * 1024 * 1024).spawn(move || {
        let _ = send.send(plan(&mut aside, &work, &reporter));
        if let Some(wake) = waker {
            wake();
        }
    });
    match started {
        Ok(_) => dock::keeping_still(s, |s| {
            s.tools.snap_grid = Some(Box::new(SnapGrid { key, count, focused: None, preview: Preview::Checking { done, progress, ready: s.ui.now + 0.05 } }));
        }),
        Err(_) => s.say(Kind::Refusal { near: None }, "Could not check grid moves", "Your computer could not start another task. Close other programs, then try again."),
    }
}

pub fn open(s: &mut State) {
    if s.ui.view != View::Board || s.away.is_some() || s.refused_view_only("Snap to grid") {
        return;
    }
    if let Some(why) = s.board_lock() {
        return s.say(Kind::Refusal { near: None }, "Snap to grid", why);
    }
    super::close_cards(s);
    s.finish_edit();
    if s.engine.as_ref().is_some_and(|engine| engine.drafting()) {
        return s.say(Kind::Refusal { near: None }, "Snap to grid", "Finish the edit in progress first.");
    }
    refresh(s);
}

pub fn cancel(s: &mut State) {
    if s.tools.snap_grid.is_some() {
        dock::keeping_still(s, |s| s.tools.snap_grid = None);
    }
}

pub fn showing(s: &State) -> bool {
    s.ui.view == View::Board && s.tools.snap_grid.is_some()
}

pub fn poll(s: &mut State) -> bool {
    let Some(card) = s.tools.snap_grid.as_ref() else { return false };
    if s.ui.view != View::Board || s.view_only() || s.board_lock().is_some() || s.engine.as_ref().is_some_and(|engine| engine.drafting()) {
        cancel(s);
        return true;
    }
    if super::gesture_active(s) || s.away.is_some() {
        return false;
    }
    if current_key(s).is_none_or(|key| key != card.key) {
        refresh(s);
        return true;
    }
    let Preview::Checking { done, ready, .. } = &card.preview else { return false };
    match super::select::wait(done, *ready, s.ui.now, "grid") {
        Ok(plan) => {
            if let Some(card) = s.tools.snap_grid.as_mut() {
                card.preview = Preview::Ready(plan);
            }
        }
        Err(TryRecvError::Empty) => return false,
        Err(TryRecvError::Disconnected) => {
            cancel(s);
            s.say(Kind::Refusal { near: None }, "Could not check grid moves", "The check stopped before it finished.");
        }
    }
    true
}

pub fn apply(s: &mut State) {
    if s.away.is_some() || s.refused_view_only("Snap to grid") {
        return;
    }
    if let Some(why) = s.board_lock() {
        return s.say(Kind::Refusal { near: None }, "Snap to grid", why);
    }
    let Some(card) = s.tools.snap_grid.as_ref() else { return };
    let Preview::Ready(plan) = &card.preview else { return };
    if plan.moves.is_empty() || s.engine.as_ref().is_some_and(|engine| engine.drafting()) {
        return;
    }
    if current_key(s).is_none_or(|key| key != card.key) {
        refresh(s);
        return s.say(Kind::Info, "Preview updated", "The selection, grid or board changed. Review the moves again.");
    }
    let calls: Vec<Call> = plan.moves.iter().map(|moved| move_call(moved.id, moved.delta)).collect();
    cancel(s);
    s.engine_send_checked_now(calls, |_| {}, |s, why| s.say(Kind::Refusal { near: None }, "Parts stayed in place", why));
}

pub fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if !showing(s) || ev.mods.ctrl || ev.mods.cmd || ev.mods.alt || ev.mods.shift {
        return false;
    }
    match ev.key {
        Key::Up | Key::Down => {
            let Some(card) = &s.tools.snap_grid else { return false };
            let Preview::Ready(plan) = &card.preview else { return true };
            let mut ids = plan.moves.iter().map(|m| m.id)
                .chain(plan.skipped.iter().map(|m| m.0))
                .chain(plan.on_grid.iter().map(|m| m.0));
            let at = ids.clone().position(|id| Some(id) == card.focused);
            let index = if ev.key == Key::Up {
                at.unwrap_or(card.count).saturating_sub(1)
            } else {
                at.map_or(0, |index| index + 1)
            };
            if let Some(id) = ids.nth(index).filter(|id| Some(*id) != card.focused) {
                inspect(s, id);
                tx.scroll_into_view_in("snap-grid-list", format!("snap-grid-item-{id}"));
            }
        }
        Key::Escape => cancel(s),
        Key::Enter => apply(s),
        _ => return false,
    }
    tx.instant();
    true
}

fn delta_text(s: &State, delta: V2) -> String {
    let units = s.doc.cursor.units;
    let offsets = [("X", delta.x), ("Y", delta.y)].into_iter()
        .filter(|(_, nm)| *nm != 0)
        .map(|(axis, nm)| {
            let sign = if nm > 0 { "+" } else { "\u{2212}" };
            format!("{axis} {sign}{}", field_length(i64::from(nm).abs(), units))
        }).collect::<Vec<_>>().join("   ");
    format!("{offsets} {}", units.short_name())
}

pub fn overlay(s: &State) -> Vec<El> {
    let Some(card) = s.tools.snap_grid.as_ref().filter(|_| showing(s)) else { return Vec::new() };
    let Preview::Ready(plan) = &card.preview else { return Vec::new() };
    let c = &s.theme.c;
    let mut shape = Shape::new();
    for moved in &plan.moves {
        shape = ghost_diff::draw_was(s, shape, &moved.was, c.ink_muted.alpha(0.9));
        shape = ghost_diff::draw(s, shape, &moved.now, c.accent.alpha(0.28), c.accent);
        let from = ghost_diff::to_screen(s, moved.was.anchor);
        let to = ghost_diff::to_screen(s, moved.now.anchor);
        shape = ghost_diff::direction(shape, from, to, c.panel, c.accent);
    }
    let mut out = vec![canvas(shape).key("snap-grid-ghosts").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).transition(motion::at_once())];
    if let Some(moved) = plan.moves.iter().find(|m| card.focused == Some(m.id) || plan.moves.len() == 1) {
        let word = delta_text(s, moved.delta);
        if let Some(at) = beside(s, moved, &word) {
            out.push(ghost_diff::badge(s, "snap-grid-distance".to_owned(), at, word));
        }
    }
    out
}

fn beside(s: &State, moved: &Move, words: &str) -> Option<[f32; 2]> {
    let [width, height] = s.canvases[View::Board.canvas()].viewport();
    let (width, floor) = (width as f32, height as f32 - frame::ABOVE_PALETTE);
    let [x, y] = ghost_diff::to_screen(s, moved.now.anchor);
    if !(0.0..=width).contains(&x) || !(0.0..=floor).contains(&y) {
        return None;
    }
    let [_, _, w, h] = rune::memo::layout("snap-grid-distance").unwrap_or([0.0, 0.0, 8.0 * words.chars().count() as f32 + 8.0, 16.0]);
    let mut bounds = [width, floor, 0.0f32, 0.0f32];
    for [a, b] in ghost_diff::frame_points(s, &moved.extent) {
        bounds = [bounds[0].min(a), bounds[1].min(b), bounds[2].max(a), bounds[3].max(b)];
    }
    let [left, top, right, bottom] = bounds;
    let gap = step::S4;
    let offset = (y - h * 0.5).max(gap);
    let center = (x - w * 0.5).clamp(gap, (width - w - 2.0 * gap).max(gap));
    if right + w + 2.0 * gap < width {
        Some([right + gap, offset])
    } else if left > w + 2.0 * gap {
        Some([left - w - gap, offset])
    } else if top > h + 2.0 * gap {
        Some([center, top - h - gap])
    } else if bottom + h + 2.0 * gap < floor {
        Some([center, bottom + gap])
    } else {
        None
    }
}

fn inspect(s: &mut State, id: Kiid) {
    let Some(card) = s.tools.snap_grid.as_mut() else { return };
    if card.focused == Some(id) {
        card.focused = None;
        s.zoom_to_selection(true);
        return;
    }
    let Preview::Ready(plan) = &card.preview else { return };
    let target = plan.moves.iter().find(|m| m.id == id).map(|m| m.extent);
    card.focused = Some(id);
    let Some(mut extent) = target.or_else(|| {
        let board = s.board()?;
        let fp = board.footprints.iter().find(|fp| fp.uuid == id)?;
        footprint_bbox(board, fp, true)
    }) else { return };
    extent.inflate_by(2_000_000);
    s.zoom_to_area(extent.origin(), extent.end());
}

fn item(s: &State, id: Kiid, name: &str, words: String, focused: bool) -> El {
    let c = &s.theme.c;
    let action = if focused { "Show selection" } else { "Show on board" };
    let label = if words.is_empty() { format!("{action}, {name}, on grid") } else { format!("{action}, {name}, {words}") };
    row().key(format!("snap-grid-item-{id}"))
        .min_h(space::ROW_H)
        .px(space::ROW_PAD)
        .py(step::S1)
        .gap(step::S2)
        .radius(radius::ROW)
        .items_center()
        .cursor(Cursor::Pointer)
        .fill(if focused { c.active } else { Color::TRANSPARENT })
        .hover(c.hover)
        .press(c.pressed)
        .motion(motion::FAST)
        .role("button").label(label)
        .help(action)
        .focusable(true)
        .on_press(move |s: &mut State| inspect(s, id))
        .child(Cut::Middle.text(name).font(ty::BODY).color(c.ink).max_w(88.0))
        .child(spacer())
        .children((!words.is_empty()).then(|| text(words).font(ty::FIGURE).color(c.ink).wrap_anywhere().shrink().min_w(0.0)))
}

fn section(s: &State, title: &str, count: usize, items: impl Iterator<Item = El>) -> Option<El> {
    let c = &s.theme.c;
    (count > 0).then(|| col().key(format!("snap-grid-{title}")).pt(step::S3)
        .child(row().px(space::ROW_PAD).h(space::ROW_H).items_center()
            .child(text(title).font(ty::BODY_STRONG).color(c.ink))
            .child(spacer())
            .child(text(count.to_string()).font(ty::FIGURE).color(c.ink)))
        .children(items))
}

pub fn panel(s: &State) -> Option<El> {
    let card = s.tools.snap_grid.as_ref().filter(|_| showing(s))?;
    let c = &s.theme.c;
    let k = &s.theme.kit;
    let units = s.doc.cursor.units;
    let title = row().h(space::ROW_H).items_center()
        .child(text("Snap to grid").font(ty::HEADING).color(c.ink));
    let summary = format!("{} selected  ·  {} {} grid", card.count, field_length(card.key.grid, units), units.short_name());
    let mut list = chrome::scrolled(col().key("snap-grid-list").grow(1.0).min_h(0.0).px(step::S2).pb(step::S3));
    let mut actions = row().gap(step::S2).padding(step::S3).items_center().border_sides([0.5, 0.0, 0.0, 0.0], c.rule)
        .child(chrome::button(k, "snap-grid-cancel", "Cancel", Weight::of(false)).on_press(cancel))
        .child(spacer());
    match &card.preview {
        Preview::Checking { .. } => {
            list = list.child(text("Checking connections and clearances…").key("snap-grid-busy").role("status").font(ty::BODY).color(c.ink).wrap().padding(step::S2));
        }
        Preview::Ready(plan) => {
            let count = plan.moves.len();
            let entry = |id, name: &str, words: String| item(s, id, name, words, card.focused == Some(id));
            list = list
                .children(section(s, "Will move", count, plan.moves.iter().map(|m| entry(m.id, &m.was.label, delta_text(s, m.delta)))))
                .children(section(s, "Skipped", plan.skipped.len(), plan.skipped.iter().map(|(id, name, why)| entry(*id, name, why.clone()))))
                .children(section(s, "On grid", plan.on_grid.len(), plan.on_grid.iter().map(|(id, name)| entry(*id, name, String::new()))));
            if count > 0 {
                let label = if count == 1 { "Move 1 part".to_owned() } else { format!("Move {count} parts") };
                actions = actions.child(chrome::button(k, "snap-grid-apply", &label, Weight::of(true)).help("Move the previewed parts").help_keys(vec!["Enter".to_owned()]).on_press(apply));
            } else {
                actions = actions.child(text("No parts to move").font(ty::LABEL).color(c.ink_muted));
            }
        }
    }
    Some(col().key("snap-grid-card").grow(1.0).min_h(0.0).min_w(0.0)
        .role("group").label("Snap to grid preview")
        .child(col().px(step::S4).pt(step::S3).pb(step::S3).gap(step::S1)
            .border_sides([0.0, 0.0, 0.5, 0.0], c.rule)
            .child(title)
            .child(text(summary).font(ty::FIGURE).color(c.ink).wrap()))
        .child(list)
        .child(actions))
}

pub fn scene(s: &mut State) {
    s.set_view(View::Board);
    let Some(board) = s.board() else { return };
    let ids: HashSet<Kiid> = board.footprints.iter().filter(|footprint| matches!(footprint.reference(), "P101" | "P102" | "P103" | "R1" | "R2" | "R3")).map(|footprint| footprint.uuid).collect();
    let coarse = (0..s.ui.grids[super::super::grid_slot(View::Board)].len()).find(|&at| s.ui.grids[super::super::grid_slot(View::Board)][at] == 1_000_000);
    if let Some(at) = coarse {
        s.ui.grid[super::super::grid_slot(View::Board)] = at;
    }
    s.set_selection(ids);
    open(s);
    s.zoom_to_selection(false);
    s.finish_board_rebuild();
}
