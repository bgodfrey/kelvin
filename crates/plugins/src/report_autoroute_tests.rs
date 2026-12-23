use kelvin_engine::core::Engine;

use super::*;
use crate::{Mode, Script, run};

fn autorouted(net: &str, run_id: &str) -> Value {
    json!({
        "routed": 1, "connections": 2, "vias": 0, "cancelled": false, "stopped": null, "run_id": run_id,
        "failed": [{ "net": net, "from_name": "J1.1", "to_name": "J2.1", "at": [110_000_000, 98_000_000], "at_mm": [110.0, 98.0], "reason": "blocked" }],
        "not_tried": [], "not_tried_count": 0, "skipped": [], "narrowed": [],
        "warnings": [{ "code": "acute", "count": 1 }],
        "verified": { "not_checked_in_search": ["courtyards_overlap"] },
    })
}

fn brief(output: &Value) -> Value {
    brief_route(&autoroute_digest(output, AUTOROUTE_ROWS))
}

fn many_failed(run_id: &str, count: usize) -> Value {
    let mut output = autorouted("A", run_id);
    let failed: Vec<Value> = (0..count)
        .map(|n| json!({ "net": format!("N{n}"), "from_name": "J1.1", "to_name": "J2.1", "at_mm": [110.0, 98.0], "kind": "blocked", "reason": "blocked by a track of another net", "fix": "allow vias" }))
        .collect();
    output["failed"] = json!(failed);
    output["connections"] = json!(count + 1);
    output["preset"] = json!({ "name": "balanced", "effective": { "check": "full" } });
    output["dfm"] = json!({ "applied": ["teardrops"] });
    output
}

fn as_the_script_sees(output: &Value) -> Value {
    let mut seen = output.clone();
    seen["failed"][0]["at_mm"] = json!([110, 98]);
    seen
}

fn applied(outputs: Vec<Value>) -> Value {
    json!({ "description": "Autoroute", "output": outputs })
}

fn ran(returned: Value, outputs: &[&Value]) -> Outcome {
    let mut ran = Outcome { result: Ok(Some(returned)), logs: Default::default(), diff: Default::default(), revision: 0, parked: None, timing: Default::default(), outputs: Default::default(), reports: Vec::new() };
    for &output in outputs {
        ran.outputs.autoroute.push(autoroute_digest(output, AUTOROUTE_ROWS));
        let (command, digest) = crate::digest::digest("board.autoroute", output).unwrap();
        ran.reports.push(Report { command: command.to_string(), digest, output: output.clone() });
    }
    ran
}

#[test]
fn an_autoroute_returned_whole_is_said_once_and_left_as_the_script_returned_it() {
    let output = autorouted("A", "r1");
    for returned in [applied(vec![as_the_script_sees(&output)]), as_the_script_sees(&output)] {
        let report = reply(&ran(returned.clone(), &[&output]));
        assert_eq!(report["result"], returned);
        assert_eq!(report["left_undone"], json!(1));
        for key in ["autoroute", "reports", "left"] {
            assert!(report.get(key).is_none(), "{key}: {report}");
        }
    }
}

#[test]
fn a_long_route_is_paged_in_full_without_repeating_its_rows_in_the_preview() {
    let mut output = autorouted("A", "r1");
    output["passes"] = json!((0..900).collect::<Vec<_>>().repeat(3));
    let mut value = applied(vec![as_the_script_sees(&output)]);
    let mut diff = Diff::default();
    diff.added.push(ItemChange { document: "t.kicad_pcb".into(), id: "track".into(), kind: "segment" });
    value["diff"] = json!(diff);
    let mut outcome = ran(value.clone(), &[&output]);
    outcome.diff = diff;
    let report = reply(&outcome);
    assert_eq!(report["result_kept"], value.to_string());
    assert_eq!(report["changes"]["added"]["segment"], 1);
    assert!(report["result"].get("diff").is_none());
    assert_eq!(report["result"]["description"], "Autoroute");
    assert_eq!(report["result"]["output"][0], json!({"run_id":"r1","details":"see autoroute"}));
    assert_eq!(report["autoroute"]["failed"][0]["net"], "A");
}

