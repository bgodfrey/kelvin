// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) pcbnew/tools/pcb_actions.cpp (the pcbnew.Plan actions) and
// pcbnew/backplane/plan_tool.cpp (Init and the handler of each action).

use kelvin_engine::backplane::compatible;
use kelvin_engine::pcb::plan::{BoardPlan, Ids, Status};
use rune::{Key, KeyEvent, KeyPlatform, Keybind};

use super::{Draft, NOTHING_SELECTED, edit, enter, look, mouse, plan, questions, shown, toggle, view, view_mut};
use crate::shell::dock::{self, BottomTab, Side, Via};
use crate::shell::feedback::Kind;
use crate::shell::keymap::{Action, Binding, Scope};
use crate::shell::palette::menu::{Menu, Pick, Row};
use crate::shell::palette::Target;
use crate::shell::{State, View};

pub const TOGGLE_VIEW: &str = "pcbnew.Plan.togglePlanView";
const TOGGLE_SHOWN: &str = "pcbnew.Plan.toggleShowPlan";
const EDIT: &str = "pcbnew.Plan.edit";
const ACCEPT: &str = "pcbnew.Plan.accept";
const REJECT: &str = "pcbnew.Plan.reject";
const TOGGLE_LOCK: &str = "pcbnew.Plan.toggleLock";
const EARLIER: &str = "pcbnew.Plan.routeEarlier";
const LATER: &str = "pcbnew.Plan.routeLater";
const WIDER: &str = "pcbnew.Plan.wider";
const NARROWER: &str = "pcbnew.Plan.narrower";
const MOVE_TO_LAYER: &str = "pcbnew.Plan.moveToLayer";
const MERGE: &str = "pcbnew.Plan.mergeGroups";
const SPLIT: &str = "pcbnew.Plan.splitGroup";
const NOTE: &str = "pcbnew.Plan.addNote";
const DELETE: &str = "pcbnew.Plan.deleteItems";
const DRAW_CORRIDOR: &str = "pcbnew.Plan.drawCorridor";
const DRAW_PLANE: &str = "pcbnew.Plan.drawPlane";
pub const APPROVE_LAYER: &str = "pcbnew.Plan.approveLayer";
pub const REJECT_LAYER: &str = "pcbnew.Plan.rejectLayer";
const PANEL: &str = "kelvin.Plan.showPanel";
pub const REPLAN: &str = "pcbnew.Plan.requestReplan";

pub const ACTIONS: [(&str, &str, &str); 21] = [
    (TOGGLE_VIEW, "Routing Plan View", "mod+shift+r"),
    (TOGGLE_SHOWN, "Show Routing Plan", ""),
    (EDIT, "Edit Routing Plan", ""),
    (ACCEPT, "Accept", "a"),
    (REJECT, "Reject", "r"),
    (TOGGLE_LOCK, "Lock / Unlock", "l"),
    (MOVE_TO_LAYER, "Move to Layer...", ""),
    (EARLIER, "Route Earlier", "["),
    (LATER, "Route Later", "]"),
    (WIDER, "Wider", "w"),
    (NARROWER, "Narrower", "shift+w"),
    (MERGE, "Merge Groups", ""),
    (SPLIT, "Split Group...", ""),
    (NOTE, "Add Note...", "n"),
    (DELETE, "Delete", "delete"),
    (DRAW_CORRIDOR, "Draw Corridor", ""),
    (DRAW_PLANE, "Draw Plane Region", ""),
    (APPROVE_LAYER, "Approve Layer", ""),
    (REJECT_LAYER, "Reject Layer", ""),
    (REPLAN, "Back to Planning", ""),
    (PANEL, "Routing Plan Panel", ""),
];

const MENU: [&[&str]; 6] = [
    &[ACCEPT, REJECT, TOGGLE_LOCK],
    &[MOVE_TO_LAYER, EARLIER, LATER, WIDER, NARROWER],
    &[MERGE, SPLIT, NOTE, DELETE],
    &[DRAW_CORRIDOR, DRAW_PLANE],
    &[APPROVE_LAYER, REJECT_LAYER, REPLAN],
    &[PANEL, TOGGLE_VIEW],
];

