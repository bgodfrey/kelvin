use serde_json::{Value, json};

use crate::geom::V2;
use crate::pcb::layer::{B_CU, F_CU};
use crate::pcb::track::BoardTrack;

use super::pcb_tests::{board, board_with_project, call};
use super::*;


use super::route_tests::{footprint, SMD_FRONT, SMD_BACK, mm, step, tracks, pair_pad, pair_board, pair_segments};

#[test]
fn a_differential_pair_is_routed_in_one_call_through_its_waypoints() {
    let mut engine = pair_board("route-pair-call");
    let p = engine.design().pcb().find_net_by_name("CLK_P").unwrap();
    let n = engine.design().pcb().find_net_by_name("CLK_N").unwrap();
    engine.apply_batch(&[call("board.route_diff_pair", json!({ "from": "P1:1", "to": "P3:1", "waypoints": [mm(20.0, 10.4), mm(30.0, 10.4)] }))]).unwrap();
    let (on_p, on_n) = (pair_segments(&engine, p), pair_segments(&engine, n));
    let reaches = |segments: &[(V2, V2, i32)], at: (f64, f64)| segments.iter().any(|(a, b, _)| [*a, *b].contains(&V2::new((at.0 * 1e6) as i32, (at.1 * 1e6) as i32)));
    assert!(reaches(&on_p, (10.0, 10.0)) && reaches(&on_p, (40.0, 10.0)), "P {on_p:?}");
    assert!(reaches(&on_n, (10.0, 10.8)) && reaches(&on_n, (40.0, 10.8)), "N {on_n:?}");
    engine.undo().unwrap();
    assert_eq!(tracks(&engine), (0, 0), "the pair is one undo entry");
}

#[test]
fn a_differential_pair_that_ends_off_its_nets_is_refused_and_changes_nothing() {
    let mut engine = pair_board("route-pair-refused");
    let revision = engine.revision();
    let refused = engine.apply_batch(&[call("board.route_diff_pair", json!({ "from": "P1:1", "to": mm(30.0, 25.0) }))]);
    let message = format!("{:?}", refused.expect_err("an end on no item of the pair"));
    assert!(message.contains("ends on no pad, via or track of its two nets"), "{message}");
    let bent = engine.apply_batch(&[call("board.route_diff_pair", json!({ "from": "P1:1", "to": "P3:1", "waypoints": [mm(18.0, 13.0), mm(26.0, 13.0)] }))]);
    let message = format!("{:?}", bent.expect_err("KiCad's placer offers no turn to a pair fixed heading down-right"));
    assert!(message.contains("from [18, 13] mm to [26, 13] mm") && message.contains("heading diagonally down-right or up-left"), "{message}");
    assert!(message.contains("board.autoroute") && message.contains("`pairs: true`"), "the refusal names the way out: {message}");
    assert_eq!((engine.revision(), tracks(&engine)), (revision, (0, 0)));
    assert_eq!((engine.revision(), tracks(&engine)), (revision, (0, 0)));
    let alone = engine.apply_batch(&[call("board.route_diff_pair", json!({ "from": "P9:1", "to": "P3:1" }))]);
    assert!(format!("{:?}", alone.unwrap_err()).contains("no footprint P9"));
}

const SWAPPED_PAIR: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew") (generator_version "8.0") (general (thickness 1.6)) (paper "A4")
 (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (36 "B.SilkS" user) (37 "F.SilkS" user) (38 "B.Mask" user) (39 "F.Mask" user) (44 "Edge.Cuts" user))
 (setup (pad_to_mask_clearance 0))
 (net 0 "") (net 1 "SIG_P") (net 2 "SIG_N")
 (footprint "X" (layer "F.Cu") (at 0 0) (property "Reference" "A" (at 0 -2 0) (layer "F.SilkS") (uuid "a00000-0000-0000-0000-000000000000")) (pad "1" smd rect (at 0 0.25) (size 0.6 0.3) (layers "F.Cu" "F.Mask") (net 1 "SIG_P"))(pad "2" smd rect (at 0 -0.25) (size 0.6 0.3) (layers "F.Cu" "F.Mask") (net 2 "SIG_N"))) (footprint "X" (layer "F.Cu") (at 20 0) (property "Reference" "B" (at 0 -2 0) (layer "F.SilkS") (uuid "b00000-0000-0000-0000-000000000000")) (pad "1" smd rect (at 0 -0.25) (size 0.6 0.3) (layers "F.Cu" "F.Mask") (net 1 "SIG_P"))(pad "2" smd rect (at 0 0.25) (size 0.6 0.3) (layers "F.Cu" "F.Mask") (net 2 "SIG_N"))) (gr_line (start -5 -5) (end 30 -5) (layer "Edge.Cuts") (stroke (width 0.1) (type solid)))(gr_line (start 30 -5) (end 30 5) (layer "Edge.Cuts") (stroke (width 0.1) (type solid)))(gr_line (start 30 5) (end -5 5) (layer "Edge.Cuts") (stroke (width 0.1) (type solid)))(gr_line (start -5 5) (end -5 -5) (layer "Edge.Cuts") (stroke (width 0.1) (type solid))))"#;
const SWAPPED_PAIR_PROJECT: &str = r#"{"meta":{"filename":"t.kicad_pro","version":3},"net_settings":{"classes":[{"name":"Default","clearance":0.15,"track_width":0.2,"via_diameter":0.6,"via_drill":0.3,"diff_pair_width":0.2,"diff_pair_gap":0.15,"diff_pair_via_gap":0.15}],"meta":{"version":4}}}"#;

#[test]
fn a_pair_whose_last_leg_does_not_fit_is_refused_after_a_waypoint_as_it_is_without_one() {
    let dir = crate::test_ref::scratch("route-pair-swapped");
    std::fs::write(dir.join("t.kicad_pcb"), SWAPPED_PAIR).unwrap();
    std::fs::write(dir.join("t.kicad_pro"), SWAPPED_PAIR_PROJECT).unwrap();
    let mut engine = Engine::open(&dir.join("t.kicad_pcb")).unwrap();
    let revision = engine.revision();
    for waypoints in [json!(null), json!([mm(10.0, 0.0)]), json!([mm(10.0, 0.0), mm(17.0, 0.0)])] {
        let mut args = json!({ "from": "A:1", "to": "B:1" });
        if !waypoints.is_null() {
            args["waypoints"] = waypoints.clone();
        }
        let refused = engine.apply_batch(&[call("board.route_diff_pair", args)]);
        let message = format!("{:?}", refused.expect_err(&format!("the pair would have to swap sides: {waypoints}")));
        assert!(message.contains("the pair does not fit from"), "{message}");
        assert_eq!((engine.revision(), tracks(&engine)), (revision, (0, 0)), "{waypoints}");
    }
}

#[test]
fn a_pair_through_a_waypoint_reports_the_length_of_the_copper_it_leaves() {
    for waypoints in [vec![mm(25.0, 10.4)], vec![mm(18.0, 10.4), mm(30.0, 10.4)]] {
        let mut engine = pair_board("route-pair-length");
        let applied = engine.apply_batch(&[call("board.route_diff_pair", json!({ "from": "P1:1", "to": "P3:1", "waypoints": waypoints }))]).unwrap();
        let left: f64 = engine.design().pcb().tracks.iter().map(|track| if let BoardTrack::Track(t) = track { f64::from(t.end.x - t.start.x).hypot(f64::from(t.end.y - t.start.y)) / 1e6 } else { 0.0 }).sum();
        let said = applied.output[0]["length_mm"].as_f64().unwrap();
        assert!(left > 60.0 && (said - left).abs() < 0.001, "said {said} mm, left {left} mm");
    }
}

fn stickhub_without_its_usb_pair(tag: &str) -> (Engine, [i32; 2], std::path::PathBuf) {
    let from = crate::test_ref::reference("kicad/demos/stickhub");
    let dir = crate::test_ref::scratch(&format!("route-pair-{tag}"));
    for entry in std::fs::read_dir(&from).unwrap().flatten() {
        if entry.path().is_file() {
            std::fs::copy(entry.path(), dir.join(entry.file_name())).unwrap();
        }
    }
    let mut engine = Engine::open(&dir.join("StickHub.kicad_pro")).unwrap();
    let board = engine.design().pcb();
    let pair = [board.find_net_by_name("/D+").unwrap(), board.find_net_by_name("/D-").unwrap()];
    let ids: Vec<String> = board.tracks.iter().filter(|track| pair.contains(&track.net())).map(|track| track.uuid().to_string()).collect();
    engine.apply_batch(&[call("board_item.delete", json!({ "ids": ids }))]).unwrap();
    (engine, pair, dir)
}

