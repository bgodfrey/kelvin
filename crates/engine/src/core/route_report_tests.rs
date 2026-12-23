use std::time::Duration;

use serde_json::{Value, json};

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::layer::F_CU;
use crate::pcb::track::{BoardTrack, Track};
use crate::router::pns_kicad_iface::BoardChange;
use crate::router::pns_kicad_iface::net_handle;

use super::args::Args;
use super::job::{Job, Phase, Stop};
use super::pcb_route::RouterInputs;
use super::pcb_route_auto::{AUTOROUTE, Entry, Plan, Routed, rippable};
use super::pcb_route_close::read_spec;
use super::pcb_route_field::{Request, TileStore, search};
use super::pcb_tests::call;
use super::route_critic_tests::{on_disk, run_with};
use super::route_inputs_tests::a_pad_outside_a_poured_zone;
use super::route_run_tests::{four_layers, fuzz_board};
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
    let request = Request { retry_max: None, keepouts:None, experiment: Default::default(), plane: None, job: &job, no_via: &|_| true, net: net_handle(net), partner: None, from: V2::new(96_000_000, 100_000_000), to: V2::new(104_000_000, 100_000_000), source: vec![F_CU], target: vec![F_CU], layers: vec![F_CU], width: 800_000, diameter: 600_000, drill: 300_000, vias: false, via_cost: 0, at_end: &|_| false, own: None, area: None, allows: None, bias: None, guard: None };
    let Err(blocked) = search(&mut tool, &request, false, &[], &mut TileStore::default()) else { panic!("the walls leave no room") };
    assert!(blocked.cancelled);
    assert!(blocked.work.expanded <= 4096, "{}", blocked.work.expanded);
}

#[test]
fn discarding_a_job_cancels_the_reporters_that_its_checks_hold() {
    let job = Job::default();
    let running = job.reporter();
    job.cancel();
    assert!(!running.is_cancelled(), "a first stop lets the check finish");
    job.discard();
    assert!(running.is_cancelled());
    assert!(job.reporter().is_cancelled(), "a check that starts after the discard stops at once");
}

#[test]
fn retries_respect_the_shorter_of_the_route_budget_and_the_outer_search_window() {
    let job = Job::default();
    job.bound(Duration::from_secs(300));
    job.restart(Some(Duration::from_secs(60)));
    let left = job.search_time_left().unwrap();
    assert!(left <= Duration::from_secs(60) && left > Duration::from_secs(30), "{left:?}");
    assert!(job.time_left().unwrap() > Duration::from_secs(200));
    job.bound(Duration::from_secs(30));
    job.restart(Some(Duration::from_secs(120)));
    assert!(job.search_time_left().unwrap() <= Duration::from_secs(27));
    job.restart(Some(Duration::ZERO));
    assert_eq!(job.search_time_left(), Some(Duration::ZERO));
    assert!(job.cancelled());
}

#[test]
fn a_benchmark_timeout_interrupts_the_fill_but_leaves_verification_running() {
    use super::job::Stop;
    let job = Job::default();
    let fill = job.reporter_until(Stop::Finish);
    let verify = job.reporter();
    job.bound(Duration::ZERO);
    assert!(job.cancelled());
    job.finish_on_timeout();
    assert_eq!(job.stop(), Stop::Finish);
    assert_eq!(job.stopped_because(), Some("time_limit"));
    assert!(fill.is_cancelled());
    assert!(!verify.is_cancelled());
    job.discard();
    job.finish_on_timeout();
    assert_eq!(job.stop(), Stop::Discard);
    assert_eq!(job.stopped_because(), Some("discarded"));
    assert!(verify.is_cancelled());
}

