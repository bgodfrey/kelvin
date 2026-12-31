// Port of KiCad 10.0.8 common/widgets/widget_hotkey_list.cpp and common/dialogs/panel_hotkeys_editor.cpp.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use kelvin_engine::action::hotkey_store::{HotkeyStore, get_section_name};
use kelvin_engine::action::hotkeys_basic::*;
use kelvin_engine::action::BoundAction;
#[cfg(test)]
use kelvin_engine::action::default_bindings;
use kelvin_engine::project::user_settings_dir;
use rune::{Chord, Key, KeyEvent, KeyPlatform, TextEdit};

use super::{Keymap, Preset, kicad_chord, lookup::shown_name, sets};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Line {
    Section(usize),
    Hotkey(usize, usize),
    Simulator(usize),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflict {
    pub at: (usize, usize),
    pub alternate: bool,
    pub key: i32,
    pub message: String,
}

pub struct Editor {
    pub store: HotkeyStore<'static>,
    pub filter: TextEdit,
    pub shown: Vec<Line>,
    pub selected: Option<(usize, usize)>,
    pub capture: Option<((usize, usize), bool)>,
    pub conflict: Option<Conflict>,
    pub differs: bool,
    pub notice: Option<String>,
    pub translations: kelvin_engine::i18n::Translations,
    pub set: Option<SetKeys>,
}

pub struct SetKeys {
    pub preset: Preset,
    keys: HashMap<&'static str, [String; 2]>,
    starts: Vec<(Chord, String)>,
}

impl SetKeys {
    fn new(preset: Preset, translations: &kelvin_engine::i18n::Translations) -> SetKeys {
        let keymap = Keymap::with_hotkeys(preset, None);
        let platform = KeyPlatform::current();
        let mut keys: HashMap<&'static str, [String; 2]> = HashMap::new();
        let mut starts: Vec<(Chord, String)> = Vec::new();
        for binding in &keymap.binds {
            let mut labels = binding.keys.chords_on(platform).iter().map(|chord| chord.label_on(platform)).chain(binding.seq.iter().map(|&two| sets::label(two, platform)));
            let found = [labels.next().unwrap_or_default(), labels.next().unwrap_or_default()];
            let held = keys.entry(binding.id).or_default();
            if held[0].is_empty() {
                *held = found;
            }
            for &two in &binding.seq {
                let name = translations.gettext(&binding.name);
                starts.push((two[0], format!("{}, like {} ({name})", two[0].label_on(platform), sets::label(two, platform))));
            }
        }
        SetKeys { preset, keys, starts }
    }
}

const RESERVED: [&str; 2] = ["Ctrl+Tab", "Ctrl+Shift+Tab"];

pub fn bound_actions() -> Vec<BoundAction<'static>> {
    let mut bound = super::import::editable_bindings();
    if let Some(dir) = user_settings_dir() {
        read_hot_key_config_into_actions(&dir.join("user.hotkeys"), &mut bound);
    }
    bound
}

fn caps_of(code: i32, platform: KeyPlatform) -> String {
    match kicad_chord(code).and_then(|spec| spec.parse::<Chord>().ok()) {
        Some(chord) if platform == KeyPlatform::Mac => chord.label_on(platform),
        _ => key_name_from_key_code(code),
    }
}

fn filter_matches(filter: &str, label: &str, keycode: i32) -> bool {
    let filter = filter.to_uppercase();
    filter.is_empty()
        || label.to_uppercase().contains(&filter)
        || key_name_from_key_code(keycode).to_uppercase().contains(&filter)
        || caps_of(keycode, KeyPlatform::current()).to_uppercase().contains(&filter)
}

pub fn keycode_of(ev: &KeyEvent) -> Option<i32> {
    keycode_of_on(ev, KeyPlatform::current())
}

