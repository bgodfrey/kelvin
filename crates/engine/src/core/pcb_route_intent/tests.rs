
use serde_json::{Value, json};

use crate::core::pcb_tests::{board, call};

fn part(index: usize, reference: &str, x: usize, pins: &[(&str, &str)]) -> String {
    let mut text = format!(
        r#"(footprint "Package_Test:P" (layer "F.Cu") (uuid "11111111-1111-4111-8111-{index:012}") (at {x} 100)
        (property "Reference" "{reference}" (at 0 -1) (layer "F.SilkS")) "#
    );
    for (pin, (net, kind)) in pins.iter().enumerate() {
        let pad = pin + 1;
        let id = index * 100 + pad;
        text.push_str(&format!(
            r#"(pad "{pad}" smd rect (at {} 0) (size 1 1) (layers "F.Cu") (net "{net}") (pintype "{kind}") (uuid "22222222-2222-4222-8222-{id:012}")) "#,
            pin * 2
        ));
    }
    text + ") "
}

fn query(text: &str) -> Value {
    board("intent", text)
        .query("board.autoroute_intent", &json!({"only_non_signal":false}))
        .unwrap()
}

#[test]
fn a_name_only_guess_can_order_but_not_constrain() {
    let text = part(1, "J1", 100, &[("CLK_OUT", "passive"), ("VBUS", "passive")]);
    let result = query(&text);
    let nets = &result["nets"];
    assert_eq!(nets[0]["role"], "signal");
    assert_eq!(nets[0]["hard"], false);
    assert_eq!(nets[1]["role"], "power");
    assert_eq!(nets[1]["tier"], 1);
    assert_eq!(nets[1]["hard"], false);
}

#[test]
fn each_power_pin_gets_the_nearest_capacitor_across_it() {
    let ic = part(1, "U1", 100, &[("VDD", "power_in"), ("GND", "power_in"), ("VDD", "power_in")]);
    let regulator = part(2, "U2", 115, &[("VDD", "power_out"), ("GND", "power_in")]);
    let caps: String = [97, 105, 113]
        .iter()
        .enumerate()
        .map(|(i, &x)| part(i + 3, &format!("C{}", i + 1), x, &[("VDD", "passive"), ("GND", "passive")]))
        .collect();
    let alone = board("intent-one-user", &(ic.clone() + &caps));
    let inferred = alone.query("board.autoroute_intent", &json!({})).unwrap();
    assert_eq!(inferred["decoupling"].as_array().unwrap().len(), 2);
    let revised = alone.query("board.autoroute_intent", &json!({"intent_overrides":[{"net":"VDD","role":"signal"}]})).unwrap();
    assert_eq!(revised["decoupling"], json!([]));
    let found = query(&(ic + &regulator + &caps));
    let pairs = found["decoupling"].as_array().unwrap();
    assert_eq!(pairs.len(), 2);
    assert_eq!(pairs[0]["distance_mm"], 3.0);
    assert_eq!(pairs[1]["distance_mm"], 1.0);
    assert_ne!(pairs[0]["cap_pad"], pairs[1]["cap_pad"]);
}

#[test]
fn an_override_beats_a_rule_and_a_rule_beats_inference() {
    let text = part(1, "U1", 100, &[("VBUS", "power_out")]) + &part(2, "U2", 110, &[("VBUS", "power_in")]);
    let mut engine = board("intent-precedence", &text);
    engine
        .apply_batch(&[call(
            "drc_rules.set",
            json!({"text":"(version 1)\n(rule \"supply\" (constraint track_width (opt 0.4mm)) (condition \"A.NetName == 'VBUS'\"))\n"}),
        )])
        .unwrap();
    let original = engine.query("board.autoroute_intent", &json!({})).unwrap();
    assert_eq!(original["nets"][0]["role"], "power");
    let mut plan = |args| engine.apply_batch(&[call("board.autoroute", args)]).unwrap().output.remove(0);
    let class = plan(json!({"plan_only":true}));
    assert_eq!(class["nets"][0]["width_nm"], 400000);
    let raised = plan(json!({"plan_only":true,"intent_overrides":[{"net":"VBUS","min_width_mm":0.6}]}));
    assert_eq!(raised["nets"][0]["width_nm"], 600000);
    let skipped = plan(json!({"plan_only":true,"intent_overrides":[{"net":"VBUS","skip":true}]}));
    assert_eq!(skipped["connections"], 0);
    assert_eq!(skipped["skipped"][0]["reason"], "skipped by you");
    let overrides = json!([{"net":"VBUS","role":"signal"}]);
    let expected = engine.query("board.autoroute_intent", &json!({"intent_overrides":overrides})).unwrap();
    let error = engine
        .apply_batch(&[call(
            "board.autoroute",
            json!({"intent_rev":original["intent_rev"],"intent_overrides":overrides}),
        )])
        .err()
        .unwrap();
    let crate::core::CommandError::Refused(reason) = error.error else {
        panic!("expected a stale revision")
    };
    let stale: serde_json::Value = serde_json::from_str(&reason).unwrap();
    assert_eq!(stale["kind"], "stale_intent");
    assert_eq!(stale["intent_rev"], expected["intent_rev"]);
    assert_ne!(stale["intent_rev"], original["intent_rev"]);
}

