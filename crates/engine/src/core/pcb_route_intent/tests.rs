use std::collections::BTreeSet;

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
fn two_nets_with_pair_names_that_share_no_two_parts_are_not_a_hard_pair() {
    let text: String = ["USB_TX_P", "USB_TX_N", "USB_TX_P", "USB_TX_N"]
        .iter()
        .enumerate()
        .map(|(i, net)| part(i, &format!("U{i}"), 100 + 5 * i, &[(net, "passive")]))
        .collect();
    let found = query(&text);
    let rows = found["nets"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    for row in rows {
        assert_eq!(row["role"], "signal");
        assert_eq!(row["pair_mate"], Value::Null);
        assert_eq!(row["hard"], false);
    }
}

#[test]
fn the_intent_reply_stays_inside_its_byte_cap_and_pages_by_cursor() {
    let text: String = (0..1800)
        .map(|i| part(i + 1, &format!("J{i}"), 100 + i % 10, &[(&format!("GND_{i:04}"), "passive")]))
        .collect();
    let engine = board("intent-caps", &text);
    for (full, cap) in [(false, 8192), (true, 32768)] {
        let mut args = json!({"full":full,"limit":1800});
        let mut names = BTreeSet::new();
        let mut revision = None;
        loop {
            let page = engine.query("board.autoroute_intent", &args).unwrap();
            assert!(page.to_string().len() <= cap);
            assert_eq!(*revision.get_or_insert(page["intent_rev"].clone()), page["intent_rev"]);
            for entry in page["nets"].as_array().unwrap() {
                assert!(names.insert(entry["net"].as_str().unwrap().to_owned()));
            }
            if page["next_cursor"].is_null() {
                break;
            }
            args["cursor"] = page["next_cursor"].clone();
        }
        assert_eq!(names.len(), 1800);
    }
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

#[test]
fn an_op_amp_input_is_analog_and_a_supply_pin_is_not() {
    let text = part(1, "U1", 100, &[("X", "input"), ("VDD", "power_in")]).replace("(pintype", r#"(pinfunction "IN+") (pintype"#);
    let found = query(&text);
    assert_eq!(found["nets"][0]["role"], "power");
    assert_eq!(found["nets"][1]["role"], "analog_sensitive");
    assert_eq!(found["nets"][1]["hard"], false);
    assert_eq!(found["nets"][1]["tier"], 1);
    let named = query(&part(2, "J1", 115, &[("AIN0", "passive")]));
    assert_eq!(named["nets"][0]["role"], "analog_sensitive");
    assert_eq!(named["nets"][0]["tier"], 4);
}

#[test]
fn an_antenna_pad_net_is_rf_and_its_track_is_protected() {
    let text = part(1, "J1", 100, &[("FEED", "passive")]).replace("Package_Test:P", "Antenna:Chip");
    let found = query(&text);
    assert_eq!(found["nets"][0]["role"], "rf_protected");
    assert_eq!(found["nets"][0]["protect"], true);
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

fn copper(engine: &crate::core::Engine, rename: Option<(&str, &str)>) -> Vec<(String, String, (i32, i32), (i32, i32), i32)> {
    use crate::pcb::track::BoardTrack;
    let pcb = engine.design().pcb();
    let mut tracks: Vec<_> = pcb
        .tracks
        .iter()
        .filter_map(|t| match t {
            BoardTrack::Track(t) => {
                let net = pcb.net_name(t.net);
                let net = rename.filter(|(from, _)| *from == net).map_or(net, |(_, to)| to);
                Some((net.to_owned(), pcb.layer_name(t.layer), (t.start.x, t.start.y), (t.end.x, t.end.y), t.width))
            }
            _ => None,
        })
        .collect();
    tracks.sort();
    tracks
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
fn a_name_only_analog_net_routes_as_a_signal_and_only_shows_its_close_run() {
    let named = |index, reference: &str, x| part(index, reference, x, &[("AIN0", "passive")]);
    let mut engine = analog_beside_clock("analog-named", named);
    let row = role_of(&engine, "AIN0");
    assert_eq!((row["role"].clone(), row["tier"].clone(), row["evidence"][0]["source"].clone()), (json!("analog_sensitive"), json!(4), json!("net_name")), "{row}");
    let out = engine.apply_batch(&[call("board.autoroute", json!({}))]).unwrap().output.remove(0);
    assert_eq!(out["routed"], 2, "{out}");
    let shown = out["intent"]["analog_close"].as_array().unwrap();
    assert_eq!((shown.len(), shown[0]["net"].clone(), shown[0]["guarded"].clone()), (1, json!("AIN0"), json!(false)), "{out}");
    assert!(shown[0]["confidence"].as_f64().unwrap() < 0.65 && shown[0]["close_mm"].as_f64().unwrap() > 0.0, "{out}");
    assert_eq!(out["intent"]["relaxed"], json!([]), "{out}");
    let mut plain = analog_beside_clock("analog-plain", |index, reference: &str, x| named(index, reference, x).replace("AIN0", "SIG0"));
    assert_eq!(role_of(&plain, "SIG0")["role"], "signal");
    plain.apply_batch(&[call("board.autoroute", json!({}))]).unwrap();
    assert_eq!(copper(&engine, None), copper(&plain, Some(("SIG0", "AIN0"))), "a name-only analog net routes exactly as a plain signal");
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
fn a_power_good_output_does_not_size_the_control_net_as_a_supply() {
    let text = part(1, "U1", 100, &[("P1V8AUX_PG", "output"), ("VCC", "power_in")]);
    let found = query(&text);
    assert_eq!(found["nets"][0]["role"], "signal");
    assert_eq!(found["nets"][0]["current_a"], Value::Null);
    assert_eq!(found["nets"][1]["role"], "power");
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
fn duplicate_pad_numbers_cannot_extend_a_pair_through_a_series_component() {
    let text = part(1, "U1", 100, &[("PCIE_TX_P", "output"), ("PCIE_TX_N", "output")])
        + &part(2, "C1", 105, &[("PCIE_TX_P", "passive"), ("NEXT_P", "passive")]).replace("(pad \"2\"", "(pad \"1\"")
        + &part(3, "C2", 110, &[("PCIE_TX_N", "passive"), ("NEXT_N", "passive")])
        + &part(4, "J1", 115, &[("NEXT_P", "passive"), ("NEXT_N", "passive")]);
    let found = query(&text);
    for row in &found["nets"].as_array().unwrap()[2..4] {
        assert_eq!(row["role"], "signal");
        assert_eq!(row["pair_mate"], Value::Null);
    }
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
fn alias_members_are_bus_lines_only_where_three_numbered_lines_link_the_same_parts() {
    let dir = crate::test_ref::scratch("intent-alias-bundle");
    let root = dir.join("crate.kicad_sch");
    std::fs::write(&root, r#"(kicad_sch (version 20260306) (generator "eeschema")
        (uuid "746f5742-ce3c-46e4-ab77-e2b0fd446c7f") (lib_symbols)
        (sheet (at 120 90) (size 30 30) (uuid "00000000-0000-4000-8000-000000000600")
            (property "Sheetname" "backplane" (at 120 89 0))
            (property "Sheetfile" "backplane.kicad_sch" (at 120 121 0))
            (instances (project "crate" (path "/746f5742-ce3c-46e4-ab77-e2b0fd446c7f" (page "2")))))
        (sheet_instances (path "/" (page "1"))))"#).unwrap();
    std::fs::write(dir.join("backplane.kicad_sch"), r#"(kicad_sch (version 20260306) (generator "eeschema")
        (uuid "00000000-0000-4000-8000-000000000700") (lib_symbols)
        (bus_alias "VME" (members "VME.A[0..2]" "VME.WRITE_N" "VME.IRQ_N[1..2]" "VME.TMS" "VME.RESET"))
        (bus (pts (xy 100 80) (xy 120 80)) (stroke (width 0) (type default)) (uuid "00000000-0000-4000-8000-000000000021"))
        (label "{VME}" (at 100 80 0) (uuid "00000000-0000-4000-8000-000000000022"))
        (bus (pts (xy 100 90) (xy 120 90)) (stroke (width 0) (type default)) (uuid "00000000-0000-4000-8000-000000000023"))
        (label "FP[0..1]" (at 100 90 0) (uuid "00000000-0000-4000-8000-000000000024")))"#).unwrap();
    let leaves = ["VME.A0", "VME.A1", "VME.A2", "VME.WRITE_N", "VME.IRQ_N1", "VME.IRQ_N2", "VME.TMS", "FP0", "FP1", "VME.RESET"];
    let names = leaves.map(|leaf| format!("/backplane/{leaf}"));
    let pins = |picked: &[usize]| picked.iter().map(|&i| (names[i].as_str(), "bidirectional")).collect::<Vec<_>>();
    let text = part(1, "P1", 100, &pins(&[0, 1, 2, 3, 4, 5, 6, 7, 8, 9])) + &part(2, "U1", 130, &pins(&[0, 1, 2, 3, 9])) + &part(3, "U2", 150, &pins(&[4, 5, 6]));
    let mut engine = board("alias-bundle", &text);
    engine.design.schematic = Some(crate::sch::eeschema_helpers::load_schematic(&root).unwrap().schematic);
    std::fs::remove_dir_all(dir).unwrap();
    let result = engine.query("board.autoroute_intent", &json!({"only_non_signal":false})).unwrap();
    let rows = result["nets"].as_array().unwrap();
    assert_eq!(rows.len(), 10);
    for row in rows {
        let leaf = row["net"].as_str().unwrap().trim_start_matches("/backplane/");
        if matches!(leaf, "VME.A0" | "VME.A1" | "VME.A2" | "VME.WRITE_N" | "FP0" | "FP1") {
            assert_eq!(row["role"], "high_speed_bus", "{leaf}");
            assert_eq!(row["evidence"][0]["source"], "sch_bus", "{leaf}");
            assert!((row["confidence"].as_f64().unwrap() - 0.80).abs() < 1e-6, "{leaf}");
        } else if leaf == "VME.RESET" {
            assert_eq!(row["role"], "reset_strap");
        } else {
            assert_eq!(row["role"], "signal", "{leaf}");
        }
    }
}

#[test]
fn a_global_power_symbol_drives_only_its_expanded_project_net() {
    let dir = crate::test_ref::scratch("intent-variable-power");
    let root = dir.join("drivers.kicad_sch");
    std::fs::write(&root, r##"(kicad_sch (version 20260306) (generator "eeschema")
        (uuid "746f5742-ce3c-46e4-ab77-e2b0fd446c7e")
        (lib_symbols (symbol "SRC" (power)
            (property "Reference" "#PWR" (at 0 0 0)) (property "Value" "SRC" (at 0 0 0))
            (symbol "SRC_1_1" (pin power_in line (at 0 0 0) (length 0) (name "P") (number "1")))))
        (symbol (lib_id "SRC") (at 110 100 0) (unit 1) (uuid "00000000-0000-4000-8000-000000000002")
            (property "Reference" "#PWR2" (at 110 98 0)) (property "Value" "${FEED_DOMAIN}" (at 110 102 0))
            (pin "1" (uuid "00000000-0000-4000-8000-000000000102"))
            (instances (project "drivers" (path "/746f5742-ce3c-46e4-ab77-e2b0fd446c7e" (reference "#PWR2") (unit 1)))))
        (wire (pts (xy 100 100) (xy 110 100)) (stroke (width 0) (type default)) (uuid "00000000-0000-4000-8000-000000000003"))
        (sheet_instances (path "/" (page "1"))))"##).unwrap();
    let mut engine = board("variable-power", &part(1, "J1", 100, &[("AUXILIARY", "passive"), ("/child/AUXILIARY", "passive")]));
    engine.design.text_vars.insert("FEED_DOMAIN".into(), "AUXILIARY".into());
    engine.design.schematic = Some(crate::sch::eeschema_helpers::load_schematic(&root).unwrap().schematic);
    std::fs::remove_dir_all(dir).unwrap();
    let result = engine.query("board.autoroute_intent", &json!({"only_non_signal":false})).unwrap();
    let rows = &result["nets"];
    assert_eq!(rows[0]["net"], "/child/AUXILIARY");
    assert_eq!(rows[0]["role"], "signal");
    assert_eq!(rows[1]["net"], "AUXILIARY");
    assert_eq!(rows[1]["role"], "power");
    assert_eq!(rows[1]["evidence"][0]["source"], "sch_power_symbol");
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
        engine.save().unwrap();
        let issues = crate::core::route_critic_tests::drc(&file);
        assert_eq!(issues.get("DanglingVia"), None, "{issues:?}");
        assert_eq!(issues.get("UnconnectedItems"), None, "{issues:?}");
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
    assert!(pcb.tracks.iter().any(|t| matches!(t, crate::pcb::track::BoardTrack::Track(t)
        if t.net == rail && t.start.x.min(t.end.x) == 102_000_000 && t.start.x.max(t.end.x) == 104_000_000)));
    engine.save().unwrap();
    assert_eq!(crate::core::route_critic_tests::drc(&file).get("UnconnectedItems"), Some(&1));
}

#[test]
fn complementary_pin_functions_pair_two_single_pad_module_nets_softly() {
    let module = |nets: [&str; 2], functions: [&str; 2]| {
        let mut text = part(1, "Module1", 100, &[(nets[0], "bidirectional"), (nets[1], "bidirectional")]);
        for (net, function) in nets.iter().zip(functions) {
            text = text.replace(&format!(r#"(net "{net}")"#), &format!(r#"(net "{net}") (pinfunction "{function}")"#));
        }
        query(&text)
    };
    let found = module(["/CM5/DPHY1_P.C_N", "/CM5/DPHY1_P.C_P"], ["MIPI1_C_N", "MIPI1_C_P"]);
    let rows = found["nets"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    for (row, mate) in rows.iter().zip(["/CM5/DPHY1_P.C_P", "/CM5/DPHY1_P.C_N"]) {
        assert_eq!(row["role"], "diff_pair");
        assert_eq!(row["pair_mate"], mate);
        assert_eq!(row["hard"], false);
    }
    for (nets, functions) in [(["DATA_N", "DATA_P"], ["GPIO1", "GPIO2"]), (["DATA_N", "DATA_P"], ["SRN", "SRP"])] {
        for row in module(nets, functions)["nets"].as_array().unwrap() {
            assert_eq!(row["role"], "signal");
            assert_eq!(row["pair_mate"], Value::Null);
        }
    }
    let ambiguous = part(1, "Module1", 100, &[("A_P", "bidirectional"), ("OTHER", "bidirectional"), ("A_N", "bidirectional")])
        .replace("(pintype", r#"(pinfunction "TX_P") (pintype"#)
        .replace(r#"(net "A_N") (pinfunction "TX_P")"#, r#"(net "A_N") (pinfunction "TX_N")"#);
    for row in query(&ambiguous)["nets"].as_array().unwrap() {
        assert_eq!(row["role"], "signal");
    }
}

fn with_functions(text: String, functions: &[(&str, &str)]) -> String {
    functions.iter().fold(text, |text, (net, function)| {
        text.replace(&format!(r#"(net "{net}") (pintype"#), &format!(r#"(net "{net}") (pinfunction "{function}") (pintype"#))
    })
}

#[test]
fn a_pulled_address_bank_beside_a_data_bus_is_a_strap_and_driven_or_unset_runs_stay_buses() {
    let connector = part(1, "J1", 100, &[
        ("GA0", "bidirectional"), ("GA1", "bidirectional"), ("GA2", "bidirectional"),
        ("D0", "bidirectional"), ("D1", "bidirectional"), ("D2", "bidirectional"),
        ("Q0", "bidirectional"), ("Q1", "bidirectional"), ("Q2", "bidirectional"),
    ]);
    let buffer = with_functions(
        part(2, "U1", 140, &[
            ("GA0", "bidirectional"), ("GA1", "bidirectional"), ("GA2", "bidirectional"),
            ("F_GA0", "bidirectional"), ("F_GA1", "bidirectional"), ("F_GA2", "bidirectional"),
            ("D0", "bidirectional"), ("D1", "bidirectional"), ("D2", "bidirectional"),
            ("Q0", "output"), ("Q1", "output"), ("Q2", "output"),
            ("E0", "bidirectional"), ("E1", "bidirectional"), ("E2", "bidirectional"),
            ("VDD", "power_in"),
        ]),
        &[("GA0", "1B1"), ("GA1", "1B2"), ("GA2", "1B3"), ("F_GA0", "1A1"), ("F_GA1", "1A2"), ("F_GA2", "1A3")],
    );
    let reader = part(3, "U2", 190, &[
        ("F_GA0", "input"), ("F_GA1", "input"), ("F_GA2", "input"),
        ("D0", "bidirectional"), ("D1", "bidirectional"), ("D2", "bidirectional"),
        ("E0", "bidirectional"), ("E1", "bidirectional"), ("E2", "bidirectional"),
        ("VDD", "power_in"),
    ]);
    let pulls: String = ["GA0", "GA1", "GA2", "Q0", "Q1", "Q2", "E0", "E1", "E2"]
        .iter()
        .enumerate()
        .map(|(i, &net)| part(10 + i, &format!("R{}", 10 + i), 100 + 4 * i, &[(net, "passive"), ("GND", "passive")]))
        .collect();
    let found = query(&(connector + &buffer + &reader + &pulls));
    let rows = found["nets"].as_array().unwrap();
    let row = |name: &str| rows.iter().find(|row| row["net"] == name).unwrap();
    for name in ["GA0", "GA1", "GA2", "F_GA0", "F_GA1", "F_GA2"] {
        assert_eq!(row(name)["role"], "reset_strap", "{name}");
        assert_eq!(row(name)["hard"], false, "{name}");
        assert_eq!(row(name)["tier"], 5, "{name}");
        assert_eq!(row(name)["evidence"][0]["source"], "footprint", "{name}");
    }
    for name in ["D0", "D1", "D2", "Q0", "Q1", "Q2", "E0", "E1", "E2"] {
        assert_eq!(row(name)["role"], "high_speed_bus", "{name}");
    }
}

#[test]
fn a_mode_or_reset_pin_function_marks_a_strap_but_a_bootstrap_or_modem_pin_does_not() {
    let pins = [("M0", "PS_MODE0"), ("M1", "MODE/S-CONF"), ("M2", "RSTn"), ("M3", "GP3/MCLR_4"), ("M4", "BOOT_A"), ("M5", "TX_MODEM")];
    let mut list = pins.map(|(net, _)| (net, "input")).to_vec();
    list.push(("VDD", "power_in"));
    let text = with_functions(part(1, "U1", 100, &list), &pins);
    let found = query(&text);
    let rows = found["nets"].as_array().unwrap();
    for (net, function) in pins {
        let row = rows.iter().find(|row| row["net"] == net).unwrap();
        if matches!(net, "M4" | "M5") {
            assert_eq!(row["role"], "signal", "{function}");
        } else {
            assert_eq!(row["role"], "reset_strap", "{function}");
            assert_eq!(row["evidence"][0]["source"], "pin_type", "{function}");
            assert_eq!(row["hard"], false, "{function}");
        }
    }
}

#[test]
fn a_pulled_run_on_imported_unspecified_pins_stays_signal_while_a_typed_reader_keeps_its_bank() {
    let connector = part(1, "J1", 100, &[
        ("S0", "bidirectional"), ("S1", "bidirectional"), ("S2", "bidirectional"),
        ("IO18", "unspecified"), ("IO19", "unspecified"), ("IO20", "unspecified"),
        ("D0", "unspecified"), ("D1", "unspecified"), ("D2", "unspecified"),
    ]);
    let reader = part(2, "U1", 140, &[("S0", "input"), ("S1", "input"), ("S2", "input"), ("VDD", "power_in")]);
    let module = part(3, "U2", 180, &[
        ("IO18", "unspecified"), ("IO19", "unspecified"), ("IO20", "unspecified"),
        ("D0", "unspecified"), ("D1", "unspecified"), ("D2", "unspecified"),
        ("VDD", "unspecified"),
    ]);
    let pulls: String = ["S0", "S1", "S2", "IO18", "IO19", "IO20"]
        .iter()
        .enumerate()
        .map(|(i, &net)| part(10 + i, &format!("R{}", 10 + i), 100 + 4 * i, &[(net, "input"), ("GND", "input")]))
        .collect();
    let found = query(&(connector + &reader + &module + &pulls));
    let rows = found["nets"].as_array().unwrap();
    let row = |name: &str| rows.iter().find(|row| row["net"] == name).unwrap();
    for name in ["S0", "S1", "S2"] {
        assert_eq!(row(name)["role"], "reset_strap", "{name}");
    }
    for name in ["IO18", "IO19", "IO20"] {
        assert_eq!(row(name)["role"], "signal", "{name}");
        assert_eq!(row(name)["hard"], false, "{name}");
    }
    for name in ["D0", "D1", "D2"] {
        assert_eq!(row(name)["role"], "high_speed_bus", "{name}");
    }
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
fn a_control_pin_of_one_chip_seen_only_by_small_parts_is_analog_but_a_shared_or_driven_one_is_not() {
    let chip = with_functions(
        part(1, "U1", 100, &[
            ("LOOP", "unspecified"), ("SOFT", "input"), ("ENABLE", "input"),
            ("SPARE", "bidirectional"), ("SHARED", "input"), ("VIN", "power_in"),
        ]),
        &[("LOOP", "FB/VSET"), ("SOFT", "SS/TR"), ("ENABLE", "EN"), ("SPARE", "ILIM"), ("SHARED", "FB")],
    );
    let monitor = part(2, "U2", 130, &[("SHARED", "input"), ("VIN", "power_in"), ("GND", "power_in"), ("ALERT", "output")]);
    let small = part(3, "R1", 150, &[("LOOP", "passive"), ("GND", "passive")])
        + &part(4, "C1", 155, &[("SOFT", "passive"), ("GND", "passive")])
        + &part(5, "R2", 160, &[("ENABLE", "passive"), ("VIN", "passive")])
        + &part(6, "R3", 165, &[("SPARE", "passive"), ("VIN", "passive")]);
    let found = query(&(chip + &monitor + &small));
    let rows = found["nets"].as_array().unwrap();
    let row = |name: &str| rows.iter().find(|row| row["net"] == name).unwrap();
    for name in ["LOOP", "SOFT"] {
        assert_eq!(row(name)["role"], "analog_sensitive", "{name}");
        assert_eq!(row(name)["confidence"], 0.75, "{name}");
        assert_eq!(row(name)["tier"], 1, "{name}");
        assert_eq!(row(name)["hard"], false, "{name}");
        assert_eq!(row(name)["evidence"][0]["source"], "pin_type", "{name}");
    }
    for name in ["ENABLE", "SPARE", "SHARED"] {
        assert_eq!(row(name)["role"], "signal", "{name}");
    }
}

#[test]
fn a_dedicated_scl_pin_or_a_powered_crystal_package_output_marks_a_clock_softly() {
    let row = |found: &Value, name: &str| found["nets"].as_array().unwrap().iter().find(|row| row["net"] == name).unwrap().clone();
    let i2c = part(1, "U1", 100, &[("WIRE_A", "input"), ("LED1", "bidirectional")])
        .replacen("(pintype", r#"(pinfunction "SCL_1") (pintype"#, 1)
        .replacen(r#"(net "LED1") (pintype"#, r#"(net "LED1") (pinfunction "LED1/SCL") (pintype"#, 1);
    let found = query(&i2c);
    let scl = row(&found, "WIRE_A");
    assert_eq!(scl["role"], "clock");
    assert_eq!(scl["confidence"], 0.75);
    assert_eq!(scl["hard"], false);
    assert_eq!(scl["tier"], 2);
    assert_eq!(row(&found, "LED1")["role"], "signal");
    let oscillator = part(1, "U1", 100, &[("VDD", "power_in"), ("SUSCLK", "output")]).replace("Package_Test:P", "Crystal:Crystal_SMD_3225-4Pin_3.2x2.5mm")
        + &part(2, "U2", 110, &[("VDD", "power_out")]);
    let found = query(&oscillator);
    let clock = row(&found, "SUSCLK");
    assert_eq!(clock["role"], "clock");
    assert!((clock["confidence"].as_f64().unwrap() - 0.72).abs() < 1e-6);
    assert_eq!(clock["hard"], false);
    assert_eq!(row(&found, "VDD")["role"], "power");
}
