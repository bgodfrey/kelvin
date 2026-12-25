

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
