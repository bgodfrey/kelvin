use std::path::Path;

use super::super::{State, View, dock, open};
use super::facts::Link;
use serde_json::json;
use crate::test_ref::pic_project;

pub(super) fn wakes_of(s: &mut State, start: impl FnOnce(&mut State)) -> std::sync::mpsc::Receiver<()> {
    let (send, wakes) = std::sync::mpsc::channel();
    let send = std::sync::Mutex::new(send);
    s.waker = Some(std::sync::Arc::new(move || {
        let _ = send.lock().map(|send| send.send(()));
    }));
    start(s);
    s.waker = Some(std::sync::Arc::new(|| {}));
    wakes
}

pub(super) fn await_wakes(wakes: &std::sync::mpsc::Receiver<()>, count: usize) {
    for _ in 0..count {
        wakes.recv_timeout(std::time::Duration::from_secs(60)).expect("the background work finished and woke the window");
    }
}

fn touring(window: [f32; 2]) -> State {
    let mut s = State::blank();
    s.ui.window_size = window;
    s.install(open::open(Path::new(pic_project()), s.look(), None).unwrap());
    s.begin_tour().expect("the practice board opens");
    s
}

#[test]
fn starting_the_tour_is_refused_while_a_tool_runs_and_leaves_the_board_untouched() {
    let mut s = State::blank();
    s.ui.window_size = [1440.0, 900.0];
    s.install(open::open(Path::new(pic_project()), s.look(), None).unwrap());
    let project = s.doc.project.clone();
    s.tools.active = Some(crate::shell::tools::Active::Delete);
    let refused = s.begin_tour().expect_err("a running tool refuses the tour");
    assert!(refused.contains("tool"), "{refused}");
    assert!(s.tour.is_none());
    assert_eq!(s.doc.project, project);
    assert!(s.tools.active.is_some());
}

fn checked(s: &mut State) {
    s.run_drc();
    s.wait_for_check();
    s.tour_observe();
}

fn repaired(s: &mut State) {
    s.tour_route_from_r1(true);
    s.tour_preview_to_d1();
    assert!(s.tour_preview_ready(), "the head reached D1, pad 2");
    s.tour_connect_to_d1();
    super::poll(s, 2.0, &mut rune::Tx::default());
}

fn lamp_board(window: [f32; 2]) -> State {
    let mut s = touring(window);
    s.set_view(View::Board);
    s
}

#[test]
fn the_tour_is_done_only_after_the_expected_finding_a_repair_at_a_newer_revision_joined_copper_and_a_fresh_zero_check() {
    use super::facts::{Check, Note};
    use super::view::{Phase, phase};
    let mut s = lamp_board([1440.0, 900.0]);
    assert_eq!(s.tour_route_refusal(), Some(Note::CheckFirst));
    let pads = s.tour.as_ref().unwrap().anchors.pads;
    assert!(!super::facts::copper_joins(s.engine.as_ref().unwrap(), &pads), "no copper joins the pads before the repair");
    checked(&mut s);
    let facts = s.tour_facts().unwrap();
    assert!(facts.expected && matches!(facts.check, Check::Fresh { errors: 1, .. }), "the finding between R1 pad 2 and D1 pad 2 is the one that was expected: {facts:?}");
    assert_eq!(phase(&s), Phase::Locate);
    assert_eq!(s.tour_route_refusal(), None);
    repaired(&mut s);
    let facts = s.tour_facts().unwrap();
    assert_eq!((facts.link, facts.seen), (Link::Joined, true), "the repair is at a newer revision than the finding");
    assert!(super::facts::copper_joins(s.engine.as_ref().unwrap(), &pads));
    assert_eq!(phase(&s), Phase::Prove, "the old result is stale");
    checked(&mut s);
    assert_eq!(phase(&s), Phase::Done);
    s.tour.as_mut().unwrap().found = None;
    assert_eq!(phase(&s), Phase::Unexpected, "a joined net whose gap was never seen is not done");
}

