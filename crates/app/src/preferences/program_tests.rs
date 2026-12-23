use super::pages::{File, PAGES};
use crate::shell::State;

static PACKAGES: std::sync::LazyLock<usize> = std::sync::LazyLock::new(|| PAGES.iter().position(|page| page.title == "Packages and Updates").expect("the page exists"));

fn opened(page: usize) -> State {
    let mut s = State::blank();
    s.open_preferences();
    s.preferences_page(page);
    s
}

fn row(page: usize, label: &str) -> usize {
    PAGES[page].rows.iter().position(|row| row.label() == Some(label)).unwrap_or_else(|| panic!("the page has no row {label}"))
}

fn kicad(s: &State, path: &str) -> Option<serde_json::Value> {
    s.preferences.as_ref().unwrap().kicad.doc.get_json(path).cloned()
}

#[test]
fn the_kelvin_update_check_is_kelvins_own_switch_and_never_the_setting_of_kicad() {
    let mut s = opened(*PACKAGES);
    assert!(!s.preferences.as_ref().unwrap().updates, "unanswered means off");
    s.preferences_toggle(*PACKAGES, row(*PACKAGES, "Check for Kelvin updates on startup"));
    let preferences = s.preferences.as_ref().unwrap();
    assert!(preferences.updates);
    assert!(!preferences.touched[File::Kicad as usize], "the kicad file is not written for it");
    assert_eq!(kicad(&s, "system.check_for_kicad_updates"), Some(true.into()), "KiCad keeps its own switch");
}
