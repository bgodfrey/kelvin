use std::path::Path;

use kelvin_engine::pcb::model3d::cache::ModelCache;
use kelvin_engine::project::{user_settings_dir, Project};
use serde_json::{Value, json};

use crate::dialogs::session_only;
use super::Viewer3d;
use crate::shell::State;
use crate::shell::feedback::Kind;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Parts {
    pub fill_missing: bool,
    pub hide_synthesized: bool,
}

impl Parts {
    pub fn synthesized(self) -> bool {
        self.fill_missing && !self.hide_synthesized
    }

    pub fn model_cache(self, project: Option<&Project>, board_dir: &Path) -> ModelCache {
        let cache = ModelCache::new(project, board_dir);
        if self.fill_missing { cache.with_installed_libraries() } else { cache }
    }
}

fn unset(backplane: bool) -> Parts {
    Parts { fill_missing: false, hide_synthesized: backplane }
}

pub fn load(dir: &Path) -> Parts {
    let settings = crate::kelvin_json::read(dir);
    let flag = |pointer: &str, unset: bool| settings.pointer(pointer).and_then(Value::as_bool).unwrap_or(unset);
    let unset = unset(kelvin_engine::backplane::compatible());
    Parts { fill_missing: flag("/missing_models/fill", unset.fill_missing), hide_synthesized: flag("/missing_models/hide_synthesized", unset.hide_synthesized) }
}

pub fn save(dir: &Path, parts: Parts) -> Result<(), String> {
    crate::kelvin_json::update(dir, |settings| {
        settings["missing_models"] = json!({ "fill": parts.fill_missing, "hide_synthesized": parts.hide_synthesized });
    })
}

pub fn at_start() -> Parts {
    if session_only() {
        return unset(kelvin_engine::backplane::compatible());
    }
    user_settings_dir().map_or_else(|| unset(kelvin_engine::backplane::compatible()), |dir| load(&dir))
}

impl Viewer3d {
    pub fn shown_parts(&self) -> Parts {
        Parts { fill_missing: self.parts.fill_missing || self.studio_shown(), ..self.parts }
    }
}

impl State {
    pub(super) fn refresh_model_parts(&mut self) {
        let shown = self.viewer3d.built.is_some() || self.viewer3d.building();
        self.viewer3d.forget_models();
        self.set_selection(std::collections::HashSet::clone(&self.selected));
        if shown {
            self.start_3d_build(true);
        }
    }

    pub fn show_synthesized_parts(&mut self) {
        let fill_missing = self.viewer3d.parts.fill_missing || !self.viewer3d.studio_shown();
        self.set_missing_model_parts(Parts { fill_missing, hide_synthesized: false });
    }

    pub fn set_missing_model_parts(&mut self, parts: Parts) {
        if self.viewer3d.parts == parts {
            return;
        }
        self.viewer3d.parts = parts;
        self.refresh_model_parts();
        if !session_only()
            && let Some(dir) = user_settings_dir()
            && let Err(error) = save(&dir, parts)
        {
            self.say(Kind::Refusal { near: None }, "3D view", format!("The choice could not be saved: {error}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;


    #[test]
    fn kicad_behaviour_is_the_default_and_the_choice_keeps_other_settings() {
        let dir = crate::test_ref::scratch("parts");
        assert_eq!(load(&dir), Parts::default());
        assert!(!load(&dir).synthesized());
        assert!(!Parts { fill_missing: true, ..unset(true) }.synthesized(), "Backplane gets no made-up parts, in the Studio look either");
        std::fs::create_dir_all(&dir).expect("a scratch folder");
        std::fs::write(dir.join("kelvin.json"), r#"{"appearance":{"theme":"dark"}}"#).expect("settings");
        let chosen = Parts { fill_missing: true, hide_synthesized: true };
        save(&dir, chosen).expect("saved");
        assert_eq!(load(&dir), chosen);
        assert!(!chosen.synthesized());
        assert_eq!(crate::kelvin_json::read(&dir)["appearance"]["theme"], "dark");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
