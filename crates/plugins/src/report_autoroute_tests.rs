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
fn the_route_reply_keeps_untried_nets_and_missed_pair_limits() {
    let mut output = autorouted("A", "r1");
    output["stopped"] = json!("time_limit");
    output["not_tried"] = json!([{ "net": "SCL", "from_name": "U1.1", "to_name": "U2.1" }]);
    output["not_tried_count"] = json!(1);
    let report = reply(&ran(applied(vec![as_the_script_sees(&output)]), &[&output]));
    assert_eq!(report["reports"][0]["not_tried_nets"], json!(["SCL"]), "{report}");
    assert_eq!(report["left"][0]["net"], "A", "{report}");

    output["pairs"] = json!([
        {"pair":["CLK_P","CLK_N"],"skew_nm":150000,"skew_limit_nm":150000},
        {"pair":["USB_P1","USB_N1"],"skew_nm":8000000,"skew_limit_nm":1000},
        {"pair":["RX+","RX-"],"skew_nm":8100000,"skew_limit_nm":200000},
    ]);
    let short = reply(&ran(json!("done"), &[&output]));
    assert_eq!(short["autoroute"]["pair_skew"], json!({
        "over_limit":2, "worst_excess_pair":["USB_P1","USB_N1"], "skew_nm":8000000, "limit_nm":1000
    }), "{short}");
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
fn a_routing_plan_describes_the_work_without_reporting_zero_open_connections() {
    let file = crate::testing::scratch("autoroute-plan-only").join("t.kicad_pcb");
    std::fs::write(&file, WALLED).unwrap();
    let mut engine = Engine::open(&file).unwrap();
    let script = Script::agent("kelvin.apply('board.autoroute', {nets: ['A'], plan_only: true}); return 'planned';", crate::Caller::User);
    let report = reply(&run(&mut engine, script, Mode::Apply));
    assert_eq!(report["autoroute"], json!({"plan_only":true,"connections":1,"nets":1,"skipped_count":0}), "{report}");
}
