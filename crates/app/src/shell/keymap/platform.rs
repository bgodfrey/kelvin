use std::path::{Path, PathBuf};

use kelvin_engine::action::find_action;
use kelvin_engine::project::user_settings_dir;
use serde_json::{Value, json};

use crate::dialogs::session_only;
use crate::update_notice::{remember_in, section};
use rune::{ChordKey, KeyPlatform, Keybind};

use super::{Action, Keymap, Preset, kicad_chord};

const SETTINGS_SECTION: &str = "keymap";
const PRESET_KEY: &str = "preset";

pub const MAC_RESERVED: &[&str] = &[
    "mod+h", "mod+m", "mod+w", "mod+q", "mod+space", "ctrl+space", "mod+tab", "mod+backquote", "mod+shift+3", "mod+shift+4",
    "mod+shift+5", "mod+f5", "mod+ctrl+f", "mod+comma",
];

pub const fn mod_name() -> &'static str {
    if matches!(KeyPlatform::current(), KeyPlatform::Mac) { "Cmd" } else { "Ctrl" }
}

pub fn needs_fn(chord: &rune::Chord) -> bool {
    match chord.key() {
        ChordKey::Home | ChordKey::End | ChordKey::PageUp | ChordKey::PageDown | ChordKey::Delete => true,
        ChordKey::Function(n) => (1..=12).contains(&n),
        _ => false,
    }
}

pub const fn alt_name() -> &'static str {
    if matches!(KeyPlatform::current(), KeyPlatform::Mac) { "Option" } else { "Alt" }
}

pub(super) fn mac_keys(action: Action, keys: Keybind) -> Keybind {
    let mac = KeyPlatform::Mac;
    match action {
        Action::RouteCorner45 => keys.on(mac, "ctrl+alt+w"),
        Action::MoveIndividually | Action::PluginContentManager => keys.on(mac, "ctrl+alt+m"),
        Action::CycleArcEditMode => keys.on(mac, "alt+shift+space"),
        Action::ZoomTool | Action::Hotkeys => keys.on(mac, "none"),
        Action::ToggleHierarchy => keys.on(mac, "alt+h"),
        Action::CloseProject => keys.on(mac, "mod+w"),
        _ => keys,
    }
}

pub fn kicad_caps(name: &str) -> Vec<String> {
    let platform = KeyPlatform::current();
    let Some(chord) = find_action(name).and_then(|a| kicad_chord(a.get_default_hot_key())) else { return Vec::new() };
    Keybind::new(&chord).chords_on(platform).first().map(|c| c.keycaps_on(platform)).unwrap_or_default()
}

impl Preset {
    pub const ALL: [Preset; 4] = [Preset::Kelvin, Preset::KiCad, Preset::Altium, Preset::Eagle];

    pub fn name(self) -> &'static str {
        match self {
            Preset::Kelvin => "Kelvin keys",
            Preset::KiCad => "KiCad keys",
            Preset::Altium => "Altium keys",
            Preset::Eagle => "Eagle keys",
        }
    }

    pub(crate) fn write_to(self, settings: &mut Value) {
        crate::kelvin_json::section_mut(settings, SETTINGS_SECTION)[PRESET_KEY] = json!(self.key());
    }

    pub(crate) fn key(self) -> &'static str {
        match self {
            Preset::Kelvin => "kelvin",
            Preset::KiCad => "kicad",
            Preset::Altium => "altium",
            Preset::Eagle => "eagle",
        }
    }

    fn from_key(key: &str) -> Preset {
        Preset::ALL.into_iter().find(|preset| preset.key() == key).unwrap_or(Preset::Kelvin)
    }
}

pub fn session_settings_dir() -> Option<PathBuf> {
    (!session_only()).then(user_settings_dir).flatten()
}

impl Keymap {
    pub fn new(preset: Preset) -> Keymap {
        Keymap::in_settings_dir(preset, user_settings_dir().as_deref())
    }

    pub(crate) fn replacing(preset: Preset, dir: Option<&Path>, previous: Preset) -> Keymap {
        let mut keymap = if let Some(dir) = dir {
            Self::in_settings_dir(preset, Some(dir))
        } else {
            Self::new(preset)
        };
        keymap.previous = Some(previous);
        keymap
    }

    pub fn at_start(settings_dir: Option<&Path>) -> Keymap {
        Keymap::in_settings_dir(settings_dir.map_or(Preset::Kelvin, saved_preset_in), settings_dir)
    }

    pub fn in_settings_dir(preset: Preset, settings_dir: Option<&Path>) -> Keymap {
        Keymap::with_hotkeys(preset, Some(super::import::kicad_hotkeys(settings_dir)))
    }
}

pub(super) fn saved_preset_in(dir: &Path) -> Preset {
    let saved = section(dir, SETTINGS_SECTION).get(PRESET_KEY).cloned();
    match saved {
        Some(Value::String(key)) => Preset::from_key(key.as_str()),
        Some(_) => Preset::Kelvin,
        None if dir.join("user.hotkeys").exists() => Preset::KiCad,
        None => Preset::Kelvin,
    }
}

pub(super) fn save_preset_in(dir: &Path, preset: Preset) {
    remember_in(dir, SETTINGS_SECTION, PRESET_KEY, json!(preset.key()));
}


impl crate::State {
    pub fn use_keymap(&mut self, preset: Preset) {
        self.use_keymap_in(preset, session_settings_dir().as_deref());
    }

    pub(in crate::shell) fn use_keymap_in(&mut self, preset: Preset, dir: Option<&Path>) {
        if let Some(dir) = dir { save_preset_in(dir, preset); }
        self.keymap = Keymap::replacing(preset, dir, self.keymap.preset);
    }
}
