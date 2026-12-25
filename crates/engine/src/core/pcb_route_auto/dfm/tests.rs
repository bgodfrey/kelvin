use super::*;
use crate::core::route_critic_tests::on_disk;
use crate::pcb::layer::F_CU;

fn mm(x: i32, y: i32) -> V2 {
    V2::new(x * 1_000_000, y * 1_000_000)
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
