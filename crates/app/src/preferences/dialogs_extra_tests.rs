
use crate::shell::State;

#[test]
fn preferences_stay_open_when_a_settings_file_cannot_be_written() {
    let mut s = State::blank();
    s.open_preferences();
    s.preferences
        .as_mut()
        .unwrap()
        .put(super::pages::File::Common, "environment.vars.KELVIN_S1E_TEST", serde_json::Value::String("kept".into()));
    let dir = crate::test_ref::scratch("preferences-blocked");
    let blocked = dir.join("kicad_common.json");
    std::fs::create_dir_all(&blocked).unwrap();
    s.preferences_ok_in(Some(&dir));
    assert!(s.preferences.is_some(), "the dialog stays open with the values");
    let said = s.preferences.as_ref().and_then(|p| p.failed.as_deref()).expect("the dialog names the failure");
    assert!(said.contains("kicad_common.json"), "{said}");
    std::fs::remove_dir(&blocked).unwrap();
    s.preferences_ok_in(Some(&dir));
    assert!(s.preferences.is_none(), "OK closes once the folder is writable");
    assert!(dir.join("kicad_common.json").is_file());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn switching_updates_off_in_the_preferences_stops_the_running_download_even_when_the_setting_cannot_be_saved() {
    let mut s = State::blank();
    s.open_preferences();
    s.preferences.as_mut().unwrap().updates = false;
    let stop = crate::update_notice::automatic_download_for_tests(&mut s.updates);
    let dir = crate::test_ref::scratch("preferences-updates-unsaved");
    let _held = crate::kelvin_json::lock_for_tests(&dir);
    s.preferences_ok_in(Some(&dir));
    assert!(!dir.join("kelvin.json").exists(), "the setting could not be written while another Kelvin held the file");
    assert!(stop.load(std::sync::atomic::Ordering::SeqCst), "the window still stops what the user switched off");
    let _ = std::fs::remove_dir_all(&dir);
}
