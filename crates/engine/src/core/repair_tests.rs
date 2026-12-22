use super::Engine;
use super::pcb_tests::{board, call};
use super::route_tests::{footprint, pair_pad};
use crate::pcb::item_bbox::{footprint_bbox, track_bbox};
use crate::pcb::write_board;
use serde_json::json;

fn connected(name: &str) -> Engine {
    let mut engine = board(
        name,
        &format!(
            "{} {}",
            footprint(1, (10.0, 10.0), &pair_pad(1, "A")),
            footprint(2, (12.0, 10.0), &pair_pad(2, "A"))
        ),
    );
    let routed = engine.apply_batch(&[call("board.autoroute", json!({}))]).unwrap();
    assert_eq!(routed.output[0]["routed"], 1);
    engine
}

#[test]
fn a_footprint_that_was_not_moved_gives_an_empty_scope() {
    let mut engine = connected("repair-connected");
    let before = write_board(engine.design().pcb());
    let depth = engine.undo_depth();
    let applied = engine.apply_batch(&[call("board.autoroute", json!({"moved":["P1"]}))]).unwrap();
    assert_eq!(applied.output[0]["repair"]["status"], "nothing to repair");
    assert_eq!(applied.output[0]["repair"]["ripped"], 0);
    for args in [
        json!({"moved":["P3"]}),
        json!({"moved":["P1"],"nets":["A"]}),
        json!({"moved":["P1"],"unlock_regions_mm":[[0,0,20,20]]}),
    ] {
        assert!(engine.apply_batch(&[call("board.autoroute", args)]).is_err());
    }
    assert_eq!(engine.undo_depth(), depth);
    assert_eq!(write_board(engine.design().pcb()), before);
}

#[test]
fn a_repair_leaves_a_locked_and_a_kept_track_in_the_halo_alone() {
    for locked in [true, false] {
        let mut engine = connected(if locked { "repair-locked" } else { "repair-kept" });
        let pcb = engine.design().pcb();
        let id = pcb.footprints[0].uuid.to_string();
        let track = pcb.tracks[0].uuid();
        if locked {
            let crate::pcb::track::BoardTrack::Track(t) = &mut engine.design.pcb_mut().tracks[0] else {
                panic!()
            };
            t.locked = true;
        }
        engine.apply_batch(&[call("item.move", json!({"ids":[id],"dy":1_000_000}))]).unwrap();
        let before = engine.design().pcb().tracks[0].clone();
        let keep = if locked { vec![] } else { vec!["A"] };
        let applied = engine
            .apply_batch(&[call("board.autoroute", json!({"moved":["P1"],"keep_nets":keep}))])
            .unwrap();
        assert_eq!(applied.output[0]["repair"]["ripped"], 0);
        assert_eq!(engine.design().pcb().tracks.iter().find(|t| t.uuid() == track), Some(&before));
    }
}

#[test]
fn a_retry_rejoins_a_moved_pad_to_a_distant_stub_or_junction_without_routing_other_opens() {
    for junction in [false,true] {
        retry_moved_pad(junction);
    }
}

fn retry_moved_pad(junction: bool) {
    let mut items = [
        footprint(1, (10., 10.), &pair_pad(1, "A")),
        footprint(2, (14., 10.), &pair_pad(2, "A")),
        footprint(3, (6., 12.), &pair_pad(3, "B")),
        footprint(4, (10., 12.), &pair_pad(4, "B")),
        r#"(segment (start 14 10) (end 10 10) (width 0.4) (layer "F.Cu") (net "A") (uuid "eeeeeeee-0000-4000-8000-000000000100"))"#.to_owned(),
    ].concat();
    if junction {
        items += &footprint(5,(10.,6.),&pair_pad(5,"A"));
        items += r#"(segment (start 10 10) (end 10 6) (width 0.4) (layer "F.Cu") (net "A") (uuid "eeeeeeee-0000-4000-8000-000000000101"))"#;
    }
    let mut engine = board(if junction {"repair-junction"} else {"repair-detached"}, &items);
    let pad_owner = engine.design().pcb().footprints[0].uuid;
    engine.apply_batch(&[call("item.move", json!({"ids":[pad_owner.to_string()],"dx":-8_000_000}))]).unwrap();
    let before = engine.design().pcb().clone();
    let local = engine.apply_batch(&[call("board.autoroute", json!({"moved":["P1"]}))]).unwrap();
    let digest = super::autoroute_digest(&local.output[0], 3);
    assert_eq!(digest["repair"]["outside"], 1, "{digest}");
    assert_eq!(digest["status"], "partial", "{digest}");
    assert_eq!(write_board(engine.design().pcb()), write_board(&before));
    let result = engine.apply_batch(&[call("board.autoroute", json!({"moved":["P1"], "retry":true}))]).unwrap();
    let after = engine.design().pcb();
    assert_eq!(result.output[0]["repair"]["connections_closed"], 1, "{}", result.output[0]);
    assert!(before.tracks.iter().all(|item| after.tracks.contains(item)));
    let opens = crate::pcb::connectivity::ConnectivityData::build(&mut after.clone()).unconnected_edges();
    assert_eq!(opens.len(), 1);
    assert_eq!(after.net_name(opens[0].net), "B");
    engine.undo().unwrap();
    assert_eq!(write_board(engine.design().pcb()), write_board(&before));
}

