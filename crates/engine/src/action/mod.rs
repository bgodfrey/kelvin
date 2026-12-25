pub mod action_manager;
pub mod construction_manager;
pub mod grid_helper;
pub mod hotkey_store;
pub mod hotkeys_basic;
pub mod pcb_grid_helper;
pub mod snap_line_manager;
pub mod table;
pub mod tool_action;
pub mod tool_dispatcher;

use std::collections::HashMap;
use std::sync::LazyLock;

pub use table::ACTIONS;
pub use tool_action::{Action, ActionFlags, ActionScope, ActionSource, BoundAction, ToolbarState};

static BY_NAME: LazyLock<HashMap<&'static str, &'static Action>> =
    LazyLock::new(|| ACTIONS.iter().map(|action| (action.name, action)).collect());

pub fn find_action(name: &str) -> Option<&'static Action> {
    BY_NAME.get(name).copied()
}

pub fn default_bindings() -> Vec<BoundAction<'static>> {
    ACTIONS.iter().map(BoundAction::new).collect()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn names_are_unique_and_well_formed() {
        let mut seen = HashSet::new();
        for action in ACTIONS {
            assert!(seen.insert(action.name), "{} appears twice", action.name);
            action.get_tool_name();
        }
    }
}
