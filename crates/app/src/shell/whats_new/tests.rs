use std::path::Path;

use rune::Runtime;
use serde_json::Value;

use super::*;
use crate::shell::keymap::Action;
use crate::shell::layout_tests::{rect_of, runtime};
use crate::shell::{BOARD, open, select_footprints};
use crate::test_ref::{pic_project, scratch};

pub(super) fn seen(dir: &Path) -> Option<String> {
    crate::kelvin_json::read(dir).pointer("/whats_new/seen").and_then(Value::as_str).map(str::to_owned)
}

pub(super) fn owed(notice: &Notice) -> bool {
    matches!(notice, Notice::Pending { .. })
}

pub(super) fn press(rt: &mut Runtime<State>, key: &str) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("{key} is on screen"));
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.05);
}

pub(super) fn frames(rt: &mut Runtime<State>, count: usize) {
    for _ in 0..count {
        rt.frame(0.05);
    }
}

pub(super) fn install_board(rt: &mut Runtime<State>) {
    rt.update(|s: &mut State, _| {
        s.install(open::open(Path::new(pic_project()), s.look(), None).unwrap());
        s.manager.shown = false;
        s.set_view(View::Board);
        s.ui.ai = true;
        let [_, _, width, height] = crate::shell::frame::Frame::of(s, s.ui.window_size).free();
        s.canvases.iter_mut().for_each(|canvas| canvas.set_viewport([f64::from(width), f64::from(height)]));
    });
    frames(rt, 3);
}