#[test]
fn a_net_that_may_be_mains_stops_the_run_until_confirmed() {
    let text = part(1, "J1", 100, &[("HV_BUS", "passive")]) + &part(2, "J2", 110, &[("HV_BUS", "passive")]);
    let mut engine = board("intent-hv", &text);
    let plan = engine
        .apply_batch(&[call("board.autoroute", json!({"plan_only":true}))])
        .unwrap()
        .output
        .remove(0);
    assert_eq!(plan["blocking"][0]["net"], "HV_BUS");
    let Err(reason) = engine.apply_batch(&[call("board.autoroute", json!({}))]) else {
        panic!("ran without confirmation")
    };
    assert!(reason.to_string().contains("HV_BUS"));
    let report = engine
        .apply_batch(&[call("board.autoroute", json!({"confirm_hv":["HV_BUS"]}))])
        .unwrap()
        .output
        .remove(0);
    assert_eq!(report["routed"], 1, "{report}");
}

#[test]
fn the_pcb_pd2_250_volt_row_and_ovii_impulse_keep_the_larger_clearance() {
    let text = part(1, "J1", 100, &[("+230V", "passive")]);
    let found = query(&text);
    assert_eq!(found["nets"][0]["clearance_mm"], 1.5);
}

#[test]
fn a_class_clearance_larger_than_the_standard_is_never_lowered() {
    let text = part(1, "J1", 100, &[("+230V", "passive")]);
    let project = r#"{"net_settings":{"classes":[{"name":"Default","clearance":3.0}],"meta":{"version":5}}}"#;
    let (engine, _) = crate::core::route_critic_tests::on_disk("intent-class", &text, "", project);
    let found = engine.query("board.autoroute_intent", &json!({})).unwrap();
    assert_eq!(found["nets"][0]["clearance_mm"], 3.0);
}

