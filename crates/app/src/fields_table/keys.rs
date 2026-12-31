use rune::{Key, KeyEvent, Tx};

use crate::shell::State;
use crate::shell::keymap::{Action, Area};

fn stays(action: Action) -> bool {
    matches!(
        action,
        Action::Palette
            | Action::Save
            | Action::ToggleBom
            | Action::SymbolFieldsTable
            | Action::GenerateBom
            | Action::OpenPreferences
            | Action::Hotkeys
            | Action::QuitEditor
            | Action::NewTab
            | Action::NextTab
            | Action::PreviousTab
            | Action::AgentWorkspace
            | Action::ToggleLeftDock
            | Action::ProjectFiles
    )
}

fn leaves_by_key(action: Action) -> bool {
    matches!(
        action,
        Action::ViewSchematic | Action::ViewBoard | Action::View3d | Action::ViewGerber | Action::FootprintEditor | Action::SymbolEditor | Action::ProjectManager | Action::CloseProject | Action::RunDrc | Action::RunErc | Action::ToggleChecks
    )
}

fn of_the_canvas(action: Action) -> bool {
    matches!(action, Action::Delete | Action::Cut | Action::Copy | Action::Paste | Action::Rotate)
}

pub fn takes(s: &mut State, action: Action) -> bool {
    match action {
        Action::Undo | Action::Redo => {
            s.fields_table_history(action == Action::Redo);
            true
        }
        Action::Find => {
            s.fields_table_focus_find();
            true
        }
        Action::SymbolFieldsTable => {
            s.fields_table_tab(super::Tab::Edit);
            true
        }
        Action::Save => !s.fields_table_ready_to_save(),
        _ if stays(action) => false,
        _ if of_the_canvas(action) => true,
        _ => !s.leave_fields_table(),
    }
}

pub fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if ev.key == Key::Tab && !ev.mods.ctrl && !ev.mods.alt && !ev.mods.cmd {
        return false;
    }
    let wanted = |action: &Action| stays(*action) || leaves_by_key(*action) || matches!(action, Action::Undo | Action::Redo | Action::Find);
    let areas = [s.area(), Area::Schematic, Area::Board];
    let Some(action) = areas.into_iter().flat_map(|area| s.keymap.actions(ev, tx, area)).find(wanted) else { return false };
    tx.instant();
    s.run_deferred(action);
    true
}
