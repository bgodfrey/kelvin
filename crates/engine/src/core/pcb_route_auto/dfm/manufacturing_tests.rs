use super::*;
use crate::core::route_critic_tests::on_disk;
use crate::pcb::layer::F_CU;

#[test]
fn two_parallel_tracks_at_the_minimum_gain_exactly_one_tenth_of_a_millimetre() {
    let (engine, _) = on_disk(
        "dfm-parallel",
        r#"
        (segment (start 100 100)(end 108 100)(width 0.2)(layer "F.Cu")(net "A")(uuid "31876543-0000-4000-8000-000000000001"))
        (segment (start 101 100.4)(end 107 100.4)(width 0.2)(layer "F.Cu")(net "B")(uuid "31876543-0000-4000-8000-000000000002"))"#,
        "",
        "{}",
    );
    let board = engine.design().pcb();
    let track = board
        .tracks
        .iter()
        .find_map(|item| match item {
            BoardTrack::Track(t) if t.start.y == 100_000_000 => Some(t),
            _ => None,
        })
        .unwrap();
    let gaps = margin::Gaps::new(board);
    assert_eq!(gaps.median(board, &BTreeSet::from([track.net]), 200_000), Some(1.0));
    let (gap, shift) = gaps.shift(track, 200_000).unwrap();
    assert_eq!((gap, shift), (200_000, V2::new(0, -100_000)));
    let moved = Track {
        start: track.start + shift,
        end: track.end + shift,
        ..track.clone()
    };
    assert_eq!(gaps.shift(&moved, 200_000), None);
}

#[test]
fn a_diagonal_entry_does_not_split_the_track_inside_the_pad_before_the_thermal_gap() {
    let (engine, file) = on_disk(
        "dfm-inside",
        r#"
        (footprint "R" (layer "F.Cu") (at 100 100) (uuid "31876543-0000-4000-8000-000000000010")
            (pad "1" smd rect (at 0 0) (size 0.95 0.8) (layers "F.Cu") (net "A") (uuid "31876543-0000-4000-8000-000000000011"))
            (pad "2" smd rect (at 0 -1.65) (size 0.95 0.8) (layers "F.Cu") (net "B") (uuid "31876543-0000-4000-8000-000000000012")))
        (segment (start 100 100)(end 102 102)(width 0.3)(layer "F.Cu")(net "A")(uuid "31876543-0000-4000-8000-000000000013"))
        (segment (start 100 98.35)(end 98 98.35)(width 0.2)(layer "F.Cu")(net "B")(uuid "31876543-0000-4000-8000-000000000014"))"#,
        "",
        "{}",
    );
    let board = engine.design().pcb();
    let BoardTrack::Track(track) = &board.tracks[0] else { panic!() };
    let mut spec = Spec::read(board, &file, None, None, &BTreeSet::from([track.net]), None);
    assert!(small_parts::narrow(board, track, &mut spec, &mut BTreeSet::new()).is_none());
    let straight = Track { end: V2::new(102_000_000, 100_000_000), ..track.clone() };
    let edit = small_parts::narrow(board, &straight, &mut spec, &mut BTreeSet::new()).unwrap();
    assert_eq!(edit.tracks[0].end, V2::new(100_500_000, 100_000_000));
}

