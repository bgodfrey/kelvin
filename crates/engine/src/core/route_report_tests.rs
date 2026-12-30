use std::time::Duration;

use serde_json::{Value, json};

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::layer::F_CU;
use crate::pcb::track::{BoardTrack, Track};
use crate::router::pns_kicad_iface::BoardChange;
use crate::router::pns_kicad_iface::net_handle;

use super::job::Job;
use super::pcb_route::RouterInputs;
use super::pcb_route_auto::{Entry, Routed, rippable};
use super::pcb_route_field::{Request, TileStore, search};
use super::pcb_tests::call;
use super::route_critic_tests::{on_disk, run_with};
use super::route_inputs_tests::a_pad_outside_a_poured_zone;
use super::route_run_tests::fuzz_board;
use super::route_safety_tests::zone_board;

fn walls(ends: &str, layers: &str) -> String {
    let pad = |index: u32, at: (f64, f64), net: &str, kind: &str, layers: &str, size: f64| {
        format!("(footprint \"P\" (layer \"F.Cu\") (uuid \"abababab-0001-4000-8000-{index:012}\") (at {} {}) (pad \"1\" {kind} (at 0 0) (size {size} {size}) (layers \"{layers}\") (net \"{net}\") (uuid \"abababab-0002-4000-8000-{index:012}\"))) ", at.0, at.1)
    };
    let wall = "thru_hole circle (drill 0.5)";
    [pad(1, (96.0, 100.0), "N", ends, layers, 0.8), pad(2, (104.0, 100.0), "N", ends, layers, 0.8), pad(3, (100.0, 84.225), "P", wall, "*.Cu", 30.0), pad(4, (100.0, 115.775), "Q", wall, "*.Cu", 30.0)].concat()
}

const WIDE_TRACK: &str = "(version 1)\n(rule w (constraint track_width (min 0.8mm) (opt 0.8mm)))\n(rule c (constraint clearance (min 0.4mm)))\n";

#[test]
fn a_stop_inside_a_search_ends_it_within_one_batch_of_expansions() {
    let (engine, _) = on_disk("report-stop-search", &walls("thru_hole circle (drill 0.5)", "*.Cu"), WIDE_TRACK, "{}");
    let board = engine.design().pcb().clone();
    let mut tool = RouterInputs::of(engine.design(), None, None, None).build(&board).unwrap();
    tool.use_command_settings();
    let net = board.find_net_by_name("N").unwrap();
    let job = Job::default();
    job.cancel();
    let request = Request { retry_max: None, keepouts:None, experiment: Default::default(), directions: None, plane: None, job: &job, no_via: &|_| true, net: net_handle(net), partner: None, from: V2::new(96_000_000, 100_000_000), to: V2::new(104_000_000, 100_000_000), source: vec![F_CU], target: vec![F_CU], layers: vec![F_CU], width: 800_000, diameter: 600_000, drill: 300_000, vias: false, via_cost: 0, at_end: &|_| false, own: None, area: None, allows: None, bias: None, guard: None };
    let Err(blocked) = search(&mut tool, &request, false, &[], &mut TileStore::default()) else { panic!("the walls leave no room") };
    assert!(blocked.cancelled);
    assert!(blocked.work.expanded <= 4096, "{}", blocked.work.expanded);
}

#[test]
fn max_seconds_stops_a_run_and_keeps_a_valid_partial_result() {
    let (mut engine, _) = on_disk("report-limit", &fuzz_board(3), "", "{}");
    let text = crate::pcb::write_board(engine.design().pcb());
    let output = run_with(&mut engine, json!({}), &Job::with_limit(Duration::ZERO));
    assert_eq!(output["stopped"], "time_limit", "{output}");
    assert_eq!(output["routed"], 0, "{output}");
    assert!(output["connections"].as_u64().is_some_and(|count| count > 0), "{output}");
    assert_eq!(output["not_tried_count"], output["connections"], "{output}");
    assert_eq!(crate::pcb::write_board(engine.design().pcb()), text);
}

#[test]
fn an_agent_run_of_the_router_stops_when_the_engine_job_is_discarded() {
    let (mut engine, _) = on_disk("report-engine-job", &fuzz_board(3), "", "{}");
    let text = crate::pcb::write_board(engine.design().pcb());
    let job = engine.run_job();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        job.discard();
    });
    let output = engine.apply_batch(&[call("board.autoroute", json!({}))]).unwrap().output.remove(0);
    assert_eq!(output["stopped"], "discarded", "{output}");
    assert_eq!(crate::pcb::write_board(engine.design().pcb()), text);
}

fn referenced(items: &str) -> String {
    let mut parts = items.split("(footprint \"P\" ");
    let mut out = parts.next().unwrap_or_default().to_string();
    for (index, part) in parts.enumerate() {
        out += &format!("(footprint \"P\" (property \"Reference\" \"R{index}\" (at 0 0) (layer \"F.Fab\") (hide yes)) {part}");
    }
    out
}