#[test]
fn stickhubs_usb_pair_is_routed_again_from_the_usb_plug_to_the_esd_diodes_with_a_via_pair() {
    let (mut engine, pair, dir) = stickhub_without_its_usb_pair("route");
    let via = mm(146.8, 108.9);
    let args = json!({ "from": "J1:3", "to": "D23:2", "waypoints": [mm(147.6, 110.0), via], "vias": [via] });
    engine.apply_batch(&[call("board.route_diff_pair", args)]).unwrap();
    let board = engine.design().pcb();
    let on = |net: i32, via: bool| board.tracks.iter().filter(|track| track.net() == net && matches!(track, BoardTrack::Via(_)) == via).count();
    assert!(on(pair[0], false) > 0 && on(pair[1], false) > 0, "both nets get tracks");
    assert_eq!((on(pair[0], true), on(pair[1], true)), (1, 1), "one via per net at the waypoint");
    let ends = |net: i32| board.tracks.iter().filter_map(|track| if let BoardTrack::Track(t) = track { Some(t) } else { None }).filter(|t| t.net == net).flat_map(|t| [t.start, t.end]).collect::<Vec<_>>();
    let pad = |reference: &str, number: &str| board.footprints.iter().find(|f| f.reference() == reference).unwrap().pads.iter().find(|p| p.number == number).unwrap().pos;
    assert!(ends(pair[0]).contains(&pad("J1", "3")) && ends(pair[0]).contains(&pad("D23", "2")), "/D+ runs from J1 to D23");
    assert!(ends(pair[1]).contains(&pad("J1", "2")) && ends(pair[1]).contains(&pad("D22", "2")), "/D- runs from J1 to D22");
    engine.undo().unwrap();
    assert_eq!(engine.design().pcb().tracks.iter().filter(|track| pair.contains(&track.net())).count(), 0, "one undo step");
    let revision = engine.revision();
    let via = mm(146.7, 108.6);
    let into_the_hub = engine.apply_batch(&[call("board.route_diff_pair", json!({ "from": "D23:2", "to": "U1:30", "layer": "B.Cu", "waypoints": [via, mm(145.0, 105.0)], "vias": [via] }))]);
    let message = format!("{:?}", into_the_hub.expect_err("the via pair does not fit beside the diodes"));
    assert!(message.contains("does not fit from [146.25, 107.65] mm to [146.7, 108.6] mm"), "a waypoint the head cannot reach stops the route: {message}");
    assert_eq!(engine.revision(), revision);
    let _ = std::fs::remove_dir_all(&dir);
}


fn crossing_board(name: &str) -> Engine {
    let pads = [
        footprint(1, (10.0, 10.0), &pair_pad(1, "NA")),
        footprint(2, (40.0, 30.0), &pair_pad(2, "NA")),
        footprint(3, (10.0, 30.0), &pair_pad(3, "NB")),
        footprint(4, (40.0, 10.0), &pair_pad(4, "NB")),
        footprint(5, (25.0, 5.0), &pair_pad(5, "NC")),
        footprint(6, (25.0, 35.0), &pair_pad(6, "NC")),
    ];
    board(name, &pads.join(" "))
}

fn track_snapshot(engine: &Engine) -> Vec<(i32, [i32; 4], i32, i32)> {
    let mut found: Vec<_> = engine
        .design()
        .pcb()
        .tracks
        .iter()
        .filter_map(|track| match track {
            BoardTrack::Track(t) => Some((t.net, [t.start.x, t.start.y, t.end.x, t.end.y], t.width, t.layer.0)),
            BoardTrack::Via(_) => None,
        })
        .collect();
    found.sort();
    found
}

const CROSSING_STARTS: [&str; 3] = ["dddddddd-0000-4000-8000-000000000301", "dddddddd-0000-4000-8000-000000000303", "dddddddd-0000-4000-8000-000000000305"];

fn autoroute_each(engine: &mut Engine, fresh: bool, mode: &str) -> u64 {
    crate::router::pns_counters::reset();
    for pad in CROSSING_STARTS {
        engine.apply_batch(&[call("board.autoroute_selected", json!({ "items": [pad], "mode": mode }))]).unwrap();
        if fresh {
            engine.retire_route_tool();
        }
    }
    crate::router::pns_counters::get(crate::router::pns_counters::Counter::WorldBuilds)
}

#[test]
fn autoroute_commands_share_one_routing_world_and_route_as_a_fresh_world_does() {
    for mode in ["walkaround", "shove"] {
        let mut shared = crossing_board("route-shared");
        let mut fresh = crossing_board("route-fresh");
        let builds_shared = autoroute_each(&mut shared, false, mode);
        let builds_fresh = autoroute_each(&mut fresh, true, mode);
        assert_eq!((builds_shared, builds_fresh), (1, 3), "{mode}");
        assert!(!track_snapshot(&shared).is_empty());
        assert_eq!(track_snapshot(&shared), track_snapshot(&fresh), "{mode}");
    }
}

#[test]
fn board_route_commands_share_one_routing_world_and_route_as_a_fresh_world_does() {
    let run = |fresh: bool| {
        let mut engine = crossing_board("route-board-route");
        crate::router::pns_counters::reset();
        for (from, to, net) in [((10.0, 10.0), (40.0, 30.0), "NA"), ((10.0, 30.0), (40.0, 10.0), "NB"), ((25.0, 5.0), (25.0, 35.0), "NC")] {
            let _ = engine.apply_batch(&[call("board.route", json!({ "from": mm(from.0, from.1), "to": mm(to.0, to.1), "net": net }))]);
            if fresh {
                engine.retire_route_tool();
            }
        }
        (crate::router::pns_counters::get(crate::router::pns_counters::Counter::WorldBuilds), track_snapshot(&engine))
    };
    let (builds_shared, shared) = run(false);
    let (builds_fresh, fresh) = run(true);
    assert_eq!((builds_shared, builds_fresh), (1, 3));
    assert!(!shared.is_empty());
    assert_eq!(shared, fresh);
}

#[test]
fn an_edit_or_an_undo_retires_the_shared_routing_world() {
    let mut engine = crossing_board("route-retire");
    let builds = |engine: &mut Engine, pad: &str| {
        crate::router::pns_counters::reset();
        engine.apply_batch(&[call("board.autoroute_selected", json!({ "items": [pad] }))]).unwrap();
        crate::router::pns_counters::get(crate::router::pns_counters::Counter::WorldBuilds)
    };
    assert_eq!(builds(&mut engine, CROSSING_STARTS[0]), 1);
    assert_eq!(builds(&mut engine, CROSSING_STARTS[1]), 0);
    engine.undo().unwrap();
    assert_eq!(builds(&mut engine, CROSSING_STARTS[1]), 1, "an undo changes the board under the world");
    let ids: Vec<String> = engine.design().pcb().tracks.iter().map(|track| track.uuid().to_string()).collect();
    engine.apply_batch(&[call("item.delete", json!({ "ids": ids }))]).unwrap();
    assert_eq!(builds(&mut engine, CROSSING_STARTS[2]), 1, "an edit changes the board under the world");
}

#[test]
fn interactive_routes_share_one_routing_world_after_a_commit_and_route_as_a_fresh_world_does() {
    let run = |fresh: bool| {
        let mut engine = crossing_board("route-interactive");
        crate::router::pns_counters::reset();
        for (from, to, net) in [((10.0, 10.0), (40.0, 30.0), "NA"), ((10.0, 30.0), (40.0, 10.0), "NB"), ((25.0, 5.0), (25.0, 35.0), "NC")] {
            step(&mut engine, "route.start", json!({ "at": mm(from.0, from.1), "net": net }));
            step(&mut engine, "route.move", json!({ "at": mm(to.0, to.1) }));
            step(&mut engine, "route.fix", json!({ "at": mm(to.0, to.1) }));
            if fresh {
                engine.retire_route_tool();
            }
        }
        (crate::router::pns_counters::get(crate::router::pns_counters::Counter::WorldBuilds), track_snapshot(&engine))
    };
    let (builds_shared, shared) = run(false);
    let (builds_fresh, fresh) = run(true);
    assert_eq!((builds_shared, builds_fresh), (1, 3));
    assert!(!shared.is_empty());
    assert_eq!(shared, fresh);
}

