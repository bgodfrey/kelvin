use std::path::Path;

use kelvin_engine::pcb::model3d::cache::ModelCache;
use kelvin_engine::project::{user_settings_dir, Project};
use serde_json::{Value, json};

use crate::dialogs::session_only;
use super::Viewer3d;
use crate::shell::State;
use crate::shell::feedback::Kind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Parts {
    pub fill_missing: bool,
    pub hide_synthesized: bool,
}

impl Default for Parts {
    fn default() -> Self {
        Self { fill_missing: false, hide_synthesized: true }
    }
}

impl Parts {
    pub fn synthesized(self) -> bool {
        self.fill_missing && !self.hide_synthesized
    }

    pub fn model_cache(self, project: Option<&Project>, board_dir: &Path) -> ModelCache {
        let cache = ModelCache::new(project, board_dir);
        if self.fill_missing { cache.substituting_missing_wrl().with_installed_libraries() } else { cache }
    }
}

fn unset(backplane: bool) -> Parts {
    Parts { fill_missing: false, hide_synthesized: backplane }
}

pub fn load(dir: &Path) -> Parts {
    let settings = crate::kelvin_json::read(dir);
    let mut parts = unset(kelvin_engine::backplane::compatible());
    let flag = |pointer: &str| settings.pointer(pointer).and_then(Value::as_bool);
    parts.fill_missing = flag("/missing_models/fill").unwrap_or(parts.fill_missing);
    parts.hide_synthesized = flag("/missing_models/hide_synthesized").unwrap_or(parts.hide_synthesized);
    parts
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
    fn backplane_gets_no_made_up_parts_in_the_studio_look_either() {
        assert!(!Parts { fill_missing: true, ..unset(true) }.synthesized());
    }
}