#[test]
fn moving_a_part_and_repairing_touches_only_copper_near_it() {
    repair_pic(json!({"moved":["U5"]}));
}

#[test]
fn repairing_without_dfm_avoids_an_acute_tee_after_the_last_via() {
    repair_pic(json!({"moved":["U5"],"dfm":false}));
}

fn moved_part(name: &str, reference: &str, dx: i32) -> (Engine, std::path::PathBuf) {
    let path = crate::test_ref::reference(&format!("kicad/demos/{name}"));
    let dir = crate::test_ref::scratch("repair-moved");
    for entry in std::fs::read_dir(path).unwrap() {
        let entry = entry.unwrap();
        if entry.path().is_file() {
            std::fs::copy(entry.path(), dir.join(entry.file_name())).unwrap();
        }
    }
    let mut engine = Engine::open(&dir.join(format!("{name}.kicad_pro"))).unwrap();
    let id = engine.design().pcb().footprints.iter().find(|fp| fp.reference() == reference).unwrap().uuid;
    engine.apply_batch(&[call("item.move", json!({"ids":[id.to_string()],"dx":dx}))]).unwrap();
    (engine, dir)
}

#[test]
fn a_repair_after_a_move_matches_a_repair_after_an_explicit_refill() {
    let outcome = |refill| {
        let (mut engine, dir) = moved_part("pic_programmer", "U5", 2_000_000);
        if refill {
            engine.apply_batch(&[call("zone.fill", json!({}))]).unwrap();
        }
        let before = write_board(engine.design().pcb());
        let repair = engine.apply_batch(&[call("board.autoroute", json!({"moved":["U5"],"dfm":false}))]);
        let result = repair.map(|_| {
            let tracks = engine.design().pcb().tracks.clone();
            engine.undo().unwrap();
            tracks
        }).map_err(|error| error.to_string());
        assert_eq!(write_board(engine.design().pcb()), before);
        std::fs::remove_dir_all(dir).unwrap();
        result
    };
    let raw = outcome(false);
    let filled = outcome(true);
    assert!(raw.is_ok(), "{:?}", raw.as_ref().err());
    assert_eq!(raw, filled);
}

#[test]
fn moving_sonde_two_mm_reconnects_cut_branches_and_undo_restores_every_track() {
    let (mut engine, dir) = moved_part("sonde xilinx", "U1", 2_000_000);
    let before = write_board(engine.design().pcb());
    let result = engine.apply_batch(&[call("board.autoroute", json!({"moved":["U1"],"dfm":false}))]).unwrap();
    let report = &result.output[0]["repair"];
    assert_eq!(report["status"], "routed");
    let after = engine.design().pcb();
    let fp = after.footprints.iter().find(|fp| fp.reference() == "U1").unwrap();
    let open = crate::pcb::connectivity::ConnectivityData::build(&mut after.clone()).unconnected_edges();
    assert!(open.iter().all(|e| !fp.pads.iter().any(|pad| pad.net == e.net)));
    assert_ne!(write_board(engine.design().pcb()), before);
    engine.undo().unwrap();
    assert_eq!(write_board(engine.design().pcb()), before);
    std::fs::remove_dir_all(dir).unwrap();
}