#[test]
fn the_autorouter_completes_connections_in_one_undo_step_and_the_same_way_every_time() {
    let run = || {
        let mut engine = crossing_board("route-autorouter");
        let applied = engine.apply_batch(&[call("board.autoroute", json!({}))]).unwrap();
        let output = applied.output[0].clone();
        (engine, output)
    };
    let (mut engine, output) = run();
    assert_eq!(output["connections"], 3, "{output}");
    assert_eq!(output["routed"], 3, "{output}");
    assert!(output["failed"].as_array().unwrap().is_empty(), "{output}");
    let (segments, _) = tracks(&engine);
    assert!(segments >= 3);
    let again = run().0;
    assert_eq!(track_snapshot(&engine), track_snapshot(&again));
    engine.undo().unwrap();
    assert_eq!(tracks(&engine), (0, 0));
}

#[test]
fn an_autoroute_beside_the_engine_ends_like_the_command_and_is_one_undo_step() {
    let file = crate::test_ref::scratch("route-autorouter-parity").join("b.kicad_pcb");
    let source = crossing_board("route-autorouter-command");
    std::fs::write(&file, crate::pcb::write_board(source.design().pcb())).unwrap();
    let mut by_command = Engine::open(&file).unwrap();
    let applied = by_command.apply_batch(&[call("board.autoroute", json!({}))]).unwrap();

    let mut engine = Engine::open(&file).unwrap();
    let job = crate::core::job::Job::default();
    let done = engine.autoroute_input(&json!({})).unwrap().run(&job).unwrap();
    assert_eq!(job.progress(), (3, 3));
    assert_eq!(tracks(&engine), (0, 0), "the run does not touch the engine");
    assert!(engine.hand_over_autorouted(done));
    let merged = engine.apply_batch(&[call("board.merge_autorouted", json!({}))]).unwrap();
    let timeless = |mut output: serde_json::Value| {
        output.as_object_mut().unwrap().remove("elapsed_ms");
        output
    };
    assert_eq!(timeless(merged.output[0].clone()), timeless(applied.output[0].clone()));
    assert_eq!(track_snapshot(&engine), track_snapshot(&by_command));
    engine.undo().unwrap();
    assert_eq!(tracks(&engine), (0, 0));
}

#[test]
fn merging_with_a_list_of_nets_keeps_only_those_nets_as_one_commit() {
    let mut engine = crossing_board("route-merge-part");
    let before = crate::pcb::write_board(engine.design().pcb());
    let done = engine.autoroute_input(&json!({})).unwrap().run(&crate::core::job::Job::default()).unwrap();
    let mut names: Vec<&str> = done.entries().iter().map(|entry| entry.net_name.as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, ["NA", "NB", "NC"]);
    assert!(engine.hand_over_autorouted(done));
    let depth = engine.undo_depth();
    engine.apply_batch(&[call("board.merge_autorouted", json!({ "nets": ["NA", "NB"] }))]).unwrap();
    let kept: std::collections::BTreeSet<_> = engine.design().pcb().tracks.iter().map(|track| engine.design().pcb().nets[track.net() as usize].as_str()).collect();
    assert_eq!(kept, ["NA", "NB"].into_iter().collect());
    assert_eq!(engine.undo_depth(), depth + 1, "the part merge is one undo step");
    engine.undo().unwrap();
    assert_eq!(crate::pcb::write_board(engine.design().pcb()), before, "one undo restores the board");
}

#[test]
fn a_run_that_allows_shove_is_not_kept_in_part() {
    let mut engine = crossing_board("route-merge-shoved");
    let done = engine.autoroute_input(&json!({ "shove": true })).unwrap().run(&crate::core::job::Job::default()).unwrap();
    assert!(done.shoved());
    assert!(engine.hand_over_autorouted(done));
    let refused = engine.apply_batch(&[call("board.merge_autorouted", json!({ "nets": ["NA"] }))]).unwrap_err();
    assert!(format!("{refused:?}").contains("You allowed existing tracks to move. Keep or discard the whole run."), "{refused:?}");
    assert!(track_snapshot(&engine).is_empty(), "the refused part put nothing on the board");
}

#[test]
fn merging_a_background_autoroute_refills_a_filled_zone() {
    const ZONE: &str = "eeeeeeee-0000-4000-8000-0000000000d1";
    let zone = format!("(zone (net \"GND\") (layers \"F.Cu\" \"B.Cu\") (uuid \"{ZONE}\") (hatch edge 0.5) (connect_pads (clearance 0.5)) (min_thickness 0.25) (fill (thermal_gap 0.5) (thermal_bridge_width 0.5)) (polygon (pts (xy 5 5) (xy 35 5) (xy 35 15) (xy 5 15))))");
    let text = format!("{} {} {zone}", footprint(1, (10.0, 10.0), &pair_pad(1, "SIG")), footprint(2, (30.0, 10.0), &pair_pad(2, "SIG")));
    let mut engine = board("route-autorouter-refill", &text);
    engine.apply_batch(&[call("zone.fill_selected", json!({ "zones": [ZONE] }))]).unwrap();
    let poured = engine.design().pcb().zones.iter().find(|zone| zone.uuid.to_string() == ZONE).unwrap().clone();
    assert!(poured.is_filled, "the pour starts filled");
    let between = V2::new(20_000_000, 10_000_000);
    assert!(poured.hit_test_filled_area(F_CU, between, 0) && poured.hit_test_filled_area(B_CU, between, 0), "the pour covers the gap the route will cross");
    let done = engine.autoroute_input(&json!({})).unwrap().run(&crate::core::job::Job::default()).unwrap();
    assert!(engine.hand_over_autorouted(done));
    engine.apply_batch(&[call("board.merge_autorouted", json!({}))]).unwrap();
    let (segments, vias) = tracks(&engine);
    assert!(segments + vias >= 1, "the merge puts the routed copper on the board");
    let refilled = engine.design().pcb().zones.iter().find(|zone| zone.uuid.to_string() == ZONE).unwrap();
    assert!(refilled.is_filled, "the pour is still filled after the merge");
    assert_ne!(refilled.fills, poured.fills, "the merge refills the pour around the new copper");
    for track in &engine.design().pcb().tracks {
        match track {
            BoardTrack::Track(track) => {
                let on = track.mid.unwrap_or(V2::new((track.start.x + track.end.x) / 2, (track.start.y + track.end.y) / 2));
                assert!(!refilled.hit_test_filled_area(track.layer, on, 0), "no pour under the new track at {on:?} on layer {:?}", track.layer);
            }
            BoardTrack::Via(via) => {
                assert!(!refilled.hit_test_filled_area(F_CU, via.pos, 0) && !refilled.hit_test_filled_area(B_CU, via.pos, 0), "no pour under the new via at {:?}", via.pos);
            }
        }
    }
    engine.undo().unwrap();
    assert_eq!(tracks(&engine), (0, 0), "the merge and the refill are one undo step");
    assert_eq!(engine.design().pcb().zones.iter().find(|zone| zone.uuid.to_string() == ZONE).unwrap().fills, poured.fills, "undo brings the pour back");

    let applied = engine.apply_batch(&[call("board.autoroute", json!({}))]).unwrap();
    let route = &applied.output[0];
    let page = engine.query("board.autoroute_failed", &json!({"run_id":route["run_id"]})).unwrap();
    assert_eq!(page["failed"], json!([]), "the route id must survive the fill: {page}");
    let layers = route["board_copper"]["tracks"].as_array().unwrap();
    assert_eq!(layers.len(), 1, "{layers:?}");
    assert_eq!(layers[0]["length_mm"], 20.0, "pads are 20 mm apart: {layers:?}");
    assert_eq!(route["board_copper"]["vias"], 0);

}

