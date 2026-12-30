use std::path::{Path, PathBuf};

use kelvin_engine::core::{VcsProject, vcs_call};
use kelvin_engine::vcs::Git;
use kelvin_engine::vcs::review::Review;
use rune::TextEdit;
use serde_json::{Value, json};

use super::Section;
use super::clash::Keep;
use super::compare::{Draft, End, Mode, Tab};
use crate::shell::{State, View};
use kelvin_engine::vcs::diff::Status;

const AUTHOR: (&str, &str) = ("Ada Lovelace", "ada@example.com");

fn prepare(s: &mut State, name: &str, args: Value) {
    if let Some(project) = s.engine.as_ref().map(VcsProject::of)
        && let Err(error) = vcs_call(Some(&project), name, &args)
    {
        eprintln!("kelvin: scene set-up {name}: {error}");
    }
    s.vcs_refresh();
}

fn open(s: &mut State, section: Section) {
    prepare(s, "vcs.history_snapshot", json!({ "title": "Manual snapshot" }));
    if let Some(info) = s.vcs.info.as_mut() {
        info.author_name = AUTHOR.0.to_owned();
        info.author_email = AUTHOR.1.to_owned();
        if !info.remote_url.is_empty() {
            info.remote_url = "https://example.com/team/programmer-board.git".to_owned();
            info.connection = "https".to_owned();
            info.remote_user = "ada".to_owned();
        }
    }
    s.vcs.author = TextEdit::new(format!("{} <{}>", AUTHOR.0, AUTHOR.1));
    s.vcs_open_section(section);
    s.vcs.pref_name = TextEdit::new(AUTHOR.0);
    s.vcs.pref_email = TextEdit::new(AUTHOR.1);
}

pub fn changes(s: &mut State) {
    open(s, Section::Changes);
}

pub fn ready(s: &mut State) {
    open(s, Section::Changes);
    let paths = s.vcs.info.iter().flat_map(|info| &info.changes).map(|change| change.path.clone());
    s.vcs.toggled = paths.map(|path| (path, true)).collect();
    s.vcs.message = TextEdit::new("Move the programming header to the board edge");
}

pub fn clean(s: &mut State) {
    let has_repo = s
        .engine
        .as_ref()
        .is_some_and(|engine| engine.design().dir.join(".git").exists());
    if !has_repo {
        prepare(s, "vcs.init", json!({}));
    }
    open(s, Section::Changes);
    let paths: Vec<String> = s.vcs.info.iter().flat_map(|info| &info.changes).map(|change| change.path.clone()).collect();
    prepare(s, "vcs.commit", json!({ "paths": paths, "message": "Route the programming header" }));
}

pub fn amend(s: &mut State) {
    open(s, Section::Changes);
    s.vcs_set_amend(true);
}

pub fn branches(s: &mut State) {
    open(s, Section::Branches);
}

pub fn branches_chosen(s: &mut State) {
    open(s, Section::Branches);
    let other = s.vcs.info.iter().flat_map(|info| &info.all_branches).find(|branch| branch.name != s.vcs.new_branch.text).map(|branch| &branch.name);
    if let Some(name) = other {
        s.vcs.new_branch = TextEdit::new(name);
    }
}

pub fn branch_new(s: &mut State) {
    open(s, Section::Branches);
    s.vcs.naming = Some(TextEdit::new("rev-c"));
}

pub fn history_selected(s: &mut State) {
    open(s, Section::Changes);
    s.vcs.selected_snapshot = s.vcs.info.iter().flat_map(|info| &info.snapshots).next().map(|snapshot| snapshot.hash.clone());
}

pub fn remote(s: &mut State) {
    open(s, Section::Remote);
}

pub fn none(s: &mut State) {
    let has_repo = s.engine.as_ref().is_some_and(|engine| engine.design().dir.join(".git").exists());
    if has_repo {
        prepare(s, "vcs.remove", json!({ "delete_history": true }));
    }
    s.vcs.open = true;
}

pub fn error(s: &mut State) {
    open(s, Section::Changes);
    s.vcs_run("vcs.push", json!({}), "Pushing");
}

fn git(at: &Path, args: &[&str]) -> String {
    let mut full = vec!["-c", "user.name=Ada", "-c", "user.email=ada@example.com", "-c", "commit.gpgsign=false"];
    full.extend(args);
    Git::new(at).run(&full).unwrap_or_else(|error| {
        eprintln!("kelvin: scene set-up: {error}");
        String::new()
    })
}

