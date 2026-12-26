use super::sets;
use super::*;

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
                if let (Some(kicad), Some(_)) = (&applied, kicad_action) {
                    let (primary, alternate) = kicad.get(id).copied().unwrap_or_default();
                    let chords: Vec<String> = [primary, alternate].into_iter().filter_map(kicad_chord).collect();
                    let spec = if chords.is_empty() { "none".to_owned() } else { chords.join(", ") };
                    keys = Keybind::new(&spec);
                }
                if matches!(action, Action::RepeatItem | Action::Command("pcbnew.PointEditor.addCorner")) {
                    keys = keys.on(KeyPlatform::Mac, "f1");
                }
                if action == Action::ShowContextMenu {
                    keys = keys.on(KeyPlatform::Mac, "none");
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
