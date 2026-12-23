

#[test]
fn the_override_item_colors_setting_is_written_into_the_user_theme_file_and_read_back() {
    use kelvin_engine::settings::settings_manager::SettingsManager;
    let directory = crate::test_ref::scratch("override-colors");
    let mut manager = SettingsManager::new(directory.clone());
    std::fs::create_dir_all(manager.color_settings_path()).unwrap();
    let file = manager.color_settings_path().join("user.json");
    assert!(!super::layers_panel::colors::read_override_item_colors(&mut manager), "without the theme file the setting is off");
    manager.add_new_color_settings("user").values.set_name("User");
    manager.save_color_settings("user", "board").unwrap();
    assert!(file.exists());
    assert!(!super::layers_panel::colors::read_override_item_colors(&mut manager));
    super::layers_panel::colors::write_override_item_colors(&mut manager, true).unwrap();
    let written = std::fs::read_to_string(&file).unwrap();
    assert!(written.contains("\"override_item_colors\": true"), "{written}");
    let mut again = SettingsManager::new(directory.clone());
    assert!(super::layers_panel::colors::read_override_item_colors(&mut again), "a new run reads the setting from the file");
    super::layers_panel::colors::write_override_item_colors(&mut again, false).unwrap();
    assert!(std::fs::read_to_string(&file).unwrap().contains("\"override_item_colors\": false"));
    let _ = std::fs::remove_dir_all(&directory);
}