#[test]
fn a_buck_node_is_found_by_its_inductor_diode_and_sw_pin() {
    let text = part(1, "U1", 100, &[("F", "power_out"), ("VIN", "power_in")]).replacen("(pintype", r#"(pinfunction "SW") (pintype"#, 1)
        + &part(2, "L1", 108, &[("F", "passive")])
        + &part(3, "D1", 110, &[("F", "passive")]);
    let found = query(&text);
    assert_eq!(found["nets"][0]["role"], "switch_node");
    assert_eq!(found["nets"][0]["hard"], true);
    assert_eq!(found["nets"][0]["preferred_width_mm"]["F.Cu"], 0.5);
}

fn close_parallel_nm(board: &crate::pcb::board::Board, victim: i32, aggressor: i32) -> f64 {
    use crate::pcb::track::{BoardTrack, Track};
    let tracks = |net: i32| board.tracks.iter().filter_map(move |t| match t {
        BoardTrack::Track(t) if t.net == net && t.mid.is_none() => Some(t),
        _ => None,
    });
    let along = |t: &Track| (f64::from(t.end.x - t.start.x), f64::from(t.end.y - t.start.y));
    let mut total = 0.0;
    for v in tracks(victim) {
        let (vx, vy) = along(v);
        let length = vx.hypot(vy);
        let (ux, uy) = (vx / length, vy / length);
        for a in tracks(aggressor).filter(|a| a.layer == v.layer) {
            let (ax, ay) = along(a);
            if (ux * ay - uy * ax).abs() > 1e-6 * ax.hypot(ay) {
                continue;
            }
            let (sx, sy) = (f64::from(a.start.x - v.start.x), f64::from(a.start.y - v.start.y));
            let (ex, ey) = (f64::from(a.end.x - v.start.x), f64::from(a.end.y - v.start.y));
            let gap = (ux * sy - uy * sx).abs() - f64::from(v.width + a.width) / 2.0;
            if gap >= 3.0 * f64::from(v.width) {
                continue;
            }
            let (p, q) = (ux * sx + uy * sy, ux * ex + uy * ey);
            total += (p.max(q).min(length) - p.min(q).max(0.0)).max(0.0);
        }
    }
    total
}

fn analog_beside_clock(name: &str, analog: impl Fn(usize, &str, usize) -> String) -> crate::core::Engine {
    let small = |text: String| text.replace("(size 1 1)", "(size 0.4 0.4)");
    let clock = |index, reference, x| small(part(index, reference, x, &[("XO", "output")]).replace("(pintype", r#"(pinfunction "CLK") (pintype"#));
    let text = small(analog(1, "U3", 100))
        + &small(analog(2, "U4", 125))
        + &clock(3, "U1", 100).replace("(at 100 100)", "(at 100 100.6)")
        + &clock(4, "U2", 125).replace("(at 125 100)", "(at 125 100.6)");
    board(name, &text)
}

fn role_of(engine: &crate::core::Engine, net: &str) -> Value {
    let roles = engine.query("board.autoroute_intent", &json!({"only_non_signal":false})).unwrap();
    roles["nets"].as_array().unwrap().iter().find(|n| n["net"] == net).unwrap().clone()
}

#[test]
fn a_pin_evidenced_analog_input_keeps_three_widths_from_a_clock_laid_beside_it() {
    let mut engine = analog_beside_clock("analog-guard", |index, reference, x| {
        part(index, reference, x, &[("AIN0", "input")]).replace("(pintype", r#"(pinfunction "AIN0") (pintype"#)
    });
    let row = role_of(&engine, "AIN0");
    assert_eq!((row["role"].clone(), row["tier"].clone(), row["evidence"][0]["source"].clone()), (json!("analog_sensitive"), json!(1), json!("pin_type")), "{row}");
    assert_eq!(role_of(&engine, "XO")["role"], "clock");
    let out = engine.apply_batch(&[call("board.autoroute", json!({}))]).unwrap().output.remove(0);
    assert_eq!(out["routed"], 2, "{out}");
    let pcb = engine.design().pcb();
    let (victim, aggressor) = (pcb.find_net_by_name("AIN0").unwrap(), pcb.find_net_by_name("XO").unwrap());
    let close = close_parallel_nm(pcb, victim, aggressor);
    assert!(close <= 5_000_000.0, "AIN0 runs {} mm within 3W of the clock: {out}", close / 1e6);
    assert!(out["intent"]["analog_close"].as_array().unwrap().iter().all(|n| n["guarded"] == true), "{out}");
    engine.undo().unwrap();
    assert_eq!(engine.design().pcb().tracks.len(), 0, "the guarded run is one undo step");
}

#[test]
fn a_capacitor_is_joined_to_its_pin_before_a_shorter_signal() {
    let ic = part(1, "U1", 100, &[("GND", "power_in"), ("VDD", "power_in")]);
    let cap = part(2, "C1", 104, &[("VDD", "passive"), ("GND", "passive")]);
    let supply = part(3, "U2", 115, &[("VDD", "power_out"), ("GND", "power_in")]);
    let signal = part(4, "J1", 103, &[("A", "passive")]).replace("103 100", "103 95") + &part(5, "J2", 103, &[("A", "passive")]).replace("103 100", "103 96.5");
    let shorter_rail =
        part(6, "J3", 110, &[("VBUS", "power_in")]).replace("110 100", "110 95") + &part(7, "J4", 110, &[("VBUS", "power_out")]).replace("110 100", "110 96.5");
    let mut engine = board("cap-first", &(ic + &cap + &supply + &signal + &shorter_rail));
    let output = engine
        .apply_batch(&[call("board.autoroute", json!({"nets":["A","VDD","VBUS"],"timing":true}))])
        .unwrap()
        .output
        .remove(0);
    let order = output["timing"]["route_order"].as_array().unwrap();
    assert_eq!(order[0], "VDD", "{output}");
    assert!(order.iter().any(|n| n == "VBUS"), "{output}");
    let b = engine.design().pcb();
    let net = b.find_net_by_name("VDD").unwrap();
    let mut total = 0.0;
    for item in b.tracks.iter() {
        if let crate::pcb::track::BoardTrack::Track(track) = item
            && track.net == net
            && track.start.x.min(track.end.x) < 104_000_000
        {
            total += crate::core::pcb_route_limits::apart(track.start, track.end);
        }
    }
    assert!((2_000_000.0..=3_000_000.0).contains(&total), "{total}");
}

#[test]
fn a_small_pushbutton_is_not_an_sma_connector() {
    let button = part(1, "SW1", 100, &[("IRQ", "passive")]).replace("Package_Test:P", "Button_Switch_SMD:SW_PUSH_SMALL");
    let connector = part(2, "J1", 105, &[("FEED", "passive")]).replace("Package_Test:P", "Connector_Coaxial:SMA_Amphenol");
    let named = part(3, "U1", 110, &[("RF_INPUT", "passive")]);
    let found = query(&(button + &connector + &named));
    let nets = found["nets"].as_array().unwrap();
    let net = |name: &str| nets.iter().find(|n| n["net"] == name).unwrap();
    assert_eq!(net("IRQ")["role"], "signal");
    assert_eq!(net("IRQ")["protect"], false);
    assert_eq!(net("FEED")["role"], "rf_protected");
    assert_eq!(net("FEED")["hard"], true);
    assert_eq!(net("RF_INPUT")["hard"], false);
}

#[test]
fn rated_output_precedes_connector_and_fuse_and_never_uses_adjust_pin_current() {
    let rated = |i, reference, net, kind, field, value| {
        part(i, reference, 100 + i * 10, &[(net, kind)]).replacen("(pad ", &format!(r#"(property "{field}" "{value}" (at 0 1) (layer "F.Fab")) (pad "#), 1)
    };
    let text = rated(1, "F1", "VCC", "passive", "Value", "750mA")
        + &rated(2, "F2", "VDD", "passive", "Current Rating", "2 A")
        + &rated(3, "J1", "VDD", "passive", "Current per Pin", "3 A")
        + &rated(4, "J2", "VIN", "passive", "Current Rating", "5 A")
        + &rated(5, "U1", "VIN", "power_out", "Output Current", "2.5 A")
        + &rated(6, "U2", "VBUS", "power_out", "Iadj", "0.01 A");
    let result = query(&text);
    let rows = result["nets"].as_array().unwrap();
    let amps = |name: &str| rows.iter().find(|n| n["net"] == name).unwrap()["current_a"].as_f64().unwrap();
    assert_eq!([amps("VCC"), amps("VDD"), amps("VIN"), amps("VBUS")], [0.75, 3.0, 2.5, 1.0]);
}

#[test]
fn an_explicit_skew_rule_pairs_distinct_endpoints_and_beats_pin_heuristics() {
    let text = part(1, "U1", 100, &[("DATA_P", "input")]).replace("(pintype", r#"(pinfunction "IN+") (pintype"#) + &part(2, "U2", 105, &[("DATA_N", "input")]);
    let rules = r#"(version 1)
(rule "channel" (condition "A.NetName == 'DATA_P' || A.NetName == 'DATA_N'") (constraint skew (max 0.125mm) (within_diff_pairs)))"#;
    let (engine, _) = crate::core::route_critic_tests::on_disk("intent-pair-rule", &text, rules, "{}");
    let found = engine.query("board.autoroute_intent", &json!({"only_non_signal":false})).unwrap();
    for (index, mate) in ["DATA_P", "DATA_N"].into_iter().enumerate() {
        let row = &found["nets"][index];
        assert_eq!(row["role"], "diff_pair");
        assert_eq!(row["pair_mate"], mate);
        assert_eq!(row["evidence"][0]["source"], "dru_rule");
        assert_eq!(row["max_skew_mm"], 0.125);
    }
}

#[test]
fn series_caps_preserve_the_two_endpoints_of_a_serial_pair() {
    let text = part(1, "U1", 100, &[("PCIE_TX_P", "output"), ("PCIE_TX_N", "output")])
        + &part(2, "C1", 105, &[("PCIE_TX_P", "passive"), ("NEXT_P", "passive")])
        + &part(3, "C2", 110, &[("PCIE_TX_N", "passive"), ("NEXT_N", "passive")])
        + &part(4, "J1", 115, &[("NEXT_P", "passive"), ("NEXT_N", "passive")]);
    let found = query(&text);
    assert_eq!(found["nets"][2]["net"], "PCIE_TX_N");
    assert_eq!(found["nets"][2]["pair_mate"], "PCIE_TX_P");
    assert_eq!(found["nets"][3]["pair_mate"], "PCIE_TX_N");
    assert_eq!(found["nets"][2]["hard"], true);
}

#[test]
fn bare_sense_pin_suffixes_do_not_couple_two_independent_traces() {
    let pins = [("SRP", "passive"), ("SRN", "passive"), ("DATA_P", "passive"), ("DATA_N", "passive")];
    let found = query(&(part(1, "U1", 100, &pins) + &part(2, "J1", 120, &pins)));
    let rows = found["nets"].as_array().unwrap();
    assert_eq!(rows.len(), 4);
    for row in rows {
        match row["net"].as_str().unwrap() {
            "SRP" | "SRN" => {
                assert_eq!(row["role"], "signal");
                assert_eq!(row["pair_mate"], Value::Null);
            }
            "DATA_P" => assert_eq!(row["pair_mate"], "DATA_N"),
            "DATA_N" => assert_eq!(row["pair_mate"], "DATA_P"),
            other => panic!("{other}"),
        }
    }
}

#[test]
fn a_class_with_only_a_track_width_keeps_nets_named_plus_and_minus_apart_from_pair_sizes() {
    let pins = [("OUT+", "passive"), ("OUT-", "passive"), ("DATA_P", "passive"), ("DATA_N", "passive")];
    let settings = r#"{"net_settings":{"classes":[{"name":"Default","track_width":0.25,"diff_pair_width":0.2,"diff_pair_gap":0.25},{"name":"Power","track_width":1.5}],"netclass_patterns":[{"netclass":"Power","pattern":"OUT*"}]}}"#;
    let (engine, _) = crate::core::route_critic_tests::on_disk("intent-wide-class", &(part(1, "U1", 100, &pins) + &part(2, "J1", 120, &pins)), "(version 1)", settings);
    let found = engine.query("board.autoroute_intent", &json!({"only_non_signal":false})).unwrap();
    let mates: Vec<_> = found["nets"].as_array().unwrap().iter().map(|row| (row["net"].as_str().unwrap(), row["pair_mate"].as_str())).collect();
    assert_eq!(mates.iter().filter(|(_, mate)| mate.is_some()).map(|(net, _)| *net).collect::<Vec<_>>(), ["DATA_N", "DATA_P"], "{mates:?}");
}

#[test]
fn three_numbered_lines_need_the_same_two_footprints_to_form_a_bus() {
    let pins = |names: &[&'static str]| names.iter().map(|&name| (name, "passive")).collect::<Vec<_>>();
    let first = pins(&["D0", "D1", "D2", "A0", "A1", "A2", "P-0", "P-1", "P-2"]);
    let second = pins(&["D0", "D1", "D2", "A0", "A1", "P-0", "P-1", "P-2"]);
    let third = pins(&["A0", "A2"]);
    let found = query(&(part(1, "U1", 100, &first) + &part(2, "U2", 130, &second) + &part(3, "U3", 160, &third)));
    let rows = found["nets"].as_array().unwrap();
    assert_eq!(rows.len(), 9);
    for row in rows {
        let name = row["net"].as_str().unwrap();
        assert_eq!(row["role"], if name.starts_with('D') { "high_speed_bus" } else { "signal" }, "{name}");
    }
}

#[test]
fn vector_and_alias_members_stay_on_the_sheet_that_drives_the_bus() {
    let dir = crate::test_ref::scratch("intent-sheet-bus");
    let root = dir.join("drivers.kicad_sch");
    std::fs::write(&root, r#"(kicad_sch (version 20260306) (generator "eeschema")
        (uuid "746f5742-ce3c-46e4-ab77-e2b0fd446c7e") (lib_symbols)
        (sheet (at 120 90) (size 30 30) (uuid "00000000-0000-4000-8000-000000000400")
            (property "Sheetname" "memory" (at 120 89 0))
            (property "Sheetfile" "memory.kicad_sch" (at 120 121 0))
            (instances (project "drivers" (path "/746f5742-ce3c-46e4-ab77-e2b0fd446c7e" (page "2")))))
        (sheet (at 160 90) (size 30 30) (uuid "00000000-0000-4000-8000-000000000401")
            (property "Sheetname" "other" (at 160 89 0))
            (property "Sheetfile" "other.kicad_sch" (at 160 121 0))
            (instances (project "drivers" (path "/746f5742-ce3c-46e4-ab77-e2b0fd446c7e" (page "3")))))
        (sheet_instances (path "/" (page "1"))))"#).unwrap();
    std::fs::write(dir.join("memory.kicad_sch"), r#"(kicad_sch (version 20260306) (generator "eeschema")
        (uuid "00000000-0000-4000-8000-000000000500") (lib_symbols)
        (bus_alias "AUX" (members "STROBE"))
        (bus_alias "LINES" (members "DATA[1..0]" "ENABLE" "nRST"))
        (bus (pts (xy 100 80) (xy 120 80)) (stroke (width 0) (type default)) (uuid "00000000-0000-4000-8000-000000000011"))
        (label "PORT{LINES}" (at 100 80 0) (uuid "00000000-0000-4000-8000-000000000012"))
        (bus (pts (xy 100 85) (xy 120 85)) (stroke (width 0) (type default)) (uuid "00000000-0000-4000-8000-000000000013"))
        (label "LINK{WORD[0..1] READY}" (at 100 85 0) (uuid "00000000-0000-4000-8000-000000000014"))
        (bus (pts (xy 100 90) (xy 120 90)) (stroke (width 0) (type default)) (uuid "00000000-0000-4000-8000-000000000001"))
        (label "DQ[0..7]" (at 100 90 0) (uuid "00000000-0000-4000-8000-000000000002"))
        (bus (pts (xy 100 95) (xy 120 95)) (stroke (width 0) (type default)) (uuid "00000000-0000-4000-8000-000000000003"))
        (label "{AUX}" (at 100 95 0) (uuid "00000000-0000-4000-8000-000000000004"))
        (wire (pts (xy 100 100) (xy 110 100)) (stroke (width 0) (type default)) (uuid "00000000-0000-4000-8000-000000000005"))
        (label "DQ7" (at 100 100 0) (uuid "00000000-0000-4000-8000-000000000006")))"#).unwrap();
    std::fs::write(dir.join("other.kicad_sch"), r#"(kicad_sch (version 20260306) (generator "eeschema")
        (uuid "00000000-0000-4000-8000-000000000501") (lib_symbols)
        (wire (pts (xy 100 100) (xy 110 100)) (stroke (width 0) (type default)) (uuid "00000000-0000-4000-8000-000000000007"))
        (label "DQ7" (at 100 100 0) (uuid "00000000-0000-4000-8000-000000000008"))
        (wire (pts (xy 100 105) (xy 110 105)) (stroke (width 0) (type default)) (uuid "00000000-0000-4000-8000-000000000009"))
        (label "STROBE" (at 100 105 0) (uuid "00000000-0000-4000-8000-000000000010")))"#).unwrap();
    let pins = [
        "/memory/DQ0", "/memory/DQ7", "/memory/STROBE", "/memory/DQ8", "/other/DQ7", "/other/STROBE",
        "/memory/PORT.DATA0", "/memory/PORT.ENABLE", "/memory/PORT.nRST", "/memory/LINK.WORD1", "/memory/LINK.READY", "/other/PORT.DATA0",
    ];
    let mut engine = board("sheet-bus", &part(1, "J1", 100, &pins.map(|name| (name, "passive"))));
    engine.design.schematic = Some(crate::sch::eeschema_helpers::load_schematic(&root).unwrap().schematic);
    std::fs::remove_dir_all(dir).unwrap();
    let result = engine.query("board.autoroute_intent", &json!({"only_non_signal":false})).unwrap();
    let rows = result["nets"].as_array().unwrap();
    assert_eq!(rows.len(), pins.len());
    for name in pins {
        let row = rows.iter().find(|row| row["net"] == name).unwrap();
        if name == "/memory/PORT.nRST" {
            assert_eq!(row["role"], "reset_strap");
        } else if matches!(name, "/memory/DQ0" | "/memory/DQ7") {
            assert_eq!(row["role"], "high_speed_bus", "{name}");
            assert_eq!(row["evidence"][0]["source"], "sch_bus");
            assert!((row["confidence"].as_f64().unwrap() - 0.80).abs() < 1e-6);
            assert_eq!(row["tier"], 3);
            assert_eq!(row["hard"], false);
        } else {
            assert_eq!(row["role"], "signal", "{name}");
        }
    }
}

#[test]
fn local_power_symbol_only_supplies_its_child_sheet_net() {
    let dir = crate::test_ref::scratch("intent-local-power");
    let root = dir.join("drivers.kicad_sch");
    std::fs::write(&root, r#"(kicad_sch (version 20260306) (generator "eeschema")
        (uuid "746f5742-ce3c-46e4-ab77-e2b0fd446c7e") (lib_symbols)
        (sheet (at 120 90) (size 30 30) (uuid "00000000-0000-4000-8000-000000000400")
            (property "Sheetname" "child" (at 120 89 0))
            (property "Sheetfile" "child.kicad_sch" (at 120 121 0))
            (instances (project "drivers" (path "/746f5742-ce3c-46e4-ab77-e2b0fd446c7e" (page "2")))))
        (sheet_instances (path "/" (page "1"))))"#).unwrap();
    std::fs::write(dir.join("child.kicad_sch"), r##"(kicad_sch (version 20260306) (generator "eeschema")
        (uuid "00000000-0000-4000-8000-000000000500")
        (lib_symbols (symbol "L_PWR" (power local)
            (property "Reference" "#PWR" (at 0 0 0)) (property "Value" "L_PWR" (at 0 0 0))
            (symbol "L_PWR_1_1" (pin power_in line (at 0 0 0) (length 0) (name "P") (number "1")))))
        (symbol (lib_id "L_PWR") (at 110 100 0) (unit 1) (uuid "00000000-0000-4000-8000-000000000002")
            (property "Reference" "#PWR2" (at 110 98 0)) (property "Value" "L_PWR" (at 110 102 0))
            (pin "1" (uuid "00000000-0000-4000-8000-000000000102"))
            (instances (project "drivers" (path "/746f5742-ce3c-46e4-ab77-e2b0fd446c7e/00000000-0000-4000-8000-000000000400"
                (reference "#PWR2") (unit 1)))))
        (wire (pts (xy 100 100) (xy 110 100)) (stroke (width 0) (type default)) (uuid "00000000-0000-4000-8000-000000000003")))"##).unwrap();
    let mut engine = board("local-power", &part(1, "J1", 100, &[("/child/L_PWR", "passive"), ("/L_PWR", "passive")]));
    engine.design.schematic = Some(crate::sch::eeschema_helpers::load_schematic(&root).unwrap().schematic);
    std::fs::remove_dir_all(dir).unwrap();
    let result = engine.query("board.autoroute_intent", &json!({"only_non_signal":false})).unwrap();
    let rows = &result["nets"];
    assert_eq!(rows[0]["net"], "/L_PWR");
    assert_eq!(rows[0]["role"], "signal");
    assert_eq!(rows[1]["net"], "/child/L_PWR");
    assert_eq!(rows[1]["role"], "power");
    assert_eq!(rows[1]["evidence"][0]["source"], "sch_power_symbol");
}

#[test]
fn a_capacitor_on_connected_ground_pours_gets_a_local_return_only_when_selected() {
    use crate::pcb::track::BoardTrack;
    let ic = part(1, "U1", 100, &[("GND", "power_in"), ("VDD", "power_in")]);
    let cap = part(2, "C1", 104, &[("VDD", "passive"), ("GND", "passive")]);
    let supply = part(3, "U2", 115, &[("VDD", "power_out"), ("GND", "power_in")]);
    let mut items = ic + &cap + &supply + r#"
    (gr_rect (start 94 93) (end 122 107) (stroke (width 0.05) (type default)) (fill no) (layer "Edge.Cuts") (uuid "eeeeeeee-0000-4000-8000-000000000401"))
    (footprint "P" (layer "F.Cu") (at 96 103) (uuid "eeeeeeee-0000-4000-8000-000000000402")
      (pad "1" thru_hole circle (at 0 0) (size 1.6 1.6) (drill 0.8) (layers "*.Cu" "*.Mask") (net "GND") (uuid "eeeeeeee-0000-4000-8000-000000000403")))"#;
    for (i, side) in ["F", "B"].iter().enumerate() {
        items.push_str(&format!(r#"(zone (net "GND") (layer "{side}.Cu") (uuid "eeeeeeee-0000-4000-8000-00000000041{i}") (hatch edge 0.5) (connect_pads yes (clearance 0.2)) (min_thickness 0.2) (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3)) (polygon (pts (xy 94 93) (xy 122 93) (xy 122 107) (xy 94 107))))"#));
    }
    let on_the_back = json!([{"net":"GND","layers":["B.Cu"]}]);
    for (name, nets, overrides, count) in [("rail-only", json!(["VDD"]), json!([]), 0), ("cap-return", json!(["VDD","GND"]), json!([]), 1), ("cap-return-back", json!(["VDD","GND"]), on_the_back, 0)] {
        let (mut engine, file) = crate::core::route_critic_tests::on_disk(name, &items, "", "{}");
        let out = engine.apply_batch(&[call("board.autoroute", json!({"nets":nets,"intent_overrides":overrides}))]).unwrap().output.remove(0);
        assert_ne!(out["routed"], 0, "{out}");
        let pcb = engine.design().pcb();
        let ground = pcb.find_net_by_name("GND").unwrap();
        let vias: Vec<_> = pcb.tracks.iter().filter_map(|t| match t {
            BoardTrack::Via(v) if v.net == ground => Some(v.pos),
            _ => None,
        }).collect();
        assert_eq!(vias.len(), count, "{out}");
        let stubs: Vec<_> = pcb.tracks.iter().filter_map(|t| match t {
            BoardTrack::Track(t) if t.net == ground => Some(t.width),
            _ => None,
        }).collect();
        assert_eq!(stubs.len(), count, "{out}");
        assert!(stubs.iter().all(|&width| width >= 300_000), "{stubs:?}");
        assert!(vias.iter().all(|p| (*p - crate::geom::V2::new(106_000_000,100_000_000)).euclidean_norm() <= 1_500_000));
        if name == "cap-return" {
            engine.save().unwrap();
            let issues = crate::core::route_critic_tests::drc(&file);
            assert_eq!(issues.get("DanglingVia"), None, "{issues:?}");
            assert_eq!(issues.get("UnconnectedItems"), None, "{issues:?}");
        }
    }
}

#[test]
fn a_supply_pad_facing_its_capacitors_same_layer_pour_gets_a_real_rail() {
    let ic = part(1, "U1", 100, &[("GND", "power_in"), ("VDD", "power_in")]);
    let cap = part(2, "C1", 104, &[("VDD", "passive"), ("GND", "passive")]);
    let items = ic + &cap + r#"
    (gr_rect (start 94 93) (end 112 107) (stroke (width 0.05) (type default)) (fill no) (layer "Edge.Cuts") (uuid "eeeeeeee-0000-4000-8000-000000000401"))
    (zone (net "VDD") (layer "F.Cu") (uuid "eeeeeeee-0000-4000-8000-000000000402") (hatch edge 0.5) (connect_pads yes (clearance 0.2)) (min_thickness 0.2) (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3)) (polygon (pts (xy 103 99) (xy 105 99) (xy 105 101) (xy 103 101))))"#;
    let (mut engine, file) = crate::core::route_critic_tests::on_disk("cap-rail", &items, "", "{}");
    let out = engine.apply_batch(&[call("board.autoroute", json!({"nets":["VDD"], "vias":false}))]).unwrap().output.remove(0);
    assert_eq!(out["routed"], 1, "{out}");
    let pcb = engine.design().pcb();
    let rail = pcb.find_net_by_name("VDD").unwrap();
    let pour_edge = 103_000_000;
    assert!(
        pcb.tracks.iter().any(|t| matches!(t, crate::pcb::track::BoardTrack::Track(t)
            if t.net == rail && t.width >= 300_000 && t.start.x.min(t.end.x) == 102_000_000 && t.start.x.max(t.end.x) - t.width / 2 >= pour_edge)),
        "the rail runs from the pad until its whole end lies in the pour: {:?}",
        pcb.tracks
    );
    engine.save().unwrap();
    assert_eq!(crate::core::route_critic_tests::drc(&file).get("UnconnectedItems"), Some(&1));
}

fn with_functions(text: String, functions: &[(&str, &str)]) -> String {
    functions.iter().fold(text, |text, (net, function)| {
        text.replace(&format!(r#"(net "{net}") (pintype"#), &format!(r#"(net "{net}") (pinfunction "{function}") (pintype"#))
    })
}

#[test]
fn an_imported_regulator_output_pin_is_a_soft_supply_and_a_typed_signal_output_is_not() {
    let regulator = part(1, "U1", 100, &[("OUT1", "unspecified"), ("SENSE", "unspecified")]);
    let dac = part(2, "U2", 110, &[("DAC", "output")]);
    let text = with_functions(regulator + &dac, &[("OUT1", "VOUT"), ("SENSE", "VIN+"), ("DAC", "VOUT")]);
    let found = query(&text);
    let rows = found["nets"].as_array().unwrap();
    let row = |name: &str| rows.iter().find(|row| row["net"] == name).unwrap();
    assert_eq!(row("OUT1")["role"], "power");
    assert_eq!(row("OUT1")["hard"], false);
    assert_eq!(row("OUT1")["tier"], 1);
    assert_eq!(row("DAC")["role"], "signal");
    assert_eq!(row("SENSE")["role"], "analog_sensitive");
}

#[test]
fn a_single_power_input_is_a_soft_supply_only_when_an_inductor_feeds_it_from_a_rail() {
    let text = part(1, "U1", 100, &[("P3V3", "power_out"), ("GND", "power_in")])
        + &part(2, "L1", 106, &[("P3V3", "passive"), ("VCCR", "passive")])
        + &part(3, "J1", 112, &[("VCCR", "power_in"), ("GND", "passive")])
        + &part(4, "U2", 120, &[("ZQ", "power_in"), ("GND", "power_in")])
        + &part(5, "R1", 126, &[("ZQ", "passive"), ("GND", "passive")])
        + &part(6, "L2", 132, &[("P3V3", "passive"), ("FILT", "passive")])
        + &part(7, "J2", 138, &[("FILT", "passive")]);
    let found = query(&text);
    let rows = found["nets"].as_array().unwrap();
    let row = |name: &str| rows.iter().find(|row| row["net"] == name).unwrap();
    assert_eq!(row("VCCR")["role"], "power");
    assert_eq!(row("VCCR")["hard"], false);
    assert_eq!(row("VCCR")["voltage"], 3.3);
    assert_eq!(row("ZQ")["role"], "signal");
    assert_eq!(row("FILT")["role"], "signal");
}

#[test]
fn a_net_class_named_after_clocks_makes_its_nets_clocks_with_the_switch() {
    let text = part(1, "J1", 100, &[("PPS_GEN", "passive"), ("OTHER", "passive")]);
    let settings = r#"{"net_settings":{"classes":[{"name":"Default","track_width":0.25},{"name":"CLK","track_width":0.15}],"netclass_patterns":[{"netclass":"CLK","pattern":"PPS_*"}]}}"#;
    let (engine, _) = crate::core::route_critic_tests::on_disk("intent-clock-class", &text, "(version 1)", settings);
    let found = engine.query("board.autoroute_intent", &json!({"only_non_signal":false})).unwrap();
    let role = |net: &str| found["nets"].as_array().unwrap().iter().find(|row| row["net"] == net).unwrap()["role"].clone();
    assert_eq!(role("PPS_GEN"), if crate::backplane::compatible() { "clock" } else { "signal" });
    assert_eq!(role("OTHER"), "signal");
}
