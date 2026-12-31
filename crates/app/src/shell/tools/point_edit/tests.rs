use super::*;
use std::collections::HashSet;

use crate::test_ref::pic_project as pic_path;

fn board_state() -> State {
    let path = std::path::Path::new(pic_path());
    let mut s = crate::shell::test_support::opened(path);
    s.set_view(View::Board);
    s.canvases[crate::shell::BOARD].set_viewport([1200.0, 800.0]);
    s
}

fn drawn(s: &mut State, command: &str, args: Value) -> Kiid {
    let mut args = args;
    if args.get("layer").is_none() {
        args["layer"] = json!("F.SilkS");
    }
    s.engine_apply(Call { command: command.into(), args }).expect("the shape is added");
    let id = s.last_added[0];
    s.set_selection(HashSet::from([id]));
    id
}

fn points(s: &State, id: Kiid) -> Vec<V2> {
    handles_of(s, id, &Source::Board).into_iter().filter_map(|(target, at)| matches!(target, Target::Point(_)).then_some(at)).collect()
}

fn center_view(s: &mut State, at: V2) {
    let index = crate::shell::BOARD;
    let (_, zoom) = s.canvases[index].destination();
    s.canvases[index].jump_to(([f64::from(at.x), f64::from(at.y)], zoom));
}

fn drag_point_by(s: &mut State, id: Kiid, index: usize, by: V2) -> V2 {
    let handle = points(s, id)[index];
    let wanted = handle + by;
    assert!(begin(s, screen(s, handle)), "a press on the handle begins the point edit");
    assert!(moved(s, screen(s, wanted), Mods::default()));
    points(s, id)[index]
}

#[test]
fn dragging_a_point_of_a_rectangle_a_circle_a_line_an_arc_a_polygon_and_a_zone_moves_that_point_and_one_undo_restores_the_shape() {
    let mut s = board_state();
    let origin = V2::new(60_000_000, 60_000_000);
    center_view(&mut s, origin);
    let grid = i32::try_from(s.grid()).expect("the grid fits");
    let step = V2::new(grid * 4, grid * 3);
    let at = |x: i32, y: i32| json!([origin.x + x * grid * 8, origin.y + y * grid * 8]);
    let cases = [
        ("board.add_rectangle", json!({ "start": at(0, 0), "end": at(4, 3) }), 2),
        ("board.add_circle", json!({ "center": at(0, 0), "point": at(3, 0) }), 1),
        ("board.add_line", json!({ "start": at(0, 0), "end": at(5, 1) }), 1),
        ("board.add_polygon", json!({ "points": [at(0, 0), at(4, 0), at(4, 4), at(0, 4)] }), 2),
        ("board.add_arc", json!({ "center": at(0, 0), "start": at(3, 0), "end": at(0, 3), "clockwise": false }), 0),
        ("board.add_zone", json!({ "layer": "F.Cu", "points": [at(0, 0), at(4, 0), at(4, 4), at(0, 4)] }), 2),
    ];
    for (command, args, index) in cases {
        let id = drawn(&mut s, command, args);
        let before = points(&s, id);
        assert!(before.len() > index, "{command} has the edit point {index}");
        let revision = s.engine.as_ref().map(kelvin_engine::core::Engine::revision);
        let after = drag_point_by(&mut s, id, index, step);
        let reached = points(&s, id);
        assert_ne!(reached[index], before[index], "{command}: the point moved");
        assert_eq!(s.engine.as_ref().map(kelvin_engine::core::Engine::revision), revision, "{command}: the design waits for the release");
        release(&mut s);
        assert_eq!(points(&s, id), reached, "{command}: the release keeps the shape that the drag showed");
        assert!((after.x - (before[index].x + step.x)).abs() <= grid && (after.y - (before[index].y + step.y)).abs() <= grid, "{command}: the point follows the pointer, snapped to the grid");
        s.history_apply(false).expect("one undo");
        assert_eq!(points(&s, id), before, "{command}: one undo puts the shape back");
    }
}

#[test]
fn cancel_during_the_drag_puts_the_shape_back_and_only_one_selected_shape_has_handles() {
    let mut s = board_state();
    let origin = V2::new(60_000_000, 60_000_000);
    center_view(&mut s, origin);
    let grid = i32::try_from(s.grid()).expect("the grid fits");
    let id = drawn(&mut s, "board.add_rectangle", json!({ "start": [origin.x, origin.y], "end": [origin.x + grid * 32, origin.y + grid * 24] }));
    let before = points(&s, id);
    drag_point_by(&mut s, id, 2, V2::new(grid * 4, grid * 4));
    assert_ne!(points(&s, id), before);
    cancel(&mut s);
    assert!(s.tools.active.is_none());
    assert_eq!(points(&s, id), before, "cancel restores the rectangle");

    s.set_selection(HashSet::new());
    assert!(handles(&s).is_empty(), "no selection, no handles");
    let other = drawn(&mut s, "board.add_line", json!({ "start": [origin.x, origin.y], "end": [origin.x + grid * 16, origin.y] }));
    s.set_selection(HashSet::from([id, other]));
    assert!(handles(&s).is_empty(), "two selected items have no handles");
}

#[test]
fn dragging_a_corner_of_a_symbol_rectangle_edits_the_library_symbol_and_one_undo_restores_it() {
    let mut s = crate::shell::symbol_editor::tests::editor();
    s.canvases[crate::shell::SYMBOL].set_viewport([1200.0, 800.0]);
    s.open_library_symbol("Device:R".into(), true);
    let id = s.symbol_editor.parts.iter().find(|part| part.label == "Rectangle").expect("Device:R has a body rectangle").id;
    s.set_selection(HashSet::from([id]));
    let source = source(&s).expect("the symbol editor has a source");
    let points = |s: &State| handles_of(s, id, &source).into_iter().filter_map(|(target, at)| matches!(target, Target::Point(_)).then_some(at)).collect::<Vec<_>>();
    let before = points(&s);
    let corner = before[3];
    let grid = i32::try_from(s.grid() / 100).expect("the grid fits");
    let (press, target) = (screen(&s, corner), screen(&s, V2::new(corner.x + grid * 2, corner.y + grid * 2)));
    assert!(begin(&mut s, press));
    assert!(moved(&mut s, target, Mods::default()));
    let after = points(&s);
    assert_eq!(after[0], before[0]);
    assert_ne!(after[3], corner, "the corner moved");
    s.tools.active = None;
    s.history_apply(false).expect("one undo");
    assert_eq!(points(&s), before);
}
