use std::path::Path;

use rune::Runtime;

use super::*;
use crate::shell::layout_tests::runtime;
use crate::shell::open;
use crate::test_ref::{pic_project, scratch};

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

#[test]
fn try_it_on_the_trusted_agent_item_opens_the_mode_menu_and_switches_nothing_on() {
    let mut rt = board_with_the_list((1440.0, 900.0));
    press(&mut rt, "whats-new-try-trusted-agent");
    frames(&mut rt, 2);
    assert!(rt.find("agent-mode-menu").is_some(), "the mode menu is open");
    rt.update(|s: &mut State, _| assert_eq!(s.doc.agent.mode, crate::shell::model::AgentMode::Review, "nothing was switched on"));
}