#[test]
fn a_cancelled_autoroute_tries_no_connection_and_a_result_for_an_edited_board_is_not_kept() {
    let mut engine = crossing_board("route-autorouter-cancel");
    let job = crate::core::job::Job::default();
    job.cancel();
    let done = engine.autoroute_input(&json!({})).unwrap().run(&job).unwrap();
    assert!(engine.hand_over_autorouted(done));
    let applied = engine.apply_batch(&[call("board.merge_autorouted", json!({}))]).unwrap();
    let output = &applied.output[0];
    assert_eq!((output["cancelled"].clone(), output["routed"].clone(), output["connections"].clone()), (json!(true), json!(0), json!(3)), "{output}");
    assert_eq!(tracks(&engine), (0, 0));

    let done = engine.autoroute_input(&json!({})).unwrap().run(&crate::core::job::Job::default()).unwrap();
    engine.apply_batch(&[call("board.autoroute", json!({ "nets": ["NC"] }))]).unwrap();
    assert!(!engine.hand_over_autorouted(done), "the board changed since the run began");
    assert!(engine.apply_batch(&[call("board.merge_autorouted", json!({}))]).is_err(), "and there is nothing to merge");
}

#[test]
fn the_autorouter_keeps_to_the_nets_it_is_given_and_refuses_an_unknown_net() {
    let mut engine = crossing_board("route-autorouter-nets");
    let applied = engine.apply_batch(&[call("board.autoroute", json!({ "nets": ["NC"] }))]).unwrap();
    assert_eq!(applied.output[0]["connections"], 1);
    assert!(track_snapshot(&engine).iter().all(|(net, ..)| engine.design().pcb().nets[*net as usize] == "NC"));
    assert!(engine.apply_batch(&[call("board.autoroute", json!({ "nets": ["NOPE"] }))]).is_err());
}

#[test]
fn the_autorouter_changes_layers_with_a_via_when_the_ends_share_no_layer() {
    let mut engine = board("route-autorouter-via", &format!("{} {}", footprint(1, (10.0, 10.0), SMD_FRONT), footprint(2, (30.0, 20.0), SMD_BACK)));
    let direct = call("board.route", json!({ "from": "P1:1", "to": "P2:1" }));
    let refusal = engine.apply_batch(&[direct]).unwrap_err().error.to_string();
    let (_, suggested) = refusal.split_once("board.autoroute ").unwrap_or_else(|| panic!("{refusal}"));
    let args: Value = serde_json::from_str(suggested).unwrap();
    assert_eq!(args["nets"], json!(["N1"]));
    assert_eq!(tracks(&engine), (0, 0));
    let applied = engine.apply_batch(&[call("board.autoroute", args)]).unwrap();
    assert_eq!(applied.output[0]["routed"], 1, "{}", applied.output[0]);
    assert!(applied.output[0]["vias"].as_u64().unwrap() >= 1);
    assert!(tracks(&engine).1 >= 1);
    let in_a_pad = |at: V2| [(10_000_000, 10_000_000), (30_000_000, 20_000_000)].iter().any(|&(x, y): &(i32, i32)| (at.x - x).abs() < 500_000 && (at.y - y).abs() < 500_000);
    assert!(engine.design().pcb().tracks.iter().all(|track| !matches!(track, BoardTrack::Via(via) if in_a_pad(via.pos))), "no via in a surface pad");
}

#[test]
fn the_autorouter_places_the_via_along_the_route_when_no_via_fits_at_its_far_end() {
    let no_vias = "(zone (net 0) (net_name \"\") (layers \"F.Cu\" \"B.Cu\") (uuid \"eeeeeeee-0000-4000-8000-000000000002\") (name \"V\") (hatch edge 0.5) (connect_pads (clearance 0)) (min_thickness 0.25) (keepout (tracks allowed) (vias not_allowed) (pads allowed) (copperpour allowed) (footprints allowed)) (fill (thermal_gap 0.5) (thermal_bridge_width 0.5)) (polygon (pts (xy 25 15) (xy 35 15) (xy 35 25) (xy 25 25))))";
    let mut engine = board("route-autorouter-site", &format!("{} {} {no_vias}", footprint(1, (10.0, 10.0), SMD_FRONT), footprint(2, (30.0, 20.0), SMD_BACK)));
    let applied = engine.apply_batch(&[call("board.autoroute", json!({}))]).unwrap();
    assert_eq!(applied.output[0]["routed"], 1, "{}", applied.output[0]);
    assert!(engine.design().pcb().tracks.iter().any(|track| matches!(track, BoardTrack::Via(via) if via.pos.x < 25_000_000)));
}

#[test]
fn the_autorouter_goes_under_a_wall_on_the_other_layer_and_comes_back() {
    let wall = "(zone (net 0) (net_name \"\") (layers \"F.Cu\") (uuid \"eeeeeeee-0000-4000-8000-000000000003\") (name \"W\") (hatch edge 0.5) (connect_pads (clearance 0)) (min_thickness 0.25) (keepout (tracks not_allowed) (vias not_allowed) (pads allowed) (copperpour allowed) (footprints allowed)) (fill (thermal_gap 0.5) (thermal_bridge_width 0.5)) (polygon (pts (xy 19 -300) (xy 21 -300) (xy 21 300) (xy 19 300))))";
    let far = SMD_FRONT.replace("000000000201", "000000000204");
    let mut engine = board("route-autorouter-wall", &format!("{} {} {wall}", footprint(1, (10.0, 10.0), SMD_FRONT), footprint(2, (30.0, 10.0), &far)));
    let applied = engine.apply_batch(&[call("board.autoroute", json!({}))]).unwrap();
    assert_eq!(applied.output[0]["routed"], 1, "{}", applied.output[0]);
    assert_eq!(applied.output[0]["vias"], 2, "{}", applied.output[0]);
}

#[test]
fn the_autorouter_takes_an_inner_layer_when_both_outer_layers_are_walled_off() {
    let wall = "(zone (net 0) (net_name \"\") (layers \"F.Cu\" \"B.Cu\") (uuid \"eeeeeeee-0000-4000-8000-000000000004\") (name \"W\") (hatch edge 0.5) (connect_pads (clearance 0)) (min_thickness 0.25) (keepout (tracks not_allowed) (vias not_allowed) (pads allowed) (copperpour allowed) (footprints allowed)) (fill (thermal_gap 0.5) (thermal_bridge_width 0.5)) (polygon (pts (xy 19 -300) (xy 21 -300) (xy 21 300) (xy 19 300))))";
    let mut empty = crate::pcb::board::Board::default();
    empty.set_copper_layer_count(4);
    let dir = crate::test_ref::scratch("route-inner");
    let file = dir.join("b.kicad_pcb");
    std::fs::write(&file, crate::pcb::write_board(&empty)).unwrap();
    let mut engine = Engine::open(&file).unwrap();
    let far = SMD_FRONT.replace("000000000201", "000000000204");
    let text = format!("{} {} {wall}", footprint(1, (10.0, 10.0), SMD_FRONT), footprint(2, (30.0, 10.0), &far));
    engine.apply_batch(&[call("item.add", json!({ "document": "b.kicad_pcb", "text": text }))]).unwrap();
    let applied = engine.apply_batch(&[call("board.autoroute", json!({}))]).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(applied.output[0]["routed"], 1, "{}", applied.output[0]);
    assert!(engine.design().pcb().tracks.iter().any(|track| matches!(track, BoardTrack::Track(track) if track.layer != crate::pcb::layer::F_CU && track.layer != B_CU)));
}

#[test]
fn the_autorouter_routes_a_differential_pair_as_a_pair_when_asked_and_keeps_it_matched() {
    let mut engine = pair_board("route-pair-auto");
    let p = engine.design().pcb().find_net_by_name("CLK_P").unwrap();
    let n = engine.design().pcb().find_net_by_name("CLK_N").unwrap();
    let applied = engine.apply_batch(&[call("board.autoroute", json!({ "nets": ["CLK_P", "CLK_N"], "pairs": true }))]).unwrap();
    let output = applied.output[0].clone();
    assert!(output["failed"].as_array().unwrap().is_empty(), "{output}");
    let length = |segments: Vec<(V2, V2, i32)>| -> f64 { segments.iter().map(|(a, b, _)| f64::from(b.x - a.x).hypot(f64::from(b.y - a.y))).sum() };
    let (on_p, on_n) = (length(pair_segments(&engine, p)), length(pair_segments(&engine, n)));
    assert!(on_p > 0.0 && (on_p - on_n).abs() < 250_000.0, "{on_p} {on_n} {output}");
}

