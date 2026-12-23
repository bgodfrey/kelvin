use std::collections::HashSet;

use kelvin_app::canvas::picture::Capture;
use kelvin_engine::cache::kpic;
use kelvin_engine::core::Call;

use super::first_picture::{Lookup, Shown};
use super::layout_tests::rect_of;
use super::right_drag_tests::board;
use super::open::Opening;
use super::{BOARD, State, View, after_frame, frame_drawn};
use super::frame::BAR_H;

const SIDEBAR: f32 = 244.0;
const STAGE: [u32; 2] = [(1440.0 - SIDEBAR) as u32, 900 - BAR_H as u32];

fn armed() -> rune::Runtime<State> {
    let (mut rt, _) = board();
    rt.update(|s: &mut State, _| {
        s.connecting = None;
        s.set_selection(HashSet::new());
        frame_drawn(s, 7);
        s.canvases[BOARD].capture = Some(Capture::new(|_, _, _| {}));
        frame_drawn(s, 7);
        assert!(s.canvases[BOARD].capture.as_ref().is_some_and(|capture| capture.settled), "an untouched board is ready to be kept");
    });
    rt
}

fn press(_: &mut State) -> u64 {
    8
}

fn select(s: &mut State) -> u64 {
    let id = s.engine.as_ref().unwrap().design().pcb().footprints[0].uuid;
    s.set_selection(HashSet::from([id]));
    7
}

fn edit(s: &mut State) -> u64 {
    let call = Call { command: "schematic.set_page_settings".into(), args: serde_json::json!({ "title": "edited" }) };
    s.engine.as_mut().unwrap().apply_batch(&[call]).unwrap();
    7
}

fn leave_the_board(s: &mut State) -> u64 {
    s.set_view(View::Schematic);
    7
}

#[test]
fn the_board_is_not_kept_after_a_press_a_selection_an_edit_or_a_view_switch() {
    let touches: [(&str, fn(&mut State) -> u64); 4] = [("a press or a key", press), ("a selection", select), ("an edit", edit), ("a view switch", leave_the_board)];
    for (what, touch) in touches {
        let mut rt = armed();
        rt.update(move |s: &mut State, _| {
            let presses = touch(s);
            frame_drawn(s, presses);
            assert!(s.canvases[BOARD].capture.is_none(), "{what}");
        });
    }
}

fn picture(size: [u32; 2]) -> kpic::Picture {
    kpic::Picture { size, points: size, adapter: 0, rgba: vec![255; size[0] as usize * size[1] as usize * 4] }
}

fn on_screen(rt: &rune::Runtime<State>, key: &str) -> bool {
    rt.elements().iter().any(|element| element.key.as_deref() == Some(key))
}

fn frames(rt: &mut rune::Runtime<State>, count: usize) {
    for _ in 0..count {
        rt.frame(1.0 / 60.0);
    }
}

fn loading(width: f32, height: f32) -> rune::Runtime<State> {
    let mut rt = super::layout_tests::runtime(width, height);
    let (send, result) = std::sync::mpsc::channel();
    std::mem::forget(send);
    let mut lookup = Lookup::default();
    lookup.shown = Some(Shown::new(kpic::Picture { adapter: 3, ..picture(STAGE) }));
    rt.update(move |s: &mut State, _| {
        s.loads_wait = false;
        s.manager.shown = false;
        s.ui.view = View::Board;
        s.opening = Opening::Loading { path: "p.kicad_pro".into(), result, gpu: None, picture: lookup, clock: super::open::Clock::started(0.0) };
    });
    frames(&mut rt, 1);
    rt
}

fn drawn(rt: &rune::Runtime<State>) -> bool {
    matches!(&rt.state.opening, Opening::Loading { picture, .. } if picture.drawn)
}

#[test]
fn a_stored_picture_is_drawn_only_in_a_window_of_its_size_on_its_adapter() {
    let area = [STAGE[0] as f32, STAGE[1] as f32];
    let slot = rect_of(&board().0, &format!("canvas{BOARD}"));
    assert_eq!(slot, [SIDEBAR, BAR_H, area[0], area[1]], "the area a picture covers is the board canvas's own, between the docks");

    let mut rt = loading(1440.0, 900.0);
    assert_eq!(rect_of(&rt, "first-picture"), slot, "drawn before the adapter is known");
    after_frame(&mut rt, 3);
    frames(&mut rt, 1);
    assert!(on_screen(&rt, "first-picture") && drawn(&rt), "the adapter that drew it");
    after_frame(&mut rt, 5);
    frames(&mut rt, 1);
    assert!(!on_screen(&rt, "first-picture"), "another adapter");

    for (width, height) in [(1000.0, 660.0), (1700.0, 1000.0)] {
        let mut rt = loading(width, height);
        after_frame(&mut rt, 3);
        assert!(!on_screen(&rt, "first-picture") && !drawn(&rt), "a window of {width} by {height}");
    }

    let shown = Shown::new(picture(STAGE));
    assert!(shown.fits(area, 1.0, 0));
    assert!(!shown.fits(area, 1.5, 0), "the same points at another scale");
    assert!(!shown.fits(area.map(|side| side / 1.5), 1.5, 0), "the same pixels at another scale");
}
