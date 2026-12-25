// Port of KiCad 10.0.8 common/hotkey_store.cpp and include/hotkey_store.h.

use std::collections::BTreeMap;

use super::hotkeys_basic::{
    MD_CTRL, MD_SHIFT, PSEUDO_WXK_CLICK, PSEUDO_WXK_DBLCLICK, PSEUDO_WXK_WHEEL, WXK_ESCAPE, WXK_NUMPAD_ENTER,
    WXK_RETURN, WXK_SPACE,
};
use super::tool_action::{Action, ActionScope, BoundAction};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hotkey {
    pub actions: Vec<usize>,
    pub edit_keycode: i32,
    pub edit_keycode_alt: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HotkeySection {
    pub section_name: String,
    pub hot_keys: Vec<Hotkey>,
}

const fn pseudo_action(label: &'static str) -> Action {
    Action { friendly_name: label, scope: ActionScope::Global, ..Action::EMPTY }
}

static GESTURES: [(Action, i32, i32); 11] = [
    (pseudo_action("Accept Autocomplete"), WXK_RETURN, WXK_NUMPAD_ENTER),
    (pseudo_action("Cancel Autocomplete"), WXK_ESCAPE, 0),
    (pseudo_action("Toggle Checkbox"), WXK_SPACE, 0),
    (pseudo_action("Pan Left/Right"), MD_CTRL + PSEUDO_WXK_WHEEL, 0),
    (pseudo_action("Pan Up/Down"), MD_SHIFT + PSEUDO_WXK_WHEEL, 0),
    (pseudo_action("Finish Drawing"), PSEUDO_WXK_DBLCLICK, 0),
    (pseudo_action("Add to Selection"), MD_SHIFT + PSEUDO_WXK_CLICK, 0),
    (pseudo_action("Highlight Net"), MD_CTRL + PSEUDO_WXK_CLICK, 0),
    (pseudo_action("Remove from Selection"), MD_CTRL + MD_SHIFT + PSEUDO_WXK_CLICK, 0),
    (pseudo_action("Ignore Grid Snaps"), MD_CTRL, 0),
    (pseudo_action("Ignore Other Snaps"), MD_SHIFT, 0),
];

#[cfg(not(windows))]
static PLATFORM_COMMANDS: [(Action, i32, i32); 2] =
    [(pseudo_action("Close"), MD_CTRL + 'W' as i32, 0), (pseudo_action("Quit"), MD_CTRL + 'Q' as i32, 0)];

#[cfg(windows)]
static PLATFORM_COMMANDS: [(Action, i32, i32); 1] = [(pseudo_action("Quit"), MD_CTRL + 'Q' as i32, 0)];

pub fn get_app_name(action: &Action) -> &str {
    action.get_app_name()
}

pub fn get_section_name(action: &Action) -> String {
    let app_name = get_app_name(action);

    match app_name {
        "common" => "Common",
        "kicad" => "Project Manager",
        "eeschema" => "Schematic Editor",
        "pcbnew" => "PCB Editor",
        "plEditor" => "Drawing Sheet Editor",
        "3DViewer" => "3D Viewer",
        "gerbview" => "Gerber Viewer",
        other => other,
    }
    .to_string()
}

#[derive(Debug, Clone)]
pub struct HotkeyStore<'a> {
    pub actions: Vec<BoundAction<'a>>,
    sections: Vec<HotkeySection>,
}

impl<'a> HotkeyStore<'a> {
    pub fn init(actions: Vec<BoundAction<'a>>, include_read_only_cmds: bool) -> Self {
        let mut store = HotkeyStore { actions, sections: Vec::new() };
        let mut master_map: BTreeMap<&'a str, Hotkey> = BTreeMap::new();

        for (index, bound) in store.actions.iter().enumerate() {
            let action = bound.action;

            if action.get_friendly_name().is_empty() {
                continue;
            }

            if action.name == "pcbnew.Control.zoneDisplayOutlines" || action.name == "pcbnew.Control.zoneDisplayTesselation"
            {
                continue;
            }

            let hotkey = master_map.entry(action.name).or_insert(Hotkey {
                actions: Vec::new(),
                edit_keycode: 0,
                edit_keycode_alt: 0,
            });
            hotkey.actions.push(index);

            if hotkey.edit_keycode == 0 {
                hotkey.edit_keycode = bound.hot_key;
                hotkey.edit_keycode_alt = bound.hot_key_alt;
            }
        }

        let mut current_app = "";
        let mut first_section = true;

        for (_, hotkey) in master_map {
            let entry_action = store.actions[hotkey.actions[0]].action;
            let entry_app = get_app_name(entry_action);

            if first_section || entry_app != current_app {
                first_section = false;
                current_app = entry_app;
                let mut section =
                    HotkeySection { section_name: get_section_name(entry_action), hot_keys: Vec::new() };

                if include_read_only_cmds && current_app == "common" {
                    for command in &PLATFORM_COMMANDS {
                        section.hot_keys.push(store.add_pseudo_action(command));
                    }
                }

                store.sections.push(section);
            }

            store.sections.last_mut().unwrap().hot_keys.push(hotkey);
        }

        if include_read_only_cmds {
            let mut section = HotkeySection { section_name: "Gestures".to_string(), hot_keys: Vec::new() };

            for gesture in &GESTURES {
                section.hot_keys.push(store.add_pseudo_action(gesture));
            }

            store.sections.push(section);
        }

        store
    }

