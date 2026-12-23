use super::*;

fn board_state() -> State {
    let path = std::path::Path::new(crate::test_ref::demo("pic_programmer/pic_programmer.kicad_pro"));
    let mut s = State::blank();
    s.install(crate::shell::open::open(path, s.look(), None).unwrap());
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

#[test]
fn constrained_draw_cases() {
    let label = "the_angle_snap_setting_limits_a_line_and_an_arc_and_ctrl_lifts_it";
    let mut line = Draw::new(Kind::Line);
    line.points = vec![V2::new(0, 0)];
    let at = V2::new(1000, 300);
    assert_eq!(constrained(&line, at, Mods::default()), at, "{label}: direct by default");
    line.angle_snap = true;
    assert_eq!(constrained(&line, at, Mods::default()), V2::new(1000, 0), "{label}");
    assert_eq!(constrained(&line, at, Mods { cmd: true, ..Mods::default() }), at, "{label}");
    let mut arc = Draw::new(Kind::Arc);
    arc.angle_snap = true;
    arc.points = vec![V2::new(0, 0)];
    let snapped = constrained(&arc, V2::new(1000, 900), Mods::default());
    assert!((snapped.x - snapped.y).abs() <= 1, "{label}: {snapped:?} is on the 45 degree ray");
    let label = "a_rectangle_keeps_to_the_diagonal_with_ctrl";
    let mut d = Draw::new(Kind::Rectangle);
    d.points = vec![V2::new(0, 0)];
    let mods = Mods { cmd: true, ..Mods::default() };
    assert_eq!(constrained(&d, V2::new(1000, 400), mods), V2::new(1000, 1000), "{label}");
    assert_eq!(constrained(&d, V2::new(1000, 400), Mods::default()), V2::new(1000, 400), "{label}");
}
