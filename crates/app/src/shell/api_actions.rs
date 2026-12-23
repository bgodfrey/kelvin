// Port of KiCad 10.0.8 common/tool/tool_manager.cpp (TOOL_MANAGER::doRunAction by name) and pcbnew/api/api_handler_pcb.cpp (handleRunAction).

use std::collections::HashSet;

use kelvin_engine::action::{ActionSource, find_action};
use kelvin_engine::core::Call;
use serde_json::json;

use super::plan;
use super::keymap::{Action, pcb_action_named};
use super::palette::Target;
use super::palette::menu::{Pick, pick, target_of};
use super::tools;
use super::tools::select::Modifiers;
use super::{State, View};

pub(super) const NO_EFFECT: &[(&str, &str)] = &[
    ("common.Control.openWithTextEditor", "only the tools of the footprint editor and the symbol editor handle it"),
    ("common.Control.openDirectory", "only the tools of the footprint editor and the symbol editor handle it"),
    ("common.InteractiveSelection.selectItem", "the handler reads an item that RunAction does not pass"),
    ("common.InteractiveSelection.selectItems", "the handler reads a list of items that RunAction does not pass"),
    ("common.InteractiveSelection.unselectItem", "the handler reads an item that RunAction does not pass"),
    ("common.InteractiveSelection.unselectItems", "the handler reads a list of items that RunAction does not pass"),
    ("common.InteractiveSelection.reselectItem", "the handler reads an item that RunAction does not pass"),
    ("common.InteractiveSelection.selectionMenu", "the handler reads a collector of items that RunAction does not pass"),
    ("common.Groups.selectNewGroupMember", "the picked item goes to the open Group Properties dialog, and the action runs without one"),
    ("common.Interactive.updateMenu", "the handler reads the menu to update, and RunAction passes none"),
    ("common.Control.activatePointEditor", "the handles of the selection are drawn from the selection at each redraw"),
    ("common.Control.updateFind", "only the schematic editor handles it"),
    ("common.Control.refreshPreview", "a running tool reads it to redraw its preview, and Kelvin redraws at each pointer move"),
    ("common.Control.updateUnits", "a running tool reads it to redraw its prompts, and Kelvin takes the units at each redraw"),
    ("common.Control.updatePreferences", "a running tool reads it to reload settings, and Kelvin reads them at each use"),
    ("common.InteractivePicker.pickerTool", "the picker needs the handlers of the tool that calls it"),
    ("common.InteractivePicker.pickerSubTool", "the picker needs the handlers of the tool that calls it"),
    ("common.Embed.extractFile", "no tool binds a handler to the action"),
    ("pcbnew.EditorControl.rescueAutosave", "no tool binds a handler to the action"),
    ("pcbnew.EditorControl.trackViaSizeChanged", "the router takes the sizes while it routes, and Kelvin reads them at each segment"),
    ("pcbnew.EditorControl.angleSnapModeChanged", "the tools read the angle mode of the settings at each use"),
    ("pcbnew.EditorControl.highlightItem", "the handler reads the item to highlight, and RunAction passes none"),
    ("pcbnew.Control.updateLocalRatsnest", "the handler reads the move offset, and RunAction passes none"),
    ("pcbnew.Control.rehatchShapes", "it rebuilds the hatch of the view cache, and Kelvin draws the hatch from the items"),
    ("pcbnew.Control.layerChanged", "a running tool reads it to follow the active layer, and Kelvin tools read the layer at each use"),
    ("pcbnew.Picker.selectItemInteractively", "the handler needs the receiver of the picked item, and RunAction passes none"),
    ("pcbnew.Picker.selectPointInteractively", "the handler needs the receiver of the picked point, and RunAction passes none"),
    ("pcbnew.InteractiveSelection.SyncSelection", "the handler reads the items of the schematic editor, and RunAction passes none"),
    ("pcbnew.InteractiveSelection.SyncSelectionWithNets", "the handler reads the items of the schematic editor, and RunAction passes none"),
    ("pcbnew.InteractiveSelection.SelectOnSheet", "the handler reads the sheet path, and RunAction passes none"),
    ("pcbnew.Generator.genCacnelEdit", "the handler needs a commit and a generator, and RunAction passes none"),
    ("pcbnew.Control.DdAppendBoard", "the handler reads the dropped file name, and RunAction passes none"),
    ("pcbnew.Control.ddImportFootprint", "the handler reads the dropped file name, and RunAction passes none"),
    ("pcbnew.FpWizard.showWizards", "only the tools of the footprint wizard handle it"),
    ("pcbnew.FpWizard.resetWizardPrms", "only the tools of the footprint wizard handle it"),
    ("pcbnew.FpWizard.selectPreviousWizardPage", "only the tools of the footprint wizard handle it"),
    ("pcbnew.FpWizard.selectNextWizardPage", "only the tools of the footprint wizard handle it"),
];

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
        s.engine_call(Call { command: "board_text.increment".into(), args: json!({ "ids": ids, "delta": delta, "part": part }) });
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
    #[cfg(test)]
    pub(super) fn can_run_pcb_action(&self, name: &str) -> bool {
        handler_of(self, name).is_some()
    }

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

#[cfg(test)]
mod tests {
    use kelvin_engine::action::ACTIONS;

    use super::*;

    fn names() -> Vec<&'static str> {
        ACTIONS.iter().map(|action| action.name).filter(|name| is_pcbnew_action(name)).collect()
    }

    #[test]
    fn every_kicad_action_of_the_board_editor_runs_or_is_on_a_written_list() {
        let mut s = State::blank();
        s.set_view(View::Board);
        let mut wrong = Vec::new();
        let names = names();
        assert!(names.len() > 550, "the board editor of KiCad has {} actions", names.len());
        for name in &names {
            let runs = s.can_run_pcb_action(name);
            let no_effect = NO_EFFECT.iter().any(|(listed, _)| listed == name);
            let not_ported = NOT_PORTED.iter().any(|(listed, _)| listed == name);
            match (runs, no_effect, not_ported) {
                (true, false, false) | (false, true, false) | (false, false, true) => {}
                (false, false, false) => wrong.push(format!("{name}: no handler and not on a list")),
                _ => wrong.push(format!("{name}: on a list and also run, or on both lists")),
            }
            assert_eq!(knows_action(name), !not_ported, "{name}");
        }
        for (listed, reason) in NO_EFFECT.iter().chain(NOT_PORTED) {
            assert!(names.contains(listed), "{listed} is not an action of the board editor");
            assert!(!reason.is_empty() && reason.len() < 140, "{listed} needs a short reason");
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
        assert!(!knows_action("pcbnew.NoSuchAction"));
    }

}
