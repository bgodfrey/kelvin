use super::*;
use crate::router::pns_kicad_iface::PreviewShape;

fn drag_board(name: &str, items: &str, layers: i32) -> (Engine, std::path::PathBuf) {
    let file = crate::test_ref::scratch(name).join("b.kicad_pcb");
    let mut empty = crate::pcb::board::Board::default();
    empty.set_copper_layer_count(layers);
    std::fs::write(&file, crate::pcb::write_board(&empty)).unwrap();
    let mut engine = Engine::open(&file).unwrap();
    engine
        .apply_batch(&[call("item.add", json!({ "document": "b.kicad_pcb", "text": items }))])
        .unwrap();
    engine.save().unwrap();
    (Engine::open(&file).unwrap(), file)
}

const END: &str = r#"
(segment (start 10 20) (end 15 20) (width 0.25) (layer "F.Cu") (net "N1") (uuid "dddddddd-0000-4000-8000-000000000005"))
(segment (start 18 20) (end 18 20.1) (width 0.25) (layer "F.Cu") (net "N2") (uuid "dddddddd-0000-4000-8000-000000000006"))"#;

fn approach(engine: &mut Engine, samples: &[f64]) {
    step(
        engine,
        "route.drag",
        json!({"at":mm(15.,20.), "items":["dddddddd-0000-4000-8000-000000000005"]}),
    );
    for &x in samples {
        step(engine, "route.move", json!({"at":mm(x,20.)}));
    }
}

#[test]
fn drag_boundary_survives_drop_and_reopen_across_mouse_histories() {
    let mut boundary = None;
    for (index, x) in [15.1, 16., 17., 17.4, 17.5, 17.6, 15., 19.].into_iter().enumerate() {
        let (mut engine, file) = drag_board(&format!("drag-end-{index}"), END, 2);
        let original = segments(&engine);
        let revision = engine.revision();
        approach(&mut engine, &[x, 18.]);
        let preview = engine.route_preview().unwrap();
        let chain = preview
            .items
            .iter()
            .find_map(|item| match &item.shape {
                PreviewShape::Chain { points, .. } if points.contains(&V2::new(10_000_000, 20_000_000)) => Some(points),
                _ => None,
            })
            .unwrap();
        let end = chain.iter().max_by_key(|p| p.x).unwrap();
        assert_eq!(chain.len(), 2);
        assert_eq!(end.y, 20_000_000);
        assert!((17_500_000..18_000_000).contains(&end.x), "{x}: {chain:?}");
        assert_eq!(*boundary.get_or_insert(end.x), end.x);
        assert_eq!(engine.revision(), revision);
        step(&mut engine, "route.drag_fix", json!({"at":mm(18.,20.)}));
        let saved = segments(&engine);
        assert_eq!(saved.len(), 2);
        assert!(saved.contains(&(chain[0], chain[1], 250_000)));
        engine.save().unwrap();
        assert_eq!(segments(&Engine::open(&file).unwrap()), saved);
        engine.undo().unwrap();
        assert_eq!(segments(&engine), original);
    }

    let neighbour = (V2::new(18_000_000, 20_000_000), V2::new(18_000_000, 20_100_000), 250_000);
    for mode in ["hug", "shove"] {
        let (mut engine, _) = drag_board(&format!("drag-end-mode-{mode}"), END, 2);
        let original = segments(&engine);
        step(
            &mut engine,
            "route.drag",
            json!({"at":mm(15.,20.), "items":["dddddddd-0000-4000-8000-000000000005"], "mode":mode}),
        );
        step(&mut engine, "route.move", json!({"at":mm(19.,20.)}));
        step(&mut engine, "route.drag_fix", json!({"at":mm(19.,20.)}));
        let lays = segments(&engine);
        assert_eq!(lays.contains(&neighbour), mode == "hug", "{mode}: {lays:?}");
        assert!(lays.iter().any(|(a, b, _)| [*a, *b].contains(&V2::new(19_000_000, 20_000_000))));
        engine.undo().unwrap();
        assert_eq!(segments(&engine), original);
    }
}

#[test]
fn drag_cannot_apply_a_preview_after_the_obstacle_moves() {
    let mut engine = board("drag-stale", END);
    approach(&mut engine, &[18.]);
    engine
        .apply_batch(&[call(
            "item.move",
            json!({"ids":["dddddddd-0000-4000-8000-000000000006"],"dx":-1_000_000,"dy":0}),
        )])
        .unwrap();
    let revision = engine.revision();
    let edited = segments(&engine);
    assert_eq!(edited[0].1.x, 15_000_000);
    assert_eq!(edited[1].0.x, 17_000_000);
    let drop = step(&mut engine, "route.drag_fix", json!({"at":mm(18.,20.)}));
    assert!(drop.applied.is_none());
    assert_eq!(engine.revision(), revision);
    assert_eq!(segments(&engine), edited);
}

