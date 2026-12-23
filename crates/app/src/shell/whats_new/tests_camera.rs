use rune::Runtime;

use super::tests::*;
use super::*;
use crate::shell::layout_tests::{rect_of, runtime};
use crate::shell::State;
use crate::test_ref::scratch;

const SIZES: [(f32, f32); 2] = [(1440.0, 900.0), (960.0, 640.0)];

fn board_ready(width: f32, height: f32) -> Runtime<State> {
    let mut rt = runtime(width, height);
    install_board(&mut rt);
    frames(&mut rt, 20);
    rt
}

fn owe_now(rt: &mut Runtime<State>, dir: &std::path::Path) {
    let dir = dir.to_path_buf();
    rt.update(move |s: &mut State, _| s.whats_new = begin(&dir, "0.2.1", 5));
}

fn tab_to(rt: &mut Runtime<State>, key: &str) {
    let reached = (0..200).any(|_| {
        rt.key(rune::KeyEvent { key: rune::Key::Tab, mods: rune::Mods::default() });
        rt.frame(1.0 / 60.0);
        rt.elements().iter().any(|e| e.key.as_deref() == Some(key) && e.focused)
    });
    assert!(reached, "Tab reaches {key}");
}

fn pointer_press(rt: &mut Runtime<State>, key: &str) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("{key} is on screen"));
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
}

fn row_is_up(rt: &Runtime<State>) -> bool {
    rt.elements().iter().any(|e| e.key.as_deref() == Some("whats-new-row"))
}

#[test]
fn a_real_pad_stays_where_it_was_in_the_window_on_every_frame_as_the_line_comes_and_goes() {
    for (width, height) in SIZES {
        let mut rt = board_ready(width, height);
        let home = pad_in_the_window(&mut rt);
        let canvas = rect_of(&rt, "canvas");
        assert!(home[0] > f64::from(canvas[0]) && home[0] < f64::from(canvas[0] + canvas[2]) && home[1] > f64::from(canvas[1]) && home[1] < f64::from(canvas[1] + canvas[3]), "{width}: the pad is on screen at {home:?}");
        owe_now(&mut rt, &scratch(&format!("whats-new-still-{width}")));
        assert_still_through(&mut rt, home, 14, &format!("{width}: the line arrives"));
        assert!(row_is_up(&rt), "{width}: the line is up");
        assert_eq!(rect_of(&rt, "whats-new-row")[1], crate::shell::frame::BAR_H, "{width}: the row starts under the bar");

        pointer_press(&mut rt, "whats-new-dismiss");
        assert_still_through(&mut rt, home, 14, &format!("{width}: Dismiss by pointer"));
        assert!(!row_is_up(&rt), "{width}: Dismiss takes the line away");

        let mut rt = board_ready(width, height);
        let home = pad_in_the_window(&mut rt);
        owe_now(&mut rt, &scratch(&format!("whats-new-still-keys-{width}")));
        assert_still_through(&mut rt, home, 14, &format!("{width}: the line arrives again"));
        tab_to(&mut rt, "whats-new-dismiss");
        rt.key(rune::KeyEvent { key: rune::Key::Enter, mods: rune::Mods::default() });
        assert_still_through(&mut rt, home, 14, &format!("{width}: Dismiss by keyboard"));
        assert!(!row_is_up(&rt), "{width}: Dismiss from the keyboard takes the line away");
    }
}
