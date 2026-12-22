use std::path::Path;

use kelvin_engine::settings::eeschema_settings::new_eeschema_settings;
use kelvin_engine::settings::layer_ids::F_CU;
use kelvin_engine::settings::pcbnew_settings::new_pcbnew_settings;

use crate::shell::State;
use crate::theme::LayerPalette;

fn write_theme(dir: &Path, stem: &str, name: &str) {
    std::fs::create_dir_all(dir.join("colors")).unwrap();
    let theme = format!("{{\"meta\":{{\"name\":\"{name}\",\"version\":5}},\"board\":{{\"copper\":{{\"f\":\"rgb(1, 2, 3)\"}}}}}}");
    std::fs::write(dir.join("colors").join(format!("{stem}.json")), theme).unwrap();
}

fn write_setting(dir: &Path, file: &str, theme: &str) {
    std::fs::write(dir.join(file), format!("{{\"appearance\":{{\"color_theme\":\"{theme}\"}}}}")).unwrap();
}

fn started_in(dir: &Path) -> State {
    let mut s = State::blank();
    let mut pcbnew = new_pcbnew_settings();
    pcbnew.load_from_file(Some(dir)).ok();
    let mut eeschema = new_eeschema_settings();
    eeschema.load_from_file(Some(dir)).ok();
    *s.ui.pcbnew = pcbnew.values;
    *s.ui.eeschema = eeschema.values;
    s.apply_saved_theme(dir);
    s
}

fn front_copper(s: &State) -> [u8; 3] {
    let color = s.board_theme().expect("a theme file is shown").get(&F_CU).expect("the theme has F.Cu").clone();
    [color.r, color.g, color.b].map(|channel| (channel * 255.0).round() as u8)
}

#[test]
fn a_start_shows_the_theme_that_the_settings_name() {
    const CHILD: &str = "KELVIN_SAVED_THEME_FOLDER";
    if let Some(config) = std::env::var_os(CHILD).map(std::path::PathBuf::from) {
        let dir = config.join("10.0");
        write_theme(&dir, "mytheme", "My Theme");
        write_setting(&dir, "pcbnew.json", "mytheme");
        crate::dialogs::persist_in_tests();
        let started = || {
            let mut s = State::blank();
            s.load_app_settings();
            s
        };
        let s = started();
        assert_eq!((s.ui.layer_colors, s.ui.user_theme_file.as_str()), (LayerPalette::User, "mytheme"));
        assert_eq!(front_copper(&s), [1, 2, 3]);
        write_setting(&dir, "pcbnew.json", "_builtin_default");
        write_setting(&dir, "eeschema.json", "mytheme");
        assert_eq!(started().ui.user_theme_file, "mytheme", "a theme that only the schematic names is shown");
        write_setting(&dir, "pcbnew.json", "_builtin_classic");
        assert_eq!(started().ui.layer_colors, LayerPalette::KiCadClassic);
        return;
    }
    let config = crate::test_ref::scratch("theme-at-start");
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "shell::saved_theme::tests::a_start_shows_the_theme_that_the_settings_name"])
        .env(CHILD, &config)
        .env("KICAD_CONFIG_HOME", &config)
        .output()
        .expect("the child test run starts");
    let report = String::from_utf8_lossy(&output.stdout).into_owned() + &String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success() && report.contains("1 passed"), "the child run proves it: {report}");
}

#[test]
fn the_default_name_alone_keeps_the_colors_of_kelvin_and_a_lost_theme_keeps_its_name() {
    let dir = crate::test_ref::scratch("theme-default");
    assert_eq!(started_in(&dir).ui.layer_colors, LayerPalette::Kelvin);
    write_setting(&dir, "pcbnew.json", "_builtin_default");
    assert_eq!(started_in(&dir).ui.layer_colors, LayerPalette::Kelvin);
    write_setting(&dir, "pcbnew.json", "gone");
    let before = std::fs::read(dir.join("pcbnew.json")).unwrap();
    assert_eq!(started_in(&dir).ui.layer_colors, LayerPalette::Kelvin);
    assert_eq!(std::fs::read(dir.join("pcbnew.json")).unwrap(), before);
    assert!(!dir.join("colors").join("gone.json").exists());
}

#[test]
fn a_theme_saved_in_preferences_is_there_after_a_restart() {
    let dir = crate::test_ref::scratch("theme-saved");
    write_theme(&dir, "mytheme", "My Theme");
    let mut s = State::blank();
    s.ui.theme_files = crate::shell::layers_panel::colors::theme_files(Some(dir.to_path_buf()));
    let restart = |s: &mut State, choose: &dyn Fn(&mut State)| {
        s.open_preferences();
        s.ui.theme_files = crate::shell::layers_panel::colors::theme_files(Some(dir.to_path_buf()));
        choose(s);
        s.preferences_ok_in(Some(&dir));
        started_in(&dir)
    };
    let themed = restart(&mut s, &|s| s.preferences_theme_file("mytheme"));
    assert_eq!((themed.ui.layer_colors, themed.ui.user_theme_file.as_str()), (LayerPalette::User, "mytheme"));
    assert_eq!(restart(&mut s, &|s| s.preferences_theme(LayerPalette::KiCad)).ui.layer_colors, LayerPalette::KiCad);
    assert_eq!(restart(&mut s, &|s| s.preferences_theme(LayerPalette::KiCadClassic)).ui.layer_colors, LayerPalette::KiCadClassic);
    assert_eq!(restart(&mut s, &|s| s.preferences_theme(LayerPalette::Kelvin)).ui.layer_colors, LayerPalette::Kelvin);
}