#[test]
fn the_practice_board_has_its_own_display_preferences_and_writes_none_of_them_back() {
    let folder = crate::test_ref::scratch("tour-prefs");
    let mut s = State::blank();
    s.ui.window_size = [1440.0, 900.0];
    s.ui.pcbnew.pcb_display_ratsnest_global = false;
    s.ui.pcbnew.pcb_display_pad_numbers = false;
    s.install(open::open(Path::new(pic_project()), s.look(), None).unwrap());
    s.begin_tour().expect("the practice board opens");
    assert!(s.ui.pcbnew.pcb_display_ratsnest_global, "the thin line the lesson is about is shown whatever the person chose");
    assert!(crate::dialogs::practice());
    s.toggle_ratsnest();
    assert!(s.ui.pcbnew.pcb_display_ratsnest_global, "the sidebar cannot hide the teaching geometry");
    crate::kelvin_json::update(&folder, |settings| settings["practice"] = json!(true)).unwrap();
    assert!(!folder.join("kelvin.json").exists(), "nothing is saved while the practice board is open");
    s.leave_tour();
    assert!(!crate::dialogs::practice());
    assert!(!s.ui.pcbnew.pcb_display_ratsnest_global && !s.ui.pcbnew.pcb_display_pad_numbers, "the person's own preferences are back");
    crate::kelvin_json::update(&folder, |settings| settings["practice"] = json!(true)).unwrap();
    assert!(folder.join("kelvin.json").exists(), "saving works again after the tour");
    let _ = std::fs::remove_dir_all(&folder);
}

fn files_below(folder: &Path) -> usize {
    std::fs::read_dir(folder).map_or(0, |entries| entries.flatten().map(|entry| if entry.path().is_dir() { files_below(&entry.path()) } else { 1 }).sum())
}

#[test]
fn the_practice_board_makes_no_first_save_backup_in_either_format_and_an_ordinary_project_does() {
    const CHILD: &str = "KELVIN_TOUR_BACKUP_FORMAT";
    if let Some(format) = std::env::var_os(CHILD) {
        let settings = std::path::PathBuf::from(std::env::var_os("KICAD_CONFIG_HOME").unwrap()).join("10.0");
        let before = files_below(&settings);
        let mut s = touring([1440.0, 900.0]);
        let engine = s.engine.as_mut().unwrap();
        engine.backup_before_first_save().unwrap();
        engine.start_first_save_backup(|| {});
        engine.wait_for_first_save_backup();
        assert_eq!(files_below(&settings), before, "format {format:?}: the practice board leaves nothing in the person's settings folder");
        s.leave_tour();
        let copy = crate::test_ref::demo_for("tour-backup", "pic_programmer/pic_programmer.kicad_pro");
        let mut ordinary = State::blank();
        ordinary.install(open::open(Path::new(copy), ordinary.look(), None).unwrap());
        ordinary.engine.as_mut().unwrap().backup_before_first_save().unwrap();
        assert!(files_below(&settings) > before, "format {format:?}: an ordinary project does make its backup there");
        return;
    }
    for format in ["1", "0"] {
        let config = crate::test_ref::scratch("tour-backup-settings");
        std::fs::create_dir_all(config.join("10.0")).unwrap();
        std::fs::write(config.join("10.0").join("kicad_common.json"), format!(r#"{{"auto_backup": {{"enabled": true, "format": {format}, "location": 1}}}}"#)).unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "shell::tour::tests::the_practice_board_makes_no_first_save_backup_in_either_format_and_an_ordinary_project_does"])
            .env(CHILD, format)
            .env("KICAD_CONFIG_HOME", &config)
            .output()
            .expect("the child test run starts");
        let report = String::from_utf8_lossy(&output.stdout).into_owned() + &String::from_utf8_lossy(&output.stderr);
        let _ = std::fs::remove_dir_all(&config);
        assert!(output.status.success() && report.contains("1 passed"), "the child run proves it: {report}");
    }
}

#[test]
fn a_tour_outcome_reaches_the_real_settings_after_restoration_and_the_next_launch_does_not_invite_again() {
    const CHILD: &str = "KELVIN_TOUR_OUTCOME";
    if let Some(how) = std::env::var_os(CHILD) {
        crate::dialogs::persist_in_tests();
        let invited = || {
            let mut fresh = State::blank();
            fresh.install(open::open(Path::new(pic_project()), fresh.look(), None).unwrap());
            super::entry::arm_invitation(&mut fresh);
            fresh.tour_entry.is_some()
        };
        assert!(invited(), "a person with no outcome is invited");
        let mut s = lamp_board([1440.0, 900.0]);
        if how == "finished" {
            checked(&mut s);
            repaired(&mut s);
            checked(&mut s);
            super::poll(&mut s, 3.0, &mut rune::Tx::default());
        }
        assert!(crate::ledger::read().hints.is_empty(), "nothing is saved while the practice board is open");
        s.leave_tour();
        let hints = crate::ledger::read().hints;
        let acted = |id: &str| hints.get(id).map_or(0, |counts| counts.acted);
        assert_eq!((acted("tour"), acted("tour-completed"), acted("tour-skipped")), (1, u64::from(how == "finished"), u64::from(how != "finished")), "{hints:?}");
        assert!(!invited(), "the next launch does not invite again");
        return;
    }
    for how in ["left", "finished"] {
        let config = crate::test_ref::scratch("tour-outcome");
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "shell::tour::tests::a_tour_outcome_reaches_the_real_settings_after_restoration_and_the_next_launch_does_not_invite_again"])
            .env(CHILD, how)
            .env("KICAD_CONFIG_HOME", &config)
            .output()
            .expect("the child test run starts");
        let report = String::from_utf8_lossy(&output.stdout).into_owned() + &String::from_utf8_lossy(&output.stderr);
        let _ = std::fs::remove_dir_all(&config);
        assert!(output.status.success() && report.contains("1 passed"), "{how}: the child run proves it: {report}");
    }
}