pub(super) fn keycode_of_on(ev: &KeyEvent, platform: KeyPlatform) -> Option<i32> {
    let mut key = match &ev.key {
        Key::Escape => return None,
        Key::Text(t) => {
            let mut chars = t.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) if c.is_ascii() => c.to_ascii_uppercase() as i32,
                _ => return None,
            }
        }
        Key::Command(c) if c.is_ascii() => c.to_ascii_uppercase() as i32,
        Key::Enter => WXK_RETURN,
        Key::Tab => WXK_TAB,
        Key::Backspace => WXK_BACK,
        Key::Delete => WXK_DELETE,
        Key::Insert => WXK_INSERT,
        Key::Home => WXK_HOME,
        Key::End => WXK_END,
        Key::Left => WXK_LEFT,
        Key::Right => WXK_RIGHT,
        Key::Up => WXK_UP,
        Key::Down => WXK_DOWN,
        Key::PageUp => WXK_PAGEUP,
        Key::PageDown => WXK_PAGEDOWN,
        Key::Function(n @ 1..=24) => WXK_F1 + i32::from(*n) - 1,
        _ => return None,
    };
    let letter = (i32::from(b'A')..=i32::from(b'Z')).contains(&key);
    if ev.mods.shift && (letter || key > 256 || key == WXK_TAB || key == WXK_SPACE) {
        key |= MD_SHIFT;
    }
    let symbol = matches!(&ev.key, Key::Text(t) if t.chars().all(|c| c.is_ascii_punctuation()));
    let (ctrl, alt) = (ev.mods.cmd || ev.mods.ctrl, ev.mods.alt);
    let alt_gr = symbol && platform == KeyPlatform::Windows && ctrl && alt;
    let option = symbol && platform == KeyPlatform::Mac && alt && !ctrl && !ev.mods.logo;
    if ctrl && !alt_gr {
        key |= MD_CTRL;
    }
    if alt && !alt_gr && !option {
        key |= MD_ALT;
    }
    Some(key)
}

impl Editor {
    pub fn new() -> Editor {
        let mut editor = Editor {
            store: HotkeyStore::init(bound_actions(), true),
            filter: TextEdit::new(""),
            shown: Vec::new(),
            selected: None,
            capture: None,
            conflict: None,
            differs: false,
            notice: None,
            translations: kelvin_engine::i18n::Translations::english(),
            set: None,
        };
        editor.update_shown_items();
        editor
    }

    pub fn show_set(&mut self, preset: Preset) {
        self.set = Some(SetKeys::new(preset, &self.translations));
        self.notice = None;
        self.update_shown_items();
    }

    fn set_labels(&self, at: (usize, usize)) -> Option<&[String; 2]> {
        let set = self.set.as_ref().filter(|set| matches!(set.preset, Preset::Altium | Preset::Eagle))?;
        if self.modified(at) {
            return None;
        }
        let name = self.store.actions[self.action_index(at)].action.name;
        Some(set.keys.get(name).unwrap_or(const { &[String::new(), String::new()] }))
    }

    fn modified(&self, (i, j): (usize, usize)) -> bool {
        let hotkey = &self.store.get_sections()[i].hot_keys[j];
        let action = self.store.actions[hotkey.actions[0]].action;
        !action.name.is_empty() && (hotkey.edit_keycode != action.get_default_hot_key()
            || hotkey.edit_keycode_alt != action.get_default_hot_key_alt())
    }

    pub fn update_shown_items(&mut self) {
        let query = self.filter.text.trim();
        let modified = query.starts_with('*');
        let filter = query.strip_prefix('*').unwrap_or(query).trim();
        self.shown.clear();
        for (i, section) in self.store.get_sections().iter().enumerate() {
            let mut first = true;
            for (j, hotkey) in section.hot_keys.iter().enumerate() {
                let action = self.store.actions[hotkey.actions[0]].action;
                let label = self.translations.gettext(shown_name(action));
                let in_set = self.set_labels((i, j)).is_some_and(|keys| !filter.is_empty() && keys.iter().any(|key| key.to_uppercase().contains(&filter.to_uppercase())));
                if (!modified || self.modified((i, j))) && (filter_matches(filter, label, hotkey.edit_keycode) || in_set) {
                    if first {
                        self.shown.push(Line::Section(i));
                        first = false;
                    }
                    self.shown.push(Line::Hotkey(i, j));
                }
            }
        }
        let wanted = filter.to_uppercase();
        let platform = KeyPlatform::current();
        let sim_lines: Vec<Line> = crate::simulator::keys::SIMULATOR_KEYS
            .iter()
            .enumerate()
            .filter(|(_, (_, label, spec))| {
                wanted.is_empty()
                    || label.to_uppercase().contains(&wanted)
                    || spec.parse::<Chord>().map_or(false, |chord| chord.label_on(platform).to_uppercase().contains(&wanted))
            })
            .map(|(k, _)| Line::Simulator(k))
            .collect();
        if !modified && !sim_lines.is_empty() {
            self.shown.push(Line::Section(self.store.get_sections().len()));
            self.shown.extend(sim_lines);
        }
        if self.selected.is_some_and(|at| !self.shown.contains(&Line::Hotkey(at.0, at.1))) {
            self.selected = None;
        }
    }