fn refused_push(s: &mut State, rewritten: bool) {
    clean(s);
    let Some(work) = s.engine.as_ref().map(|engine| engine.design().dir.clone()) else { return };
    let root = std::env::temp_dir().join(format!("kelvin-scene-push-{}-{rewritten}", std::process::id()));
    let (bare, other) = (root.join("board.git"), root.join("other"));
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::create_dir_all(&bare);
    let branch = git(&work, &["symbolic-ref", "--short", "HEAD"]);
    git(&bare, &["init", "-q", "--bare", "-b", branch.trim()]);
    prepare(s, "vcs.remote", json!({ "url": bare.to_string_lossy().replace('\\', "/"), "type": "local" }));
    prepare(s, "vcs.push", json!({}));
    if rewritten {
        git(&work, &["commit", "-q", "--allow-empty", "-m", "Label the header"]);
        prepare(s, "vcs.push", json!({}));
        git(&work, &["commit", "-q", "--amend", "--allow-empty", "-m", "Label the programming header"]);
    } else {
        git(&root, &["clone", "-q", "board.git", "other"]);
        git(&other, &["commit", "-q", "--allow-empty", "-m", "Widen the power tracks"]);
        git(&other, &["push", "-q", "origin", "HEAD"]);
        git(&work, &["commit", "-q", "--allow-empty", "-m", "Label the programming header"]);
    }
    s.vcs_run("vcs.push", json!({}), "Pushing");
}

pub fn pull_first(s: &mut State) {
    refused_push(s, false);
}

pub fn force_push(s: &mut State) {
    refused_push(s, true);
}

fn moved(folder: &Path, by_mm: [f64; 2]) {
    let board = std::fs::read_dir(folder).ok().into_iter().flatten().flatten().map(|entry| entry.path()).find(|path| path.extension().is_some_and(|extension| extension == "kicad_pcb"));
    let Some((board, text)) = board.and_then(|board| Some((board.clone(), std::fs::read_to_string(board).ok()?))) else { return };
    let Ok(root) = kelvin_engine::sexpr::parse(&text) else { return };
    let places: Vec<_> = root.children().filter(|child| child.name() == "footprint").filter_map(|footprint| footprint.child("at")).take(2).collect();
    let mut out = text.clone();
    for at in places.into_iter().rev() {
        let moved = |index: usize, by: f64| at.atom(index).and_then(|atom| Some((atom.start..atom.start + atom.raw.len(), format!("{}", atom.raw.parse::<f64>().ok()? + by))));
        for (span, value) in [moved(1, by_mm[1]), moved(0, by_mm[0])].into_iter().flatten() {
            out.replace_range(span, &value);
        }
    }
    if let Err(error) = std::fs::write(&board, out) {
        eprintln!("kelvin: scene set-up: {error}");
    }
}

pub fn pull_clash(s: &mut State) {
    clean(s);
    let Some(work) = s.engine.as_ref().map(|engine| engine.design().dir.clone()) else { return };
    let root = std::env::temp_dir().join(format!("kelvin-scene-clash-{}", std::process::id()));
    let (bare, other) = (root.join("board.git"), root.join("other"));
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::create_dir_all(&bare);
    let branch = git(&work, &["symbolic-ref", "--short", "HEAD"]);
    git(&bare, &["init", "-q", "--bare", "-b", branch.trim()]);
    prepare(s, "vcs.remote", json!({ "url": bare.to_string_lossy().replace('\\', "/"), "type": "local" }));
    prepare(s, "vcs.push", json!({}));
    git(&root, &["clone", "-q", "board.git", "other"]);
    moved(&other, [3.0, 0.0]);
    git(&other, &["commit", "-q", "-am", "Move the connectors right"]);
    git(&other, &["push", "-q", "origin", "HEAD"]);
    moved(&work, [0.0, 3.0]);
    git(&work, &["commit", "-q", "-am", "Move the connectors down"]);
    s.vcs_run("vcs.pull", json!({}), "Pulling");
}

pub fn pull_joined(s: &mut State) {
    pull_clash(s);
    s.clash_keep_all(Keep::Theirs);
    s.clash_join();
}

pub fn dirty(s: &mut State) {
    open(s, Section::Changes);
    s.doc.dirty = true;
}

fn typed_remote(s: &mut State, address: &str, user: &str) {
    open(s, Section::Remote);
    s.vcs.remote_url = TextEdit::new(address);
    s.vcs.remote_user = TextEdit::new(user);
    s.vcs.remote_kind = None;
    s.vcs_check_key();
}

