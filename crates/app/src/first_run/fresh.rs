use super::*;
use crate::shell::keymap::{self, Keymap};

pub(super) enum Next {
    Continue,
    Run(Action),
    Demo(PathBuf, Instant),
}

impl Next {
    pub(super) fn open(self, s: &mut State, again: bool) {
        match self {
            Self::Continue => {}
            Self::Run(action) => s.run(action),
            Self::Demo(path, _) if again => crate::project_manager::open(s, &path, false),
            Self::Demo(path, pressed) => crate::receipt::first_open(s, &path, pressed, None, false),
        }
    }
}

pub(super) struct Preferences {
    keymap: Option<Keymap>,
    saved: Result<(), String>,
}

pub(super) fn prepare(dir: &Path, settings: Option<&Path>, previous: Preset, choice: Option<(Preset, usize)>, fresh: bool) -> Preferences {
    let saved = crate::kelvin_json::update(dir, |config| {
        let appearance = crate::kelvin_json::section_mut(config, "appearance");
        if appearance.get("theme").is_none() {
            appearance["theme"] = serde_json::json!("system");
        }
        if settings.is_some() {
            if let Some((preset, _)) = choice {
                preset.write_to(config);
                if preset == Preset::KiCad { Habits::KICAD.write_to(config); }
            }
            ledger::finish_setup(config, fresh, choice.map(|(preset, custom)| (preset.key(), custom)));
        }
    });
    let keymap = choice.map(|(preset, _)| Keymap::replacing(preset, settings, previous));
    Preferences { keymap, saved }
}

impl Preferences {
    pub(super) fn apply(self, s: &mut State) {
        if let Err(error) = self.saved {
            s.say(Kind::SaveFailed, "Setup preferences were not saved", error);
        }
        if let Some(keymap) = self.keymap {
            s.keymap = keymap;
        }
    }
}

pub(super) struct Started {
    next: Next,
    prefs: Preferences,
    failures: Vec<String>,
    mode: Result<(), String>,
}

impl Started {
    pub(super) fn finish(self, s: &mut State) {
        let open = run(s);
        let (again, agent_mode, talk) = (open.reopened(), open.agent_mode, open.talk);
        if let Err(error) = self.mode {
            s.say(Kind::SaveFailed, "AI setting was not saved", error);
        } else {
            s.ui.agent_mode = agent_mode;
            s.ui.talk = talk;
        }
        if !self.failures.is_empty() {
            s.say(Kind::Refusal { near: None }, "Some files were not written", self.failures.join("\n"));
        }
        self.prefs.apply(s);
        s.load_app_settings();
        s.close_first_run();
        if !again { crate::shell::agentbar::after_setup(s); }
        self.next.open(s, again);
    }
}

impl State {
    pub fn first_run_start_fresh(&mut self) {
        self.start_fresh(Next::Continue);
    }

    pub(super) fn start_fresh(&mut self, next: Next) {
        let open = run(self);
        if open.busy() {
            return;
        }
        let (dir, environment, tables, fresh) = (open.dir.clone(), open.environment.clone(), !open.missing.is_empty(), open.needs_settings);
        let (agent_mode, talk, improve) = (open.agent_mode, open.talk, open.improve);
        if !open.ai && self.ui.ai && !crate::ai_switch::apply(self, false) {
            return;
        }
        let previous = self.keymap.preset;
        let settings = keymap::session_settings_dir();
        self.prepare_first_run(move || {
            let mode = crate::ai_switch::save_mode(None, agent_mode, talk);
            if improve != crate::usage::choices(&dir).1 {
                crate::usage::save(&dir, "improve", improve);
            }
            apply_settings_defaults(&dir);
            let failures = if tables { apply_library_defaults(&dir, &environment) } else { Vec::new() };
            let prefs = prepare(&dir, settings.as_deref(), previous, fresh.then_some((Preset::Kelvin, 0)), true);
            Prepared::Fresh(Started { next, prefs, failures, mode })
        });
    }
}