#[test]
fn an_autoroute_in_a_cut_result_keeps_the_digest_with_its_warnings() {
    let mut output = autorouted("A", "r1");
    output["passes"] = json!((0..2000).map(|n| json!({ "pass": n })).collect::<Vec<_>>());
    let report = reply(&ran(applied(vec![as_the_script_sees(&output)]), &[&output]));
    assert!(report["result_bytes"].is_u64(), "{report}");
    assert_eq!(report["autoroute"], brief(&output));
    assert_eq!(report["autoroute"]["warnings"], json!([{ "code": "acute", "count": 1 }]));
    assert!(report.get("reports").is_none() && report.get("left").is_none(), "{report}");
    assert_eq!(report["left_undone"], json!(1));
}

#[test]
fn an_autoroute_the_script_only_summed_up_is_said_once_by_its_digest() {
    let output = autorouted("A", "r1");
    let summed = json!({ "routed": 1, "connections": 2, "run_id": "r1" });
    for returned in [json!(1), summed.clone(), applied(vec![summed])] {
        let report = reply(&ran(returned, &[&output]));
        assert_eq!(report["autoroute"], brief(&output));
        assert!(report.get("reports").is_none() && report.get("left").is_none(), "{report}");
        assert_eq!(report["left_undone"], json!(1));
    }
}

#[test]
fn a_second_autoroute_the_script_did_not_return_keeps_its_own_digest() {
    let (first, second) = (autorouted("A", "r1"), autorouted("B", "r2"));
    let report = reply(&ran(applied(vec![as_the_script_sees(&first)]), &[&first, &second]));
    assert_eq!(report["autoroute"], brief(&second), "{report}");
    assert!(report.get("reports").is_none() && report.get("left").is_none(), "{report}");
    assert_eq!(report["left_undone"], json!(2));
}

#[test]
fn a_stopped_autoroute_keeps_the_row_that_names_the_nets_not_tried() {
    let mut output = autorouted("A", "r1");
    output["stopped"] = json!("time_limit");
    output["not_tried"] = json!([{ "net": "SCL", "from_name": "U1.1", "to_name": "U2.1" }]);
    output["not_tried_count"] = json!(1);
    let report = reply(&ran(applied(vec![as_the_script_sees(&output)]), &[&output]));
    assert_eq!(report["reports"][0]["not_tried_nets"], json!(["SCL"]), "{report}");
    assert_eq!(report["left"][0]["net"], "A", "{report}");
}

#[test]
fn a_stopped_reply_is_compact_and_keeps_the_exact_continuation() {
    let mut output = many_failed("r1", 30);
    output["stopped"] = json!("time_limit");
    output["continue_id"] = json!("c_0123456789abcdef");
    output["continue_max_seconds"] = json!(240);
    output["not_tried"] = json!([{ "net": "SCL", "from_name": "U1.1", "to_name": "U2.1" }]);
    output["not_tried_count"] = json!(1);
    let report = reply(&ran(json!(1), &[&output]));
    let route = &report["autoroute"];
    assert_eq!(route["next"][0], json!({ "command": "board.autoroute", "args": { "continue_id": "c_0123456789abcdef", "max_seconds": 240 } }), "{report}");
    assert_eq!((&route["continue_id"], &route["not_tried_count"], &route["stopped"]), (&json!("c_0123456789abcdef"), &json!(1), &json!("time_limit")), "{report}");
    let shown = route["failed"].as_array().unwrap().len();
    assert!(shown <= 3, "{report}");
    assert_eq!(route["failed_cursor"], json!(format!("f_{shown}")), "{report}");
    for key in ["open", "skipped", "preset", "dfm", "summary", "open_count", "failed_omitted"] {
        assert!(route.get(key).is_none(), "{key}: {report}");
    }
    assert!(report.get("reports").is_none() && report.get("left").is_none(), "{report}");
    assert!(report.to_string().len() < 2_000, "{} {report}", report.to_string().len());
}

#[test]
fn a_completed_reply_shows_the_first_rows_and_a_cursor_to_the_rest() {
    let output = many_failed("r1", 30);
    let report = reply(&ran(json!(1), &[&output]));
    let route = &report["autoroute"];
    let nets: Vec<&Value> = route["failed"].as_array().unwrap().iter().map(|row| &row["net"]).collect();
    assert_eq!(nets, [&json!("N0"), &json!("N1"), &json!("N2")], "{report}");
    assert_eq!((&route["failed_total"], &route["failed_cursor"]), (&json!(30), &json!("f_3")), "{report}");
    assert_eq!(route["next"], json!([{ "query": "board.autoroute_failed", "args": { "run_id": "r1", "cursor": "f_3" } }]), "{report}");
    assert!(report.to_string().len() < 2_000, "{} {report}", report.to_string().len());
}

fn oversized_passes() -> Value {
    json!([{ "pass": 1, "detail": "x".repeat(1_048_576) }])
}