pub fn remote_https(s: &mut State) {
    typed_remote(s, "https://git.example.com/team/programmer-board.git", "ada");
    s.vcs.remote_password = TextEdit::new("ghp_example_token");
}

pub fn remote_https_user_missing(s: &mut State) {
    typed_remote(s, "https://git.example.com/team/programmer-board.git", "");
    s.vcs.remote_password = TextEdit::new("ghp_example_token");
}

pub fn remote_ssh(s: &mut State) {
    typed_remote(s, "git@git.example.com:team/programmer-board.git", "");
    s.vcs.remote_key = TextEdit::new("");
    s.vcs_check_key();
}

pub fn remote_ssh_missing_key(s: &mut State) {
    typed_remote(s, "git@git.example.com:team/programmer-board.git", "");
    let key = std::env::temp_dir()
        .join("kelvin-scene-no-key")
        .join("id_ed25519");
    s.vcs.remote_key = TextEdit::new(key.to_string_lossy().replace('\\', "/"));
    s.vcs_check_key();
}

pub fn remote_ssh_encrypted_key(s: &mut State) {
    let key = std::env::temp_dir().join(format!("kelvin-scene-key-{}", std::process::id()));
    let text = "-----BEGIN RSA PRIVATE KEY-----\nProc-Type: 4,ENCRYPTED\nDEK-Info: AES-128-CBC,00\n\nAAAA\n-----END RSA PRIVATE KEY-----\n";
    if let Err(error) = std::fs::write(&key, text) {
        eprintln!("kelvin: scene set-up key: {error}");
    }
    typed_remote(s, "git@git.example.com:team/programmer-board.git", "");
    s.vcs.remote_key = TextEdit::new(key.to_string_lossy().replace('\\', "/"));
    s.vcs_check_key();
    let _ = std::fs::remove_file(&key);
}

pub fn remote_local(s: &mut State) {
    let path = s.engine.as_ref().map_or_else(
        || PathBuf::from("remote.git"),
        |engine| {
            let dir = &engine.design().dir;
            dir.parent().map_or_else(|| dir.join("remote.git"), |parent| parent.join("remote.git"))
        },
    );
    typed_remote(s, &path.to_string_lossy().replace('\\', "/"), "");
}

pub fn preferences(s: &mut State) {
    open(s, Section::Preferences);
    s.vcs.repositories = vec![
        kelvin_engine::vcs::Repository { name: "git@git.example.com:team/programmer-board.git".into(), path: "git@git.example.com:team/programmer-board.git".into(), auth_type: "ssh".into(), username: "git".into(), ssh_path: "C:/Users/ada/.ssh/id_ecdsa".into(), active: true },
        kelvin_engine::vcs::Repository { name: "https://example.com/team/shared-parts.git".into(), path: "https://example.com/team/shared-parts.git".into(), auth_type: "password".into(), username: "ada".into(), ssh_path: String::new(), active: true },
    ];
}

pub fn repository_edit(s: &mut State) {
    preferences(s);
    s.vcs_repository_form(Some(0));
}

pub fn repository_add_problem(s: &mut State) {
    preferences(s);
    s.vcs_repository_form(None);
    if let Some(form) = s.vcs.repository_form.as_mut() {
        form.path = TextEdit::new("https://example.com/team/shared-parts.git");
    }
    s.vcs_repository_save();
}

pub fn preferences_own_author(s: &mut State) {
    open(s, Section::Preferences);
    s.vcs.prefs.use_default_author = false;
}

pub fn preferences_bad_interval(s: &mut State) {
    open(s, Section::Preferences);
    s.vcs.pref_interval = TextEdit::new("90");
}

pub fn tracking_off(s: &mut State) {
    open(s, Section::Changes);
    if let Some(info) = s.vcs.info.as_mut() {
        *info = super::Info { git_off: true, ..super::Info::default() };
    }
}

pub fn integration_off(s: &mut State) {
    open(s, Section::Changes);
    if let Some(info) = s.vcs.info.as_mut() {
        *info = super::Info { integration_disabled: true, ..super::Info::default() };
    }
}

fn compared(s: &mut State, view: View) {
    s.ui.view = view;
    s.compare_open(None, None);
}

fn first_placed(s: &State, wanted: impl Fn(&kelvin_engine::vcs::diff::Diff, usize) -> bool) -> Option<usize> {
    let diff = s.compare()?.diff()?;
    (0..diff.entries.len()).find(|&at| diff.entries[at].area.is_some() && wanted(diff, at))
}

