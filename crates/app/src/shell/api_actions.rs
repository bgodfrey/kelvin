// Port of KiCad 10.0.8 common/tool/tool_manager.cpp (TOOL_MANAGER::doRunAction by name) and pcbnew/api/api_handler_pcb.cpp (handleRunAction).

use std::collections::HashSet;

use kelvin_engine::action::{ActionSource, find_action};
use serde_json::json;

use super::plan;
use super::keymap::{Action, pcb_action_named};
use super::palette::Target;
use super::palette::menu::{Pick, pick, target_of};
use super::tools;
use super::tools::select::Modifiers;
use super::{State, View};

pub(super) const NOT_PORTED: &[(&str, &str)] = &[];

pub(super) fn is_pcbnew_action(name: &str) -> bool {
    find_action(name).is_some_and(|action| matches!(action.source, ActionSource::Common | ActionSource::Pcbnew))
}

pub(super) fn knows_action(name: &str) -> bool {
    plan::named(name).is_some() || is_pcbnew_action(name) && !NOT_PORTED.iter().any(|(listed, _)| *listed == name)
}

enum Handler {
    Row(Action),
    Id(&'static str),
    Target(Target),
    Call(fn(&mut State)),
}

fn select_under_cursor(s: &mut State) {
    if s.shown_selection().is_empty()
        && let Some(point) = s.ui.pointer
    {
        tools::select::select_point(s, point, Modifiers::default());
    }
}

fn increment_texts(s: &mut State, delta: i32, part: &str) {
    let ids: Vec<String> = s.shown_selection().iter().map(ToString::to_string).collect();
    if !ids.is_empty() {
        s.run_command("board_text.increment", json!({ "ids": ids, "delta": delta, "part": part }));
    }
}

fn special_handler(name: &str) -> Option<Handler> {
    Some(match name {
        "common.InteractiveSelection" => Handler::Row(Action::SelectionTool),
        "common.InteractiveSelection.clear" => Handler::Call(|s| s.set_selection(HashSet::new())),
        "common.InteractiveSelection.cursor" => Handler::Call(select_under_cursor),
        "common.Interactive.cancel" => Handler::Call(tools::cancel),
        "common.InteractiveSelection.SelectColumns" | "common.InteractiveSelection.Rows" | "common.InteractiveSelection.SelectTable" => Handler::Id(find_action(name)?.name),
        "common.Control.zoomPreset" => Handler::Call(|s| s.zoom_to_preset(0)),
        "common.Control.gridPreset" => Handler::Call(|s| s.grid_preset(0)),
        "common.Control.centerContents" => Handler::Call(State::center_contents),
        "pcbnew.Control.hideDynamicRatsnest" => Handler::Call(State::local_ratsnest_end),
        "pcbnew.InteractiveRouter.InlineDrag" => Handler::Row(Action::DragTrack45),
        "eeschema.Interactive.increment" | "eeschema.Interactive.incrementPrimary" => Handler::Call(|s| increment_texts(s, 1, "primary")),
        "eeschema.Interactive.decrementPrimary" => Handler::Call(|s| increment_texts(s, -1, "primary")),
        "eeschema.Interactive.incrementSecondary" => Handler::Call(|s| increment_texts(s, 1, "secondary")),
        "eeschema.Interactive.decrementSecondary" => Handler::Call(|s| increment_texts(s, -1, "secondary")),
        _ => return None,
    })
}

fn handler_of(s: &State, name: &str) -> Option<Handler> {
    plan::named(name).map(Handler::Id).or_else(|| pcb_action_named(name).map(Handler::Row)).or_else(|| special_handler(name)).or_else(|| target_of(s, name).map(Handler::Target))
}

impl State {
    pub(super) fn run_pcb_action(&mut self, name: &str) {
        self.set_view(View::Board);
        match handler_of(self, name) {
            Some(Handler::Row(action)) => self.run(action),
            Some(Handler::Id(id)) => self.run_kicad_action(id),
            Some(Handler::Target(target)) => pick(self, &Pick::Run(target), &mut rune::Tx::default()),
            Some(Handler::Call(run)) => run(self),
            None => {}
        }
    }
}