#[test]
fn a_route_too_large_to_keep_is_pointed_at_and_not_previewed() {
    let mut output = autorouted("A", "r1");
    output["passes"] = oversized_passes();
    let report = reply(&ran(applied(vec![as_the_script_sees(&output)]), &[&output]));
    assert_eq!(report["result"]["output"][0], json!({ "run_id": "r1", "details": "see autoroute" }), "{report}");
    assert!(report.get("result_kept").is_none() && report.get("hint").is_none(), "{report}");
    let whole = reply(&ran(as_the_script_sees(&output), &[&output]));
    assert_eq!(whole["result"], json!({ "run_id": "r1", "details": "see autoroute" }), "{whole}");
    assert!(whole.get("result_start").is_none(), "{whole}");
}

#[test]
fn a_route_returned_beside_other_data_is_pointed_at_and_the_other_data_stays_whole() {
    let mut output = autorouted("A", "r1");
    output["passes"] = json!((0..900).collect::<Vec<_>>().repeat(3));
    let seen = as_the_script_sees(&output);
    let mut diff = Diff::default();
    diff.added.push(ItemChange { document: "t.kicad_pcb".into(), id: "track".into(), kind: "segment" });
    let mut wrapper = applied(vec![seen.clone()]);
    wrapper["diff"] = json!(diff);
    wrapper["warnings"] = json!(["net A now joins net B"]);
    let parts: Vec<_> = (0..100).map(|n| json!(format!("R{n}"))).collect();
    let pointer = json!({ "run_id": "r1", "details": "see autoroute" });
    for (returned, at) in [
        (json!({ "route": wrapper.clone(), "parts": parts.clone() }), "/route/output/0"),
        (json!({ "route": seen.clone(), "parts": parts.clone() }), "/route"),
        (json!([seen.clone(), { "parts": parts.clone() }]), "/0"),
        (json!({ "deep": [{ "rows": [seen.clone()] }], "parts": parts.clone() }), "/deep/0/rows/0"),
    ] {
        let mut outcome = ran(returned.clone(), &[&output]);
        outcome.diff = diff.clone();
        let report = reply(&outcome);
        assert_eq!(report["result"].pointer(at), Some(&pointer), "{report}");
        assert!(report["result"].to_string().contains(&json!(parts).to_string()), "{report}");
        assert_eq!(report["result_kept"], returned.to_string());
        assert_eq!(report["result_bytes"], returned.to_string().len());
        assert_eq!(report["autoroute"], brief(&output));
        assert!(report.get("reports").is_none() && report.get("left").is_none(), "{report}");
        if at == "/route/output/0" {
            assert!(report["result"]["route"].get("diff").is_none(), "{report}");
            assert_eq!(report["result"]["route"]["warnings"], wrapper["warnings"]);
        }
    }
}

#[test]
fn each_of_two_returned_routes_is_pointed_at_by_its_own_run() {
    let (mut first, second) = (autorouted("A", "r1"), autorouted("B", "r2"));
    first["passes"] = json!((0..900).collect::<Vec<_>>().repeat(3));
    let report = reply(&ran(json!([first, second]), &[&first, &second]));
    assert_eq!(report["result"], json!([{ "run_id": "r1", "details": "see autoroute" }, { "run_id": "r2", "details": "see autoroute" }]), "{report}");
    assert_eq!(report["autoroute"], json!([brief(&first), brief(&second)]), "{report}");
}

#[test]
fn a_small_result_that_holds_its_route_is_shown_whole_and_said_once() {
    let output = autorouted("A", "r1");
    let returned = json!({ "route": as_the_script_sees(&output), "note": "kept" });
    let report = reply(&ran(returned.clone(), &[&output]));
    assert_eq!(report["result"], returned);
    assert!(report.get("autoroute").is_none() && report.get("reports").is_none(), "{report}");
}

#[test]
fn a_route_the_script_edited_is_its_own_data_and_is_not_replaced() {
    let mut output = autorouted("A", "r1");
    output["passes"] = json!((0..900).collect::<Vec<_>>().repeat(3));
    let mut edited = as_the_script_sees(&output);
    edited["note"] = json!("mine");
    let report = reply(&ran(json!({ "route": edited }), &[&output]));
    assert_eq!(report["result"]["route"]["note"], "mine", "{report}");
    assert!(report["result"]["route"].get("details").is_none(), "{report}");
}