    pub fn section_name(&self, section: usize) -> &str {
        if section == self.store.get_sections().len() {
            return "Simulator";
        }
        &self.store.get_sections()[section].section_name
    }

    pub fn columns(&self, (i, j): (usize, usize)) -> [String; 4] {
        let hotkey = &self.store.get_sections()[i].hot_keys[j];
        let bound = &self.store.actions[hotkey.actions[0]];
        let action = bound.action;
        let mut label = self.translations.gettext(shown_name(action)).to_owned();
        if label.is_empty() {
            label = action.name.to_owned();
        }
        label = label.replace("...", "").replace('\u{2026}', "");
        if self.modified((i, j)) {
            label.push_str(" *");
        }
        let description = match action.get_description() {
            "Zoom in horizontally the plot area" => "Zoom in along the horizontal axis of the plot",
            "Zoom out horizontally the plot area" => "Zoom out along the horizontal axis of the plot",
            "Zoom in vertically the plot area" => "Zoom in along the vertical axis of the plot",
            "Zoom out vertically the plot area" => "Zoom out along the vertical axis of the plot",
            other => other,
        }.replace(['\n', '\r'], " ");
        let platform = KeyPlatform::current();
        let [key, alternate] = self.set_labels((i, j)).cloned().unwrap_or_else(|| [caps_of(hotkey.edit_keycode, platform), caps_of(hotkey.edit_keycode_alt, platform)]);
        [label, key, alternate, description]
    }

    fn action_index(&self, (i, j): (usize, usize)) -> usize {
        self.store.get_sections()[i].hot_keys[j].actions[0]
    }

    pub fn edit_item(&mut self, at: (usize, usize), key: i32, alternate: bool) {
        if RESERVED.iter().any(|name| key != 0 && key_code_from_key_name(name) == key) {
            self.notice = Some(format!("'{}' is a reserved hotkey in KiCad and cannot be assigned.", caps_of(key, KeyPlatform::current())));
            return;
        }
        let platform = KeyPlatform::current();
        let chord = kicad_chord(key).and_then(|spec| spec.parse::<Chord>().ok());
        if let (Some(chord), Some(set)) = (chord, &self.set)
            && let Some((_, example)) = set.starts.iter().find(|(first, _)| first.same_keys(&chord, platform))
        {
            self.notice = Some(format!("In {}, {example} starts two-key shortcuts. Pick another key.", set.preset.name()));
            return;
        }
        self.change_hotkey(at, key, alternate);
    }

    fn conflict_label(&self, at: (usize, usize), key: i32) -> Option<String> {
        let selected = self.action_index(at);
        let name = self.store.actions[selected].action.name;
        if let Some(other) = self.store.check_key_conflicts(selected, key) {
            let action = self.store.actions[other.actions[0]].action;
            return Some(format!("'{}' in {}", self.translations.gettext(shown_name(action)), get_section_name(action)));
        }
        let chord = kicad_chord(key)?.parse::<Chord>().ok()?;
        let platform = KeyPlatform::current();
        let preset = self.set.as_ref().map_or(Preset::KiCad, |set| set.preset);
        let mut store = self.store.clone();
        store.save_all_hotkeys();
        let keymap = Keymap::with_hotkeys(preset, Some(super::import::kicad_hotkeys_of(store.actions)));
        let scope = keymap.binds.iter().find(|b| b.id == name)?.scope;
        let other = keymap.binds.iter().find(|b| {
            b.id != name && (b.id.starts_with("kelvin.Edit.") || name.starts_with("kelvin.Edit."))
                && sets::overlap(b.scope, scope)
                && b.keys.chords_on(platform).iter().any(|other| other.same_keys(&chord, platform))
        })?;
        Some(format!("'{}' in {}", self.translations.gettext(&other.name), preset.name()))
    }