pub fn is_action(id: &str) -> bool {
    ACTIONS.iter().any(|(action, ..)| *action == id)
}

pub fn named(name: &str) -> Option<&'static str> {
    ACTIONS.iter().map(|(action, ..)| *action).find(|action| compatible() && *action == name)
}

fn needs_selection(id: &str) -> bool {
    matches!(id, ACCEPT | REJECT | TOGGLE_LOCK | MOVE_TO_LAYER | EARLIER | LATER | WIDER | NARROWER | DELETE | SPLIT | MERGE)
}

fn selected(s: &State) -> Ids {
    view(s).map(|view| view.selected.clone()).unwrap_or_default()
}

fn corridors(ids: &Ids) -> usize {
    ids.iter().filter(|id| id.starts_with("c-")).count()
}

pub fn disabled(s: &State, id: &str) -> Option<&'static str> {
    if s.ui.view != View::Board || plan(s).is_none() {
        return Some("The board editor does this.");
    }
    (needs_selection(id) && selected(s).is_empty()).then_some(NOTHING_SELECTED)
}

fn offered(ids: &Ids, id: &str) -> bool {
    match id {
        MERGE => corridors(ids) >= 2,
        SPLIT => ids.len() == 1 && corridors(ids) == 1,
        _ => !needs_selection(id) || !ids.is_empty(),
    }
}

fn panel_open(s: &State) -> bool {
    dock::bottom_visible(s) && dock::bottom_tab(s) == BottomTab::Plan
}

fn keycaps(key: &str) -> Vec<String> {
    let platform = KeyPlatform::current();
    Keybind::new(key).chords_on(platform).first().map(|chord| chord.keycaps_on(platform)).unwrap_or_default()
}

fn caps(s: &State, id: &'static str, key: &str) -> Vec<String> {
    if id == TOGGLE_VIEW { s.keymap.caps(Action::Command(id)) } else { keycaps(key) }
}

pub fn bindings() -> Vec<Binding> {
    let binding = |(id, label, key): (&'static str, &str, &str)| {
        let keys = Keybind::new(if id == TOGGLE_VIEW { key } else { "" });
        let label = if id == DELETE { "Delete Plan Items" } else { label };
        Binding { action: Action::Command(id), id, name: label.to_owned(), group: "Routing plan", scope: Scope::Board, keys, seq: Vec::new() }
    };
    if compatible() { ACTIONS.into_iter().map(binding).collect() } else { Vec::new() }
}

pub fn in_the_view_menu(s: &State, mut bar: Vec<Row>) -> Vec<Row> {
    let menu = bar.iter_mut().find_map(|row| match row {
        Row::Submenu { title: "View", rows } => Some(rows),
        _ => None,
    });
    if s.ui.view == View::Board && compatible() && let Some(rows) = menu {
        let item = |label: &str, id: &'static str, on: bool| {
            let target = Target::Command(Action::Command(id));
            Row::Item { label: label.to_owned(), keys: s.keymap.caps(Action::Command(id)), pick: Pick::Run(target), disabled: disabled(s, id), checked: Some(on) }
        };
        rows.extend([Row::Separator, item("Show Routing Plan", TOGGLE_SHOWN, shown(s)), item("Routing Plan View", TOGGLE_VIEW, view(s).is_some()), item("Routing Plan Panel", PANEL, panel_open(s))]);
    }
    bar
}

pub fn menu(s: &mut State, at: [f32; 2]) {
    let ids = selected(s);
    let mut rows: Vec<Row> = Vec::new();
    for group in MENU {
        let known = |id: &&'static str| ACTIONS.iter().find(|(action, ..)| action == id);
        let items = group.iter().filter(|id| offered(&ids, id)).filter_map(known).map(|(id, label, key)| Row::Item {
            label: (*label).to_owned(),
            keys: caps(s, id, key),
            pick: Pick::Run(Target::Command(Action::Command(id))),
            disabled: None,
            checked: matches!(*id, TOGGLE_VIEW | PANEL).then(|| *id == TOGGLE_VIEW || panel_open(s)),
        });
        let items: Vec<Row> = items.collect();
        if !items.is_empty() && !rows.is_empty() {
            rows.push(Row::Separator);
        }
        rows.extend(items);
    }
    s.palette.menu = Some(Menu { at, rows, open: None, open_sub: None, clear: None, anchor: None });
}

