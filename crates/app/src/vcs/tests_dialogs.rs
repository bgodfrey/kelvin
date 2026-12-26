use std::path::{Path, PathBuf};

use kelvin_engine::core::{VcsProject, vcs_call};
use rune::TextEdit;
use serde_json::json;

use super::Section;
use crate::shell::State;
use crate::shell::open;

use crate::test_ref::pic_project as pic_path;

fn project_copy(name: &str) -> Option<PathBuf> {
    let source = Path::new(pic_path()).parent().filter(|source| source.is_dir())?;
    let directory = crate::test_ref::scratch(&format!("vcs-{name}"));
    for entry in std::fs::read_dir(source).unwrap().filter_map(Result::ok).filter(|entry| entry.path().is_file()) {
        std::fs::copy(entry.path(), directory.join(entry.file_name())).unwrap();
    }
    Some(directory)
}

fn opened(directory: &Path) -> State {
    let mut s = State::blank();
    s.install(open::open(&directory.join("pic_programmer.kicad_pro"), s.look(), None).unwrap());
    s
}

fn settle(s: &mut State) {
    for _ in 0..600 {
        if s.vcs.job.is_none() {
            return;
        }
        if !s.vcs_take() {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
    panic!("the version control job did not finish");
}

fn run(s: &mut State, name: &'static str, args: serde_json::Value) {
    s.vcs_run(name, args, "Working");
    settle(s);
}

fn started(name: &str) -> (PathBuf, State) {
    let directory = project_copy(name).unwrap();
    let mut s = opened(&directory);
    settle(&mut s);
    run(&mut s, "vcs.init", json!({}));
    s.vcs_open_section(Section::Changes);
    s.vcs_refresh();
    settle(&mut s);
    (directory, s)
}

fn log(s: &State) -> serde_json::Value {
    let project = VcsProject::of(s.engine.as_ref().unwrap());
    vcs_call(Some(&project), "vcs.log", &json!({ "limit": 10 })).unwrap()
}

#[test]
fn the_commit_dialog_commits_the_chosen_files_with_the_message_and_the_author_that_were_typed() {
    let (directory, mut s) = started("commit");
    std::fs::write(directory.join("assembly.md"), "first line\n").unwrap();
    std::fs::write(directory.join("notes.md"), "left out\n").unwrap();
    s.vcs_refresh();
    settle(&mut s);
    let changes = s.vcs.info.as_ref().unwrap().changes.clone();
    assert!(changes.iter().any(|change| change.path == "assembly.md" && change.status == "New"));
    assert!(changes.iter().any(|change| change.path == "notes.md"));

    assert_eq!(s.vcs.commit_block(), Some("Commit message cannot be empty"));
    s.vcs.message = TextEdit::new("Add the assembly notes");
    s.vcs.toggled = changes.iter().map(|change| (change.path.clone(), false)).collect();
    assert_eq!(s.vcs.commit_block(), Some("Select at least one file to commit"));
    s.vcs.toggled.insert("assembly.md".into(), true);
    assert_eq!(s.vcs.commit_block(), None);
    s.vcs.author = TextEdit::new("Ada Lovelace <ada@example.com>");

    s.vcs_commit();
    settle(&mut s);

    let log = log(&s);
    let first = &log["commits"][0];
    assert_eq!(first["message"].as_str().unwrap().trim(), "Add the assembly notes");
    assert!(first["author"].as_str().unwrap().contains("Ada Lovelace"), "{first}");
    let info = s.vcs.info.as_ref().unwrap();
    assert!(info.changes.iter().all(|change| change.path != "assembly.md"), "the chosen file is committed");
    assert!(info.changes.iter().any(|change| change.path == "notes.md"), "the file that was not chosen stays a change");
    assert_eq!(s.vcs.message.text, "", "the message clears after the commit");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn files_that_kelvins_own_git_job_writes_are_reloaded_and_never_blamed_on_another_program() {
    let (directory, s) = started("own-write");
    let git = |args: &[&str]| assert!(std::process::Command::new("git").arg("-C").arg(&directory).args(["-c", "user.name=a", "-c", "user.email=a@b"]).args(args).output().unwrap().status.success(), "{args:?}");
    let board = directory.join("pic_programmer.kicad_pcb");
    let titled = |path: &Path| std::fs::read_to_string(path).unwrap().contains("(title \"theirs\")");
    git(&["add", "--", "*.kicad_*"]);
    git(&["commit", "-qm", "ours"]);
    git(&["branch", "-M", "ours"]);
    git(&["checkout", "-qb", "theirs"]);
    let mut theirs = kelvin_engine::core::Engine::open(&directory.join("pic_programmer.kicad_pro")).unwrap();
    theirs.apply_batch(&[kelvin_engine::core::Call { command: "board.set_page_settings".into(), args: json!({ "title": "theirs" }) }]).unwrap();
    theirs.save().unwrap();
    git(&["commit", "-qam", "theirs"]);
    git(&["checkout", "-q", "ours"]);
    drop(s);
    let mut s = opened(&directory);
    settle(&mut s);

    s.vcs_run("vcs.switch", json!({ "name": "theirs" }), "Switching");
    for _ in 0..600 {
        if titled(&board) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(titled(&board) && s.vcs.job.is_some());
    crate::shell::workspace::poll(&mut s, 10.0);
    assert!(!s.confirm.is_open(), "asked while the git job still ran");
    settle(&mut s);
    crate::shell::workspace::poll(&mut s, 20.0);
    assert!(!s.confirm.is_open(), "asked after the reload");
    assert!(s.engine.as_ref().unwrap().design().render(kelvin_engine::core::DocId::Board).contains("(title \"theirs\")"));
    let _ = std::fs::remove_dir_all(&directory);
}
