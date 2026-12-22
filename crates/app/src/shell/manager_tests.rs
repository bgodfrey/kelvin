use std::path::Path;

use super::keymap::Action;
use super::State;
use super::palette::menu::Row;
use crate::project_manager::Files;
use crate::project_manager::files::{TreePick, context_menu, pick};
use crate::vcs::Info;
use crate::test_ref::pic_project as pic_path;


fn labels(rows: &[Row]) -> Vec<String> {
    rows.iter()
        .map(|row| match row {
            Row::Item { label, disabled, .. } => format!("{label}{}", if disabled.is_some() { " (off)" } else { "" }),
            Row::Separator => "-".into(),
            Row::Submenu { title, .. } => format!("{title} >"),
            Row::Project(project) => project.title.clone(),
            Row::Heading(title) => (*title).to_owned(),
        })
        .collect()
}


#[test]
fn the_tree_follows_the_folder_of_the_project_once_a_second_and_ignores_the_history_folder() {
    let directory = crate::test_ref::scratch("tree-watch-test");
    std::fs::create_dir_all(directory.join(".history")).unwrap();
    std::fs::write(directory.join("demo.kicad_pro"), "{}").unwrap();
    std::fs::write(directory.join("a.txt"), "a").unwrap();
    let mut files = Files::load(&directory.join("demo.kicad_pro"));
    let names = |files: &Files| -> Vec<String> { files.rows.iter().map(|row| row.item.path.file_name().unwrap().to_string_lossy().into_owned()).collect() };
    assert!(!names(&files).contains(&"b.txt".to_owned()));
    assert_eq!(files.watcher_info().is_some(), cfg!(windows), "only KiCad on Windows names the watcher");
    assert!(!files.changed(10.0), "nothing changed");
    std::fs::write(directory.join("b.txt"), "b").unwrap();
    assert!(!files.changed(10.5), "the folder is looked at once a second");
    assert!(files.changed(11.0), "a new file changes the tree");
    assert!(names(&files).contains(&"b.txt".to_owned()));
    std::fs::write(directory.join(".history").join("backup.zip"), "z").unwrap();
    assert!(!files.changed(12.5), "a change below .history is no change of the tree");
    std::fs::remove_file(directory.join("a.txt")).unwrap();
    assert!(files.changed(14.0), "a deleted file changes the tree");
    assert!(!names(&files).contains(&"a.txt".to_owned()));
    let _ = std::fs::remove_dir_all(&directory);
}