pub(super) fn stand_in_agent(s: &mut State, folder: &str, present: bool) {
    let base = scratch(folder);
    let bin = base.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    if present {
        let path = bin.join(if cfg!(windows) { "claude.cmd" } else { "claude" });
        std::fs::write(&path, "").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    s.agent_bar.home = Some(crate::shell::agentbar::Home::in_folder(&base, vec![bin], None));
}

pub(super) fn board_with_the_list(rt_size: (f32, f32)) -> Runtime<State> {
    let mut rt = runtime(rt_size.0, rt_size.1);
    install_board(&mut rt);
    rt.update(|s: &mut State, _| {
        stand_in_agent(s, "whats-new-agent-present", true);
        open_list_of(s, "0.2.1");
    });
    frames(&mut rt, 2);
    rt
}

pub(super) fn world_in_the_window(rt: &mut Runtime<State>, canvas_index: usize, at: [f64; 2]) -> [f64; 2] {
    let canvas = rect_of(rt, "canvas");
    let seen = std::rc::Rc::new(std::cell::Cell::new([0.0; 2]));
    let out = seen.clone();
    rt.update(move |s: &mut State, _| {
        let on_canvas = s.canvases[canvas_index].screen_at(at);
        out.set([f64::from(canvas[0]) + on_canvas[0], f64::from(canvas[1]) + on_canvas[1]]);
    });
    seen.get()
}

pub(super) fn pad_in_the_window(rt: &mut Runtime<State>) -> [f64; 2] {
    let at = std::rc::Rc::new(std::cell::Cell::new([0.0; 2]));
    let out = at.clone();
    rt.update(move |s: &mut State, _| {
        let pos = s.engine.as_ref().unwrap().design().board.as_ref().unwrap().1.footprints[0].pads[0].pos;
        out.set([f64::from(pos.x), f64::from(pos.y)]);
    });
    world_in_the_window(rt, BOARD, at.get())
}

pub(super) fn assert_still_through(rt: &mut Runtime<State>, home: [f64; 2], frames_to_check: usize, what: &str) {
    for frame in 0..frames_to_check {
        rt.frame(0.05);
        let now = pad_in_the_window(rt);
        assert!((now[0] - home[0]).abs() < 0.6 && (now[1] - home[1]).abs() < 0.6, "{what}, frame {frame}: the pad moved in the window from {home:?} to {now:?}");
    }
}

#[test]
fn the_line_is_owed_after_an_update_and_never_on_a_fresh_install_twice_or_after_a_downgrade() {
    let fresh = scratch("whats-new-fresh");
    assert!(!owed(&begin(&fresh, "0.2.1", 1)), "a fresh install gets the tour, not the line");
    assert_eq!(seen(&fresh).as_deref(), Some("0.2.1"), "a fresh install records the version it started on");
    assert!(!owed(&begin(&fresh, "0.2.1", 2)), "the second start of the same version");

    let before_records = scratch("whats-new-unrecorded");
    assert!(owed(&begin(&before_records, "0.2.1", 7)), "0.2.0 recorded no version: a used install that runs 0.2.1 is an update");
    assert_eq!(seen(&before_records), None, "nothing is recorded before the line is on screen");

    let recorded = scratch("whats-new-recorded");
    assert!(claim(&recorded, "0.2.0"));
    assert!(owed(&begin(&recorded, "0.2.1", 9)), "an update from a recorded version");

    let downgrade = scratch("whats-new-downgrade");
    assert!(claim(&downgrade, "0.2.2"));
    assert!(!owed(&begin(&downgrade, "0.2.1", 9)), "a downgrade never shows it");
    assert_eq!(seen(&downgrade).as_deref(), Some("0.2.2"), "and does not forget the newer version, so the way back up stays quiet");

    let unlisted = scratch("whats-new-unlisted");
    assert!(claim(&unlisted, "0.2.1"));
    assert!(!owed(&begin(&unlisted, "999.0.0", 9)), "a version without a list shows nothing");
    assert_eq!(seen(&unlisted).as_deref(), Some("999.0.0"), "and is recorded so a skipped list does not appear later");
}

#[test]
fn try_it_does_what_the_item_says_for_every_item_and_changes_no_setting_by_itself() {
    let try_item = |id: &str, ready: fn(&mut State)| {
        let mut rt = board_with_the_list((1440.0, 900.0));
        rt.update(move |s: &mut State, _| ready(s));
        frames(&mut rt, 2);
        press(&mut rt, &format!("whats-new-try-{id}"));
        frames(&mut rt, 2);
        assert!(rt.find("whats-new-card").is_none(), "{id}: Try it closes the list");
        rt
    };
    let rt = try_item("rotate-by-angle", |s| select_footprints(s, &["U1"]));
    assert!(rt.find("rotate-card").is_some(), "rotate: the angle input opens over the selection");
    let mut rt = try_item("auto-pan", |_| {});
    rt.update(|s: &mut State, _| assert!(matches!(&s.tools.active, Some(crate::shell::tools::Active::Route(route)) if !route.diff_pair()), "auto-pan: the single-track route tool starts"));
    let mut rt = try_item("pad-exits", |_| {});
    rt.update(|s: &mut State, _| assert!(s.palette.form.as_ref().and_then(|form| form.dialog).is_some_and(|dialog| dialog.title == "Interactive Router Settings"), "pad-exits: the router settings open"));
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("arg-orthogonal_pad_entry") && e.focused), "pad-exits: the option itself has the focus");
    let mut rt = try_item("optimize-tracks", |_| {});
    rt.update(|s: &mut State, _| assert_eq!(s.palette.form.as_ref().map(|form| form.name), Some("board.optimize_tracks")));
    let mut rt = try_item("fabrication-notes", |_| {});
    rt.update(|s: &mut State, _| assert_eq!(s.native.panel.as_ref().map(|panel| panel.id.as_str()), Some("fab-bundle"), "fabrication-notes: the Fab Bundle panel opens"));
    let mut rt = try_item("trusted-agent", |_| {});
    assert!(rt.find("agent-mode-menu").is_some(), "trusted-agent: the mode menu is open");
    rt.update(|s: &mut State, _| assert!(s.agent_bar.open, "trusted-agent: the agent bar is open"));
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("agent-mode-trusted") && e.focused), "trusted-agent: Trusted has the focus");
    rt.update(|s: &mut State, _| assert_eq!(s.doc.agent.mode, crate::shell::model::AgentMode::Review, "trusted-agent: nothing was switched on"));
    let mut rt = try_item("manual", |_| {});
    rt.update(|s: &mut State, _| {
        assert!(s.ui.toasts.is_empty(), "manual: no refusal");
        assert_eq!(crate::shell::web_help::address(Action::GettingStarted, s.ui.view).as_deref(), Some("https://trykelvin.app/manual/"), "manual: the page it opens");
    });
}

#[test]
fn every_item_action_names_a_command_the_app_has() {
    let mut s = State::blank();
    s.install(open::open(Path::new(pic_project()), s.look(), None).unwrap());
    for release in releases() {
        for item in &release.items {
            if let Resolved::Plugin(id) = resolve(&item.action) {
                assert!(s.native.listed().any(|plugin| plugin.manifest.id == id), "{}: {} runs {id}, which is no keymap command, engine command or built-in plugin", release.version, item.id);
            }
        }
    }
}
