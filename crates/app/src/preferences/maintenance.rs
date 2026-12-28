// Port of KiCad 10.0.8 common/dialogs/panel_maintenance.cpp (Clear "Open Recent" History, Reset "Don't Show Again" Dialogs, Reset All Dialogs to Defaults, Reset All Program Settings to Defaults).
// Forced by Kelvin's dialogs: KiCad has no dialog control values to clear and resets at once; Kelvin asks once before it resets every setting, because the reset cannot be undone.

use std::path::PathBuf;

use kelvin_engine::project::user_settings_dir;
use kelvin_engine::settings::common_settings::new_common_settings;
use kelvin_engine::settings::eeschema_settings::new_eeschema_settings;
use kelvin_engine::settings::footprint_editor_settings::new_footprint_editor_settings;
use kelvin_engine::settings::maintenance::{clear_do_not_show_again, clear_do_not_show_again_of, clear_do_not_show_again_values, clear_file_history, clear_file_history_of, reset_to_defaults};
use kelvin_engine::settings::pcbnew_settings::new_pcbnew_settings;
use kelvin_engine::settings::pl_editor_settings::new_pl_editor_settings;
use kelvin_engine::settings::symbol_editor_settings::new_symbol_editor_settings;

use super::pages::Maintenance;
use super::panel;
use crate::dialogs::{app_settings, session_only};
use crate::shell::State;
use crate::shell::feedback::Kind;
use crate::shell::model::AgentMode;

fn settings_dir() -> Option<PathBuf> {
    if session_only() { None } else { user_settings_dir() }
}

impl State {
    pub fn preferences_maintain(&mut self, action: Maintenance) {
        match action {
            Maintenance::ClearFileHistory => self.clear_open_recent(),
            Maintenance::ClearDontShowAgain => self.reset_dont_show_again("\"Don't show again\" dialogs reset."),
            Maintenance::ClearDialogState => self.reset_dont_show_again("All dialogs reset to defaults."),
            Maintenance::ResetAll => panel(self).confirm_reset = true,
            Maintenance::DetectPython => self.preferences_detect_python(),
            Maintenance::BrowsePython | Maintenance::SaveReport => {}
            Maintenance::FirstRun => {
                self.close_preferences();
                self.show_first_run();
            }
            Maintenance::Again => {
                self.close_preferences();
                self.open_first_run_again();
            }
            Maintenance::RemoveImport if panel(self).can_remove_import => {
                self.close_preferences();
                self.open_kicad_import();
                if self.first_run.is_some() {
                    self.first_run_remove();
                }
            }
            Maintenance::RemoveImport => {}
        }
    }

    pub fn preferences_clear_stock_models(&mut self) {
        match self.clear_stock_models() {
            Ok(_) => {
                let p = panel(self);
                p.stock_models = 0;
                p.stock_absent = 0;
                p.notice = Some("Downloaded 3D models deleted. The 3D view shows stand-ins for them again.");
            }
            Err(reason) => self.say(Kind::Refusal { near: None }, "Downloaded 3D models not deleted", reason),
        }
    }

    pub fn preferences_forget_absent_stock_models(&mut self) {
        match self.forget_absent_stock_models() {
            Ok(_) => {
                let p = panel(self);
                p.stock_absent = 0;
                p.notice = Some("The 3D view offers those models again.");
            }
            Err(reason) => self.say(Kind::Refusal { near: None }, "Missing models not forgotten", reason),
        }
    }

    pub fn preferences_cancel_reset(&mut self) {
        panel(self).confirm_reset = false;
    }

    fn clear_open_recent(&mut self) {
        if let Some(dir) = settings_dir() {
            clear_file_history(&dir);
        }
        let p = panel(self);
        clear_file_history_of(&mut p.kicad);
        clear_file_history_of(&mut p.eeschema);
        clear_file_history_of(&mut p.symbol_editor);
        clear_file_history_of(&mut p.pcbnew);
        clear_file_history_of(&mut p.gerbview);
        clear_file_history_of(&mut p.viewer3d);
        p.notice = Some("File history cleared.");
        self.ui.eeschema.base.params.system_file_history.clear();
        self.ui.pcbnew.base.params.system_file_history.clear();
        self.ui.symbol_editor.base.params.system_file_history.clear();
        self.image_converter_history.clear();
    }

    fn reset_dont_show_again(&mut self, notice: &'static str) {
        if let Some(dir) = settings_dir() {
            clear_do_not_show_again(&dir);
        }
        let p = panel(self);
        clear_do_not_show_again_of(&mut p.common);
        p.notice = Some(notice);
        clear_do_not_show_again_values(&mut self.ui.common);
        self.confirm.clear_do_not_show_again_dialogs();
    }

    pub fn preferences_reset_all(&mut self) {
        if let Some(dir) = settings_dir() {
            reset_to_defaults(&dir);
        }
        let page = panel(self).page;
        self.confirm.clear_do_not_show_again_dialogs();
        self.ui.common = Box::new(app_settings(new_common_settings));
        self.ui.eeschema = Box::new(app_settings(new_eeschema_settings));
        self.ui.pcbnew = Box::new(app_settings(new_pcbnew_settings));
        *self.ui.symbol_editor = app_settings(new_symbol_editor_settings);
        *self.ui.footprint_editor = app_settings(new_footprint_editor_settings);
        *self.ui.pl_editor = app_settings(new_pl_editor_settings);
        self.viewer3d.settings_loaded = false;
        if let Some(dir) = settings_dir() {
            self.ui.habits = crate::shell::habits::Habits::defaults(Some(&dir));
            self.ui.habits.save(&dir);
            if let Err(reason) = crate::ledger::forget_outside_review(&dir) {
                self.say(Kind::Refusal { near: None }, "Review for agents outside Kelvin not reset", reason);
            }
        }
        self.set_outside_review_mode(AgentMode::default());
        self.open_preferences();
        let mut fresh = self.preferences.take().expect("Preferences was just opened");
        fresh.page = page;
        fresh.notice = Some("All program settings reset to defaults.");
        fresh.touched = [true; 9];
        self.apply_preferences(&fresh);
        self.apply_viewer3d_options(&fresh.viewer3d, &[]);
        fresh.touched = [false; 9];
        self.preferences = Some(fresh);
    }
}
