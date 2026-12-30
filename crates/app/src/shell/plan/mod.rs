// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) pcbnew/backplane/plan_tool.cpp (EnterPlanView,
// TogglePlanView, SelectItems, fitBesideOverview, zoomTo, edit): the plan view, a tool of the board editor that shows and edits the
// routing plan.

mod actions;
mod draw;
mod header;
mod items;
mod look;
mod mouse;
mod paint;
pub mod panel;
mod questions;

use std::sync::Arc;

use kelvin_engine::core::typed_items::{SET_PLAN, Typed};
use kelvin_engine::core::{Author, Call, Transaction};
use kelvin_engine::geom::V2;
use kelvin_engine::pcb::plan::{BoardPlan, Hit, Ids};
use serde_json::json;

pub use actions::{APPROVE_LAYER, REJECT_LAYER, REPLAN, bindings, disabled, in_the_view_menu, is_action, key, named, run};
pub use draw::overlay;
pub use look::layer_name;
pub use mouse::{cancel, moved, primary, secondary, status};

use super::feedback::Kind;
use super::tools::{self, Active};
use super::{BOARD, State, View};

const LEAST_CANVAS: [f64; 2] = [400.0, 300.0];
const TAKEN: [f64; 2] = [150.0, 116.0];
const SHIFT: [f64; 2] = [60.0, 46.0];
pub const NOTHING_SELECTED: &str = "Select a corridor or plane first: click it (a click on another layer's corridor switches to that layer).";

struct Grab {
    hit: Hit,
    from: V2,
    by: V2,
    preview: BoardPlan,
}

pub struct Draft {
    pub plane: bool,
    pub points: Vec<V2>,
    pub to: Option<V2>,
}

#[derive(Default)]
pub struct PlanView {
    pub selected: Ids,
    pub hovered: Option<String>,
    pub draft: Option<Draft>,
    grab: Option<Grab>,
}

impl PlanView {
    fn preview(&self) -> Option<&BoardPlan> {
        self.grab.as_ref().map(|grab| &grab.preview)
    }

    pub fn busy(&self) -> bool {
        self.grab.is_some() || self.draft.is_some()
    }
}

pub fn view(s: &State) -> Option<&PlanView> {
    match &s.tools.active {
        Some(Active::Plan(view)) => Some(view),
        _ => None,
    }
}

fn view_mut(s: &mut State) -> Option<&mut PlanView> {
    match &mut s.tools.active {
        Some(Active::Plan(view)) => Some(view),
        _ => None,
    }
}

pub fn shown(s: &State) -> bool {
    kelvin_engine::backplane::compatible() && s.ui.pcbnew.pcb_display_show_routing_plan
}

pub fn plan(s: &State) -> Option<Arc<BoardPlan>> {
    s.engine.as_ref()?.design().board.as_ref().map(|(_, board)| Arc::clone(&board.plan))
}

pub fn enter(s: &mut State) {
    if s.ui.view != View::Board || view(s).is_some() || plan(s).is_none() {
        return;
    }
    tools::take_over(s);
    s.set_selection(Default::default());
    s.tools.active = Some(Active::Plan(Box::default()));
    s.ui.pcbnew.pcb_display_show_routing_plan = true;
    fit_beside_the_overview(s);
}

pub fn toggle(s: &mut State) {
    if view(s).is_some() { tools::end_active(s) } else { enter(s) }
}

fn fit_beside_the_overview(s: &mut State) {
    let Some(edges) = look::look(s).map(|look| look.edges) else { return };
    let centre = tools::board::mirror(s, edges.centre());
    let canvas = &mut s.canvases[BOARD];
    let [across, down] = canvas.viewport();
    let turn = canvas.turn();
    let [width, height] = turn.span([edges.width() as f64, edges.height() as f64]);
    if width <= 0.0 || height <= 0.0 || across < LEAST_CANVAS[0] || down < LEAST_CANVAS[1] {
        return;
    }
    let scale = ((across - TAKEN[0]) / width).min((down - TAKEN[1]) / height);
    let [right, down] = turn.undo([SHIFT[0] / scale, -SHIFT[1] / scale]);
    canvas.jump_to(([f64::from(centre.x) + right, f64::from(centre.y) + down], scale));
}

fn go_to_layer(s: &mut State, name: &str) -> bool {
    let row = draw::copper_named(s, name).and_then(|layer| s.doc.layers.iter().find(|row| i32::from(row.id.0) == layer.0));
    let Some(id) = row.map(|row| row.id) else { return false };
    s.doc.active_layer = id;
    s.layer_changed();
    true
}

pub fn select(s: &mut State, ids: &[String], zoom: bool) -> Vec<String> {
    let Some(plan) = plan(s) else { return Vec::new() };
    let mut known: Vec<String> = Vec::new();
    for id in ids.iter().filter(|id| plan.has_item(id)) {
        if !known.contains(id) {
            known.push(id.clone());
        }
    }
    if known.is_empty() {
        return known;
    }
    enter(s);
    let Some(view) = view_mut(s) else { return Vec::new() };
    view.selected = known.iter().cloned().collect();
    if let Some(layer) = known.iter().find_map(|id| plan.item_layer(id)) {
        go_to_layer(s, layer);
    }
    if zoom && let Some((lo, hi)) = plan.window_on(&known) {
        let (a, b) = (tools::board::mirror(s, lo), tools::board::mirror(s, hi));
        s.frame_for_the_host(View::Board, V2::new(a.x.min(b.x), a.y), V2::new(a.x.max(b.x), b.y));
    }
    known
}

pub fn edit(s: &mut State, label: &str, op: &str, items: Vec<String>, change: impl FnOnce(&mut BoardPlan)) {
    s.finish_edit();
    if let Some(why) = s.board_lock() {
        return s.say(Kind::Refusal { near: None }, label, why);
    }
    let (Some(plan), Some(engine)) = (plan(s), s.engine.as_mut()) else { return };
    let mut next = (*plan).clone();
    change(&mut next);
    let Some(next) = next.following(&plan, "", op, items) else { return };
    let calls = vec![Call { command: SET_PLAN.to_owned(), args: json!({}) }];
    let transaction = Transaction { label: label.to_owned(), author: Author::Human, calls };
    match engine.apply_typed(transaction, Typed { plan: Some(Arc::new(next)), ..Typed::default() }) {
        Ok(applied) => s.refresh_after(&applied.diff),
        Err(error) => s.say(Kind::Refusal { near: None }, label, error.to_string()),
    }
}