#[test]
fn an_open_that_completes_late_during_the_practice_runs_no_teardown_not_while_a_check_runs_and_not_after_a_committed_repair() {
    let other = std::path::PathBuf::from(crate::test_ref::demo_for("late-open", "ecc83/ecc83-pp.kicad_pro"));
    let mut s = lamp_board([1440.0, 900.0]);
    let recent = s.manager.recent.len();
    s.run_drc();
    assert!(s.checks.running.is_some());
    crate::project_manager::open_prepared(&mut s, other.clone(), false);
    assert!(s.checks.running.is_some(), "the running check was not cancelled");
    assert!(!s.confirm.is_open() && s.manager.files.is_none() && s.tour.is_some());
    s.wait_for_check();
    s.tour_observe();
    repaired(&mut s);
    assert!(s.unsaved_project(), "the practice board holds a committed repair");
    crate::project_manager::open_prepared(&mut s, other.clone(), false);
    crate::project_manager::open(&mut s, &other, false);
    assert!(!s.confirm.is_open(), "no question about saving the practice board opens");
    assert_eq!((s.doc.project.as_str(), s.manager.recent.len(), s.manager.files.is_none()), ("lamp", recent, true), "the practice board is as it was, nothing was saved, locked or remembered");
    assert!(s.unsaved_project(), "the repair is still unsaved");
}

#[test]
fn a_check_that_ends_after_leave_changes_nothing_and_a_replayed_tour_starts_unchecked() {
    use super::facts::Check;
    let mut s = lamp_board([1440.0, 900.0]);
    let wakes = wakes_of(&mut s, State::run_drc);
    assert!(s.checks.running.is_some());
    s.leave_tour();
    let origin_ran = *s.checks.ran_at;
    await_wakes(&wakes, 1);
    s.take_check(&mut rune::Tx::default());
    assert!(s.checks.running.is_none() && s.checks.drc.is_none() && *s.checks.ran_at == origin_ran, "the late result of the practice board did not reach the original project");
    s.begin_tour().expect("the tour replays");
    assert_eq!(s.tour_facts().unwrap().check, Check::Never);
}

#[test]
fn the_practice_board_takes_no_grid_change_and_no_edit_from_outside() {
    use crate::shell::palette::menu::{Pick, pick};
    let mut s = lamp_board([1440.0, 900.0]);
    let slot = crate::shell::grid_slot(View::Board);
    let (before, count) = (s.ui.grid[slot], s.ui.grids[slot].len());
    assert!(count > 1);
    pick(&mut s, &Pick::Grid((before + 1) % count), &mut rune::Tx::default());
    assert_eq!(s.ui.grid[slot], before, "the grid is the person's, not the practice board's");
    let revision = s.engine.as_ref().unwrap().revision();
    let id = s.engine.as_ref().unwrap().design().pcb().footprints[0].uuid;
    s.stage_api_call(1, "plugin", kelvin_engine::core::Call { command: "item.delete".into(), args: json!({ "ids": [id.to_string()] }) });
    assert_eq!(s.engine.as_ref().unwrap().revision(), revision, "an outside client cannot edit the practice board");
    let selected = s.selected.clone();
    s.run_app_request(kelvin_engine::core::AppRequest::MoveItems { ids: vec![id], client: "plugin".to_owned(), connection: 1 });
    assert_eq!(s.selected, selected, "an outside client cannot select on the practice board");
}

