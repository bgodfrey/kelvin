use std::{collections::HashMap, path::Path};

use kelvin_engine::action::hotkey_store::HotkeyStore;
use kelvin_engine::action::hotkeys_basic::*;
use kelvin_engine::action::action_manager::FrameType;
use kelvin_engine::action::{BoundAction, default_bindings};

use super::{Area, Scope};

pub fn command_scope(def: &kelvin_engine::core::CommandDef) -> Scope {
    let all = |app: &str| !def.kicad_actions.is_empty() && def.kicad_actions.iter().all(|id| id.starts_with(app));
    if all("pcbnew.") {
        Scope::Board
    } else if all("eeschema.") {
        Scope::Schematic
    } else {
        Scope::Everywhere
    }
}

pub struct UserHotkeys {
    pub(super) keys: HashMap<&'static str, (i32, i32)>,
    pub(super) bound: Vec<BoundAction<'static>>,
}

pub(super) fn editable_bindings() -> Vec<BoundAction<'static>> {
    use kelvin_engine::action::{Action, ActionScope};
    use std::sync::LazyLock;
    static EXTRAS: LazyLock<Vec<Action>> = LazyLock::new(|| {
        super::ROWS.iter().filter(|row| matches!(row.0, super::Action::Nudge(..) | super::Action::EditValues)).map(|row| {
            Action { name: row.1, friendly_name: row.2, scope: ActionScope::Global, ..Action::EMPTY }
        }).collect()
    });
    let mut bound = default_bindings();
    bound.extend(EXTRAS.iter().map(BoundAction::new));
    bound
}

pub(super) fn kicad_hotkeys(settings_dir: Option<&Path>) -> UserHotkeys {
    let mut bound = editable_bindings();
    if let Some(dir) = settings_dir {
        read_hot_key_config_into_actions(&dir.join("user.hotkeys"), &mut bound);
    }
    kicad_hotkeys_of(bound)
}

pub fn kicad_hotkeys_of(bound: Vec<BoundAction<'static>>) -> UserHotkeys {
    let mut store = HotkeyStore::init(bound, false);
    store.save_all_hotkeys();
    let mut keys = HashMap::new();
    for hotkey in store.get_sections().iter().flat_map(|section| &section.hot_keys) {
        if let Some(&index) = hotkey.actions.first() {
            keys.insert(store.actions[index].action.name, (hotkey.edit_keycode, hotkey.edit_keycode_alt));
        }
    }
    UserHotkeys { keys, bound: store.actions }
}

pub(super) fn frame_of(area: Area) -> Option<FrameType> {
    match area {
        Area::Board => Some(FrameType::PcbEditor),
        Area::Schematic => Some(FrameType::Sch),
        Area::Symbol => Some(FrameType::SchSymbolEditor),
        Area::Gerber => Some(FrameType::Gerber),
        Area::DrawingSheet => Some(FrameType::PlEditor),
        Area::Manager | Area::Viewer3d => None,
    }
}