    fn add_pseudo_action(&mut self, entry: &'static (Action, i32, i32)) -> Hotkey {
        self.actions.push(BoundAction { action: &entry.0, hot_key: entry.1, hot_key_alt: entry.2 });
        Hotkey { actions: vec![self.actions.len() - 1], edit_keycode: entry.1, edit_keycode_alt: entry.2 }
    }

    pub fn get_sections(&self) -> &[HotkeySection] {
        &self.sections
    }

    pub fn get_sections_mut(&mut self) -> &mut [HotkeySection] {
        &mut self.sections
    }

    pub fn save_all_hotkeys(&mut self) {
        for section in &self.sections {
            for hotkey in &section.hot_keys {
                for &index in &hotkey.actions {
                    self.actions[index].set_hot_key(hotkey.edit_keycode, hotkey.edit_keycode_alt);
                }
            }
        }
    }

    pub fn reset_all_hotkeys_to_default(&mut self) {
        for section in &mut self.sections {
            for hotkey in &mut section.hot_keys {
                let action = self.actions[hotkey.actions[0]].action;
                hotkey.edit_keycode = action.get_default_hot_key();
                hotkey.edit_keycode_alt = action.get_default_hot_key_alt();
            }
        }
    }

    pub fn reset_all_hotkeys_to_original(&mut self) {
        for section in &mut self.sections {
            for hotkey in &mut section.hot_keys {
                let bound = &self.actions[hotkey.actions[0]];
                hotkey.edit_keycode = bound.hot_key;
                hotkey.edit_keycode_alt = bound.hot_key_alt;
            }
        }
    }

    pub fn check_key_conflicts(&self, action: usize, key: i32) -> Option<&Hotkey> {
        let action = self.actions[action].action;
        let section_name = get_section_name(action);
        let common_name = get_section_name(&Action { name: "common.Control.Fake", scope: ActionScope::Global, ..Action::EMPTY });

        for section in &self.sections {
            if !(section.section_name == section_name || section.section_name == common_name) {
                continue;
            }

            for hotkey in &section.hot_keys {
                let other = self.actions[hotkey.actions[0]].action;

                if std::ptr::eq(other, action) {
                    continue;
                }

                if hotkey.edit_keycode == key || hotkey.edit_keycode_alt == key {
                    if other.scope == ActionScope::Context
                        && action.scope == ActionScope::Context
                        && other.get_tool_name() != action.get_tool_name()
                    {
                        continue;
                    }

                    return Some(hotkey);
                }
            }
        }

        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    

    const fn test_action(name: &'static str, friendly_name: &'static str, hotkey: i32) -> Action {
        Action { name, friendly_name, scope: ActionScope::Global, default_hotkey: hotkey, ..Action::EMPTY }
    }

    static TEST1: Action = test_action("common.test1", "Test1", 'A' as i32);
    static TEST2: Action = test_action("common.test2", "Test2", 'B' as i32);

    #[test]
    fn persistence_and_defaults() {
        let mut store = HotkeyStore::init(vec![BoundAction::new(&TEST1), BoundAction::new(&TEST2)], false);

        assert!(!store.get_sections().is_empty());
        store.get_sections_mut()[0].hot_keys[0].edit_keycode = 'C' as i32;
        store.save_all_hotkeys();
        assert_eq!(store.actions[0].hot_key, 'C' as i32);

        store.reset_all_hotkeys_to_default();
        assert_eq!(store.get_sections()[0].hot_keys[0].edit_keycode, TEST1.default_hotkey);
    }

    #[test]
    fn hotkey_conflicts_cases() {
        let cases: [(&str, fn()); 2] = [("duplicate_registration", || {
                    let store = HotkeyStore::init(vec![BoundAction::new(&TEST1), BoundAction::new(&TEST2)], false);

                    assert!(store.check_key_conflicts(0, store.actions[1].hot_key).is_some());
                    assert!(store.check_key_conflicts(0, 'Z' as i32).is_none());
                                        }),
            ("context_actions_conflict_only_within_the_same_tool", || {
                    static A: Action = Action {
                        name: "pcbnew.ToolA.one",
                        friendly_name: "One",
                        scope: ActionScope::Context,
                        default_hotkey: 'K' as i32,
                        ..Action::EMPTY
                    };
                    static B: Action = Action {
                        name: "pcbnew.ToolB.two",
                        friendly_name: "Two",
                        scope: ActionScope::Context,
                        default_hotkey: 'K' as i32,
                        ..Action::EMPTY
                    };
                    static C: Action = Action {
                        name: "pcbnew.ToolA.three",
                        friendly_name: "Three",
                        scope: ActionScope::Context,
                        default_hotkey: 'K' as i32,
                        ..Action::EMPTY
                    };
                    let store = HotkeyStore::init(vec![BoundAction::new(&A), BoundAction::new(&B), BoundAction::new(&C)], false);
                    let index_of = |name: &str| store.actions.iter().position(|a| a.action.name == name).unwrap();

                    assert!(store.check_key_conflicts(index_of("pcbnew.ToolA.one"), 'K' as i32).is_some());
                    assert!(store.check_key_conflicts(index_of("pcbnew.ToolB.two"), 'K' as i32).is_none());
                                        }),
        ];
        crate::test_ref::run_cases(&cases);
    }

    #[test]
    fn reset_to_original_restores_the_saved_keys() {
        let mut store = HotkeyStore::init(vec![BoundAction::new(&TEST1)], false);
        store.get_sections_mut()[0].hot_keys[0].edit_keycode = 'Q' as i32;
        store.reset_all_hotkeys_to_original();
        assert_eq!(store.get_sections()[0].hot_keys[0].edit_keycode, 'A' as i32);
    }

}
