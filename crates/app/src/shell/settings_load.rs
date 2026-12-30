use kelvin_engine::settings::common_settings::new_common_settings;
use kelvin_engine::settings::eeschema_settings::new_eeschema_settings;
use kelvin_engine::settings::json_settings::SettingsError;
use kelvin_engine::settings::footprint_editor_settings::new_footprint_editor_settings;
use kelvin_engine::settings::layer_ids::LAYER_RATSNEST;
use kelvin_engine::settings::pcbnew_settings::new_pcbnew_settings;
use kelvin_engine::settings::pl_editor_settings::new_pl_editor_settings;
use kelvin_engine::settings::symbol_editor_settings::new_symbol_editor_settings;

use std::path::Path;

use serde_json::json;

use super::{State, habits, toolbar_config};
use crate::dialogs::{app_settings, session_only, write_app_settings};

const AUTO_PAN_ON: &str = "auto_pan_on";
const WARP_OFF: &str = "warp_off";

pub(crate) fn migrate_once(dir: &Path) {
    let done = crate::kelvin_json::read(dir);
    let pending = |marker: &str| done.pointer(&format!("/migrations/{marker}")).is_none();
    let (auto_pan, warp) = (pending(AUTO_PAN_ON), pending(WARP_OFF));
    if !auto_pan && !warp {
        return;
    }
    let mut common = new_common_settings();
    match common.load_from_file(Some(dir)) {
        Ok(()) => {
            let values = &mut common.values;
            let flips = (auto_pan && !values.input_auto_pan) | (warp && (values.input_center_on_zoom || values.input_warp_mouse_on_move));
            if auto_pan {
                values.input_auto_pan = true;
            }
            if warp {
                values.input_center_on_zoom = false;
                values.input_warp_mouse_on_move = false;
            }
            if flips {
                write_app_settings(new_common_settings, &common.values, dir);
            }
        }
        Err(SettingsError::Missing(_)) => {}
        Err(_) => return,
    }
    let markers = [(auto_pan, AUTO_PAN_ON), (warp, WARP_OFF)];
    crate::update_notice::remember_many(dir, "migrations", markers.into_iter().filter_map(|(pending, marker)| pending.then(|| (marker, json!(true)))));
}

impl State {
    pub(crate) fn load_app_settings(&mut self) {
        if !session_only() && let Some(dir) = kelvin_engine::project::user_settings_dir() {
            migrate_once(&dir);
        }
        self.ui.common = Box::new(app_settings(new_common_settings));
        self.ui.habits = habits::Habits::load(kelvin_engine::project::user_settings_dir().as_deref());
        self.apply_habits();
        self.ui.toolbars = Box::new(toolbar_config::Toolbars::load());
        self.ui.eeschema = Box::new(app_settings(new_eeschema_settings));
        self.ui.pcbnew = Box::new(app_settings(new_pcbnew_settings));
        self.appearance.set_visible(LAYER_RATSNEST, self.ui.pcbnew.pcb_display_ratsnest_global);
        self.follow_system = crate::preferences::appearance::follows_system_at_start();
        *self.ui.symbol_editor = app_settings(new_symbol_editor_settings);
        *self.ui.footprint_editor = app_settings(new_footprint_editor_settings);
        *self.ui.pl_editor = app_settings(new_pl_editor_settings);
        self.load_editor_grids(None);
        if !session_only() && let Some(dir) = kelvin_engine::project::user_settings_dir() {
            self.load_saved_themes(&dir);
        }
        self.symbol_editor.hide_electrical_types = !self.ui.symbol_editor.show_pin_electrical_type;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_0_2_0_settings_folder_with_both_warps_on_turns_them_off_once_and_the_users_later_choice_holds() {
        let dir = crate::test_ref::scratch("warp-off-once");
        let write = |warps: bool| {
            let mut common = new_common_settings();
            common.values.input_center_on_zoom = warps;
            common.values.input_warp_mouse_on_move = warps;
            common.values.input_auto_pan = true;
            common.values.appearance_toolbar_icon_size = 32;
            write_app_settings(new_common_settings, &common.values, &dir);
        };
        let saved = || {
            let mut common = new_common_settings();
            common.load_from_file(Some(&dir)).unwrap();
            (common.values.input_center_on_zoom, common.values.input_warp_mouse_on_move, common.values.input_auto_pan, common.values.appearance_toolbar_icon_size)
        };
        write(true);
        assert_eq!(saved(), (true, true, true, 32), "0.2.0 wrote both warps on");
        migrate_once(&dir);
        assert_eq!(saved(), (false, false, true, 32), "the first start turns both off and changes nothing else");
        let text = std::fs::read_to_string(dir.join("kicad_common.json")).unwrap();
        assert!(!text.contains("warp_off"), "the marker is not in a file KiCad reads");
        write(true);
        migrate_once(&dir);
        assert_eq!(saved(), (true, true, true, 32), "a user who turned them back on keeps them on");
    }
}
