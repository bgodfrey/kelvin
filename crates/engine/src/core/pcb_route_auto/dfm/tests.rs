use super::*;
use crate::core::route_critic_tests::on_disk;
use crate::pcb::layer::F_CU;

fn mm(x: i32, y: i32) -> V2 {
    V2::new(x * 1_000_000, y * 1_000_000)
}

#[test]
fn a_miter_keeps_the_ends_but_never_buys_a_straighter_path_with_more_than_five_percent_length() {
    let board = straighten::Courtyards::new(&Board::default());
    let a = mm(0, 0);
    let b = mm(10, 6);
    let too_long = [a, mm(3, 3), mm(4, 3), mm(7, 6), b];
    assert!(straighten::candidates(&board, 1, &too_long).is_empty());
    let low = V2::new(10_000_000, 1_500_000);
    let clean = [a, V2::new(500_000, 500_000), mm(1, 1), V2::new(1_500_000, 1_500_000), low];
    assert!(straighten::candidates(&board, 1, &clean).is_empty());
    let short = [a, V2::new(750_000, 750_000), V2::new(1_750_000, 750_000), V2::new(2_500_000, 1_500_000), low];
    let candidates = straighten::candidates(&board, 1, &short);
    assert_eq!(candidates[0], [a, V2::new(9_250_000, 0), V2::new(10_000_000, 750_000), low]);
}

#[test]
fn a_margin_shift_that_slants_two_legs_into_another_parts_courtyard_is_refused() {
    let (engine, _) = on_disk(
        "dfm-courtyard",
        r#"
        (footprint "Package_Test:Other" (layer "F.Cu")(at 103 100)(uuid "91876543-0000-4000-8000-000000000010")
        (pad "1" smd rect (at 0 0)(size 1 1)(layers "F.Cu")(net "B")(uuid "91876543-0000-4000-8000-000000000011"))
        (fp_rect (start -1 -1) (end 1 1) (stroke (width 0.05) (type solid)) (fill none) (layer "F.CrtYd") (uuid "91876543-0000-4000-8000-000000000012")))
        (segment (start 100 98)(end 103 98)(width 0.2)(layer "F.Cu")(net "A")(uuid "91876543-0000-4000-8000-000000000001"))
        (segment (start 103 98)(end 106 98)(width 0.2)(layer "F.Cu")(net "A")(uuid "91876543-0000-4000-8000-000000000002"))"#,
        "",
        "{}",
    );
    let board = engine.design().pcb();
    let tracks: Vec<_> = board
        .tracks
        .iter()
        .filter_map(|item| match item {
            BoardTrack::Track(t) => Some(t),
            _ => None,
        })
        .collect();
    let net = tracks[0].net;
    let courtyards = straighten::Courtyards::new(board);
    let into = [mm(100, 98), V2::new(103_000_000, 99_500_000), mm(106, 98)];
    let slanted = edit("margin", &tracks, &into, F_CU);
    let crossing = courtyards.across(net, slanted.tracks.iter().map(|t| Seg::new(t.start, t.end)));
    assert!((crossing - 2.0 * 3_354_101.966).abs() < 1.0, "{crossing}");
    assert!(adds_courtyard_crossing(&courtyards, &slanted, net, &tracks));
    assert!(!adds_courtyard_crossing(&courtyards, &edit("acute", &tracks, &into, F_CU), net, &tracks));
    let away = edit("margin", &tracks, &[mm(100, 98), V2::new(103_000_000, 97_900_000), mm(106, 98)], F_CU);
    assert!(!adds_courtyard_crossing(&courtyards, &away, net, &tracks));
}

#[test]
fn a_via_in_the_middle_of_an_edit_is_a_fixed_end_even_when_both_tracks_share_a_layer() {
    let (engine, _) = on_disk(
        "dfm-branch",
        r#"
        (segment (start 100 100)(end 102 102)(width 0.2)(layer "F.Cu")(net "A")(uuid "51876543-0000-4000-8000-000000000001"))
        (segment (start 102 102)(end 105 100)(width 0.2)(layer "F.Cu")(net "A")(uuid "51876543-0000-4000-8000-000000000002"))
        (via (at 102 102)(size 0.6)(drill 0.3)(layers "F.Cu" "B.Cu")(net "A")(uuid "51876543-0000-4000-8000-000000000003"))"#,
        "",
        "{}",
    );
    let board = engine.design().pcb();
    let tracks: Vec<_> = board
        .tracks
        .iter()
        .filter_map(|item| match item {
            BoardTrack::Track(t) if t.layer == F_CU => Some(t),
            _ => None,
        })
        .collect();
    let paths = chains(board, &tracks, tracks[0].net);
    assert_eq!(paths.len(), 2);
    assert!(paths.iter().all(|(_, p)| p.len() == 2 && p.contains(&mm(102, 102))));
}