#[test]
fn a_half_millimetre_entry_leaves_the_rest_of_the_wide_track_unchanged() {
    let part = |n, x, other| format!(r#"
        (footprint "R" (layer "F.Cu") (at {x} 100) (uuid "31876543-0000-4000-8000-0000000000{n}0")
            (pad "1" smd rect (at 0 0) (size 0.6 0.6) (layers "F.Cu") (net "A") (uuid "31876543-0000-4000-8000-0000000000{n}1"))
            (pad "2" smd rect (at 0 2) (size 0.6 0.6) (layers "F.Cu") (net "{other}") (uuid "31876543-0000-4000-8000-0000000000{n}2")))"#);
    let (engine, file) = on_disk(
        "dfm-entry",
        &(part(1, 100, "C") + &part(2, 108, "B") + r#"
        (segment (start 100 100)(end 108 100)(width 0.8)(layer "F.Cu")(net "A")(uuid "31876543-0000-4000-8000-000000000003"))
        (segment (start 108 102)(end 112 102)(width 0.25)(layer "F.Cu")(net "B")(uuid "31876543-0000-4000-8000-000000000004"))"#),
        "",
        "{}",
    );
    let mut board = engine.design().pcb().clone();
    board.footprints.sort_by_key(|f| f.pos.x);
    let track = board.tracks.iter().find_map(|item| match item {
        BoardTrack::Track(t) if t.width == 800_000 => Some(t),
        _ => None,
    }).unwrap();
    let mut spec = Spec::read(&board, &file, None, None, &BTreeSet::from([track.net]), None);
    let edit = small_parts::narrow(&board, track, &mut spec, &mut BTreeSet::new()).unwrap();
    let [neck, trunk] = edit.tracks.as_slice() else { panic!() };
    assert_eq!((neck.start, neck.end, neck.width), (track.end, V2::new(107_500_000, 100_000_000), 250_000));
    assert_eq!((trunk.start, trunk.end, trunk.width, trunk.layer), (neck.end, track.start, 800_000, F_CU));
}

#[test]
fn a_silk_via_moves_both_legs_one_grid_step_outside_the_reference() {
    let (engine, _) = on_disk(
        "dfm-via-move",
        r#"
        (footprint "Package_Test:Connector" (layer "F.Cu") (at 100 100) (uuid "71876543-0000-4000-8000-000000000001")
        (property "Reference" "J17" (at 0 0) (layer "F.SilkS") (effects (font (size 1 1)(thickness 0.1))))
        (pad "1" smd rect (at 4 0) (size 1 1) (layers "F.Cu") (net "A") (uuid "71876543-0000-4000-8000-000000000002")))
        (segment (start 100 100)(end 104 100)(width 0.2)(layer "F.Cu")(net "A")(uuid "71876543-0000-4000-8000-000000000003"))
        (segment (start 96 100)(end 100 100)(width 0.2)(layer "B.Cu")(net "A")(uuid "71876543-0000-4000-8000-000000000004"))
        (via (at 100 100)(size 0.6)(drill 0.3)(layers "F.Cu" "B.Cu")(net "A")(uuid "71876543-0000-4000-8000-000000000005"))"#,
        "",
        "{}",
    );
    let mut board = engine.design().pcb().clone();
    let fp = &board.footprints[0];
    let field = fp.fields.iter().find(|f| f.text.base.text == "J17").unwrap();
    let top = crate::pcb::item_bbox::text_bbox(&board, Some(fp), &field.text).top();
    let site = V2::new(100_000_000, top - 50_000);
    for item in &mut board.tracks {
        match item {
            BoardTrack::Track(t) if t.layer == F_CU => t.start = site,
            BoardTrack::Track(t) => t.end = site,
            BoardTrack::Via(v) => v.pos = site,
        }
    }
    let mut legs = Vec::new();
    let mut via = None;
    for item in &board.tracks {
        match item {
            BoardTrack::Track(t) => legs.push(t),
            BoardTrack::Via(v) => via = Some(v),
        }
    }
    let sites = keepouts::sites(&board, &keepouts::Keepouts::new(&board), via.unwrap(), &legs);
    let first = &sites[0];
    let expected = V2::new(100_000_000, top - 150_000);
    assert_eq!(first.via.as_ref().unwrap().pos, expected);
    assert_eq!(first.tracks.len(), 2);
    assert!(first.tracks.iter().all(|t| t.start == expected || t.end == expected));
    let ban = crate::core::pcb_route_limits::ViaBan::of(&board, &[], 600_000, 300_000, 0);
    assert!(!ban.clear(V2::new(104_000_000, 100_000_000)));
    assert!(ban.clear(V2::new(106_000_000, 100_000_000)));
    let mut branched = board.clone();
    branched.tracks.push(BoardTrack::Track(Track {
        uuid: Kiid::NIL,
        start: site + V2::new(-1_000_000, 390_000),
        end: site + V2::new(1_000_000, 390_000),
        ..legs[0].clone()
    }));
    assert!(keepouts::sites(&branched, &keepouts::Keepouts::new(&branched), via.unwrap(), &legs).is_empty());
}

#[test]
fn a_margin_shift_slides_the_middle_of_a_miter_along_its_legs_so_every_segment_keeps_its_angle() {
    let at = |x: f64, y: f64| V2::new((x * 1e6).round() as i32, (y * 1e6).round() as i32);
    let up = V2::new(0, 100_000);
    assert_eq!(
        margin::moved(&[at(0.0, 0.0), at(1.0, 1.0), at(4.0, 1.0), at(5.0, 0.0)], up),
        Some(vec![at(0.0, 0.0), at(1.1, 1.1), at(3.9, 1.1), at(5.0, 0.0)])
    );
    let up_left = V2::new(-70_711, 70_711);
    assert_eq!(
        margin::moved(&[at(0.0, 0.0), at(1.0, 0.0), at(3.0, 2.0), at(4.0, 2.0)], up_left),
        Some(vec![at(0.0, 0.0), at(0.858578, 0.0), at(2.858578, 2.0), at(4.0, 2.0)])
    );
    assert_eq!(
        margin::moved(&[at(0.0, 0.0), at(2.0, 0.0), at(4.0, 2.0), at(5.0, 1.0)], V2::new(-70_710, 70_711)),
        Some(vec![at(0.0, 0.0), at(1.85858, 0.0), at(3.92929, 2.07071), at(5.0, 1.0)])
    );
    assert_eq!(margin::moved(&[at(0.0, 0.0), at(0.05, 0.05), at(4.0, 0.05), at(4.05, 0.0)], -up), None);
    assert_eq!(margin::moved(&[at(0.0, 0.0), at(1.0, 0.0), at(3.0, 1.0), at(4.0, 1.0)], up), None);
    assert_eq!(
        margin::moved(&[at(0.0, 0.0), at(2.0, 1.0), at(5.0, 3.0), at(9.0, 4.0)], up),
        Some(vec![at(0.0, 0.0), at(2.0, 1.1), at(5.0, 3.1), at(9.0, 4.0)])
    );
}
