
use rune::TextEdit;

use super::pages::{File, PAGES, Row};
use crate::shell::State;
const COMMON: usize = 0;

fn label_of(row: &Row) -> Option<&'static str> {
    match row {
        Row::Check(label, _) | Row::Inverted(label, _) | Row::Flag(label, _, _) | Row::Pick(label, _, _) | Row::Text(label, _) => Some(label),
        Row::Number { label, .. } => Some(label),
        _ => None,
    }
}

fn opened() -> State {
    let mut s = State::blank();
    s.open_preferences();
    s.preferences_page(COMMON);
    s
}

fn row(label: &str) -> usize {
    PAGES[COMMON].rows.iter().position(|row| label_of(row) == Some(label)).unwrap_or_else(|| panic!("the Common page has no row {label}"))
}

fn stored(s: &State, path: &str) -> i64 {
    s.preferences.as_ref().unwrap().number_of(File::Common, path)
}

fn flips(s: &mut State, label: &str, path: &str, stored_when_box_on: bool) {
    let index = row(label);
    let (Row::Check(..) | Row::Inverted(..)) = &PAGES[COMMON].rows[index] else { panic!("{label} is a check box") };
    let before = stored(s, path) != 0;
    let box_before = s.preferences.as_ref().unwrap().flag(&PAGES[COMMON].rows[index], File::Common);
    s.preferences_toggle(COMMON, index);
    let box_after = s.preferences.as_ref().unwrap().flag(&PAGES[COMMON].rows[index], File::Common);
    assert_ne!(box_before, box_after, "{label}: the box flips");
    assert_eq!(stored(s, path) != 0, if stored_when_box_on { box_after } else { !box_after }, "{label}: the stored value follows the box");
    assert_ne!(stored(s, path) != 0, before, "{label}: the setting changes");
}

fn typed(s: &mut State, label: &str, text: &str) {
    let index = row(label);
    s.preferences.as_mut().unwrap().edits[COMMON][index] = TextEdit::new(text);
    s.preferences_edited(COMMON, index);
}

fn picked(s: &mut State, label: &str, value: i64) {
    s.preferences_pick(COMMON, row(label), value);
}

#[test]
fn the_project_backup_group_writes_the_switch_the_format_the_location_and_the_size_in_bytes() {
    let mut s = opened();
    flips(&mut s, "Automatically backup projects", "auto_backup.enabled", true);
    picked(&mut s, "Format", 1);
    picked(&mut s, "Location", 1);
    typed(&mut s, "Maximum total backup size", "50");
    assert_eq!((stored(&s, "auto_backup.format"), stored(&s, "auto_backup.location")), (1, 1), "Zip archive in the user data directory");
    assert_eq!(stored(&s, "auto_backup.limit_total_size"), 50 * 1024 * 1024, "the field is in MB, the setting in bytes");
}

#[test]
fn cancel_writes_the_old_colours_back_to_the_user_theme_file_and_removes_a_file_that_the_session_made() {
    use kelvin_engine::settings::color4d::Color4d;
    use kelvin_engine::settings::settings_manager::SettingsManager;
    let directory = crate::test_ref::scratch("theme-restore");
    let mut manager = SettingsManager::new(directory.clone());
    std::fs::create_dir_all(manager.color_settings_path()).unwrap();
    let file = manager.color_settings_path().join("user.json");
    let layer = 0;
    let red = Color4d::new(1.0, 0.0, 0.0, 1.0);
    let green = Color4d::new(0.0, 1.0, 0.0, 1.0);
    manager.add_new_color_settings("user").values.set_name("User");
    manager.save_color_settings("user", "board").unwrap();
    manager.get_color_settings("user").values.set_color(layer, red.clone());
    manager.save_color_settings("user", "board").unwrap();
    let before = std::sync::Arc::new(SettingsManager::new(directory.clone()).get_color_settings("user").values.colors.clone());
    assert_eq!(before.get(&layer), Some(&red), "the theme of the opening holds the red");
    manager.get_color_settings("user").values.set_color(layer, green.clone());
    manager.save_color_settings("user", "board").unwrap();
    let mut changed = SettingsManager::new(directory.clone());
    assert_eq!(changed.get_color_settings("user").values.get_color(layer), green, "the file holds the colour of the edit");
    crate::shell::layers_panel::colors::restore_user_theme_in(&mut manager, crate::shell::layers_panel::colors::USER, Some(&before)).unwrap();
    let mut restored = SettingsManager::new(directory.clone());
    assert_eq!(restored.get_color_settings("user").values.get_color(layer), red, "Cancel wrote the old colour back to the file");
    crate::shell::layers_panel::colors::restore_user_theme_in(&mut manager, crate::shell::layers_panel::colors::USER, None).unwrap();
    assert!(!file.exists(), "a theme file that the session made is removed");
    let _ = std::fs::remove_dir_all(&directory);
}