#[test]
fn a_bridge_can_lose_both_vias_only_when_the_other_layer_joins_both_ends() {
    let (engine, _) = on_disk(
        "dfm-bridge",
        r#"
        (segment (start 100 100)(end 102 100)(width 0.25)(layer "F.Cu")(net "A")(uuid "61876543-0000-4000-8000-000000000001"))
        (segment (start 102 100)(end 105 100)(width 0.2)(layer "B.Cu")(net "A")(uuid "61876543-0000-4000-8000-000000000002"))
        (segment (start 105 100)(end 107 100)(width 0.25)(layer "F.Cu")(net "A")(uuid "61876543-0000-4000-8000-000000000003"))
        (via (at 102 100)(size 0.6)(drill 0.3)(layers "F.Cu" "B.Cu")(net "A")(uuid "61876543-0000-4000-8000-000000000004"))
        (via (at 105 100)(size 0.6)(drill 0.3)(layers "F.Cu" "B.Cu")(net "A")(uuid "61876543-0000-4000-8000-000000000005"))"#,
        r#"(version 1)
        (rule "front" (layer "F.Cu") (constraint track_width (opt 0.25mm)))"#,
        "{}",
    );
    let board = engine.design().pcb();
    let mut legs = Vec::new();
    let mut holes = Vec::new();
    for item in &board.tracks {
        match item {
            BoardTrack::Track(t) => legs.push(t),
            BoardTrack::Via(v) => holes.push(v),
        }
    }
    let bridge = legs.iter().find(|t| t.layer != F_CU).unwrap();
    let path = [mm(102, 100), mm(105, 100)];
    assert_eq!(vias::bridge(&[*bridge], &holes, &path, &legs), Some(F_CU));
    assert_eq!(vias::bridge(&[*bridge], &holes[..1], &path, &legs), None);
    assert_eq!(vias::bridge(&[*bridge], &holes, &path, &legs[..2]), None);
    let mut candidate = edit("vias", &[*bridge], &path, F_CU);
    candidate.remove.extend(holes.iter().map(|via| via.uuid));
    let inputs = RouterInputs::of(engine.design(), engine.project.as_ref(), None, None);
    let changes = board.tracks.iter().cloned().map(|item| BoardChange::Add { item, group: None }).collect();
    let entry = Entry { of: vec![0], changes, narrowed: None };
    let mut ids = CopperIds::new(board, &entry.changes);
    let result = trial(board, &inputs, &candidate, &entry, &mut ids, &Job::default());
    assert_eq!(result.err().as_deref(), Some("explicit track width"));
    candidate.tracks[0].width = 250_000;
    let accepted = trial(board, &inputs, &candidate, &entry, &mut ids, &Job::default()).unwrap();
    assert_eq!(accepted.changes.len(), 3);
    assert!(accepted.changes.iter().filter_map(written).all(|item| matches!(item, BoardTrack::Track(t) if t.layer == F_CU && t.width == 250_000)));
}

