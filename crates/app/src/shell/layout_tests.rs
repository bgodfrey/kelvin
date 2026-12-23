use std::path::Path;

use rune::{AppSpec, Env};

use super::{State, open};
use crate::theme;

use crate::test_ref::pic_project as pic_path;

pub(super) fn runtime(width: f32, height: f32) -> rune::Runtime<State> {
    let spec = AppSpec {
        scenes: super::SCENES,
        fonts: theme::text::FONTS,
        families: theme::text::FAMILIES,
        setup: Some(super::setup),
        poll: Some(super::poll),
        on_key: Some(super::on_key),
        hold: Some(super::holds),
        hold_input: Some(super::holds_input),
        ..AppSpec::new("Kelvin", (width, height), super::init, super::view)
    };
    let mut rt = rune::App::new(spec).headless_runtime((width, height), Env::default());
    rt.frame(0.0);
    rt
}

pub(super) fn tab_and_return(rt: &mut rune::Runtime<State>, key: &str) {
    let press = |rt: &mut rune::Runtime<State>, pressed| {
        rt.key(rune::KeyEvent { key: pressed, mods: rune::Mods::default() });
        rt.frame(1.0 / 60.0);
    };
    let reached = (0..200).any(|_| {
        press(rt, rune::Key::Tab);
        rt.elements().iter().any(|e| e.key.as_deref() == Some(key) && e.focused)
    });
    assert!(reached, "Tab reaches {key}");
    press(rt, rune::Key::Enter);
}

pub(super) fn rect_of(rt: &rune::Runtime<State>, key: &str) -> [f32; 4] {
    rt.elements().iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{key} is on screen")).rect
}

pub(super) fn open_pic(width: f32, height: f32) -> rune::Runtime<State> {
    let mut rt = runtime(width, height);
    rt.update(|s: &mut State, _| {
        s.install(open::open(Path::new(pic_path()), s.look(), None).unwrap());
        s.manager.shown = false;
    });
    rt.frame(1.0 / 60.0);
    rt
}