const SECOND: &str = "dddddddd-0000-4000-8000-000000000002";
const THIRD: &str = "dddddddd-0000-4000-8000-000000000003";

fn via_rows() -> String {
    let mut items = String::new();
    for (id, y) in [(1, 18), (2, 20), (3, 22)] {
        items += &format!(
            r#"
(via (at 20 {y}) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net "N{id}") (uuid "dddddddd-0000-4000-8000-00000000000{id}"))
(segment (start 12 {y}) (end 20 {y}) (width 0.25) (layer "F.Cu") (net "N{id}") (uuid "dddddddd-0000-4000-8000-00000000001{id}"))
(segment (start 20 {y}) (end 28 {y}) (width 0.25) (layer "B.Cu") (net "N{id}") (uuid "dddddddd-0000-4000-8000-00000000002{id}"))"#
        );
    }
    items
}

fn copper(engine: &Engine) -> Vec<BoardTrack> {
    let mut tracks = engine.design().pcb().tracks.to_vec();
    tracks.sort_by_key(BoardTrack::uuid);
    tracks
}

fn check_rows(engine: &Engine, xs: [i32; 3]) {
    let board = engine.design().pcb();
    assert_eq!(tracks(engine), (6, 3));
    for (i, x) in xs.into_iter().enumerate() {
        let y = 18_000_000 + i as i32 * 2_000_000;
        let pos = V2::new(x * 1_000_000, y);
        let net = board.find_net_by_name(&format!("N{}", i + 1)).unwrap();
        let uuid = format!("dddddddd-0000-4000-8000-{:012}", i + 1);
        assert!(
            board
                .tracks
                .iter()
                .any(|t| matches!(t, BoardTrack::Via(v) if v.pos == pos && v.net == net && v.uuid.to_string() == uuid))
        );
        for (layer, far) in [(crate::pcb::layer::F_CU, 12_000_000), (B_CU, 28_000_000)] {
            let fixed = V2::new(far, y);
            assert!(
                board
                    .tracks
                    .iter()
                    .any(|t| matches!(t, BoardTrack::Track(s) if s.net == net && s.layer == layer &&
                ((s.start == fixed && s.end == pos) || (s.start == pos && s.end == fixed)))),
                "{pos:?} {layer:?}"
            );
        }
    }
}

#[test]
fn drag_moves_all_selected_vias_and_both_exits_in_either_order_with_one_undo() {
    for mode in ["mark_obstacles", "walkaround", "shove", "hug"] {
        for (index, ids) in [[SECOND, THIRD], [THIRD, SECOND]].into_iter().enumerate() {
            let (mut engine, file) = drag_board(&format!("drag-group-{mode}-{index}"), &via_rows(), 2);
            let original = copper(&engine);
            let revision = engine.revision();
            step(&mut engine, "route.drag", json!({"at":mm(20.,20.),"items":ids,"mode":mode}));
            step(&mut engine, "route.move", json!({"at":mm(22.,20.)}));
            let mut centers: Vec<_> = engine
                .route_preview()
                .unwrap()
                .items
                .into_iter()
                .filter_map(|item| match item.shape {
                    PreviewShape::Via { center, .. } => Some((center.x, center.y)),
                    _ => None,
                })
                .collect();
            centers.sort_unstable();
            assert_eq!(centers, [(22_000_000, 20_000_000), (22_000_000, 22_000_000)]);
            assert_eq!(engine.revision(), revision);
            step(&mut engine, "route.drag_fix", json!({"at":mm(22.,20.)}));
            let xs = [20, 22, 22];
            check_rows(&engine, xs);
            engine.save().unwrap();
            check_rows(&Engine::open(&file).unwrap(), xs);
            engine.undo().unwrap();
            assert_eq!(copper(&engine), original);
        }
    }
}