fn repair_pic(args: serde_json::Value) {
    let (mut engine, dir) = moved_part("pic_programmer", "U5", 500_000);
    let before = engine.design().pcb().clone();
    let fp = before.footprints.iter().find(|fp| fp.reference() == "U5").unwrap();
    let mut region = footprint_bbox(&before, fp, false).unwrap();
    let halo = ((region.width() as f64).hypot(region.height() as f64) / 2.).round() as i32;
    region.inflate_by(halo.max(3_000_000));
    let result = engine.apply_batch(&[call("board.autoroute", args)]).unwrap();
    let report = &result.output[0];
    assert_eq!(
        report["repair"]["region"],
        json!([region.left(), region.top(), region.right(), region.bottom()])
    );
    let after = engine.design().pcb();
    let mut changed = 0;
    for (source, other) in [(&before, after), (after, &before)] {
        for track in source.tracks.iter().filter(|track| !other.tracks.contains(track)) {
            assert!(region.contains_box(&track_bbox(source, track)));
            changed += 1;
        }
    }
    assert!(changed * 20 <= before.tracks.len(), "{changed} of {}", before.tracks.len());
    assert_eq!(report["repair"]["status"], "routed");
    assert!(changed > 2);
    let junction = crate::geom::V2::new(210_185_000, 118_110_000);
    let mut legs = Vec::new();
    for item in &after.tracks {
        let crate::pcb::track::BoardTrack::Track(track) = item else { continue };
        if track.start == junction {
            legs.push(track.end - junction);
        } else if track.end == junction {
            legs.push(track.start - junction);
        }
    }
    assert_eq!(legs.len(), 3);
    for (i, leg) in legs.iter().enumerate() {
        assert!(legs[i + 1..].iter().all(|&other| leg.dot(other) <= 0), "acute VCC_PIC junction: {legs:?}");
    }
    assert!(report["repair"]["ripped"].as_u64().unwrap() < changed as u64);
    assert_eq!(report["repair"]["drc_new"], 0, "{report}");
    let nets: std::collections::BTreeSet<_> = fp.pads.iter().map(|pad| pad.net).filter(|&net| net > 0).collect();
    let open = crate::pcb::connectivity::ConnectivityData::build(&mut after.clone()).unconnected_edges();
    assert!(open.iter().all(|edge| !nets.contains(&edge.net)), "{report}");
    engine.undo().unwrap();
    assert_eq!(write_board(engine.design().pcb()), write_board(&before));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_pad_crossing_a_track_preserves_both_local_tails_for_reconnection() {
    let mut items = [
        footprint(1, (10., 9.), &pair_pad(1, "B")),
        footprint(2, (5., 10.), &pair_pad(2, "A")),
        footprint(3, (15., 10.), &pair_pad(3, "A")),
    ]
    .concat();
    for (i, (a, b)) in [(5, 7), (7, 8), (8, 12), (12, 13), (13, 15)].into_iter().enumerate() {
        items.push_str(&format!(
            r#"(segment (start {a} 10) (end {b} 10) (width 0.25) (layer "F.Cu") (net "A") (uuid "eeeeeeee-0000-4000-8000-{i:012}"))"#
        ));
    }
    let mut engine = board("repair-local-tails", &items);
    let id = engine.design().pcb().footprints[0].uuid;
    engine
        .apply_batch(&[call("item.move", json!({"ids":[id.to_string()],"dy":1_000_000}))])
        .unwrap();
    let before = engine.design().pcb().clone();
    let result = engine.apply_batch(&[call("board.autoroute", json!({"moved":["P1"]}))]).unwrap();
    assert_eq!(result.output[0]["repair"]["ripped"], 1);
    let after = engine.design().pcb();
    assert_eq!(before.tracks.iter().filter(|t| after.tracks.contains(t)).count(), 4);
    assert!(
        crate::pcb::connectivity::ConnectivityData::build(&mut after.clone())
            .unconnected_edges()
            .is_empty()
    );
}

#[test]
fn a_two_mm_pic_repair_stays_within_the_edit_budget_and_undo_restores_copper() {
    let (mut engine, dir) = moved_part("pic_programmer", "U5", 2_000_000);
    let before = engine.design().pcb().clone();
    engine.apply_batch(&[call("board.autoroute", json!({"moved":["U5"],"dfm":false}))]).unwrap();
    let after = engine.design().pcb();
    let edits = before.tracks.iter().filter(|t| !after.tracks.contains(t)).count()
        + after.tracks.iter().filter(|t| !before.tracks.iter().any(|old| old.uuid() == t.uuid())).count();
    engine.undo().unwrap();
    assert_eq!(write_board(engine.design().pcb()), write_board(&before));
    std::fs::remove_dir_all(dir).unwrap();
    assert!(edits > 0 && edits * 20 <= before.tracks.len(), "{edits} edits for {} tracks", before.tracks.len());
}

#[test]
fn a_track_that_turned_onto_the_old_pad_stays_and_gains_one_stub_at_its_own_width() {
    let items = [
        footprint(1, (10., 10.), &pair_pad(1, "A")),
        footprint(2, (10., 12.5), &pair_pad(2, "A")),
        r#"(segment (start 10 12.5) (end 10 10) (width 0.4) (layer "F.Cu") (net "A") (uuid "eeeeeeee-0000-4000-8000-000000000100"))"#.to_string(),
    ]
    .concat();
    let mut engine = board("repair-turn", &items);
    let id = engine.design().pcb().footprints[0].uuid;
    engine
        .apply_batch(&[call("item.move", json!({"ids":[id.to_string()],"dx":2_000_000}))])
        .unwrap();
    let before = engine.design().pcb().clone();
    let result = engine.apply_batch(&[call("board.autoroute", json!({"moved":["P1"],"dfm":false}))]).unwrap();
    assert_eq!(result.output[0]["repair"]["ripped"], 0, "{}", result.output[0]);
    let after = engine.design().pcb();
    assert!(before.tracks.iter().all(|track| after.tracks.contains(track)));
    let added: Vec<_> = after.tracks.iter().filter(|track| !before.tracks.contains(track)).collect();
    let [crate::pcb::track::BoardTrack::Track(stub)] = added.as_slice() else { panic!("{added:?}") };
    assert_eq!((stub.width, stub.layer), (400_000, crate::pcb::layer::F_CU));
    let ends = [stub.start, stub.end];
    assert!(ends.contains(&crate::geom::V2::new(10_000_000, 10_000_000)));
    assert!(ends.contains(&crate::geom::V2::new(12_000_000, 10_000_000)));
    assert!(
        crate::pcb::connectivity::ConnectivityData::build(&mut after.clone())
            .unconnected_edges()
            .is_empty()
    );
    engine.undo().unwrap();
    assert_eq!(write_board(engine.design().pcb()), write_board(&before));
}

#[test]
fn a_repair_reroutes_on_the_given_layers_instead_of_adding_a_stub_on_another() {
    let drilled = |index| pair_pad(index, "A").replace("smd rect", "thru_hole circle").replace("(layers \"F.Cu\")", "(drill 0.3) (layers \"*.Cu\")");
    let items = [
        footprint(1, (10., 10.), &drilled(1)),
        footprint(2, (10., 12.5), &drilled(2)),
        r#"(segment (start 10 12.5) (end 10 10) (width 0.4) (layer "F.Cu") (net "A") (uuid "eeeeeeee-0000-4000-8000-000000000100"))"#.to_string(),
    ]
    .concat();
    let mut engine = board("repair-layers", &items);
    let id = engine.design().pcb().footprints[0].uuid;
    engine.apply_batch(&[call("item.move", json!({"ids":[id.to_string()],"dx":2_000_000}))]).unwrap();
    let result = engine.apply_batch(&[call("board.autoroute", json!({"moved":["P1"],"layers":["B.Cu"],"dfm":false}))]).unwrap();
    let after = engine.design().pcb();
    assert!(crate::pcb::connectivity::ConnectivityData::build(&mut after.clone()).unconnected_edges().is_empty(), "{}", result.output[0]);
    assert!(after.tracks.iter().all(|item| matches!(item, crate::pcb::track::BoardTrack::Track(track) if track.layer == crate::pcb::layer::B_CU)), "{:?}", after.tracks);
}

#[test]
fn a_turn_whose_stub_would_cross_other_copper_is_still_ripped_and_rerouted() {
    let items = [
        footprint(1, (10., 10.), &pair_pad(1, "A")),
        footprint(2, (10., 12.5), &pair_pad(2, "A")),
        footprint(3, (11., 9.5), &pair_pad(3, "B")),
        footprint(4, (11., 10.5), &pair_pad(4, "B")),
        r#"(segment (start 10 12.5) (end 10 10) (width 0.25) (layer "F.Cu") (net "A") (uuid "eeeeeeee-0000-4000-8000-000000000100"))"#.to_string(),
        r#"(segment (start 11 9.5) (end 11 10.5) (width 0.25) (layer "F.Cu") (net "B") (uuid "eeeeeeee-0000-4000-8000-000000000101"))"#.to_string(),
    ]
    .concat();
    let mut engine = board("repair-turn-blocked", &items);
    let id = engine.design().pcb().footprints[0].uuid;
    engine
        .apply_batch(&[call("item.move", json!({"ids":[id.to_string()],"dx":2_000_000}))])
        .unwrap();
    let before = engine.design().pcb().clone();
    let result = engine.apply_batch(&[call("board.autoroute", json!({"moved":["P1"],"dfm":false}))]).unwrap();
    assert_eq!(result.output[0]["repair"]["ripped"], 1, "{}", result.output[0]);
    let after = engine.design().pcb();
    let on = |board: &crate::pcb::board::Board, name: &str| {
        let net = board.find_net_by_name(name).unwrap();
        board.tracks.iter().filter(|track| track.net() == net).cloned().collect::<Vec<_>>()
    };
    assert_eq!(on(after, "B"), on(&before, "B"));
    assert!(on(&before, "A").iter().all(|track| !after.tracks.contains(track)));
    assert!(
        crate::pcb::connectivity::ConnectivityData::build(&mut after.clone())
            .unconnected_edges()
            .is_empty()
    );
}
