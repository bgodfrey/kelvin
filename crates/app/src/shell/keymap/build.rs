use super::sets;
use super::*;

use std::collections::HashMap;

pub struct Keymap {
    pub preset: Preset,
    pub binds: Vec<Binding>,
    pub(super) user: Vec<BoundAction<'static>>,
    pub(super) by_chord: HashMap<String, Vec<KeyHit>>,
    pub pending: Option<rune::Chord>, pub previous: Option<Preset>,
}

impl Keymap {
    pub(in crate::shell) fn with_hotkeys(preset: Preset, user: Option<UserHotkeys>) -> Keymap {
        let (kicad, bound) = user.map(|user| (Some(user.keys), user.bound)).unwrap_or_default();
        let applied = kicad.clone().filter(|_| preset == Preset::KiCad);
        let binds: Vec<Binding> = ROWS
            .iter()
            .map(|&Row(action, id, label, group, scope, spec)| {
                let kicad_action = find_action(id);
                let name = kicad_action.map(lookup::shown_name).filter(|n| !n.is_empty()).unwrap_or(label).to_owned();
                let mut keys = Keybind::new(spec);
                if action == Action::Delete {
                    keys = keys.on(KeyPlatform::Mac, "backspace");
                }
                let custom = if matches!(action, Action::Nudge(..) | Action::EditValues) {
                    kicad.as_ref().and_then(|keys| keys.get(id).copied())
                } else {
                    applied.as_ref().filter(|_| kicad_action.is_some()).map(|keys| keys.get(id).copied().unwrap_or_default())
                };
                if let Some((primary, alternate)) = custom {
                    let chords: Vec<String> = [primary, alternate].into_iter().filter_map(kicad_chord).collect();
                    let spec = if chords.is_empty() { "none".to_owned() } else { chords.join(", ") };
                    keys = Keybind::new(&spec);
                }
                if matches!(action, Action::RepeatItem | Action::Command("pcbnew.PointEditor.addCorner")) {
                    keys = keys.on(KeyPlatform::Mac, "f1");
                }
                if action == Action::ShowContextMenu && custom.is_none() {
                    keys = if preset == Preset::Kelvin {
                        Keybind::new("menu, shift+f10").on(KeyPlatform::Mac, "shift+f10")
                    } else {
                        keys.on(KeyPlatform::Mac, "none")
                    };
                }
                let keys = platform::mac_keys(action, keys);
                Binding { action, id, name, group, scope, keys, seq: Vec::new() }
            })
            .chain(super::super::plan::bindings())
            .collect();
        let binds = sets::apply(preset, binds, kicad.as_ref());
        let by_chord = lookup::index(&binds, &bound);
        let user = if preset == Preset::KiCad { bound } else { Vec::new() };
        Keymap { preset, binds, user, by_chord, pending: None, previous: None }
    }
}