#[test]
fn a_shortcut_hitting_another_nets_via_preserves_the_original_chain() {
    let (engine, _) = on_disk(
        "dfm-undo",
        r#"
        (footprint "Package_Test:Source" (layer "F.Cu")(at 100 100)(uuid "81876543-0000-4000-8000-000000000010")
        (pad "1" smd rect (at 0 0)(size 1 1)(layers "F.Cu")(net "A")(uuid "81876543-0000-4000-8000-000000000011")))
        (segment (start 100 100)(end 103 103)(width 0.2)(layer "F.Cu")(net "A")(uuid "81876543-0000-4000-8000-000000000001"))
        (segment (start 103 103)(end 106 100)(width 0.2)(layer "F.Cu")(net "A")(uuid "81876543-0000-4000-8000-000000000002"))
        (via (at 103 100)(free yes)(size 0.8)(drill 0.4)(layers "F.Cu" "B.Cu")(net "B")(uuid "81876543-0000-4000-8000-000000000003"))"#,
        "",
        "{}",
    );
    let board = engine.design().pcb();
    let before = crate::pcb::write_board(board);
    let tracks: Vec<_> = board
        .tracks
        .iter()
        .filter_map(|i| match i {
            BoardTrack::Track(t) => Some(t),
            _ => None,
        })
        .collect();
    let candidate = edit("straighten", &tracks, &[mm(100, 100), mm(106, 100)], F_CU);
    let inputs = RouterInputs::of(engine.design(), engine.project.as_ref(), None, None);
    let changes = tracks.iter().map(|t| BoardChange::Add { item: BoardTrack::Track((*t).clone()), group: None }).collect();
    let entry = Entry { of: vec![0], changes, narrowed: None };
    let mut ids = CopperIds::new(board, &entry.changes);
    let why = trial(board, &inputs, &candidate, &entry, &mut ids, &Job::default()).err().unwrap();
    assert!(["Clearance violation", "Shorting items", "Items shorting two nets"].contains(&why.as_str()), "{why}");
    assert_eq!(crate::pcb::write_board(board), before);

    let mut crossing = board.clone();
    let foreign = crossing.find_net_by_name("B").unwrap();
    let obstacle = crossing.tracks.iter_mut().find(|item| item.net() == foreign).unwrap();
    *obstacle = BoardTrack::Track(Track {
        start: mm(103, 99),
        end: mm(103, 101),
        net: foreign,
        uuid: obstacle.uuid(),
        ..tracks[0].clone()
    });
    let result = trial(&crossing, &inputs, &candidate, &entry, &mut ids, &Job::default());
    assert_eq!(result.err().as_deref(), Some("copper changed net"));
}

#[test]
fn an_acute_join_between_entries_keeps_the_shared_pad_fixed() {
    let (engine, _) = on_disk(
        "dfm-split-entry",
        r#"
        (segment (start 100 100)(end 104 100)(width 0.2)(layer "F.Cu")(net "A")(uuid "71876543-0000-4000-8000-000000000011"))
        (segment (start 100 100)(end 103 103)(width 0.2)(layer "F.Cu")(net "A")(uuid "71876543-0000-4000-8000-000000000012"))"#,
        "",
        "{}",
    );
    let board = engine.design().pcb();
    let diagonal = board
        .tracks
        .iter()
        .find_map(|item| match item {
            BoardTrack::Track(t) if t.end == mm(103, 103) => Some(t),
            _ => None,
        })
        .unwrap();
    assert!(acute::sharp_joint(board, diagonal));
    let edits = acute::branches(board, &[diagonal]);
    assert_eq!(edits.len(), 1);
    let edit = &edits[0];
    assert_eq!(edit.remove, BTreeSet::from([diagonal.uuid]));
    let notch = V2::new(100_000_000, 100_500_000);
    let rejoin = V2::new(100_500_000, 100_500_000);
    let legs: Vec<_> = edit.tracks.iter().map(|t| (t.start, t.end)).collect();
    assert_eq!(legs, [(mm(100, 100), notch), (notch, rejoin), (rejoin, mm(103, 103))]);
}

#[test]
fn trimming_a_shared_prefix_retains_the_entire_run_at_its_original_width() {
    let (engine, _) = on_disk(
        "dfm-overlap",
        r#"
        (segment (start 100 100)(end 104 100)(width 0.2)(layer "F.Cu")(net "A")(uuid "71876543-0000-4000-8000-000000000011"))
        (segment (start 101 100)(end 100 100)(width 0.2)(layer "F.Cu")(net "A")(uuid "71876543-0000-4000-8000-000000000012"))"#,
        "",
        "{}",
    );
    let board = engine.design().pcb();
    let tracks: Vec<_> = board
        .tracks
        .iter()
        .filter_map(|item| match item {
            BoardTrack::Track(t) => Some(t),
            _ => None,
        })
        .collect();
    let edits = acute::branches(board, &tracks);
    assert_eq!(edits.len(), 1);
    let tail = &edits[0].tracks[0];
    assert_eq!((tail.start, tail.end, tail.width), (mm(101, 100), mm(104, 100), 200_000));
    let wide = Track { start: mm(100, 100), width: 300_000, ..tail.clone() };
    assert!(acute::branches(board, &[&wide]).is_empty());
}