#[test]
fn the_job_reports_its_phases_in_order() {
    use super::route_safety_tests::pad;
    use Phase::{Checking, Finishing, Reading, Routing, RoutingAgain};

    let later = [pad(5, (101.0, 97.0), "B"), pad(6, (108.0, 108.5), "B")];
    for (name, end, extra, nets, routed, expected) in [
        ("report-phases", 112.0, &[][..], json!(["A"]), 0, &[Reading, Routing, Checking, RoutingAgain, Finishing][..]),
        ("report-recheck", 111.0, &later[..], json!(["A", "B"]), 1, &[Reading, Routing, Checking, RoutingAgain, Checking, Finishing][..]),
    ] {
        let (mut engine, _) = zone_board(name, (110.0, end), extra);
        let mut job = Job::default();
        job.stop_at_checkpoint = Some(8);
        let output = run_with(&mut engine, json!({ "nets": nets, "vias": false }), &job);
        assert_eq!(output["routed"], routed, "{output}");
        assert_eq!(output["failed"][0]["net"], "A", "{output}");
        let phases: Vec<Phase> = job.history().iter().map(|&(phase, _)| phase).collect();
        assert_eq!(phases.as_slice(), expected, "{name}: {output}");
    }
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
fn max_seconds_ends_the_checks_of_a_run_and_not_only_its_search() {
    let job = Job::default();
    job.restart(Some(Duration::ZERO));
    assert_eq!(job.stop(), Stop::Finish);
    assert_eq!(job.stopped_because(), Some("time_limit"));
}

#[test]
fn a_background_run_takes_max_seconds_as_its_deadline() {
    let (engine, _) = on_disk("report-limit-background", &fuzz_board(3), "", "{}");
    let job = Job::default();
    engine.autoroute_input(&json!({"max_seconds": 900})).unwrap().run(&job).unwrap();
    assert!(job.search_time_left().is_some_and(|left| left <= Duration::from_secs(900)));
}

#[test]
fn a_stop_before_the_spec_is_read_stops_the_read_at_the_first_net() {
    let (engine, file) = on_disk("report-prep-stop", &fuzz_board(3), "", "{}");
    let board = engine.design().pcb();
    let plan = Plan::read(board, &file, &Args::parse(AUTOROUTE.args, &json!({})).unwrap()).unwrap();
    let inputs = RouterInputs::of(engine.design(), engine.project.as_ref(), None, None);
    let job = Job::default();
    job.cancel();
    let spec = read_spec(&plan, board, &inputs, Some(&job));
    let first = plan.connections.first().expect("the board has open connections").net;
    assert!(spec.net(first).is_none(), "a cancelled job stops the per-net read instead of reading every net");
    let nets: std::collections::BTreeSet<i32> = plan.connections.iter().map(|connection| connection.net).collect();
    assert_eq!(job.phase(), Phase::Reading);
    assert_eq!(job.progress(), (0, nets.len()), "the reading phase counts the nets it still has to read");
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

#[test]
fn each_agent_run_of_the_router_reports_only_its_own_phases() {
    let (mut engine, _) = on_disk("report-two-runs", &fuzz_board(3), "", "{}");
    for run in 0..2 {
        let output = engine.apply_batch(&[call("board.autoroute", json!({ "timing": true }))]).unwrap().output.remove(0);
        let readings = output["timing"]["phases"].as_array().unwrap().iter().filter(|phase| phase["phase"] == "reading").count();
        assert_eq!(readings, 1, "run {run}: {output}");
        engine.undo().unwrap();
    }
}

#[test]
fn a_restarted_job_counts_its_limit_from_now_and_keeps_a_discard() {
    let job = Job::default();
    std::thread::sleep(Duration::from_millis(80));
    job.restart(Some(Duration::from_millis(60)));
    assert!(!job.cancelled(), "the limit counts from the restart, not from when the job was made");
    std::thread::sleep(Duration::from_millis(80));
    assert!(job.cancelled());
    job.restart(None);
    assert!(!job.cancelled() && job.stopped_because().is_none(), "a time limit does not stop the next run");
    job.discard();
    job.restart(None);
    assert!(job.discarded(), "a client's cancel outlives a restart");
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
    let boards = (1..=4).map(fuzz_board).chain([a_pad_outside_a_poured_zone()]);
    let mut skipped_seen = 0;
    for (index, items) in boards.enumerate() {
        for limit in [None, Some(Duration::ZERO)] {
            let (mut engine, _) = on_disk(&format!("report-count-{index}-{}", limit.is_some()), &referenced(&items), "", "{}");
            engine.apply_batch(&[call("zone.fill", json!({}))]).unwrap();
            let open = ConnectivityData::build(&mut engine.design().pcb().clone()).unconnected_edges().len();
            let job = limit.map_or_else(Job::default, Job::with_limit);
            let output = run_with(&mut engine, json!({}), &job);
            let listed: Vec<&Value> = ["failed", "skipped", "not_tried"].iter().flat_map(|key| output[*key].as_array().unwrap()).collect();
            let names: std::collections::BTreeSet<String> = listed.iter().map(|entry| format!("{} {} {}", entry["net"], entry["from_name"], entry["to_name"])).collect();
            assert_eq!(names.len(), listed.len(), "{output}");
            assert_eq!(output["routed"].as_u64().unwrap() as usize + listed.len(), open, "{output}");
            skipped_seen += output["skipped"].as_array().unwrap().len();
        }
    }
    assert!(skipped_seen > 0);
}

#[test]
fn a_run_that_makes_an_island_of_pour_reports_isolated_copper_as_a_warning() {
    let smd = |index: u32, at: (f64, f64), net: &str| {
        format!("(footprint \"P\" (layer \"F.Cu\") (uuid \"abababab-0001-4000-8000-{index:012}\") (at {} {}) (pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (net \"{net}\") (uuid \"abababab-0002-4000-8000-{index:012}\"))) ", at.0, at.1)
    };
    let items = [
        "(gr_rect (start 95 96) (end 135 114) (stroke (width 0.05) (type default)) (fill no) (layer \"Edge.Cuts\") (uuid \"abababab-0004-4000-8000-000000000001\")) ".to_string(),
        "(zone (net \"GND\") (layer \"F.Cu\") (uuid \"abababab-0005-4000-8000-000000000001\") (hatch edge 0.5) (connect_pads yes (clearance 0.2)) (min_thickness 0.2) (filled_areas_thickness no) (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3) (island_removal_mode 1) (island_area_min 10)) (polygon (pts (xy 100 100) (xy 130 100) (xy 130 110) (xy 100 110)))) ".to_string(),
        smd(1, (103.0, 103.0), "GND"),
        smd(2, (103.0, 107.0), "GND"),
        smd(3, (122.0, 98.0), "A"),
        smd(4, (122.0, 112.0), "A"),
    ]
    .concat();
    let (mut engine, _) = on_disk("report-island", &items, "", "{}");
    engine.apply_batch(&[call("zone.fill", json!({}))]).unwrap();
    let output = engine.apply_batch(&[call("board.autoroute", json!({ "nets": ["A"], "vias": false }))]).unwrap().output.remove(0);
    assert_eq!(output["routed"], 1, "{output}");
    let codes: Vec<&str> = output["warnings"].as_array().unwrap().iter().filter_map(|warning| warning["code"].as_str()).collect();
    assert!(codes.contains(&"isolated_copper"), "{output}");
}

#[test]
fn the_reason_of_the_second_try_is_reported_when_the_first_had_no_layer() {
    let pour = |index: u32, layer: &str| {
        format!("(zone (net \"GND\") (layer \"{layer}\") (uuid \"abababab-0005-4000-8000-{index:012}\") (hatch edge 0.5) (connect_pads yes (clearance 0.2)) (min_thickness 0.2) (filled_areas_thickness no) (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3)) (polygon (pts (xy 80 60) (xy 120 60) (xy 120 140) (xy 80 140)))) ")
    };
    let items = [
        "(gr_rect (start 80 60) (end 120 140) (stroke (width 0.05) (type default)) (fill no) (layer \"Edge.Cuts\") (uuid \"abababab-0004-4000-8000-000000000001\")) ".to_string(),
        pour(1, "F.Cu"),
        pour(2, "B.Cu"),
        walls("smd circle", "F&B.Cu"),
    ]
    .concat();
    let (mut engine, _) = four_layers("report-no-layer", &items);
    engine.apply_batch(&[call("drc_rules.set", json!({ "text": WIDE_TRACK }))]).unwrap();
    let output = engine.apply_batch(&[call("board.autoroute", json!({ "nets": ["N"], "variants": false }))]).unwrap().output.remove(0);
    let reason = output["failed"][0]["reason"].as_str().unwrap_or_default();
    assert!(!reason.contains("no signal layer") && reason.contains("too narrow"), "{output}");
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