#[test]
fn drag_translates_a_shared_inner_trace_once_and_cancel_discards_the_branch() {
    let items = format!(
        r#"
(via (at 20 20) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net "N2") (uuid "{SECOND}"))
(via (at 20 22) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net "N2") (uuid "{THIRD}"))
(segment (start 20 20) (end 20 22) (width 0.25) (layer "In1.Cu") (net "N2") (uuid "dddddddd-0000-4000-8000-000000000012"))"#
    );
    let (mut engine, file) = drag_board("drag-shared", &items, 4);
    let original = copper(&engine);
    let revision = engine.revision();
    for cancel in [true, false] {
        step(&mut engine, "route.drag", json!({"at":mm(20.,20.),"items":[THIRD,SECOND],"layer":"B.Cu"}));
        step(&mut engine, "route.move", json!({"at":mm(22.,20.)}));
        let ended = if cancel {
            let ended = step(&mut engine, "route.cancel", json!({}));
            assert_eq!(engine.revision(), revision);
            assert_eq!(copper(&engine), original);
            ended
        } else {
            step(&mut engine, "route.drag_fix", json!({"at":mm(22.,20.)}))
        };
        assert_eq!(ended.layer, "B.Cu");
    }
    engine.save().unwrap();
    let saved = Engine::open(&file).unwrap();
    assert_eq!(tracks(&saved), (1, 2));
    let mut ends = Vec::new();
    for track in copper(&saved) {
        match track {
            BoardTrack::Track(s) => {
                assert_eq!(s.layer, crate::pcb::layer::PcbLayerId(4));
                assert_eq!(s.start.x, 22_000_000);
                assert_eq!(s.end.x, 22_000_000);
                ends.extend([s.start.y, s.end.y]);
            }
            BoardTrack::Via(v) => assert_eq!(v.pos.x, 22_000_000),
        }
    }
    ends.sort_unstable();
    assert_eq!(ends, [20_000_000, 22_000_000]);
    engine.undo().unwrap();
    assert_eq!(copper(&engine), original);
}

#[test]
fn drag_refuses_locked_missing_or_blocked_members_without_a_partial_commit() {
    let locked = via_rows().replace("(via (at 20 22)", "(via (locked yes) (at 20 22)");
    let mut engine = board("drag-locked", &locked);
    let revision = engine.revision();
    for ids in [
        [SECOND, THIRD],
        [THIRD, SECOND],
        [SECOND, SECOND],
        [SECOND, "dddddddd-0000-4000-8000-000000000099"],
    ] {
        assert!(engine.route_step("route.drag", &json!({"at":mm(20.,20.),"items":ids})).is_err());
        assert_eq!(engine.revision(), revision);
    }
    let blocked = via_rows()
        + r#"(segment (start 21.5 22) (end 21.5 22.2) (width 0.25) (layer "F.Cu") (net "N1") (uuid "dddddddd-0000-4000-8000-000000000004"))"#;
    let mut engine = board("drag-blocked", &blocked);
    let original = copper(&engine);
    let revision = engine.revision();
    step(&mut engine, "route.drag", json!({"at":mm(20.,20.),"items":[SECOND,THIRD],"mode":"mark_obstacles"}));
    step(&mut engine, "route.move", json!({"at":mm(20.5,20.)}));
    step(&mut engine, "route.move", json!({"at":mm(22.,20.)}));
    let result = step(&mut engine, "route.drag_fix", json!({"at":mm(22.,20.)}));
    assert!(result.applied.is_none());
    assert_eq!(engine.revision(), revision);
    assert_eq!(copper(&engine), original);
    let stitched = r#"(footprint "P" (layer "F.Cu") (at 20 22) (uuid "dddddddd-0000-4000-8000-000000000011")
  (pad "1" smd circle (at 0 0) (size 0.6 0.6) (layers "F.Cu") (net "GND") (uuid "dddddddd-0000-4000-8000-000000000012")))
(via (at 20 22) (size 0.5) (drill 0.3) (layers "F.Cu" "B.Cu") (net "GND") (uuid "dddddddd-0000-4000-8000-000000000013"))
(segment (start 10 20) (end 30 20) (width 0.25) (layer "B.Cu") (net "N1") (uuid "dddddddd-0000-4000-8000-000000000014"))"#;
    let mut engine = board("drag-off-pad", stitched);
    step(&mut engine, "route.drag", json!({"at":mm(20.,20.),"items":["dddddddd-0000-4000-8000-000000000014"],"layer":"B.Cu","mode":"shove"}));
    (1..=30).for_each(|moved| drop(step(&mut engine, "route.move", json!({"at":mm(20.,20. + 0.1 * f64::from(moved))}))));
    step(&mut engine, "route.drag_fix", json!({"at":mm(20.,23.)}));
    let vias: Vec<V2> = engine.design().pcb().tracks.iter().filter_map(|track| if let BoardTrack::Via(via) = track { Some(via.pos) } else { None }).collect();
    assert!(vias.iter().all(|at| (*at - V2::new(20_000_000, 22_000_000)).euclidean_norm() < 300_000), "the via left its pad: {vias:?}");
    assert!(segments(&engine).iter().any(|(start, _, _)| start.y > 20_500_000), "the trace follows the hand up to the via");
}
