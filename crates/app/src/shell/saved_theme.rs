use std::path::Path;

use kelvin_engine::settings::color_settings::{COLOR_BUILTIN_CLASSIC, COLOR_BUILTIN_DEFAULT};
use serde_json::Value;

use super::State;
use super::layers_panel::colors::{load_footprint_theme, load_user_theme, theme_files};
use crate::preferences::Preferences;
use crate::preferences::pages::File;
use crate::theme::LayerPalette;
use crate::update_notice::{remember_in, section};

const SECTION: &str = "colors";
const KICAD_DEFAULT_CHOSEN: &str = "kicad_default";

impl Preferences {
    pub(crate) fn keep_theme(&mut self, dir: &Path, palette: LayerPalette, file: &str) {
        if (palette, file) == (self.colors_before.0, self.colors_before.1.as_str()) {
            return;
        }
        for editor in [File::Pcbnew, File::Eeschema] {
            self.put(editor, "appearance.color_theme", Value::String(theme_name(palette, file).to_owned()));
        }
        remember_in(dir, SECTION, KICAD_DEFAULT_CHOSEN, Value::Bool(palette == LayerPalette::KiCad));
    }
}

fn theme_name(palette: LayerPalette, file: &str) -> &str {
    match palette {
        LayerPalette::KiCadClassic => COLOR_BUILTIN_CLASSIC,
        LayerPalette::User => file,
        LayerPalette::Kelvin | LayerPalette::KiCad => COLOR_BUILTIN_DEFAULT,
    }
}

impl State {
    pub(crate) fn apply_saved_theme(&mut self, dir: &Path) {
        let named = [&self.ui.pcbnew.base.params.appearance_color_theme, &self.ui.eeschema.base.params.appearance_color_theme]
            .into_iter()
            .find(|name| !name.is_empty() && *name != COLOR_BUILTIN_DEFAULT)
            .cloned();
        self.ui.theme_files = theme_files(Some(dir.to_path_buf()));
        let palette = match named {
            None if section(dir, SECTION).get(KICAD_DEFAULT_CHOSEN) == Some(&Value::Bool(true)) => LayerPalette::KiCad,
            None => LayerPalette::Kelvin,
            Some(name) if name == COLOR_BUILTIN_CLASSIC => LayerPalette::KiCadClassic,
            Some(name) => {
                let lowered = name.to_lowercase();
                let found = self.ui.theme_files.iter().find(|theme| theme.builtin.is_none() && theme.key == name)
                    .or_else(|| self.ui.theme_files.iter().find(|theme| theme.builtin.is_none() && theme.name.to_lowercase() == lowered))
                    .map(|theme| theme.key.clone());
                match found {
                    Some(key) if self.choose_theme_file(&key) => LayerPalette::User,
                    _ => LayerPalette::Kelvin,
                }
            }
        };
        self.set_layer_palette(palette);
    }

    pub(super) fn load_saved_themes(&mut self, dir: &Path) {
        self.ui.user_theme = load_user_theme();
        self.ui.user_theme_file = super::layers_panel::colors::USER.to_owned();
        self.ui.footprint_theme = load_footprint_theme();
        self.apply_saved_theme(dir);
    }
}

#[cfg(test)]
#[path = "saved_theme_tests.rs"]
mod tests;