#[test]
fn a_cancelled_autoroute_tries_no_pair() {
    let mut engine = pair_board("route-pair-cancel");
    let job = crate::core::job::Job::default();
    job.cancel();
    let done = engine.autoroute_input(&json!({ "nets": ["CLK_P", "CLK_N"], "pairs": true })).unwrap().run(&job).unwrap();
    assert!(engine.hand_over_autorouted(done));
    let output = engine.apply_batch(&[call("board.merge_autorouted", json!({}))]).unwrap().output[0].clone();
    assert_eq!(output["routed"], 0, "{output}");
    assert_eq!(tracks(&engine), (0, 0));
}

#[test]
fn the_routing_world_equals_a_fresh_world_after_routes_rollbacks_edits_undo_and_redo() {
    let mut engine = crossing_board("route-world-digest");
    let agree = |engine: &mut Engine, what: &str| {
        if let Some((session, fresh)) = engine.route_world_digests() {
            assert_eq!(session, fresh, "{what}");
        }
    };
    engine.apply_batch(&[call("board.autoroute", json!({ "nets": ["NA"], "shove": true }))]).unwrap();
    assert!(engine.route_world_digests().is_some(), "the world outlives the autoroute");
    agree(&mut engine, "after the first autoroute");
    engine.apply_batch(&[call("board.autoroute", json!({ "nets": ["NB", "NC"], "shove": true }))]).unwrap();
    agree(&mut engine, "after the second autoroute");
    let blank = pair_board("route-world-digest-rollback");
    let mut tool = blank.router_inputs().build(blank.design().pcb()).unwrap();
    let fresh = tool.world_digest();
    tool.set_diff_pair(true);
    tool.start(V2::new(10_000_000, 10_000_000), crate::router::pns_item::NetHandle::NULL).unwrap();
    tool.move_to(V2::new(20_000_000, 10_400_000));
    assert!(tool.pair_head_fixable());
    tool.fix(V2::new(20_000_000, 10_400_000));
    tool.abort();
    assert!(!tool.idle(), "the fix left a commit");
    assert_ne!(tool.world_digest(), fresh, "and a segment in the world");
    assert!(tool.discard_commits());
    assert_eq!(tool.world_digest(), fresh, "rolling back a fixed segment in place restores the world");
    engine.undo().unwrap();
    agree(&mut engine, "after the undo");
    engine.redo().unwrap();
    agree(&mut engine, "after the redo");
    let ids: Vec<String> = engine.design().pcb().footprints.iter().take(1).map(|f| f.uuid.to_string()).collect();
    engine.apply_batch(&[call("item.move", json!({ "ids": ids, "dx": 1_000_000, "dy": 0 }))]).unwrap();
    agree(&mut engine, "after a footprint moved");
    engine.apply_batch(&[call("board.autoroute", json!({}))]).unwrap();
    agree(&mut engine, "after an autoroute that follows the move");
}

#[test]
fn a_route_takes_pad_names_and_a_refusal_names_the_blocking_item_in_mm_with_a_next_step() {
    let smd = |index: u32, net: &str, at: (f64, f64)| footprint(index, at, &pair_pad(index, net));
    let tht = |index: u32, at: (f64, f64)| footprint(index, at, &format!("(pad \"1\" thru_hole circle (at 0 0) (size 1.6 1.6) (drill 0.8) (layers \"*.Cu\") (net \"N1\") (uuid \"dddddddd-0000-4000-8000-00000000040{index}\"))"));
    let mut engine = board("route-names", &format!("{} {}", smd(1, "N1", (10.0, 10.0)), smd(2, "N1", (30.0, 20.0))));
    engine.apply_batch(&[call("board.route", json!({ "from": "P1:1", "to": "P2:1" }))]).unwrap();
    assert!(tracks(&engine).0 > 0);

    let mut covered = board("route-covered", &format!("{} {} {}", smd(1, "N1", (10.0, 10.0)), smd(2, "N1", (30.0, 20.0)), smd(3, "N2", (10.3, 10.0))));
    let message = covered.apply_batch(&[call("board.route", json!({ "from": "P1:1", "to": "P2:1" }))]).unwrap_err().error.to_string();
    assert!(message.contains("violates DRC") && message.contains("pad P3.1 (net N2) at [10.3, 10] mm") && message.contains("stops at [10, 10] mm") && message.contains("next: "), "{message}");

    let wall = "(segment (start 20 -20) (end 20 50) (width 0.5) (layer \"F.Cu\") (net \"N2\") (uuid \"dddddddd-0000-4000-8000-000000000501\"))";
    let mut walled = board("route-walled", &format!("{} {} {wall}", tht(1, (10.0, 10.0)), tht(2, (30.0, 10.0))));
    let message = walled.apply_batch(&[call("board.route", json!({ "from": "P1:1", "to": "P2:1" }))]).unwrap_err().error.to_string();
    assert!(message.contains("track of net N2 on F.Cu") && message.contains("next: pass layer:\"B.Cu\", tried and it routes"), "{message}");
    walled.apply_batch(&[call("board.route", json!({ "from": "P1:1", "to": "P2:1", "layer": "B.Cu" }))]).unwrap();
}

fn assert_routed_pair(output: &Value, connections: u64) {
    assert_eq!((output["routed"].as_u64(), output["connections"].as_u64()), (Some(connections), Some(connections)), "{output}");
    let pair = &output["pairs"][0];
    assert!(pair["skew_nm"].is_i64(), "{output}");
    assert!(pair["skew_nm"].as_i64().unwrap() <= pair["skew_limit_nm"].as_i64().unwrap(), "{output}");
    assert!(pair["coupled_share"].as_f64().unwrap() >= 0.5, "{output}");
}

#[test]
#[ignore = "release: autoroutes a pair on the corpus StickHub board with zone refills; costly"]
fn one_autoroute_call_routes_stickhubs_usb_pair_with_staggered_vias_and_matched_lengths() {
    let (mut engine, pair, dir) = stickhub_without_its_usb_pair("auto");
    let fills = |engine: &Engine| engine.design().pcb().zones.iter().map(|zone| format!("{:?}", zone.fills)).collect::<Vec<_>>();
    let before = fills(&engine);
    let applied = engine.apply_batch(&[call("board.autoroute", json!({ "nets": ["/D+", "/D-"], "pairs": true }))]).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let output = &applied.output[0];
    assert_routed_pair(output, 4);
    assert!(output["pairs"][0]["vias"].as_array().unwrap().iter().all(|vias| vias.as_u64().unwrap() >= 2), "{output}");
    assert!(pair.iter().all(|&net| !pair_segments(&engine, net).is_empty()));
    assert!(fills(&engine) != before, "the zones are filled again around the new copper");
    let plug = (143_900_000..=156_100_000, 108_500_000);
    for track in engine.design().pcb().tracks.iter().filter(|track| pair.contains(&track.net())) {
        if let BoardTrack::Via(via) = track {
            assert!(!plug.0.contains(&via.pos.x) || via.pos.y + 250_000 <= plug.1, "a via among the contacts of J1 at {:?}", via.pos);
        }
    }
}

#[test]
fn a_pair_that_splits_around_back_side_pads_is_routed_coupled_and_tuned() {
    let pair = |index, at, layer: &str, offset: &str| {
        let positive = pair_pad(index, "CLK_P");
        let negative = pair_pad(index + 1, "CLK_N").replace("pad \"1\"", "pad \"2\"").replace("(at 0 0)", offset);
        footprint(index, at, &format!("{positive} {negative}").replace("F.Cu", layer))
    };
    let pads = [
        pair(1, (10.0, 10.0), "F.Cu", "(at 0 0.8)"),
        pair(3, (25.0, 9.0), "B.Cu", "(at 0 3)"),
        pair(5, (40.0, 10.0), "F.Cu", "(at 2 0.8)"),
    ];
    let mut engine = board("route-pair-split", &pads.join(" "));
    let applied = engine.apply_batch(&[call("board.autoroute", json!({ "nets": ["CLK_P", "CLK_N"], "pairs": true }))]).unwrap();
    let output = &applied.output[0];
    assert_routed_pair(output, 4);
}

