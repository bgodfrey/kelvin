use super::*;

fn spot(items: &str, ids: &str, sheet: &str, x: f64) -> Value {
    json!({ "items": items, "ids": ids, "sheet": sheet, "x": x, "y": 1.0, "detail": "d" })
}

fn one_rule(spots: Vec<Value>, capped: bool) -> Value {
    json!({ "errors": spots.len(), "warnings": 0, "rules": [{ "rule": "r", "severity": "error", "count": spots.len(), "capped": capped, "violations": spots }] })
}

#[test]
fn delta_matches_new_errors_over_swaps_moves_and_renames() {
    let report = |items: &[(&str, &str)]| {
        let violations: Vec<Value> = items.iter().map(|(items, detail)| json!({ "items": items, "detail": detail })).collect();
        json!({ "errors": items.len(), "warnings": 0, "rules": [{ "rule": "clearance", "severity": "error", "count": items.len(), "violations": violations }] })
    };
    let at = |segment: &str, x: f64| json!({ "errors": 1, "warnings": 0, "rules": [{ "rule": "clearance", "severity": "error", "count": 1, "violations": [{ "items": "C11.1, track N B.Cu", "uuids": ["pad", segment], "x": x, "y": 1.0, "detail": "d" }] }] });
    let pairs = |rows: &[(&str, [&str; 2], f64)]| {
        let violations: Vec<Value> = rows.iter().map(|(items, uuids, x)| json!({ "items": items, "uuids": uuids, "x": x, "y": 1.0, "detail": "d" })).collect();
        json!({ "errors": rows.len(), "warnings": 0, "rules": [{ "rule": "clearance", "severity": "error", "count": rows.len(), "violations": violations }] })
    };
    let via = |id: &str, x: f64| spot("via GND, track VCC F.Cu", id, "", x);
    let held = vec![spot("U1.1, U1.2", "", "", 1.0); 3];
    let cases: Vec<(&str, Value, Value, bool, Option<fn(&str, &Value)>)> = vec![
        ("an_error_that_takes_the_place_of_another_of_its_rule_is_new", report(&[("A, B", "actual 0.10 mm")]), report(&[("C, D", "actual 0.10 mm")]), true, Some(|label, verdict| assert_eq!((verdict["worse"][0]["more"].as_u64(), verdict["better"][0]["fewer"].as_u64()), (Some(1), Some(1)), "{label}: {verdict}"))),
        ("another_segment_of_the_same_pair_at_the_same_place_is_not_new", at("one", 5.0), at("other", 5.0), false, Some(|label, verdict| assert!(verdict.get("worse").is_none() && verdict.get("better").is_none(), "{label}: {verdict}"))),
        ("another_segment_of_the_same_pair_at_the_same_place_is_not_new/moved", at("one", 5.0), at("other", 9.0), true, None),
        ("the_same_items_with_another_measure_are_the_same_error", report(&[("A, B", "actual 0.10 mm"), ("E, F", "x")]), report(&[("A, B", "actual 0.20 mm")]), false, Some(|label, verdict| {
            assert!(verdict.get("worse").is_none(), "{label}: {verdict}");
            assert_eq!(verdict["better"][0]["fewer"].as_u64(), Some(1), "{label}: {verdict}");
        })),
        ("attack_an_error_on_two_other_tracks_of_the_same_nets_is_new", one_rule(vec![spot("track GND F.Cu, track VCC F.Cu", "#aaaaaa #bbbbbb", "", 10.0)], false), one_rule(vec![spot("track GND F.Cu, track VCC F.Cu", "#cccccc #dddddd", "", 90.0)], false), true, None),
        ("attack_a_second_error_of_a_known_name_that_replaces_another_is_new", one_rule(vec![via("#a1a1a1 #b1b1b1", 1.0), via("#a2a2a2 #b2b2b2", 2.0), spot("R1.1, R2.1", "", "", 5.0)], false), one_rule(vec![via("#a1a1a1 #b1b1b1", 1.0), via("#a2a2a2 #b2b2b2", 2.0), via("#a3a3a3 #b3b3b3", 3.0)], false), true, None),
        ("attack_an_erc_error_that_moves_to_another_sheet_is_new", one_rule(vec![spot("wire", "#aaaaaa", "/A/", 10.0)], false), one_rule(vec![spot("wire", "#eeeeee", "/B/", 10.0)], false), true, None),
        ("attack_a_capped_rule_cannot_prove_that_nothing_is_new", one_rule(held.clone(), true), one_rule(held, true), true, None),
        ("attack_a_renamed_part_does_not_turn_its_old_errors_into_new_ones", one_rule(vec![spot("R1.1, R2.1", "", "", 5.0)], false), one_rule(vec![spot("R101.1, R2.1", "", "", 5.0)], false), false, None),
        ("gate2_two_errors_that_swap_partners_are_new", pairs(&[("A, B", ["a", "b"], 1.0), ("C, D", ["c", "d"], 50.0)]), pairs(&[("A, D", ["a", "d"], 1.0), ("C, B", ["c", "b"], 50.0)]), true, None),
    ];
    for (label, before, after, expected_new, check) in cases {
        let verdict = delta(&before, &after);
        let mut holds = Holds::new();
        gate_holds(&mut holds, &before, &after, &verdict);
        assert_eq!(!holds.is_empty(), expected_new, "{label}: {verdict}");
        if let Some(check) = check {
            check(label, &verdict);
        }
    }
}