#[test]
fn a_route_too_large_to_keep_leaves_its_neighbours_and_says_when_they_are_cut() {
    let mut output = autorouted("A", "r1");
    output["passes"] = oversized_passes();
    let small = reply(&ran(json!({ "route": output, "parts": ["R1"] }), &[&output]));
    assert_eq!(small["result"], json!({ "route": { "run_id": "r1", "details": "see autoroute" }, "parts": ["R1"] }), "{small}");
    assert!(small.get("hint").is_none() && small.get("result_kept").is_none(), "{small}");
    let parts: Vec<_> = (0..2000).map(|n| json!(format!("R{n}"))).collect();
    let cut = reply(&ran(json!({ "route": output, "parts": parts }), &[&output]));
    assert_eq!(cut["result"]["route"]["details"], "see autoroute", "{cut}");
    assert_eq!(cut["hint"], "too large to keep: slice in the script", "{cut}");
    output["pairs"] = json!([{ "p": "D_P", "n": "D_N" }]);
    let paired = reply(&ran(json!({ "route": output }), &[&output]));
    assert_eq!(paired["result"]["route"]["pairs"], output["pairs"], "{paired}");
}

fn item_changes(count: usize) -> Vec<ItemChange> {
    (0..count).map(|n| ItemChange { document: "t.kicad_pcb".into(), id: format!("33333333-0000-4000-8000-{n:012}"), kind: "segment" }).collect()
}

fn routed_after_an_earlier_edit(added: usize, passes: Value) -> (Value, Value, impl Fn(Value) -> Value) {
    let mut output = autorouted("A", "r1");
    output["passes"] = passes;
    let own = Diff { added: item_changes(added), ..Diff::default() };
    let envelope = json!({ "revision": 7, "description": "Autoroute", "diff": own, "output": [as_the_script_sees(&output)] });
    let run = Diff { removed: item_changes(1), ..own.clone() };
    let report = move |returned: Value| {
        let mut outcome = ran(returned, &[&output]);
        outcome.diff = run.clone();
        reply(&outcome)
    };
    (envelope, json!(own), report)
}

fn long_passes() -> Value {
    json!((0..900).collect::<Vec<_>>().repeat(3))
}

#[test]
fn a_kept_apply_envelope_counts_its_own_long_diff_and_the_kept_text_has_every_id() {
    let counted = |count: usize| json!({ "count": count, "details": "see result_id" });
    for (added, wrapped) in [(47, false), (43, true)] {
        let (envelope, _, report) = routed_after_an_earlier_edit(added, long_passes());
        let returned = if wrapped { json!({ "a": envelope }) } else { envelope };
        let report = report(returned.clone());
        let shown = if wrapped { &report["result"]["a"] } else { &report["result"] };
        assert_eq!(shown["diff"], json!({ "added": counted(added), "modified": [], "removed": [] }), "{report}");
        assert_eq!(shown["output"][0], json!({ "run_id": "r1", "details": "see autoroute" }), "{report}");
        assert_eq!((&shown["revision"], &shown["description"]), (&json!(7), &json!("Autoroute")), "{report}");
        assert_eq!(report["result_kept"], returned.to_string());
    }
}

#[test]
fn a_diff_is_counted_only_past_its_row_limit_and_only_when_the_reply_keeps_the_full_result() {
    for (added, passes, counted) in [(8, long_passes(), false), (9, long_passes(), true), (9, oversized_passes(), false)] {
        let (envelope, own, report) = routed_after_an_earlier_edit(added, passes);
        let report = report(envelope);
        assert_eq!(report["result"]["diff"]["added"]["count"] == json!(added), counted, "{report}");
        assert_eq!(report["result"]["diff"] == own, !counted, "{report}");
    }
    let (envelope, _, report) = routed_after_an_earlier_edit(9, json!([]));
    let report = report(envelope.clone());
    assert_eq!(report["result"], envelope);
}

#[test]
fn lists_the_script_picked_or_reshaped_are_not_counted() {
    let (envelope, own, report) = routed_after_an_earlier_edit(20, long_passes());
    let picked = report(json!({ "a": envelope.clone(), "picked": own["added"], "other": { "diff": own } }));
    assert_eq!(picked["result"]["picked"], own["added"], "{picked}");
    assert_eq!(picked["result"]["other"]["diff"], own, "{picked}");
    assert_eq!(picked["result"]["a"]["diff"]["added"]["count"], 20, "{picked}");
    let mut reshaped = envelope;
    reshaped["diff"]["added"] = json!((0..20).map(|n| format!("track {n}")).collect::<Vec<_>>());
    let report = report(reshaped.clone());
    assert_eq!(report["result"]["diff"], reshaped["diff"], "{report}");
}