#[test]
fn the_project_tree_menu_offers_the_rows_that_kicad_allows_for_each_kind_and_renames_and_creates_in_the_folder() {
    let directory = crate::test_ref::scratch("tree-ops-test");
    std::fs::create_dir_all(directory.join("out")).unwrap();
    std::fs::write(directory.join("demo.kicad_pro"), "{}").unwrap();
    std::fs::write(directory.join("notes.txt"), "a").unwrap();
    std::fs::write(directory.join("plot.pdf"), "a").unwrap();
    let project = directory.join("demo.kicad_pro");
    let mut s = State::blank();
    s.vcs.info = Some(Info { git_off: true, ..Info::default() });
    s.manager.files = Some(Files::load(&project));
    let delete = if cfg!(target_os = "windows") { "Delete" } else { "Move to Trash" };
    let words = |s: &mut State, name: &str| {
        context_menu(s, &directory.join(name), [10.0, 10.0]);
        labels(&s.palette.menu.as_ref().expect("the row has a menu").rows)
    };
    assert_eq!(words(&mut s, "notes.txt"), ["Edit in a Text Editor", "Rename File...", "-", delete]);
    assert_eq!(words(&mut s, "plot.pdf"), ["Rename File...", "-", delete], "a pdf has no text editor row");
    let open_folder = if cfg!(target_os = "macos") { "Open Folder in Finder" } else { "Open Folder in File Explorer" };
    assert_eq!(words(&mut s, "out"), ["New Folder\u{2026}", open_folder], "a folder is not renamed or deleted");

    pick(&mut s, &TreePick::Rename(directory.join("notes.txt")));
    s.manager.entry = rune::TextEdit::new("readme.txt");
    crate::project_manager::tree_ops::commit_name(&mut s);
    assert!(s.manager.prompt.is_none() && directory.join("readme.txt").exists() && !directory.join("notes.txt").exists());

    pick(&mut s, &TreePick::Rename(directory.join("readme.txt")));
    s.manager.entry = rune::TextEdit::new("readme.md");
    crate::project_manager::tree_ops::commit_name(&mut s);
    assert!(s.manager.prompt.is_some() && s.manager.entry_error.as_deref().is_some_and(|e| e.starts_with("Changing file extension")), "a new extension is asked once");
    crate::project_manager::tree_ops::commit_name(&mut s);
    assert!(s.manager.prompt.is_none() && directory.join("readme.md").exists());

    pick(&mut s, &TreePick::NewDirectory(directory.join("out")));
    s.manager.entry = rune::TextEdit::new("svg");
    crate::project_manager::tree_ops::commit_name(&mut s);
    assert!(directory.join("out").join("svg").is_dir());
    pick(&mut s, &TreePick::NewDirectory(directory.join("out")));
    s.manager.entry = rune::TextEdit::new("svg");
    crate::project_manager::tree_ops::commit_name(&mut s);
    assert!(s.manager.entry_error.is_some() && s.manager.prompt.is_some(), "a directory that exists keeps the question open");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn run_jobs_runs_the_jobset_of_the_tree_and_names_the_result_or_the_failure() {
    let directory = crate::test_ref::scratch("run-jobs-test");
    std::fs::write(directory.join("demo.kicad_pro"), "{}").unwrap();
    let write = |command: &str| {
        let job = serde_json::json!({ "id": "say", "type": "special_execute", "description": "", "settings": { "command": command, "ignore_exit_code": false, "record_output": true } });
        let jobset = serde_json::json!({ "jobs": [job], "meta": { "version": 1 }, "outputs": [{ "id": "dest", "type": "folder", "description": "", "only": [], "settings": { "output_path": "out/" } }] });
        std::fs::write(directory.join("run.kicad_jobset"), jobset.to_string()).unwrap();
    };
    let mut s = State::blank();
    s.manager.files = Some(Files::load(&directory.join("demo.kicad_pro")));
    write("echo hello jobset");
    pick(&mut s, &TreePick::RunJobs(directory.join("run.kicad_jobset")));
    assert_eq!(s.ui.toasts.last().map(|t| t.detail.as_str()), Some("1 jobs succeeded, 0 job failed"));
    assert!(directory.join("out/say.log").is_file(), "the destination holds the output of the job");
    write("exit 3");
    pick(&mut s, &TreePick::RunJobs(directory.join("run.kicad_jobset")));
    let Some(crate::project_manager::Prompt::Failed { title, message }) = &s.manager.prompt else { panic!("a failed run shows its report") };
    assert_eq!(title, "Not done");
    assert!(message.starts_with("0 jobs succeeded, 1 job failed"), "{message}");
    let _ = std::fs::remove_dir_all(&directory);
}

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

#[test]
fn a_run_keeps_the_result_and_the_messages_of_each_job_for_the_log_of_its_destination() {
    let directory = crate::test_ref::scratch("run-log-test");
    std::fs::write(directory.join("demo.kicad_pro"), "{}").unwrap();
    let write = |command: &str| {
        let job = serde_json::json!({ "id": "say", "type": "special_execute", "description": "", "settings": { "command": command, "ignore_exit_code": false, "record_output": true } });
        let jobset = serde_json::json!({ "jobs": [job], "meta": { "version": 1 }, "outputs": [{ "id": "dest", "type": "folder", "description": "", "only": [], "settings": { "output_path": "out/" } }] });
        std::fs::write(directory.join("run.kicad_jobset"), jobset.to_string()).unwrap();
    };
    let mut s = State::blank();
    s.manager.files = Some(Files::load(&directory.join("demo.kicad_pro")));
    let path = directory.join("run.kicad_jobset");
    write("echo hello jobset");
    pick(&mut s, &TreePick::RunJobs(path.clone()));
    let [(logged, destination)] = s.manager.run_logs.as_slice() else { panic!("one destination ran") };
    assert_eq!((logged, destination.id.as_str(), destination.jobs.len()), (&path, "dest", 1));
    assert!(destination.jobs[0].success && destination.jobs[0].id == "say");
    write("exit 3");
    pick(&mut s, &TreePick::RunJobs(path.clone()));
    let [(_, destination)] = s.manager.run_logs.as_slice() else { panic!("the run replaces the log of its destination") };
    assert!(!destination.jobs[0].success, "the failed job is marked");
    crate::project_manager::jobset::open(&mut s, &path);
    crate::project_manager::jobset::toggle_log(&mut s, "dest");
    let editor = s.manager.editor.as_ref().expect("the jobset is open");
    assert!(editor.log.is_some());
    let _ = std::fs::remove_dir_all(&directory);
}

