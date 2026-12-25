use super::*;

fn board_state() -> State {
    let path = std::path::Path::new(crate::test_ref::demo("pic_programmer/pic_programmer.kicad_pro"));
    let mut s = crate::shell::test_support::opened(path);
    s.ui.view = View::Board;
    s.doc.active_layer = s.doc.layers.iter().find(|row| row.name == "F.Silkscreen").unwrap().id;
    s
}

fn drawings(s: &State) -> usize {
    s.engine.as_ref().unwrap().design().pcb().drawings.len()
}

fn click_at(s: &mut State, x: i32, y: i32) {
    draw(s).unwrap().end = V2::new(x * 1_000_000, y * 1_000_000);
    click(s, false);
}

#[test]
fn delete_last_point_takes_a_line_back_one_segment_and_undoes_its_commit() {
    let mut s = board_state();
    let before = drawings(&s);
    start(&mut s, Kind::Line);
    click_at(&mut s, 100, 80);
    click_at(&mut s, 110, 80);
    click_at(&mut s, 110, 90);
    assert_eq!(drawings(&s), before + 2);
    s.run(Action::DrawDeleteLastPoint);
    assert_eq!(drawings(&s), before + 1);
    assert_eq!(draw(&mut s).unwrap().points, vec![V2::new(110_000_000, 80_000_000)], "the chain continues from the start of the removed segment");
    s.run(Action::DrawDeleteLastPoint);
    assert_eq!(drawings(&s), before);
}