const WALLED: &str = r#"(kicad_pcb
	(version 20260206)
	(generator "pcbnew")
	(generator_version "10.0")
	(general (thickness 1.6))
	(paper "A4")
	(layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
	(net 1 "GND")
	(net 2 "A")
	(gr_rect (start 100 96) (end 120 114) (stroke (width 0.05) (type default)) (fill no) (layer "Edge.Cuts") (uuid "33333333-0000-4000-8000-000000000001"))
	(zone (net "GND") (layer "F.Cu") (uuid "33333333-0000-4000-8000-000000000002") (hatch edge 0.5) (connect_pads yes (clearance 0.2)) (min_thickness 0.2) (filled_areas_thickness no) (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3)) (polygon (pts (xy 100 100) (xy 120 100) (xy 120 110) (xy 100 110))))
	(footprint "P" (layer "F.Cu") (uuid "33333333-0000-4000-8000-000000000007") (at 103 105)
		(pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "GND") (uuid "33333333-0000-4000-8000-000000000008")))
	(footprint "P" (layer "F.Cu") (uuid "33333333-0000-4000-8000-000000000009") (at 117 105)
		(pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "GND") (uuid "33333333-0000-4000-8000-00000000000a")))
	(footprint "P" (layer "F.Cu") (uuid "33333333-0000-4000-8000-000000000003") (at 110 98)
		(pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 2 "A") (uuid "33333333-0000-4000-8000-000000000004")))
	(footprint "P" (layer "F.Cu") (uuid "33333333-0000-4000-8000-000000000005") (at 110 112)
		(pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 2 "A") (uuid "33333333-0000-4000-8000-000000000006")))
)
"#;

#[test]
fn edits_after_routing_report_the_final_copper_separately_from_the_router_pass() {
    let mut engine = crate::tests_agent::engine("after-route");
    let route = "kelvin.apply('board.autoroute',{nets:['VCC']});";
    let extra = "kelvin.apply('board.add_track',{layer:'F.Cu',start:'R1.1',end:[109000000,105000000],net:'VCC'});";
    for mode in [Mode::Preview, Mode::Apply] {
        let script = Script::agent(format!("{route} {extra} return 'wired';"), crate::Caller::User);
        let report = reply(&run(&mut engine, script, mode));
        assert_eq!(report["autoroute"]["routed"], 1, "{report}");
        assert_eq!(report["final_copper"]["tracks"][0]["length_mm"], 7.0, "{report}");
        assert_eq!(report["final_copper"]["vias"], 0);
        assert!(report["autoroute"].get("board_copper").is_none(), "{report}");
    }
    let mut engine = crate::tests_agent::engine("only-route");
    let report = reply(&crate::tests_agent::go(&mut engine, &format!("{route} return 'wired';")));
    assert_eq!(report["autoroute"]["board_copper"]["tracks"][0]["length_mm"], 2.0, "{report}");
    assert!(report.get("final_copper").is_none());
}

#[test]
fn a_routing_plan_describes_the_work_without_reporting_zero_open_connections() {
    let file = crate::testing::scratch("autoroute-plan-only").join("t.kicad_pcb");
    std::fs::write(&file, WALLED).unwrap();
    let mut engine = Engine::open(&file).unwrap();
    let script = Script::agent("kelvin.apply('board.autoroute', {nets: ['A'], plan_only: true}); return 'planned';", crate::Caller::User);
    let report = reply(&run(&mut engine, script, Mode::Apply));
    assert_eq!(report["autoroute"], json!({"plan_only":true,"connections":1,"nets":1,"skipped_count":0}), "{report}");
}

#[test]
fn a_script_that_returns_its_real_autoroute_gets_no_second_report_of_it() {
    let file = crate::testing::scratch("autoroute-said-once").join("t.kicad_pcb");
    std::fs::write(&file, WALLED).unwrap();
    let mut engine = Engine::open(&file).unwrap();
    let script = Script::agent("return kelvin.apply('board.autoroute', {nets: ['A'], vias: false});", crate::Caller::User);
    let report = reply(&run(&mut engine, script, Mode::Apply));
    assert_eq!(report["left_undone"], json!(1), "{report}");
    assert!(report.get("reports").is_none() && report.get("left").is_none(), "{report}");
    assert_eq!(report.get("autoroute").is_some(), report.get("result_bytes").is_some(), "{report}");
}