    fn change_hotkey(&mut self, at: (usize, usize), key: i32, alternate: bool) {
        let (_, exists) = key_name_from_key_code_found(key);
        let hotkey = &self.store.get_sections()[at.0].hot_keys[at.1];
        let current = if alternate { hotkey.edit_keycode_alt } else { hotkey.edit_keycode };
        if !exists || current == key {
            return;
        }
        if key != 0
            && let Some(other) = self.conflict_label(at, key)
        {
            let message = format!("'{}' is already assigned to {other}. Only one action runs per key press. Continue?", caps_of(key, KeyPlatform::current()));
            self.conflict = Some(Conflict { at, alternate, key, message });
            return;
        }
        self.set_key(at, key, alternate);
    }

    fn set_key(&mut self, at: (usize, usize), key: i32, alternate: bool) {
        let hotkey = &mut self.store.get_sections_mut()[at.0].hot_keys[at.1];
        if alternate {
            hotkey.edit_keycode_alt = key;
        } else {
            hotkey.edit_keycode = key;
        }
        self.update_shown_items();
    }

    pub fn accept_conflict(&mut self) {
        if let Some(conflict) = self.conflict.take() {
            self.set_key(conflict.at, conflict.key, conflict.alternate);
        }
    }

    pub fn reject_conflict(&mut self) {
        self.conflict = None;
    }

    pub fn undo_changes(&mut self, at: (usize, usize)) {
        let (key, alternate) = self.store.original_keys(&self.store.get_sections()[at.0].hot_keys[at.1]);
        self.change_hotkey(at, key, false);
        self.change_hotkey(at, alternate, true);
    }

    pub fn restore_defaults(&mut self, at: (usize, usize)) {
        let action = self.store.actions[self.action_index(at)].action;
        self.change_hotkey(at, action.get_default_hot_key(), false);
        self.change_hotkey(at, action.get_default_hot_key_alt(), true);
    }

    pub fn clear(&mut self, at: (usize, usize), alternate: bool) {
        self.change_hotkey(at, 0, alternate);
    }

    pub fn reset_all(&mut self, to_default: bool) {
        if to_default {
            self.store.reset_all_hotkeys_to_default();
        } else {
            self.store.reset_all_hotkeys_to_original();
        }
        self.update_shown_items();
    }

    pub fn import(&mut self, file: &Path) {
        let mut imported = BTreeMap::new();
        read_hot_key_config(file, &mut imported);
        let names: Vec<Vec<Vec<&'static str>>> =
            self.store.get_sections().iter().map(|s| s.hot_keys.iter().map(|h| h.actions.iter().map(|&index| self.store.actions[index].action.name).collect()).collect()).collect();
        for (section, names) in self.store.get_sections_mut().iter_mut().zip(names) {
            for (hotkey, name) in section.hot_keys.iter_mut().zip(names) {
                let mut keys = name.iter().filter_map(|name| imported.get(*name));
                if let Some(&(primary, alternate)) = keys.clone().find(|keys| keys.0 != 0 || keys.1 != 0).or_else(|| keys.next()) {
                    hotkey.edit_keycode = primary;
                    hotkey.edit_keycode_alt = alternate;
                }
            }
        }
        self.update_shown_items();
    }