#[test]
fn an_overlapping_branch_meets_the_unchanged_trunk_at_a_right_angle() {
    let (engine, _) = on_disk(
        "dfm-overlap-tee",
        r#"
        (segment (start 100 100)(end 104 100)(width 0.2)(layer "F.Cu")(net "A")(uuid "71876543-0000-4000-8000-000000000011"))
        (segment (start 101 100)(end 100 100)(width 0.2)(layer "F.Cu")(net "A")(uuid "71876543-0000-4000-8000-000000000012"))
        (segment (start 101 100)(end 103 102)(width 0.2)(layer "F.Cu")(net "A")(uuid "71876543-0000-4000-8000-000000000013"))"#,
        "",
        "{}",
    );
    let board = engine.design().pcb();
    let tracks: Vec<_> = board
        .tracks
        .iter()
        .filter_map(|item| match item {
            BoardTrack::Track(t) if t.end != mm(104, 100) => Some(t),
            _ => None,
        })
        .collect();
    let candidate = acute::branches(board, &tracks).into_iter().find(|e| e.tee.is_some()).unwrap();
    let inputs = RouterInputs::of(engine.design(), engine.project.as_ref(), None, None);
    let changes = tracks.iter().map(|t| BoardChange::Add { item: BoardTrack::Track((*t).clone()), group: None }).collect();
    let entry = Entry { of: vec![0], changes, narrowed: None };
    let mut ids = CopperIds::new(board, &entry.changes);
    let edited = trial(board, &inputs, &candidate, &entry, &mut ids, &Job::default()).unwrap();
    let segments: Vec<_> = edited
        .changes
        .iter()
        .filter_map(written)
        .filter_map(|t| match t {
            BoardTrack::Track(t) => Some((t.start, t.end)),
            _ => None,
        })
        .collect();
    let contact = V2::new(101_500_000, 100_000_000);
    let corner = V2::new(101_500_000, 100_500_000);
    assert_eq!(segments, [(contact, corner), (corner, mm(103, 102))]);
}

#[test]
fn a_retraced_diagonal_leaves_the_trunk_at_right_angles_without_losing_the_far_end() {
    let (engine, _) = on_disk(
        "dfm-diagonal-tee",
        r#"
        (segment (start 100 100)(end 100.45 100.45)(width 0.3)(layer "B.Cu")(net "A")(uuid "71876543-0000-4000-8000-000000000011"))
        (segment (start 100.06 100.06)(end 100 100)(width 0.3)(layer "B.Cu")(net "A")(uuid "71876543-0000-4000-8000-000000000012"))
        (segment (start 102 100.06)(end 100.06 100.06)(width 0.3)(layer "B.Cu")(net "A")(uuid "71876543-0000-4000-8000-000000000013"))"#,
        "",
        "{}",
    );
    let board = engine.design().pcb();
    let tracks: Vec<_> = board.tracks.iter().filter_map(|item| match item {
        BoardTrack::Track(t) if t.start != mm(100, 100) => Some(t),
        _ => None,
    }).collect();
    let edits = acute::branches(board, &tracks);
    let [candidate] = edits.as_slice() else { panic!("expected a single diagonal tee") };
    assert_eq!(candidate.remove, tracks.iter().map(|track| track.uuid).collect::<BTreeSet<_>>());
    let inputs = RouterInputs::of(engine.design(), engine.project.as_ref(), None, None);
    let changes = tracks.iter().map(|t| BoardChange::Add { item: BoardTrack::Track((*t).clone()), group: None }).collect();
    let entry = Entry { of: vec![0], changes, narrowed: None };
    let mut ids = CopperIds::new(board, &entry.changes);
    let edited = trial(board, &inputs, candidate, &entry, &mut ids, &Job::default()).unwrap();
    let segments: Vec<_> = edited.changes.iter().filter_map(written).filter_map(|item| match item {
        BoardTrack::Track(t) => Some((t.start, t.end, t.width)),
        _ => None,
    }).collect();
    let contact = V2::new(100_255_000, 100_255_000);
    let elbow = V2::new(100_450_000, 100_060_000);
    assert_eq!(segments, [(contact, elbow, 300_000), (elbow, V2::new(102_000_000, 100_060_000), 300_000)]);
}

