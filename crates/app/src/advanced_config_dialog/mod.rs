// Port of KiCad 10.0.8 kicad/dialogs/dialog_edit_cfg.cpp (the dialog Edit Advanced Configuration: the filter, the grid of the keys of kicad_advanced with their values, bold for a value that differs from its default, a click on a bool toggles it, Reset to default, OK) and kicad/menubar.cpp (the command shows only when the environment variable KICAD_EDIT_ADVANCED_CFG is 1).

pub mod scenes;
mod view;

use kelvin_engine::project::advanced_config::AdvancedConfig;
use kelvin_engine::project::advanced_entries::{AdvancedEntries, ENTRIES, Kind};
use kelvin_engine::project::user_settings_dir;
use std::path::PathBuf;
use rune::TextEdit;
use rune_kit::Kit;

pub use view::view;

use crate::dialogs::session_only;
use crate::shell::State;
use crate::theme::kit;

pub const TITLE: &str = "Edit Advanced Configuration";
pub const ENV_NAME: &str = "KICAD_EDIT_ADVANCED_CFG";

pub struct EditAdvancedConfig {
    pub entries: AdvancedEntries,
    pub edits: Vec<TextEdit>,
    pub filter: TextEdit,
    pub directory: Option<PathBuf>,
    pub kit: Kit,
}

pub fn enabled() -> bool {
    std::env::var(ENV_NAME).is_ok_and(|value| value == "1")
}

pub fn order() -> Vec<usize> {
    let mut order: Vec<usize> = (0..ENTRIES.len()).collect();
    order.sort_by_key(|&index| ENTRIES[index].key.to_lowercase());
    order
}

impl EditAdvancedConfig {
    pub fn shown(&self) -> Vec<usize> {
        let query = self.filter.text.to_uppercase();
        order().into_iter().filter(|&index| query.is_empty() || ENTRIES[index].key.to_uppercase().contains(&query) || crate::shell::names::key_title(ENTRIES[index].key).to_uppercase().contains(&query)).collect()
    }

    pub fn value_of(&self, index: usize) -> &str {
        self.entries.value(ENTRIES[index].key).unwrap_or_default()
    }

    pub fn extant(&self, index: usize) -> bool {
        self.entries.is_extant(ENTRIES[index].key)
    }

    fn commit_edit(&mut self, index: usize) {
        let text = &self.edits[index].text;
        if text != self.value_of(index) {
            self.entries.set(ENTRIES[index].key, &text);
        }
    }

    fn refresh_edit(&mut self, index: usize) {
        self.edits[index] = TextEdit::new(self.value_of(index));
    }
}

fn panel(s: &mut State) -> &mut EditAdvancedConfig {
    s.edit_advanced_config.as_mut().expect("Edit Advanced Configuration is open")
}

pub fn edit_of(s: &mut State, index: usize) -> &mut TextEdit {
    &mut panel(s).edits[index]
}

pub fn filter_of(s: &mut State) -> &mut TextEdit {
    &mut panel(s).filter
}

impl State {
    pub fn open_edit_advanced_config(&mut self) {
        let directory = if session_only() { None } else { user_settings_dir() };
        let entries = AdvancedEntries::load(directory.as_deref());
        let edits = ENTRIES.iter().map(|entry| TextEdit::new(entries.value(entry.key).unwrap_or_default())).collect();
        self.edit_advanced_config = Some(Box::new(EditAdvancedConfig { entries, edits, filter: TextEdit::new(""), directory, kit: kit(&self.theme.c) }));
        self.ui.palette_open = false;
    }

    pub fn advanced_config_toggle(&mut self, index: usize) {
        if ENTRIES[index].kind != Kind::Bool {
            return;
        }
        let dialog = panel(self);
        let on = dialog.value_of(index) == "true";
        dialog.entries.set(ENTRIES[index].key, if on { "false" } else { "true" });
        dialog.refresh_edit(index);
        self.save_advanced_config();
    }

    pub fn advanced_config_reset(&mut self, index: usize) {
        let dialog = panel(self);
        dialog.entries.reset(ENTRIES[index].key);
        dialog.refresh_edit(index);
        self.save_advanced_config();
    }

    pub fn advanced_config_ok(&mut self) {
        let dialog = panel(self);
        for index in 0..ENTRIES.len() {
            dialog.commit_edit(index);
        }
        self.save_advanced_config();
        self.edit_advanced_config = None;
    }

    fn save_advanced_config(&mut self) {
        let dialog = panel(self);
        let Some(dir) = &dialog.directory else { return };
        if dialog.entries.save(&dir).is_ok() {
            self.ui.advanced = AdvancedConfig::load(Some(&dir));
        }
    }
}