#[test]
fn the_autorouter_places_no_via_among_the_contacts_of_an_edge_connector() {
    let courtyard = "(fp_rect (start -4 -3) (end 7 3) (stroke (width 0.05) (type default)) (fill no) (layer \"F.CrtYd\") (uuid \"dddddddd-0000-4000-8000-000000000401\"))";
    let finger = "(pad \"1\" connect rect (at 3 0) (size 6 1) (layers \"F.Cu\") (net \"N1\") (uuid \"dddddddd-0000-4000-8000-000000000402\"))";
    let mut engine = board("route-edge-contacts", &format!("{} {}", footprint(1, (30.0, 10.0), &format!("{courtyard} {finger}")), footprint(2, (28.0, 10.0), SMD_BACK)));
    let applied = engine.apply_batch(&[call("board.autoroute", json!({}))]).unwrap();
    assert_eq!(applied.output[0]["routed"], 1, "{}", applied.output[0]);
    let vias: Vec<V2> = engine.design().pcb().tracks.iter().filter_map(|track| if let BoardTrack::Via(via) = track { Some(via.pos) } else { None }).collect();
    assert!(!vias.is_empty());
    let outside = |at: V2| at.x < 25_800_000 || at.x > 37_200_000 || at.y < 6_800_000 || at.y > 13_200_000;
    assert!(vias.iter().all(|&at| outside(at)), "{vias:?}");
}

fn preview_run(engine: &mut Engine) -> Value {
    let before = crate::pcb::write_board(engine.design().pcb());
    let depth = engine.undo_depth();
    let result = engine.apply_batch(&[call("board.autoroute", json!({"dry_run": true}))]).unwrap();
    assert_eq!(result.output[0]["held"], true);
    assert_eq!(crate::pcb::write_board(engine.design().pcb()), before);
    assert_eq!(engine.undo_depth(), depth);
    result.output[0]["run_id"].clone()
}

#[test]
fn accepting_a_subset_writes_what_writing_that_subset_by_hand_writes() {
    let mut engine = crossing_board("accept-part");
    let before = crate::pcb::write_board(engine.design().pcb());
    let args = json!({"intent_overrides":[{"net":"NC","skip":true}]});
    let input = engine.autoroute_input(&args).unwrap();
    let preview = input.describe().unwrap();
    let skipped = input.run(&job::Job::default()).unwrap();
    assert_eq!(skipped.output()["skipped"], preview["skipped"]);
    assert!(!skipped.entries().iter().any(|entry| entry.net_name == "NC"));
    assert_eq!(preview["connections"], 2);
    assert_eq!(preview["skipped"][0]["reason"], "skipped by you");
    let id = preview_run(&mut engine);
    assert!(engine.apply_batch(&[call("board.merge_autorouted", json!({}))]).is_err());
    assert_eq!(id.as_str().unwrap().len(), 12);
    assert_eq!(preview_run(&mut engine), id);
    let mut expected = engine.design().pcb().clone();
    let held = engine.pending_autoroute.as_ref().unwrap();
    for change in &held.entries().iter().find(|entry| entry.net_name == "NA").unwrap().changes {
        let crate::router::pns_kicad_iface::BoardChange::Add { item, .. } = change else { panic!("expected fresh copper") };
        expected.tracks.push(item.clone());
    }
    let accept = |id: Value| call("board.autoroute_accept", json!({"run_id": id, "mode":"keep_and_reroute", "keep_nets":["NA"]}));
    assert!(engine.apply_batch(&[accept(json!("wrong"))]).is_err());
    assert_eq!(crate::pcb::write_board(engine.design().pcb()), before);
    let result = engine.apply_batch(&[accept(id.clone())]).unwrap();
    assert_eq!(result.output[0]["kept"], json!(["NA"]));
    assert_eq!(result.output[0]["reroute_nets"], json!(["NB","NC"]));
    assert_eq!(crate::pcb::write_board(engine.design().pcb()), crate::pcb::write_board(&expected));
    engine.undo().unwrap();
    assert_eq!(crate::pcb::write_board(engine.design().pcb()), before);
    assert!(engine.apply_batch(&[accept(id)]).is_err());
    let next = preview_run(&mut engine);
    let discard = call("board.autoroute_accept", json!({"run_id":next,"mode":"discard"}));
    let depth = engine.undo_depth();
    engine.apply_batch(&[discard]).unwrap();
    assert_eq!(engine.undo_depth(), depth);
    assert_eq!(crate::pcb::write_board(engine.design().pcb()), before);
    assert!(engine.pending_autoroute.is_none());
    let id = preview_run(&mut engine);
    let region = call("board.autoroute_accept", json!({"run_id":id, "mode":"keep_and_reroute", "keep_regions_mm":[[2000,37,-2000,9],[8,31,41,3]]}));
    let result = engine.apply_batch(&[region]).unwrap();
    assert_eq!(result.output[0]["kept"], json!(["NA","NB"]));
    assert_eq!(result.output[0]["reroute_nets"], json!(["NC"]));
    engine.undo().unwrap();
    assert_eq!(crate::pcb::write_board(engine.design().pcb()), before);
    let id = preview_run(&mut engine);
    let replacement = engine.apply_batch(&[call("board.autoroute",json!({"dry_run":true,"nets":["NC"]}))]).unwrap();
    let other = &replacement.output[0]["run_id"];
    assert_ne!(&id, other);
    assert!(engine.apply_batch(&[accept(id)]).is_err());
    engine.apply_batch(&[call("board.autoroute_accept",json!({"run_id":other}))]).unwrap();
    assert!(engine.design().pcb().tracks.iter().all(|t| engine.design().pcb().net_name(t.net()) == "NC"));
    engine.undo().unwrap();
    assert_eq!(crate::pcb::write_board(engine.design().pcb()), before);
}

#[test]
fn a_stale_run_id_is_refused() {
    let mut engine = crossing_board("accept-stale");
    let id = preview_run(&mut engine);
    engine.apply_batch(&[call("board.autoroute", json!({"nets":["NB"]}))]).unwrap();
    let before = crate::pcb::write_board(engine.design().pcb());
    let depth = engine.undo_depth();
    let error = engine.apply_batch(&[call("board.autoroute_accept", json!({"run_id":id}))]).unwrap_err();
    assert!(format!("{error:?}").contains("the board changed since the run; run again"), "{error:?}");
    assert_eq!(crate::pcb::write_board(engine.design().pcb()), before);
    assert_eq!(engine.undo_depth(), depth);
}

fn protected_crossing(name: &str, args: Value) {
    let mut engine = crossing_board(name);
    engine.apply_batch(&[call("board.autoroute", json!({"nets":["NC"]}))]).unwrap();
    let original = engine.design().pcb().clone();
    let code = original.find_net_by_name("NC").unwrap();
    let parsed = args::Args::parse(pcb_route_auto::AUTOROUTE.args, &args).unwrap();
    let plan = pcb_route_auto::Plan::read(&original, std::path::Path::new("test.kicad_pcb"), &parsed).unwrap();
    let private = plan.world_board(&original);
    assert!(private.tracks.iter().any(|item| matches!(item, BoardTrack::Track(t) if t.locked)));
    assert!(original.tracks.iter().all(|item| matches!(item, BoardTrack::Track(t) if !t.locked)));
    let result = engine.apply_batch(&[call("board.autoroute", args)]).unwrap();
    assert_eq!(result.output[0]["connections"], 2);
    let mut after = engine.design().pcb().clone();
    after.tracks.retain(|item| item.net() == code);
    assert_eq!(crate::pcb::write_board(&original), crate::pcb::write_board(&after));
}