fn octilinear(path: &[V2]) -> bool {
    path.windows(2).all(|p| {
        let d = p[1] - p[0];
        d.x == 0 || d.y == 0 || d.x.abs() == d.y.abs()
    })
}

#[test]
fn a_forty_five_degree_corner_is_bevelled_with_a_right_angle_and_a_135_degree_joint() {
    let axial_first = acute::bevel(&[mm(5, 0), mm(0, 0), mm(5, 5)]).unwrap();
    assert_eq!(axial_first, [mm(5, 0), V2::new(500_000, 0), V2::new(500_000, 500_000), mm(5, 5)]);
    let diagonal_first = acute::bevel(&[mm(5, 5), mm(0, 0), mm(5, 0)]).unwrap();
    assert_eq!(diagonal_first, [mm(5, 5), V2::new(500_000, 500_000), V2::new(500_000, 0), mm(5, 0)]);
    let short_diagonal = acute::bevel(&[mm(5, 0), mm(0, 0), V2::new(600_000, -600_000)]).unwrap();
    assert_eq!(short_diagonal, [mm(5, 0), V2::new(300_000, 0), V2::new(300_000, -300_000), V2::new(600_000, -600_000)]);
    assert!(octilinear(&axial_first) && octilinear(&diagonal_first) && octilinear(&short_diagonal));
}

#[test]
fn an_axial_track_leaving_a_diagonal_neighbour_at_45_degrees_rejoins_its_own_line_at_135_degrees() {
    let (engine, _) = on_disk(
        "dfm-octilinear-branch",
        r#"
        (segment (start 100 100)(end 103 103)(width 0.2)(layer "F.Cu")(net "A")(uuid "71876543-0000-4000-8000-000000000011"))
        (segment (start 100 100)(end 104 100)(width 0.2)(layer "F.Cu")(net "A")(uuid "71876543-0000-4000-8000-000000000012"))"#,
        "",
        "{}",
    );
    let board = engine.design().pcb();
    let axial = board
        .tracks
        .iter()
        .find_map(|item| match item {
            BoardTrack::Track(t) if t.end == mm(104, 100) => Some(t),
            _ => None,
        })
        .unwrap();
    let edits = acute::branches(board, &[axial]);
    let [edit] = edits.as_slice() else { panic!("expected one branch repair") };
    let path: Vec<_> = std::iter::once(edit.tracks[0].start).chain(edit.tracks.iter().map(|t| t.end)).collect();
    assert_eq!(path, [mm(100, 100), V2::new(100_250_000, 99_750_000), V2::new(100_500_000, 100_000_000), mm(104, 100)]);
    assert!(octilinear(&path));
}

#[test]
fn a_pad_entry_at_45_degrees_is_recentred_with_octilinear_copper_or_left_alone() {
    let (engine, _) = on_disk(
        "dfm-octilinear-entry",
        r#"
        (footprint "Package_Test:Long" (layer "F.Cu")(at 100 100)(uuid "81876543-0000-4000-8000-000000000020")
        (pad "1" smd rect (at 0 0)(size 3 1)(layers "F.Cu")(net "A")(uuid "81876543-0000-4000-8000-000000000021")))
        (segment (start 100 100)(end 120 120)(width 0.2)(layer "F.Cu")(net "A")(uuid "81876543-0000-4000-8000-000000000022"))"#,
        "",
        "{}",
    );
    let board = engine.design().pcb();
    let track = board
        .tracks
        .iter()
        .find_map(|item| match item {
            BoardTrack::Track(t) => Some(t),
            _ => None,
        })
        .unwrap();
    let long = acute::centre_entry(board, track, &[mm(100, 100), mm(120, 120)]).unwrap();
    assert_eq!(long, [mm(100, 100), V2::new(101_600_000, 100_000_000), V2::new(101_600_000, 101_600_000), mm(120, 120)]);
    assert!(octilinear(&long));
    assert_eq!(acute::centre_entry(board, track, &[mm(100, 100), mm(110, 110)]), None);
}
