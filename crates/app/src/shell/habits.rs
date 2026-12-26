use std::path::Path;

use serde_json::{Value, json};

use super::{State, feedback, keymap};
use super::keymap::{Action, Preset};

#[derive(PartialEq)]
enum Profile {
    New,
    Existing,
    Chose(bool),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Habits {
    pub two_finger_pans: bool,
    pub smooth_motion: bool,
    pub steady_zoom: bool,
}

impl Habits {
    pub const KICAD: Self = Self { two_finger_pans: false, smooth_motion: false, steady_zoom: false };
    pub const KELVIN: Self = Self { two_finger_pans: true, smooth_motion: true, steady_zoom: true };

    fn profile(dir: &Path) -> Profile {
        match crate::kelvin_json::read(dir)["keymap"]["preset"].as_str() {
            Some("kicad") => Profile::Chose(false),
            Some("kelvin") => Profile::Chose(true),
            _ if dir.join("kicad_common.json").exists() => Profile::Existing,
            _ => Profile::New,
        }
    }

    pub(crate) fn defaults(dir: Option<&Path>) -> Habits {
        let kelvin = dir.is_none_or(|dir| !matches!(Self::profile(dir), Profile::Chose(false) | Profile::Existing));
        Habits { two_finger_pans: kelvin, smooth_motion: true, steady_zoom: kelvin }
    }

    pub fn load(dir: Option<&Path>) -> Habits {
        let mut habits = Self::defaults(dir);
        let Some(dir) = dir else { return habits };
        let stored = crate::update_notice::section(dir, "habits");
        let flag = |key: &str| stored.get(key).and_then(Value::as_bool);
        if let Some(on) = flag("two_finger_pans") {
            habits.two_finger_pans = on;
            habits.steady_zoom = on;
        }
        if let Some(on) = flag("smooth_motion") {
            habits.smooth_motion = on;
        }
        if let Some(on) = flag("steady_zoom") {
            habits.steady_zoom = on;
        }
        if stored.is_empty() && Self::profile(dir) == Profile::New {
            habits.save(dir);
        }
        habits
    }

    pub fn save(&self, dir: &Path) {
        if let Err(error) = crate::kelvin_json::update(dir, |settings| {
            let section = &mut settings["habits"];
            if !section.is_object() {
                *section = json!({});
            }
            section["two_finger_pans"] = json!(self.two_finger_pans);
            section["smooth_motion"] = json!(self.smooth_motion);
            section["steady_zoom"] = json!(self.steady_zoom);
        }) {
            eprintln!("kelvin: navigation settings could not be saved: {error}");
        }
    }

    pub(crate) fn value(&self, key: &str) -> bool {
        match key {
            "two_finger_pans" => self.two_finger_pans,
            "smooth_motion" => self.smooth_motion,
            "steady_zoom" => self.steady_zoom,
            _ => false,
        }
    }

    pub(crate) fn set_value(&mut self, key: &str, on: bool) {
        match key {
            "two_finger_pans" => self.two_finger_pans = on,
            "smooth_motion" => self.smooth_motion = on,
            "steady_zoom" => self.steady_zoom = on,
            _ => {}
        }
    }
}

impl State {
    pub(super) fn switch_keymap(&mut self) {
        let preset = if self.keymap.preset == Preset::Kelvin { Preset::KiCad } else { Preset::Kelvin };
        self.use_keymap(preset);
        self.say(feedback::Kind::Info, "Keymap", format!("{}. Every tooltip and hint follows it.", preset.name()));
    }

    pub(super) fn previous_keymap(&mut self) {
        let Some(preset) = self.keymap.previous else { return };
        self.use_keymap(preset);
        self.say(feedback::Kind::Info, "Shortcuts", format!("{} again.", preset.name()));
    }

    pub(crate) fn choose_keymap(&mut self, preset: Preset) {
        if self.keymap.preset == preset {
            return;
        }
        self.use_keymap(preset);
        self.say_with_action("Shortcuts", format!("{}. Menus and tooltips follow them.", preset.name()), ("Undo", Action::PreviousKeymap));
    }

    pub(crate) fn work_like(&mut self, kicad: bool, quiet: bool) {
        let (preset, habits) = if kicad { (Preset::KiCad, Habits::KICAD) } else { (Preset::Kelvin, Habits::KELVIN) };
        if !quiet && let Some(p) = self.preferences.as_mut() {
            p.work_like = Some(preset);
            p.habits = habits;
            return;
        }
        self.work_like_in(preset, habits, quiet, keymap::session_settings_dir().as_deref());
    }

    pub(crate) fn work_like_in(&mut self, preset: Preset, habits: Habits, quiet: bool, dir: Option<&Path>) {
        self.use_keymap_in(preset, dir);
        self.ui.habits = habits;
        if let Some(dir) = dir {
            habits.save(dir);
        }
        self.apply_habits();
        if quiet {
            return;
        }
        let title = "Keymap, scroll and motion";
        match preset {
            Preset::KiCad if habits == Habits::KICAD => self.say_with_action(title, "Keys, scroll and motion now follow KiCad. Work like Kelvin undoes it.", ("See what differs", Action::ComingFromKicad)),
            Preset::Kelvin if habits == Habits::KELVIN => self.say(feedback::Kind::Info, title, "Keys, scroll and motion are Kelvin's again."),
            _ => {}
        }
    }

    pub(crate) fn apply_habits(&mut self) {
        for canvas in &mut self.canvases {
            canvas.set_smooth(self.ui.habits.smooth_motion);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kicad_navigation() -> Habits {
        Habits { two_finger_pans: false, smooth_motion: true, steady_zoom: false }
    }

    #[test]
    fn a_saved_preset_or_habit_wins_over_the_presence_of_a_common_settings_file() {
        let dir = crate::test_ref::scratch("habits-explicit");
        std::fs::write(dir.join("kicad_common.json"), b"{}").unwrap();
        crate::update_notice::remember_in(&dir, "keymap", "preset", json!("kelvin"));
        assert_eq!(Habits::load(Some(&dir)), Habits::KELVIN, "an explicit Kelvin preset");
        let other = crate::test_ref::scratch("habits-explicit-kicad");
        crate::update_notice::remember_in(&other, "keymap", "preset", json!("kicad"));
        assert_eq!(Habits::load(Some(&other)), kicad_navigation(), "an explicit KiCad preset, with no KiCad file");
        crate::update_notice::remember_in(&other, "habits", "steady_zoom", json!(true));
        assert_eq!(Habits::load(Some(&other)), Habits { steady_zoom: true, ..kicad_navigation() }, "a saved habit beats the preset");
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&other);
    }
}