#[test]
fn an_ordinary_project_is_never_highlighted_or_touched_by_the_tour_poll_and_new_tabs_still_settle() {
    let scratch = super::lamp::extract().unwrap();
    let mut s = State::blank();
    s.install(open::open(&scratch.project(), s.look(), None).unwrap());
    assert!(s.tour.is_none());
    super::poll(&mut s, 1.0, &mut rune::Tx::default());
    assert!(s.net.is_none(), "the idle poll highlighted a net of an ordinary project");
    s.ui.pointer = Some([5.0, 5.0]);
    crate::shell::workspace::new_tab(&mut s);
    assert!(s.ui.pointer.is_none(), "a new tab settles the tab that it leaves");
}

#[test]
fn tour_agent_bar_never_starts_a_process_and_review_keeps_each_segment_identifiable_until_accept() {
    for with_project in [true, false] {
        let mut s = State::blank();
        s.ui.window_size = [1440.0, 900.0];
        if with_project {
            s.install(open::open(Path::new(pic_project()), s.look(), None).unwrap());
        }
        s.ui.palette_open = true;
        s.ui.query.text = "take the tour".into();
        s.ui.palette_index = 0;
        crate::shell::palette::activate(&mut s, &mut rune::Tx::default());
        assert!(s.tour.is_some(), "with_project: {with_project}");
        assert!(!s.ui.palette_open);
        assert!(s.agents.proposing.is_none() && s.agents.pending.is_none());
        s.run(crate::shell::keymap::Action::AgentBar);
        assert!(s.agent_bar.open, "the normal shortcut must open the local example");
        assert!(s.agent_bar.running.is_none() && s.agents.sessions.is_empty());
        assert!(!crate::ai_switch::on(&s), "live agents stay disconnected");
        super::review_example(&mut s, &mut rune::Tx::default());
        assert!(!s.agent_bar.open && s.agent_bar.running.is_none());
        assert_eq!(s.ui.view, View::Board);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while s.agents.ghost.is_none() && std::time::Instant::now() < deadline {
            s.agent_events();
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let ghost = s.agents.ghost.as_ref().expect("the tour previews the route without a connected agent");
        let owners = ghost.owners.as_ref().expect("each edit must highlight its own copper");
        assert_eq!(owners.len(), 3);
        let tracks: std::collections::HashSet<_> = owners.iter().flatten().copied().collect();
        assert_eq!(tracks.len(), 3);
        assert_eq!(tracks, ghost.ids.added.iter().copied().collect());
        assert!(s.agents.sessions.is_empty());
        assert_eq!(s.tour_copper(), (0, 0));
        s.run(crate::shell::keymap::Action::AcceptProposal);
        assert_eq!(s.tour_copper(), (3, 15_330_256));
        s.run(crate::shell::keymap::Action::Undo);
        assert_eq!(s.tour_copper(), (0, 0));
        s.leave_tour();
        assert_eq!(s.engine.is_some(), with_project);
    }
}

fn named_origin_files(s: &State) -> Vec<(std::path::PathBuf, Vec<u8>)> {
    fn walk(folder: &Path, files: &mut Vec<(std::path::PathBuf, Vec<u8>)>) {
        let mut entries: Vec<_> = std::fs::read_dir(folder).unwrap_or_else(|error| panic!("{}: {error}", folder.display())).map(|entry| entry.unwrap().path()).collect();
        entries.sort();
        for path in entries {
            let transient = path.extension().is_some_and(|extension| extension == "lck") || path.file_name().is_some_and(|name| name.to_string_lossy().starts_with("_autosave") || name == ".history");
            if path.is_dir() && !transient {
                walk(&path, files);
            } else if !transient {
                let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
                files.push((path, bytes));
            }
        }
    }
    let engines = s.engine.iter().chain(s.workspace.parked().filter_map(|tab| tab.engine.as_ref()));
    let mut folders: Vec<std::path::PathBuf> = engines.filter_map(|engine| engine.project.as_ref().and_then(|project| project.path.parent().map(Path::to_path_buf))).collect();
    folders.sort();
    folders.dedup();
    assert!(!folders.is_empty(), "the witness names at least one project folder");
    let mut files = Vec::new();
    folders.iter().for_each(|folder| walk(folder, &mut files));
    files
}

fn named_origin_witness(s: &State) -> String {
    let engine = s.engine.as_ref().unwrap();
    let mut selected: Vec<String> = s.selected.iter().map(|id| id.to_string()).collect();
    selected.sort();
    let parked: Vec<String> = s.workspace.parked().map(|tab| format!("{}:{}:{}", tab.doc.project, tab.unsaved_work(), tab.engine.as_ref().map_or(0, |engine| engine.undo_depth()))).collect();
    format!(
        "{} {:?} tab {}/{} dirty {} undo {} redo {} revision {} selected {selected:?} pending {} properties {} focus {:?} board {} parked {parked:?}",
        s.doc.project,
        s.manager.project(),
        s.workspace.active(),
        s.workspace.count(),
        s.unsaved_work(),
        engine.undo_depth(),
        engine.can_redo(),
        engine.revision(),
        s.agents.pending.is_some(),
        s.ui.focus_properties,
        s.focus_items,
        s.ui.view == View::Board,
    )
}

#[test]
fn a_finished_circuit_and_a_second_check_give_a_named_dirty_origin_back_exactly_with_its_history_its_files_and_its_other_tabs() {
    use super::view::{Phase, phase};
    let mut s = State::blank();
    s.ui.window_size = [1440.0, 900.0];
    s.install(open::open(Path::new(pic_project()), s.look(), None).unwrap());
    crate::shell::workspace::scenes::tabs(&mut s);
    assert!(crate::shell::workspace::activate(&mut s, 2));
    let footprints: Vec<_> = s.engine.as_ref().unwrap().design().pcb().footprints.iter().map(|footprint| footprint.uuid).collect();
    for id in &footprints[..2] {
        s.engine_call(kelvin_engine::core::Call { command: "item.delete".into(), args: json!({ "ids": [id.to_string()] }) });
    }
    s.engine.as_mut().unwrap().undo().expect("one deletion is undone");
    s.set_selection(std::collections::HashSet::from([footprints[2]]));
    assert!(s.unsaved_work() && s.engine.as_ref().unwrap().can_redo());
    let (before, files) = (named_origin_witness(&s), named_origin_files(&s));
    let name = s.doc.project.clone();
    s.begin_tour().expect("the practice board opens");
    checked(&mut s);
    repaired(&mut s);
    checked(&mut s);
    super::poll(&mut s, 3.0, &mut rune::Tx::default());
    assert_eq!(phase(&s), Phase::Done);
    assert_eq!(s.tour_back_label(), format!("Back to {name}"), "the way back names the project");
    s.leave_tour();
    assert_eq!(named_origin_witness(&s), before, "identity, dirty flags, undo and redo, selection, focus and the other tabs");
    let after = named_origin_files(&s);
    let changed: Vec<_> = files.iter().chain(&after).filter(|file| !(files.contains(file) && after.contains(file))).map(|file| file.0.clone()).collect();
    assert!(changed.is_empty(), "no byte of any project file changed: {changed:?}");
    s.engine.as_mut().unwrap().redo().expect("the undone deletion can still be redone");
}

#[test]
fn closing_checks_does_not_strand_the_next_instruction_because_the_prove_step_opens_them_again() {
    use super::view::{Phase, phase};
    let mut s = lamp_board([1440.0, 900.0]);
    s.ui.panels = true;
    checked(&mut s);
    super::poll(&mut s, 1.0, &mut rune::Tx::default());
    assert!(dock::checks_open(&s), "the tour opens Checks for the first check");
    dock::toggle_checks(&mut s);
    assert!(!dock::checks_open(&s), "the person closed Checks");
    repaired(&mut s);
    super::poll(&mut s, 2.1, &mut rune::Tx::default());
    assert_eq!(phase(&s), Phase::Prove);
    assert!(dock::checks_open(&s), "entering the step that asks for the second check shows where to run it: proving {} view {:?} panels {} phase {:?}", s.tour.as_ref().unwrap().proving, s.ui.view, s.ui.panels, phase(&s));
}