#[test]
fn a_kept_net_is_not_moved_even_when_shove_is_on() {
    protected_crossing("protect-net", json!({"shove":true,"keep_nets":["NC"],"unlock_nets":["NC"]}));
}

#[test]
fn a_kept_region_protects_the_copper_that_lies_in_it() {
    protected_crossing("protect-region", json!({"unlock_regions_mm":[[0,0,50,50]],"keep_regions_mm":[[24,19,26,20]]}));
    let via = |x: i32, locked: &str| format!(r#"(via (at {x} 10) (size 1) (drill 0.4) (layers "F.Cu" "B.Cu") {locked} (net "A") (uuid "eeeeeeee-0000-4000-8000-0000000000{x}"))"#);
    let vias = board("protect-vias", &format!("{} {} {} {}", footprint(1, (40.0, 10.0), &pair_pad(1, "A")), via(10,""), via(20,"(locked yes)"), via(30,"")));
    let source = vias.design().pcb();
    let parsed = Args::parse(pcb_route_auto::AUTOROUTE.args, &json!({"unlock_nets":["A"], "keep_regions_mm":[[10.4,9,11,11]]})).unwrap();
    let plan = pcb_route_auto::Plan::read(source, std::path::Path::new("test.kicad_pcb"), &parsed).unwrap();
    let flags = |b: &crate::pcb::board::Board| b.tracks.iter().map(|item| match item { BoardTrack::Via(v) => (v.pos.x / 1_000_000,v.locked), _ => unreachable!() }).collect::<std::collections::BTreeMap<_,_>>();
    assert_eq!(flags(&plan.world_board(source)), [(10,true),(20,true),(30,false)].into());
    assert_eq!(flags(source), [(10,false),(20,true),(30,false)].into());
    let mut engine = crossing_board("protect-invalid");
    for invalid in [json!({"x":0}), json!([[1,2,3]]), json!([[1,2,3,"4"]]), json!([[0,0,1,1e30]])] {
        assert!(engine.apply_batch(&[call("board.autoroute",json!({"keep_regions_mm":invalid}))]).is_err());
    }
}

#[test]
fn refusing_a_partial_keep_that_adds_a_short_restores_the_board_and_preview() {
    let mut engine = crossing_board("accept-recheck");
    let id = preview_run(&mut engine);
    let before = crate::pcb::write_board(engine.design().pcb());
    let depth = engine.undo_depth();
    let preview = std::sync::Arc::get_mut(engine.pending_autoroute.as_mut().unwrap()).unwrap();
    let entry = preview.routed.entries.iter_mut().find(|entry| entry.net_name == "NA").unwrap();
    let segment = entry.changes.iter_mut().find_map(|change| match change {
        crate::router::pns_kicad_iface::BoardChange::Add { item: BoardTrack::Track(track), .. } => Some(track),
        _ => None,
    }).unwrap();
    segment.start = V2::new(10_000_000, 30_000_000);
    let error = engine.apply_batch(&[call("board.autoroute_accept", json!({"run_id": id, "mode":"keep_and_reroute", "keep_nets":["NA"]}))]).unwrap_err();
    assert!(error.error.to_string().contains("Keeping this selection would"), "{error:?}");
    assert_eq!(crate::pcb::write_board(engine.design().pcb()), before);
    assert_eq!(engine.undo_depth(), depth);
    engine.apply_batch(&[call("board.autoroute_accept", json!({"run_id":id,"mode":"discard"}))]).unwrap();
    assert_eq!(crate::pcb::write_board(engine.design().pcb()), before);
}

#[test]
fn the_lay_counters_add_up() {
    let mut engine = pair_board("route-lay-counts");
    let result = engine.apply_batch(&[call("board.autoroute", json!({"nets":["CLK_P","CLK_N"],"pairs":true,"timing":true,"intent":false}))]).unwrap();
    let lay = &result.output[0]["field"]["lay"];
    let count = |field:&str| lay[field].as_u64().unwrap();
    let (first, accepted, found) = (count("accepted_first_try"),count("accepted"),count("found"));
    assert!(first > 0 && first <= accepted && accepted <= found, "{lay}");
    assert_eq!(accepted + count("rejected_after_all_trims"),found,"{lay}");
    assert!(count("pair_found") > 0 && count("pair_accepted") <= count("pair_found"),"{lay}");
}

fn rows_board(name: &str) -> Engine {
    rows_board_with(name, "")
}

fn rows_board_with(name: &str, extra: &str) -> Engine {
    let mut text = String::new();
    for row in 0..42usize {
        let net = match row {
            40 => "CLK_P".to_string(),
            41 => "CLK_N".to_string(),
            _ => format!("S{row}'\\\"q"),
        };
        let y = if row == 41 { 65.8 } else { 5.0 + row as f64 * 1.5 };
        for (end, x) in [10.0, 40.0].into_iter().enumerate() {
            let id = row * 2 + end;
            let (part, label, pad) = (1000 + id, 2000 + id, 3000 + id);
            text.push_str(&format!(
                "(footprint \"P\" (layer \"F.Cu\") (uuid \"dddddddd-0000-4000-8000-{part:012}\") (at {x} {y}) \
                 (property \"Reference\" \"P{id}\" (at 0 -2 0) (layer \"F.Fab\") (uuid \"dddddddd-0000-4000-8000-{label:012}\") (effects (font (size 1 1) (thickness 0.15)))) \
                 (pad \"1\" smd rect (at 0 0) (size 0.6 0.6) (layers \"F.Cu\") (net \"{net}\") (uuid \"dddddddd-0000-4000-8000-{pad:012}\"))) "
            ));
        }
    }
    text.push_str("(segment (start 45 5) (end 45 60) (width 0.5) (layer \"F.Cu\") (net \"VCC\") (uuid \"dddddddd-0000-4000-8000-000000009000\"))");
    text.push_str(extra);
    board(name, &text)
}

fn partial_run(engine: &mut Engine, extra: Value) -> Value {
    let mut job = crate::core::job::Job::default();
    job.stop_at_checkpoint = Some(8);
    engine.set_run_job(std::sync::Arc::new(job));
    let mut request = json!({"pairs": true, "keep_nets": ["VCC"], "keep_regions_mm": [[44, 4, 46, 61]]});
    for (key, value) in extra.as_object().unwrap() {
        request[key] = value.clone();
    }
    let output = engine.apply_batch(&[call("board.autoroute", request)]).unwrap().output.remove(0);
    engine.set_run_job(Default::default());
    output
}

fn resume(engine: &mut Engine, id: &Value) -> Result<Value, String> {
    engine.apply_batch(&[call("board.autoroute", json!({"continue_id": id}))]).map(|mut applied| applied.output.remove(0)).map_err(|error| error.error.to_string())
}

fn open_connections(engine: &Engine) -> usize {
    crate::pcb::connectivity::ConnectivityData::build(&mut engine.design().pcb().clone()).unconnected_edges().len()
}

fn has_rail(engine: &Engine) -> bool {
    engine.design().pcb().tracks.iter().any(|item| matches!(item, BoardTrack::Track(t) if t.start == V2::new(45_000_000, 5_000_000) && t.end == V2::new(45_000_000, 60_000_000)))
}

#[test]
fn a_stopped_autoroute_continues_every_connection_it_did_not_try_once() {
    let mut engine = rows_board("route-continue");
    let first = partial_run(&mut engine, json!({}));
    let routed = first["routed"].as_u64().unwrap();
    assert_eq!((first["stopped"].clone(), first["connections"].clone()), (json!("stopped"), json!(42)), "{first}");
    assert!(routed > 0 && routed < 22, "{first}");
    assert_eq!(first["not_tried_count"].as_u64(), Some(42 - routed), "{first}");
    let id = first["continue_id"].clone();
    let next = resume(&mut engine, &id).unwrap();
    assert_eq!((next["connections"].as_u64(), next["routed"].as_u64()), (Some(42 - routed), Some(42 - routed)), "{next}");
    assert!(next.get("continue_id").is_none(), "{next}");
    assert_eq!(open_connections(&engine), 0);
    assert!(has_rail(&engine));
    assert!(resume(&mut engine, &id).unwrap_err().contains("no continuation has this continue_id"));
}

#[test]
fn a_continuation_is_refused_after_anything_it_was_bound_to_changed() {
    let mut engine = rows_board("route-continue-stale");
    let first = partial_run(&mut engine, json!({}));
    let id = first["continue_id"].clone();
    let candidate = crate::pcb::write_board(engine.design().pcb());

    let widened = engine.apply_batch(&[call("board.autoroute", json!({"continue_id": id, "shove": true}))]).unwrap_err().error.to_string();
    assert!(widened.contains("pass only continue_id and max_seconds"), "{widened}");
    assert!(resume(&mut engine, &first["run_id"]).unwrap_err().contains("no continuation has this continue_id"));
    assert!(engine.apply_batch(&[call("board.autoroute_accept", json!({"run_id": id}))]).is_err());
    let mut other = rows_board("route-continue-other");
    assert!(resume(&mut other, &id).unwrap_err().contains("no continuation has this continue_id"));

    engine.design.drc_rules = Some("(version 1)".to_string());
    assert!(resume(&mut engine, &id).unwrap_err().contains("the rules or project settings changed"));
    engine.design.drc_rules = None;

    let part = engine.design().pcb().footprints[0].uuid.to_string();
    engine.apply_batch(&[call("item.move", json!({"ids": [part], "dx": 100_000, "dy": 0}))]).unwrap();
    assert!(resume(&mut engine, &id).unwrap_err().contains("the board changed"));
    let history = engine.query("board.autoroute_failed", &json!({"run_id": first["run_id"]})).unwrap();
    assert_eq!(history["historical"], json!(true), "{history}");
    engine.undo().unwrap();
    assert_eq!(crate::pcb::write_board(engine.design().pcb()), candidate);

    std::sync::Arc::get_mut(engine.autoroute_reports.resumes.front_mut().unwrap()).unwrap().expires = std::time::Instant::now();
    assert!(resume(&mut engine, &id).unwrap_err().contains("expired"));
    assert_eq!(crate::pcb::write_board(engine.design().pcb()), candidate);
}

#[test]
fn a_stopped_preview_continues_as_a_preview_of_the_whole_request() {
    let mut engine = rows_board("route-continue-preview");
    let before = crate::pcb::write_board(engine.design().pcb());
    let first = partial_run(&mut engine, json!({"dry_run": true}));
    let next = resume(&mut engine, &first["continue_id"]).unwrap();
    assert_eq!((next["held"].clone(), next["routed"].as_u64(), next["connections"].as_u64()), (json!(true), Some(42), Some(42)), "{next}");
    assert_eq!(crate::pcb::write_board(engine.design().pcb()), before);
    assert_ne!(next["run_id"], first["run_id"]);
    engine.apply_batch(&[call("board.autoroute_accept", json!({"run_id": next["run_id"]}))]).unwrap();
    assert_eq!(open_connections(&engine), 0);
    assert!(has_rail(&engine));
    engine.undo().unwrap();
    assert_eq!(crate::pcb::write_board(engine.design().pcb()), before);
}

fn boxed_in() -> String {
    let pads = footprint(1, (60.0, 5.0), &pair_pad(1, "BOXED")) + &footprint(2, (60.0, 12.0), &pair_pad(2, "BOXED"));
    let corners = [(59, 4), (61, 4), (61, 6), (59, 6), (59, 4)];
    let ring: String = corners.windows(2).enumerate().map(|(side, ends)| format!(
        " (segment (start {} {}) (end {} {}) (width 0.5) (layer \"F.Cu\") (net \"VCC\") (uuid \"dddddddd-0000-4000-8000-00000000910{side}\"))",
        ends[0].0, ends[0].1, ends[1].0, ends[1].1
    )).collect();
    pads + &ring
}

#[test]
fn a_continuation_keeps_the_stranded_nets_and_names_their_retry_with_the_same_masks() {
    let mut engine = rows_board_with("route-continue-stranded", &boxed_in());
    let first = partial_run(&mut engine, json!({"vias": false}));
    assert_eq!(first["failed"][0]["net"], "BOXED", "{first}");
    let next = resume(&mut engine, &first["continue_id"]).unwrap();
    assert!(next["failed"].as_array().unwrap().is_empty(), "{next}");
    assert_eq!(next["open_by"]["next"], json!({"command": "board.autoroute", "args": {
        "nets": ["BOXED"], "retry": true, "pairs": true, "vias": false, "keep_nets": ["VCC"], "keep_regions_mm": [[44, 4, 46, 61]]
    }}), "{next}");
}

#[test]
fn a_continuation_gives_a_connection_the_shove_pass_that_the_stop_cut_off() {
    let mut engine = rows_board_with("route-continue-shove", &boxed_in());
    let first = partial_run(&mut engine, json!({"vias": false, "shove": true}));
    let waiting = first["not_tried_count"].as_u64().unwrap();
    assert_eq!(first["failed"][0]["net"], "BOXED", "{first}");
    let next = resume(&mut engine, &first["continue_id"]).unwrap();
    assert_eq!(next["connections"].as_u64(), Some(waiting + 1), "first: {first}, next: {next}");
    assert_eq!(next["failed"][0]["net"], "BOXED", "{next}");
}

#[test]
fn only_the_last_route_of_a_committed_batch_can_offer_an_exact_continuation() {
    let mut engine = rows_board("route-batch-next");
    let mut job = crate::core::job::Job::default();
    job.stop_at_checkpoint = Some(8);
    engine.set_run_job(std::sync::Arc::new(job));
    let calls = [call("board.autoroute", json!({"plan_only": true})), call("board.autoroute", json!({"pairs": true, "keep_nets": ["VCC"]}))];
    let (_, preview, _) = engine.preview_batch_output(&calls).unwrap();
    assert!(preview[1]["continue_id"].is_null(), "{preview:?}");
    let mut job = crate::core::job::Job::default();
    job.stop_at_checkpoint = Some(8);
    engine.set_run_job(std::sync::Arc::new(job));
    let first = engine.apply_batch(&calls).unwrap().output.remove(1);
    engine.set_run_job(Default::default());
    let history = engine.query("board.autoroute_failed", &json!({"run_id": first["run_id"], "limit": 1})).unwrap();
    assert_eq!(history["failed"][0]["net"], first["not_tried"][0]["net"]);
    assert_eq!(history["next_cursor"], "f_1");
    let rest = resume(&mut engine, &first["continue_id"]).unwrap();
    assert_eq!(rest["connections"].as_u64(), Some(42 - first["routed"].as_u64().unwrap()), "{rest}");
    assert_eq!(open_connections(&engine), 0);
    assert!(has_rail(&engine));
}

#[test]
fn an_autoroute_follows_a_net_class_set_earlier_in_the_same_batch() {
    let pads = footprint(1, (10.0, 10.0), &pair_pad(1, "NA")) + &footprint(2, (40.0, 10.0), &pair_pad(2, "NA"));
    let mut engine = board_with_project("route-batch-setup", &pads);
    engine.apply_batch(&[
        call("net_classes.merge", json!({"classes": [{"name": "Default", "track_width": 500_000}]})),
        call("board.autoroute", json!({})),
    ]).unwrap();
    let widths: Vec<i32> = engine.design().pcb().tracks.iter().filter_map(|item| match item { BoardTrack::Track(track) => Some(track.width), _ => None }).collect();
    assert!(!widths.is_empty() && widths.iter().all(|&width| width == 500_000), "{widths:?}");
}

#[test]
fn the_reroute_call_after_a_partial_accept_keeps_the_masks_of_the_preview() {
    let mut engine = crossing_board("accept-masks");
    let held = engine.apply_batch(&[call("board.autoroute", json!({"dry_run": true, "keep_nets": ["NC"]}))]).unwrap().output.remove(0);
    let accept = json!({"run_id": held["run_id"], "mode": "keep_and_reroute", "keep_nets": ["NA"]});
    let result = engine.apply_batch(&[call("board.autoroute_accept", accept)]).unwrap().output.remove(0);
    let next: Value = serde_json::from_str(result["next"].as_str().unwrap().strip_prefix("board.autoroute ").unwrap()).unwrap();
    assert_eq!(next, json!({"dry_run": true, "nets": ["NB", "NC"], "keep_nets": ["NA", "NC"]}));
}
