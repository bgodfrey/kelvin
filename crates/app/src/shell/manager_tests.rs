use std::path::Path;

use super::keymap::Action;
use super::State;
use crate::test_ref::pic_project as pic_path;

#[test]
fn a_test_run_cannot_resolve_or_write_the_users_kicad_settings() {
    let _ = State::blank();
    assert!(kelvin_engine::project::user_settings_protected());
    if std::env::var_os("KICAD_CONFIG_HOME").is_none_or(|home| home.is_empty()) {
        assert_eq!(kelvin_engine::project::user_settings_dir(), None);
        assert!(!kelvin_engine::project::history::ManagerSettings::load().push_project(Path::new(pic_path())), "a protected run writes no file history");
        let history = kelvin_engine::settings::settings_manager::calculate_user_settings_path(kelvin_engine::settings::settings_manager::Platform::current(), &|name| std::env::var(name).ok(), true, true);
        assert!(history.starts_with(std::env::temp_dir()), "the settings path of a protected run is a scratch folder: {history:?}");
    }
}

fn git(dir: &Path, args: &[&str]) {
    let status = std::process::Command::new("git").current_dir(dir).args(["-c", "user.name=t", "-c", "user.email=t@example.com"]).args(args).status().expect("git runs");
    assert!(status.success(), "git {args:?}");
}

#[test]
fn cloning_a_local_repository_opens_its_first_project_and_a_failed_clone_leaves_the_pane_with_the_error() {
    let source = crate::test_ref::scratch("source");
    let project = source.join("boards").join("amp");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("amp.kicad_pro"), "{}").unwrap();
    git(&source, &["init", "-q"]);
    git(&source, &["add", "-A"]);
    git(&source, &["commit", "-q", "-m", "first"]);
    let place = crate::test_ref::scratch("place");
    let mut s = State::blank();
    s.run(Action::CloneProject);
    s.manager.folder = rune::TextEdit::new(place.display().to_string());
    s.manager.cloning.url = rune::TextEdit::new(source.to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/"));
    s.manager.cloning.kind = Some(2);
    s.manager.cloning.name = rune::TextEdit::new("amp-clone");
    crate::project_manager::repository::start(&mut s);
    assert_eq!(s.manager.cloning.error, None);
    assert_eq!(s.manager.project(), Some(place.join("amp-clone").join("boards").join("amp").join("amp.kicad_pro").as_path()));
    assert!(place.join("amp-clone").join("boards").join("amp").join("amp.kicad_pro").is_file());

    let mut s = State::blank();
    s.run(Action::CloneProject);
    s.manager.folder = rune::TextEdit::new(place.display().to_string());
    s.manager.cloning.url = rune::TextEdit::new(source.to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/"));
    s.manager.cloning.kind = Some(2);
    s.manager.cloning.name = rune::TextEdit::new("amp-clone");
    crate::project_manager::repository::start(&mut s);
    assert_eq!(s.manager.cloning.error.as_deref(), Some("The selected folder is not empty. Choose an empty folder."));
    assert!(s.manager.project().is_none());

    s.manager.cloning.name = rune::TextEdit::new("missing-source");
    s.manager.cloning.url = rune::TextEdit::new(place.join("no-such-repository").to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/"));
    crate::project_manager::repository::start(&mut s);
    assert!(s.manager.cloning.error.is_some() && s.manager.project().is_none());
    let _ = std::fs::remove_dir_all(&source);
    let _ = std::fs::remove_dir_all(&place);
}