#[test]
fn every_open_connection_is_routed_failed_skipped_or_not_tried_once() {
    let boards = [(fuzz_board(1), ""), (a_pad_outside_a_poured_zone(), ""), (walls("thru_hole circle (drill 0.5)", "*.Cu"), WIDE_TRACK)];
    let (mut skipped_seen, mut failed_seen) = (0, 0);
    for (index, (items, rules)) in boards.into_iter().enumerate() {
        for limit in [None, Some(Duration::ZERO)] {
            let (mut engine, _) = on_disk(&format!("report-count-{index}-{}", limit.is_some()), &referenced(&items), rules, "{}");
            engine.apply_batch(&[call("zone.fill", json!({}))]).unwrap();
            let open = ConnectivityData::build(&mut engine.design().pcb().clone()).unconnected_edges().len();
            let job = limit.map_or_else(Job::default, Job::with_limit);
            let output = run_with(&mut engine, json!({}), &job);
            let listed: Vec<&Value> = ["failed", "skipped", "not_tried"].iter().flat_map(|key| output[*key].as_array().unwrap()).collect();
            let names: std::collections::BTreeSet<String> = listed.iter().map(|entry| format!("{} {} {}", entry["net"], entry["from_name"], entry["to_name"])).collect();
            assert_eq!(names.len(), listed.len(), "{output}");
            assert_eq!(output["routed"].as_u64().unwrap() as usize + listed.len(), open, "{output}");
            skipped_seen += output["skipped"].as_array().unwrap().len();
            failed_seen += output["failed"].as_array().unwrap().len();
        }
    }
    assert!(skipped_seen > 0 && failed_seen > 0, "{skipped_seen} skipped, {failed_seen} failed");
}

fn segment(from: (i32, i32), to: (i32, i32)) -> BoardTrack {
    BoardTrack::Track(Track { start: V2::new(from.0, from.1), mid: None, end: V2::new(to.0, to.1), width: 200_000, layer: F_CU, has_solder_mask: false, local_solder_mask_margin: None, net: 0, locked: false, uuid: Kiid::random() })
}

fn add(item: &BoardTrack) -> BoardChange {
    BoardChange::Add { item: item.clone(), group: None }
}

#[test]
fn a_rip_leaves_the_track_that_a_later_connection_was_built_on() {
    let neck = V2::new(0, 0);
    let near = segment((0, 0), (1_000_000, 0));
    let entry = |of, changes| Entry { of: vec![of], changes, narrowed: None };
    let mut log = vec![entry(0, vec![add(&near)]), entry(1, vec![BoardChange::Remove(near.uuid()), add(&segment((50_000_000, 0), (60_000_000, 0)))])];
    assert_eq!(rippable(&log, neck), Vec::<usize>::new());
    log[1].changes.push(add(&segment((0, 100_000), (1_000_000, 100_000))));
    assert_eq!(rippable(&log, neck), [1, 0]);
}

#[test]
fn a_merge_skips_and_reports_a_change_that_names_a_missing_item() {
    let (mut engine, _) = on_disk("report-stale", &fuzz_board(1), "", "{}");
    let missing = Kiid::random();
    let changed = segment((101_000_000, 101_000_000), (102_000_000, 101_000_000));
    let kept = segment((101_000_000, 103_000_000), (102_000_000, 103_000_000));
    engine.pending_autoroute = Some(std::sync::Arc::new(super::Autorouted { of: engine.stamp(), dry_run: false, routed: Routed { repair: None, changes: vec![BoardChange::Remove(missing), BoardChange::Modify(changed.clone()), add(&kept)], entries: Vec::new(), shoved: false, output: json!({}), open: Default::default() } }));
    let output = engine.apply_batch(&[call("board.merge_autorouted", json!({}))]).unwrap().output.remove(0);
    assert_eq!(output["not_applied"], json!([missing.to_string(), changed.uuid().to_string()]));
    assert!(engine.design().pcb().tracks.iter().any(|track| track.uuid() == kept.uuid()));
}

#[test]
fn a_stopped_job_still_refills_the_zones_around_the_merged_routes() {
    let (mut engine, _) = zone_board("report-refill", (110.0, 112.0), &[]);
    engine.apply_batch(&[call("zone.fill", json!({}))]).unwrap();
    let before = engine.design().pcb().zones[0].fills.clone();
    let track = segment((105_000_000, 105_000_000), (115_000_000, 105_000_000));
    engine.pending_autoroute = Some(std::sync::Arc::new(super::Autorouted { of: engine.stamp(), dry_run: false, routed: Routed { repair: None, changes: vec![add(&track)], entries: Vec::new(), shoved: false, output: json!({}), open: Default::default() } }));
    engine.run_job().cancel();
    engine.apply_batch(&[call("board.merge_autorouted", json!({}))]).unwrap();
    assert_ne!(engine.design().pcb().zones[0].fills, before);
}

#[test]
fn a_stopped_zone_fill_changes_no_zone() {
    let (mut engine, _) = zone_board("report-fill-stop", (110.0, 112.0), &[]);
    let text = crate::pcb::write_board(engine.design().pcb());
    engine.run_job().cancel();
    let refused = engine.apply_batch(&[call("zone.fill", json!({}))]).unwrap_err();
    assert!(refused.error.to_string().contains("stopped"), "{}", refused.error);
    assert_eq!(crate::pcb::write_board(engine.design().pcb()), text);
}
