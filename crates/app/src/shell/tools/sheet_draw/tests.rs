use super::*;

fn v(x: i32, y: i32) -> V2 {
    V2::new(x, y)
}

#[test]
fn wire_segment_cases() {
    let label = "the_first_corner_follows_the_longer_leg_then_keeps_its_posture";
    let mut d = Draw::new(Kind::Wire);
    d.click(v(0, 0));
    d.follow(v(100, 40));
    assert_eq!(d.segments, vec![(v(0, 0), v(100, 0)), (v(100, 0), v(100, 40))], "{label}");
    d.follow(v(60, 90));
    assert_eq!(d.segments, vec![(v(0, 0), v(60, 0)), (v(60, 0), v(60, 90))], "{label}");
    d.follow(v(30, 0));
    assert_eq!(d.points(), vec![v(0, 0), v(30, 0)], "{label}");
    let label = "a_wire_from_a_sheet_pin_leaves_horizontally_and_steps_off_the_edge";
    let mut d = Draw::new(Kind::Wire);
    d.pins = vec![(v(0, 0), false)];
    d.grid = 10;
    d.click(v(0, 0));
    d.follow(v(0, 50));
    assert_eq!(d.points(), vec![v(0, 0), v(10, 0), v(10, 50)], "{label}");
    let mut left = Draw::new(Kind::Wire);
    left.pins = vec![(v(0, 0), true)];
    left.grid = 10;
    left.click(v(0, 0));
    left.follow(v(0, 50));
    assert_eq!(left.points(), vec![v(0, 0), v(-10, 0), v(-10, 50)], "{label}");
    let label = "free_mode_draws_one_diagonal_segment_per_click";
    let mut d = Draw::new(Kind::Wire);
    d.mode = LINE_MODE_FREE;
    d.click(v(0, 0));
    d.follow(v(100, 40));
    assert_eq!(d.points(), vec![v(0, 0), v(100, 40)], "{label}");
    d.click(v(100, 40));
    d.follow(v(150, 90));
    assert_eq!(d.points(), vec![v(0, 0), v(100, 40), v(150, 90)], "{label}");
    assert!(d.undo_last_segment(), "{label}");
    assert_eq!(d.points(), vec![v(0, 0), v(100, 40)], "{label}");
    let label = "forty_five_mode_bends_at_forty_five_degrees_and_places_both_segments_at_a_click";
    let mut d = Draw::new(Kind::Wire);
    d.mode = LINE_MODE_45;
    d.click(v(0, 0));
    d.follow(v(100, 40));
    assert_eq!(d.points(), vec![v(0, 0), v(60, 0), v(100, 40)], "{label}");
    d.posture = true;
    d.follow(v(100, 40));
    assert_eq!(d.points(), vec![v(0, 0), v(40, 40), v(100, 40)], "{label}");
    d.click(v(100, 40));
    assert_eq!(d.segments.len(), 4, "{label}");
    d.follow(v(100, 90));
    assert_eq!(d.points().first(), Some(&v(0, 0)), "{label}");
    assert_eq!(d.points().last(), Some(&v(100, 90)), "{label}");
    let label = "a_click_keeps_the_corner_and_the_posture_key_turns_it";
    let mut d = Draw::new(Kind::Wire);
    d.click(v(0, 0));
    d.follow(v(100, 40));
    d.click(v(100, 40));
    d.follow(v(100, 90));
    assert_eq!(d.points(), vec![v(0, 0), v(100, 0), v(100, 90)], "{label}");
    let mut d = Draw::new(Kind::Wire);
    d.click(v(0, 0));
    d.follow(v(100, 40));
    d.switch_posture();
    assert_eq!(d.segments, vec![(v(0, 0), v(0, 40)), (v(0, 40), v(100, 40))], "{label}");
    let label = "undo_last_segment_drops_the_pending_segment_and_keeps_the_stretched_one_and_stops_at_two";
    let mut d = Draw::new(Kind::Wire);
    d.click(v(0, 0));
    d.follow(v(100, 40));
    d.click(v(100, 40));
    d.follow(v(100, 90));
    assert!(d.undo_last_segment(), "{label}");
    assert_eq!(d.points(), vec![v(0, 0), v(100, 0), v(100, 90)], "{label}");
    assert!(!d.undo_last_segment(), "{label}");
}