type Log = Vec<(String, Value)>;

fn clean(log: &mut Log, tool: &str, args: Value) -> Result<Answer, String> {
    log.push((tool.to_owned(), args.clone()));
    Ok(said(match tool {
        "check" => json!({ "errors": 0, "warnings": 0, "rules": [] }).to_string(),
        "execute" => json!({ "applied": args["preview"] != true }).to_string(),
        "undo" => json!({ "applied": true }).to_string(),
        "save" => json!({ "written": ["a.kicad_pcb"] }).to_string(),
        _ => "{}".to_owned(),
    }))
}

fn names(log: &Log) -> Vec<&str> {
    log.iter().map(|call| call.0.as_str()).collect()
}

#[test]
fn attack_undo_false_or_null_undoes_nothing() {
    for undo in [json!(false), json!(null), json!("no")] {
        let mut log = Log::new();
        let _ = run(&mut log, &mut Keys::default(), clean, json!({ "undo": undo, "save": true }));
        assert!(log.iter().all(|call| call.0 != "undo"), "undo {undo}: {:?}", names(&log));
    }
}

#[test]
fn conflicting_undo_and_code_run_neither_and_leave_the_draft_for_repair() {
    let mut log = Log::new();
    let reply = run(&mut log, &mut Keys::default(), clean, json!({ "undo": "undo", "code": "return 1", "save": true }));
    let message = reply.err().expect("mixing undo and code must be refused");
    assert!(message.contains("Nothing ran") && message.contains("omit undo"), "{message}");
    assert!(log.is_empty(), "{:?}", names(&log));
}

fn no_board(log: &mut Log, tool: &str, args: Value) -> Result<Answer, String> {
    if tool == "check" && args["erc"] != true {
        log.push((tool.to_owned(), args));
        return Err("error: the project has no board".to_owned());
    }
    clean(log, tool, args)
}

#[test]
fn attack_a_save_that_no_check_looked_at_is_held_back() {
    let mut log = Log::new();
    let reply = run(&mut log, &mut Keys::default(), no_board, json!({ "code": "x", "save": true })).unwrap().text;
    assert!(log.iter().all(|call| call.0 != "save"), "{reply}");
}

#[test]
fn attack_a_plugin_that_is_not_an_object_is_an_error_not_a_panic() {
    for plugin in [json!("list"), json!(["list"]), json!(7), json!(true)] {
        for preview in [false, true] {
            let mut log = Log::new();
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&mut log, &mut Keys::default(), clean, json!({ "plugin": plugin, "preview": preview })).map(|answer| answer.text)));
            assert!(outcome.is_ok(), "plugin {plugin} preview {preview} panics");
            assert!(outcome.unwrap().is_err() && log.is_empty(), "plugin {plugin} preview {preview} reaches a tool: {log:?}");
        }
    }
}

#[test]
fn gate2_every_flag_of_do_refuses_other_types_and_unknown_fields_reach_no_tool() {
    let odd = [json!("true"), json!("false"), json!(""), json!(0), json!(1), json!([]), json!([true]), json!({}), json!("none ")];
    for name in ["preview", "save", "verify", "undo", "code", "plan", "plugin"] {
        for value in &odd {
            if (name == "code" && value.is_string()) || (name == "plugin" && value.is_object()) {
                continue;
            }
            let mut args = json!({});
            if !["code", "plan", "plugin", "undo"].contains(&name) {
                args["code"] = json!("x");
            }
            args[name] = value.clone();
            let mut log = Log::new();
            let answer = run(&mut log, &mut Keys::default(), clean, args.clone()).map(|answer| answer.text);
            assert!(answer.is_err() && log.is_empty(), "{args} was taken: {answer:?} {log:?}");
        }
    }
    for args in [json!({ "code": "x", "Save": true }), json!({ "code": "x", "verify_": "none" }), json!([1]), json!("save"), json!(null), json!({ "save": null })] {
        let mut log = Log::new();
        assert!(run(&mut log, &mut Keys::default(), clean, args.clone()).is_err() && log.is_empty(), "{args}");
    }
}