fn focus_on(s: &mut State, wanted: impl Fn(&kelvin_engine::vcs::diff::Diff, usize) -> bool) {
    if let Some(at) = first_placed(s, &wanted).or_else(|| first_placed(s, |_, _| true)) {
        s.compare_focus(at, false);
    }
}

pub fn compare_board(s: &mut State) {
    compared(s, View::Board);
}

pub fn compare_board_focus(s: &mut State) {
    compared(s, View::Board);
    focus_on(s, |diff, at| diff.entries[at].status == Status::Moved);
}

pub fn compare_board_swipe(s: &mut State) {
    compare_board_focus(s);
    s.compare_set_mode(Mode::Swipe);
}

pub fn compare_board_before(s: &mut State) {
    compare_board_focus(s);
    s.compare_set_mode(Mode::Before);
}

pub fn compare_board_buried(s: &mut State) {
    compared(s, View::Board);
    s.compare_set_mode(Mode::Before);
    focus_on(s, |diff, at| diff.entries[at].status != Status::Moved);
}

pub fn compare_board_menu(s: &mut State) {
    compared(s, View::Board);
    if let Some(compare) = s.vcs.compare.as_mut() {
        compare.menu = Some(End::From);
    }
}

fn pinned(s: &mut State) {
    compared(s, View::Board);
    let Some(compare) = s.compare() else { return };
    if compare.pins().next().is_some() {
        return;
    }
    let iu = compare.iu_per_mm();
    let moved = compare.markers().iter().find(|marker| marker.status == Status::Moved);
    let routed = compare.diff().and_then(|diff| compare.markers().iter().find(|marker| diff.entries[marker.entry].changes.iter().any(|&change| diff.changes[change].layer.starts_with("In"))));
    let spots: Vec<[f64; 2]> = [moved, routed].into_iter().flatten().map(|marker| [f64::from(marker.hi.x) / iu, f64::from(marker.lo.y) / iu]).collect();
    let notes = ["Check the courtyard against the neighbouring capacitor before this move ships.", "Is the shorter route on the inner layer still length matched?"];
    let file = compare.page_file();
    match stand_in_review(&file, spots.iter().zip(notes)) {
        Ok(review) => {
            if let Some(compare) = s.vcs.compare.as_mut() {
                compare.review = Some(review);
            }
        }
        Err(error) => eprintln!("kelvin: scene set-up pins: {error}"),
    }
}

fn stand_in_review<'a>(file: &str, pins: impl Iterator<Item = (&'a [f64; 2], &'a str)>) -> Result<Review, String> {
    let dir = std::env::temp_dir().join(format!("kelvin-scene-pins-{}", std::process::id()));
    let made = (|| {
        std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
        std::fs::write(dir.join(file), "").map_err(|error| error.to_string())?;
        let name = Path::new(file).file_stem().map_or_else(String::new, |stem| stem.to_string_lossy().into_owned());
        let project = VcsProject { dir: dir.clone(), name, view_only: false };
        for (spot, note) in pins {
            vcs_call(Some(&project), "vcs.pin_add", &json!({ "note": note, "x_mm": spot[0], "y_mm": spot[1], "file": file, "author": "Ada Lovelace" })).map_err(|error| error.to_string())?;
        }
        Review::load(&Review::sidecar(&dir, &project.name)).map_err(|error| error.to_string())
    })();
    let _ = std::fs::remove_dir_all(&dir);
    made
}

pub fn compare_board_pins(s: &mut State) {
    pinned(s);
    if let Some(compare) = s.vcs.compare.as_mut() {
        compare.tab = Tab::Pins;
    }
    let first = s.compare().and_then(|compare| compare.pins().next()).map(|pin| pin.id);
    if let Some(id) = first {
        s.compare_pin_show(id);
    }
}

pub fn compare_board_draft(s: &mut State) {
    compare_board_focus(s);
    let at = s.compare().and_then(|compare| compare.focus.and_then(|focus| compare.marker(focus))).map(|marker| [f64::from(marker.hi.x), f64::from(marker.hi.y)]);
    if let (Some(at), Some(compare)) = (at, s.vcs.compare.as_mut()) {
        compare.draft = Some(Draft { at, note: TextEdit::new("Keep this part clear of the connector") });
    }
}

pub fn compare_schematic(s: &mut State) {
    compared(s, View::Schematic);
}

pub fn compare_schematic_focus(s: &mut State) {
    compared(s, View::Schematic);
    focus_on(s, |_, _| true);
}