    pub fn write(&self, file: &Path) -> std::io::Result<()> {
        let mut store = self.store.clone();
        store.save_all_hotkeys();
        let actions: Vec<BoundAction> = store.actions.iter().filter(|b| !b.action.name.is_empty()).copied().collect();
        write_hot_key_config(file, &actions)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(editor: &Editor, name: &str) -> (usize, usize) {
        for (i, section) in editor.store.get_sections().iter().enumerate() {
            for (j, hotkey) in section.hot_keys.iter().enumerate() {
                if editor.store.actions[hotkey.actions[0]].action.name == name {
                    return (i, j);
                }
            }
        }
        panic!("{name} is not in the editor");
    }

    const MAC: bool = cfg!(target_os = "macos");
    const ALT: &str = if MAC { "Option+" } else { "Alt+" };
    const ALT_CAPS: &str = if MAC { "⌥" } else { "Alt+" };
    fn defaults() -> Editor {
        let mut editor = Editor {
            store: HotkeyStore::init(default_bindings(), true),
            filter: TextEdit::new(""),
            shown: Vec::new(),
            selected: None,
            capture: None,
            conflict: None,
            differs: false,
            notice: None,
            translations: kelvin_engine::i18n::Translations::english(),
            set: None,
        };
        editor.update_shown_items();
        editor
    }

    #[test]
    fn the_written_file_is_kicads() {
        let dir = crate::test_ref::scratch("hotkeys");
        let file = dir.join("user.hotkeys");
        let _ = std::fs::remove_file(&file);
        let mut editor = defaults();
        let alt_f5 = format!("{ALT}F5");
        let changes = [("pcbnew.InteractiveRouter.SingleTrack", "Shift+X", false), ("eeschema.InteractiveDrawing.placeSymbol", alt_f5.as_str(), true), ("common.Control.zoomFitScreen", "", false)];
        for (name, key, alternate) in changes {
            let row = at(&editor, name);
            editor.edit_item(row, key_code_from_key_name(key), alternate);
            editor.accept_conflict();
        }
        editor.write(&file).unwrap();
        let written = std::fs::read_to_string(&file).unwrap();

        let mut expected: BTreeMap<&str, (i32, i32)> = kelvin_engine::action::ACTIONS.iter().map(|a| (a.name, (a.get_default_hot_key(), a.get_default_hot_key_alt()))).collect();
        for (name, key, alternate) in changes {
            let entry = expected.get_mut(name).unwrap();
            if alternate { entry.1 = key_code_from_key_name(key) } else { entry.0 = key_code_from_key_name(key) }
        }
        let text: String = expected.iter().map(|(name, (a, b))| format!("{name}\t{}\t{}\n", key_name_from_key_code(*a), key_name_from_key_code(*b))).collect();
        assert_eq!(written, text);
        assert!(written.contains("pcbnew.InteractiveRouter.SingleTrack\tShift+X\t\n"));

        let mut reread = defaults();
        reread.import(&file);
        let row = at(&reread, "eeschema.InteractiveDrawing.placeSymbol");
        assert_eq!(reread.columns(row)[2], format!("{ALT_CAPS}F5"));
        reread.filter = TextEdit::new("*");
        reread.update_shown_items();
        assert!(reread.shown.contains(&Line::Hotkey(row.0, row.1)));
        assert!(reread.columns(row)[0].ends_with(" *"));
        reread.undo_changes(row);
        assert!(!reread.shown.contains(&Line::Hotkey(row.0, row.1)));
        editor.reset_all(false);
        assert!(!editor.columns(row)[0].ends_with(" *"));

        let mut design = defaults();
        design.store = HotkeyStore::init(super::super::import::editable_bindings(), true);
        design.show_set(Preset::Kelvin);
        let fine = at(&design, "kelvin.Edit.fineNudgeRight");
        design.edit_item(fine, key_code_from_key_name("X"), false);
        assert_eq!(design.conflict.as_ref().map(|conflict| conflict.at), Some(fine), "X starts a track in the PCB editor");
        design.reject_conflict();
        let custom = MD_ALT | MD_SHIFT | (WXK_F1 + 11);
        design.edit_item(fine, custom, false);
        assert_eq!(design.conflict, None);
        design.write(&file).unwrap();
        for preset in Preset::ALL {
            let map = Keymap::in_settings_dir(preset, Some(&dir));
            assert_eq!(map.actions(&crate::shell::test_keys::event_of("alt+shift+f12"), &rune::Tx::default(), super::super::Area::Board), [super::super::Action::Nudge(1, 0, true)]);
        }
        design.clear(fine, false);
        design.write(&file).unwrap();
        assert!(Keymap::in_settings_dir(Preset::Kelvin, Some(&dir)).caps(super::super::Action::Nudge(1, 0, true)).is_empty());
        kelvin_engine::fs_retry::remove_dir_all(&dir).unwrap();
    }

}