pub fn key(s: &mut State, event: &KeyEvent) -> bool {
    if view(s).is_none() || event.mods.ctrl || event.mods.alt || event.mods.cmd {
        return false;
    }
    let id = match (&event.key, event.mods.shift) {
        (Key::Delete | Key::Backspace, false) => DELETE,
        (Key::Enter, false) => return mouse::end_drawing(s),
        (Key::Text(typed), shift) => match (typed.to_lowercase().as_str(), shift) {
            ("a", false) => ACCEPT,
            ("r", false) => REJECT,
            ("l", false) => TOGGLE_LOCK,
            ("[", false) => EARLIER,
            ("]", false) => LATER,
            ("w", false) => WIDER,
            ("w", true) => NARROWER,
            ("n", false) => NOTE,
            _ => return false,
        },
        _ => return false,
    };
    run(s, id);
    true
}

fn change(s: &mut State, label: &str, op: &str, change: impl FnOnce(&mut BoardPlan, &Ids)) {
    let ids = selected(s);
    edit(s, label, op, ids.iter().cloned().collect(), |plan| change(plan, &ids));
}

fn draw(s: &mut State, plane: bool) {
    enter(s);
    if let Some(view) = view_mut(s) {
        view.draft = Some(Draft { plane, points: Vec::new(), to: None });
    }
}

pub fn run(s: &mut State, id: &str) {
    if let Some(why) = disabled(s, id) {
        return s.say(Kind::Refusal { near: None }, why, "");
    }
    if id != TOGGLE_VIEW && view(s).is_some_and(|view| view.busy()) {
        return;
    }
    let layer = look::layer_name(s);
    match id {
        TOGGLE_VIEW => toggle(s),
        PANEL if panel_open(s) => dock::set_open(s, Side::Bottom, false, Via::Pointer),
        PANEL => dock::open_tab(s, BottomTab::Plan, Via::Pointer),
        TOGGLE_SHOWN => s.ui.pcbnew.pcb_display_show_routing_plan ^= true,
        EDIT => enter(s),
        ACCEPT => change(s, "Accept Plan Items", "approve", |plan, ids| plan.accept(ids)),
        REJECT => change(s, "Reject Plan Items", "reject", |plan, ids| plan.reject(ids)),
        TOGGLE_LOCK => change(s, "Lock / Unlock Plan Items", "lock", |plan, ids| plan.toggle_lock(ids)),
        EARLIER => change(s, "Route Earlier", "order", |plan, ids| plan.reorder(ids, false)),
        LATER => change(s, "Route Later", "order", |plan, ids| plan.reorder(ids, true)),
        WIDER => change(s, "Widen Corridor", "width", |plan, ids| plan.scale_width(ids, true)),
        NARROWER => change(s, "Narrow Corridor", "width", |plan, ids| plan.scale_width(ids, false)),
        MERGE => change(s, "Merge Plan Groups", "merge", |plan, ids| plan.merge_groups(ids)),
        DELETE => {
            change(s, "Delete Plan Items", "delete", |plan, ids| plan.delete_items(ids));
            if let Some(view) = view_mut(s) {
                view.selected.clear();
            }
        }
        MOVE_TO_LAYER => questions::layer(s),
        SPLIT => questions::split(s),
        NOTE => questions::note(s),
        DRAW_CORRIDOR => draw(s, false),
        DRAW_PLANE => draw(s, true),
        APPROVE_LAYER => edit(s, &format!("Approve {layer} Plan"), "approve_layer", vec![layer.clone()], |plan| plan.set_layer_status(&layer, Status::Approved)),
        REJECT_LAYER => edit(s, &format!("Reject {layer} Plan"), "reject_layer", vec![layer.clone()], |plan| plan.reject_layer(&layer)),
        REPLAN => edit(s, "Back to Planning", "replan", Vec::new(), BoardPlan::back_to_planning),
        _ => {}
    }
}
