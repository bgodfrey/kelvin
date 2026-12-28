use std::path::Path;

use kelvin_engine::settings::common_settings::new_common_settings;
use kelvin_engine::settings::eda_3d_viewer_settings::new_eda_3d_viewer_settings;
use kelvin_engine::settings::eeschema_settings::new_eeschema_settings;
use kelvin_engine::settings::footprint_editor_settings::new_footprint_editor_settings;
use kelvin_engine::settings::gerbview_settings::new_gerbview_settings;
use kelvin_engine::settings::kicad_settings::new_kicad_settings;
use kelvin_engine::settings::params::Params;
use kelvin_engine::settings::json_settings::JsonSettings;
use kelvin_engine::settings::pcbnew_settings::new_pcbnew_settings;
use kelvin_engine::settings::pl_editor_settings::new_pl_editor_settings;
use kelvin_engine::settings::symbol_editor_settings::new_symbol_editor_settings;
use serde_json::Value;

use super::pages::{File, PAGES, Row};
use crate::shell::State;
use crate::shell::model::AgentMode;

const FILES: [File; 9] = [File::Common, File::Pcbnew, File::Eeschema, File::SymbolEditor, File::Viewer3d, File::Gerbview, File::Kicad, File::FootprintEditor, File::DrawingSheetEditor];

fn file_name(file: File) -> String {
    match file {
        File::Common => new_common_settings().filename,
        File::Pcbnew => new_pcbnew_settings().filename,
        File::Eeschema => new_eeschema_settings().filename,
        File::SymbolEditor => new_symbol_editor_settings().filename,
        File::Viewer3d => new_eda_3d_viewer_settings().filename,
        File::Gerbview => new_gerbview_settings().filename,
        File::Kicad => new_kicad_settings().filename,
        File::FootprintEditor => new_footprint_editor_settings().filename,
        File::DrawingSheetEditor => new_pl_editor_settings().filename,
    }
}

fn seed<T: Params + Default>(dir: &Path, mut settings: JsonSettings<T>) {
    std::fs::write(dir.join(format!("{}.json", settings.filename)), settings.format_as_string()).unwrap();
}

fn read(dir: &Path, file: File, path: &str) -> Option<bool> {
    let text = std::fs::read_to_string(dir.join(format!("{}.json", file_name(file)))).unwrap();
    let document: Value = serde_json::from_str(&text).unwrap();
    path.split('.').try_fold(&document, |value, key| value.get(key))?.as_bool()
}

fn reload<T: Params + Default>(settings: &mut JsonSettings<T>, dir: &Path) {
    let _ = settings.load_from_file(Some(dir));
    settings.store();
}

#[test]
fn issue_23_a_checkbox_changed_in_preferences_is_written_over_an_existing_settings_file_of_every_kind() {
    let dir = crate::test_ref::scratch("issue23-preferences");
    seed(&dir, new_common_settings());
    seed(&dir, new_pcbnew_settings());
    seed(&dir, new_eeschema_settings());
    seed(&dir, new_symbol_editor_settings());
    seed(&dir, new_eda_3d_viewer_settings());
    seed(&dir, new_gerbview_settings());
    seed(&dir, new_kicad_settings());
    seed(&dir, new_footprint_editor_settings());
    seed(&dir, new_pl_editor_settings());

    let mut s = State::blank();
    s.open_preferences();
    {
        let p = s.preferences.as_mut().unwrap();
        reload(&mut p.common, &dir);
        reload(&mut p.pcbnew, &dir);
        reload(&mut p.eeschema, &dir);
        reload(&mut p.symbol_editor, &dir);
        reload(&mut p.gerbview, &dir);
        reload(&mut p.kicad, &dir);
        reload(&mut p.footprint_editor, &dir);
        reload(&mut p.pl_editor, &dir);
    }
    let mut expected = Vec::new();
    for file in FILES {
        let (page, row, path) = PAGES
            .iter()
            .enumerate()
            .filter(|(_, page)| page.file == file)
            .find_map(|(page, entry)| entry.rows.iter().enumerate().find_map(|(row, item)| match item {
                Row::Check(_, path) if read(&dir, file, path).is_some() => Some((page, row, *path)),
                _ => None,
            }))
            .unwrap_or_else(|| panic!("no check box row of {} is in its seeded file", file_name(file)));
        let before = read(&dir, file, path).unwrap();
        s.preferences_page(page);
        s.preferences_toggle(page, row);
        expected.push((file, path, !before));
    }
    s.preferences_ok_in(Some(&dir));

    let missing: Vec<String> = expected.iter().filter(|(file, path, want)| read(&dir, *file, path) != Some(*want)).map(|(file, path, _)| format!("{}: {path}", file_name(*file))).collect();
    assert!(missing.is_empty(), "not written over the existing file: {missing:?}");

    let saved = || crate::ledger::read_in(&dir).outside_review;
    s.open_preferences();
    s.set_outside_review(AgentMode::TrustedLive);
    s.close_preferences();
    assert_eq!((s.ui.outside_review, saved()), (AgentMode::Review, None), "Cancel keeps Review");

    let lock = crate::kelvin_json::lock_for_tests(&dir);
    s.open_preferences();
    s.set_outside_review(AgentMode::TrustedLive);
    s.preferences_ok_in(Some(&dir));
    assert_eq!((s.ui.outside_review, saved()), (AgentMode::Review, None), "a failed write keeps Review");
    assert!(s.preferences.is_some(), "a failed write keeps Preferences open");
    lock.unlock().unwrap();

    s.preferences_ok_in(Some(&dir));
    assert_eq!((s.ui.outside_review, saved()), (AgentMode::TrustedLive, Some(AgentMode::TrustedLive)), "Save applies and persists");

    crate::ledger::forget_outside_review(&dir).expect("the reset is written");
    s.open_preferences();
    s.preferences_reset_all();
    assert_eq!((s.ui.outside_review, saved()), (AgentMode::Review, None), "a reset of all settings returns to Review");
    let _ = std::fs::remove_dir_all(&dir);
}
