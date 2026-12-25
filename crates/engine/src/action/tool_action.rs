// Port of KiCad 10.0.8 include/tool/tool_action.h and common/tool/tool_action.cpp.


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionScope {
    Context = 1,
    Active,
    Global,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionFlags {
    None,
    Activate,
    Notify,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolbarState {
    Hidden,
    Toggle,
    Cancel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionSource {
    Common,
    Pcbnew,
    Eeschema,
    GerbView,
    PlEditor,
    KicadManager,
    Viewer3d,
    Cvpcb,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Action {
    pub name: &'static str,
    pub source: ActionSource,
    pub scope: ActionScope,
    pub default_hotkey: i32,
    pub default_hotkey_mac: Option<i32>,
    pub default_hotkey_alt: i32,
    pub legacy_hotkey_name: &'static str,
    pub friendly_name: &'static str,
    pub friendly_name_mac: Option<&'static str>,
    pub tooltip: &'static str,
    pub tooltip_mac: Option<&'static str>,
    pub menu_text: Option<&'static str>,
    pub description: Option<&'static str>,
    pub icon: Option<&'static str>,
    pub flags: ActionFlags,
    pub toolbar_state: &'static [ToolbarState],
    pub ui_id: Option<&'static str>,
    pub group: Option<&'static str>,
    pub parameter_type: Option<&'static str>,
    pub parameter: Option<&'static str>,
}

impl Action {
    pub const EMPTY: Action = Action {
        name: "",
        source: ActionSource::Common,
        scope: ActionScope::Context,
        default_hotkey: 0,
        default_hotkey_mac: None,
        default_hotkey_alt: 0,
        legacy_hotkey_name: "",
        friendly_name: "",
        friendly_name_mac: None,
        tooltip: "",
        tooltip_mac: None,
        menu_text: None,
        description: None,
        icon: None,
        flags: ActionFlags::None,
        toolbar_state: &[],
        ui_id: None,
        group: None,
        parameter_type: None,
        parameter: None,
    };

    pub fn get_default_hot_key(&self) -> i32 {
        if cfg!(target_os = "macos") {
            self.default_hotkey_mac.unwrap_or(self.default_hotkey)
        } else {
            self.default_hotkey
        }
    }

    pub fn get_default_hot_key_alt(&self) -> i32 {
        self.default_hotkey_alt
    }

    pub fn get_friendly_name(&self) -> &'static str {
        if cfg!(target_os = "macos") {
            self.friendly_name_mac.unwrap_or(self.friendly_name)
        } else {
            self.friendly_name
        }
    }

    pub fn get_menu_label(&self) -> &'static str {
        self.menu_text.unwrap_or_else(|| self.get_friendly_name())
    }

    fn tooltip_text(&self) -> &'static str {
        if cfg!(target_os = "macos") {
            self.tooltip_mac.unwrap_or(self.tooltip)
        } else {
            self.tooltip
        }
    }

    pub fn get_description(&self) -> &'static str {
        self.description.unwrap_or_else(|| self.tooltip_text())
    }

    pub fn get_tool_name(&self) -> &'static str {
        let dot_count = self.name.matches('.').count();

        match dot_count {
            1 => self.name,
            2 => &self.name[..self.name.rfind('.').unwrap()],
            _ => panic!("action name {:?} has {dot_count} dots", self.name),
        }
    }

    pub fn get_app_name(&self) -> &'static str {
        self.name.split('.').next().unwrap_or("")
    }
}

#[derive(Debug, Clone, Copy)]
pub struct BoundAction<'a> {
    pub action: &'a Action,
    pub hot_key: i32,
    pub hot_key_alt: i32,
}

impl<'a> BoundAction<'a> {
    pub fn new(action: &'a Action) -> Self {
        BoundAction { action, hot_key: action.get_default_hot_key(), hot_key_alt: 0 }
    }

    pub fn set_hot_key(&mut self, keycode: i32, keycode_alt: i32) {
        self.hot_key = keycode;
        self.hot_key_alt = keycode_alt;
    }

    pub fn is_hot_key_user_bound(&self, matched_hot_key: i32) -> bool {
        (self.hot_key == matched_hot_key && self.hot_key != self.action.get_default_hot_key())
            || (self.hot_key_alt == matched_hot_key && self.hot_key_alt != self.action.default_hotkey_alt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn test_action(name: &'static str, hotkey: i32) -> Action {
        Action { name, friendly_name: "Test", scope: ActionScope::Global, default_hotkey: hotkey, ..Action::EMPTY }
    }

    static TEST: Action = test_action("common.test", 'A' as i32);

    #[test]
    fn user_bound_hotkey_cases() {
        let cases: [(&str, fn()); 5] = [("user_bound_detection_default_untouched", || {
                    assert!(!BoundAction::new(&TEST).is_hot_key_user_bound('A' as i32));
                                        }),
            ("user_bound_detection_custom_value", || {
                    let mut action = BoundAction::new(&TEST);
                    action.set_hot_key('B' as i32, 0);
                    assert!(action.is_hot_key_user_bound('B' as i32));
                    assert!(!action.is_hot_key_user_bound('A' as i32));
                                        }),
            ("user_bound_detection_identity_rebind_is_indistinguishable", || {
                    let mut action = BoundAction::new(&TEST);
                    action.set_hot_key('A' as i32, 0);
                    assert!(!action.is_hot_key_user_bound('A' as i32));
                                        }),
            ("user_bound_detection_alt_slot_independent", || {
                    let mut action = BoundAction::new(&TEST);
                    action.set_hot_key('A' as i32, 'B' as i32);
                    assert!(!action.is_hot_key_user_bound('A' as i32));
                    assert!(action.is_hot_key_user_bound('B' as i32));
                                        }),
            ("user_bound_detection_shared_default_collision_preserved", || {
                    static COMMON: Action = test_action("common.showDatasheet", 'D' as i32);
                    static FRAME: Action = test_action("pcbnew.dragMove45", 'D' as i32);
                    assert!(!BoundAction::new(&COMMON).is_hot_key_user_bound('D' as i32));
                    assert!(!BoundAction::new(&FRAME).is_hot_key_user_bound('D' as i32));
                                        }),
        ];
        crate::test_ref::run_cases(&cases);
    }

}
