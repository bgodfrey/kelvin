use serde_json::{Value, json};

use super::pcb_tests::{board, call, footprint};

const NOTE: &str = "(gr_text \"Check R1 value\" (at 1 1) (layer \"F.SilkS\") (uuid \"dddddddd-0000-4000-8000-000000000007\") (effects (font (size 1 1) (thickness 0.15))))";

fn hits(engine: &mut super::Engine, args: Value) -> Vec<(String, String)> {
    let found = engine.apply_batch(&[call("board.find", args)]).unwrap().output[0].clone();
    found["hits"].as_array().unwrap().iter().map(|hit| (hit["kind"].as_str().unwrap().to_owned(), hit["text"].as_str().unwrap().to_owned())).collect()
}

#[test]
fn find_footprint_matches_the_reference_in_any_case_and_refuses_an_unknown_one() {
    let mut engine = board("find-footprint", &footprint(""));
    let found = engine.apply_batch(&[call("board.find_footprint", json!({ "reference": " r1 " }))]).unwrap().output[0].clone();
    assert_eq!((found["id"].as_str(), found["reference"].as_str()), (Some(super::pcb_tests::FOOTPRINT), Some("R1")));
    assert!(engine.apply_batch(&[call("board.find_footprint", json!({ "reference": "R9" }))]).is_err());
    assert!(engine.apply_batch(&[call("board.find_footprint", json!({ "reference": "  " }))]).is_err());
}

#[test]
fn find_lists_the_footprint_then_the_board_text_in_kicads_order_and_honors_the_search_options() {
    let mut engine = board("find", &format!("{}\n{NOTE}", footprint("")));
    let undoable = engine.can_undo();
    let all = hits(&mut engine, json!({ "find": "r1" }));
    assert_eq!(all, [("footprint".to_owned(), "R1".to_owned()), ("text".to_owned(), "Check R1 value".to_owned())]);
    assert_eq!(hits(&mut engine, json!({ "find": "r1", "match_case": true })), [], "match case");
    assert_eq!(hits(&mut engine, json!({ "find": "r1", "references": false, "texts": false })), [], "only the reference was a hit of the footprint");
    assert_eq!(hits(&mut engine, json!({ "find": "10k", "texts": false })), [("footprint".to_owned(), "10k".to_owned())], "the value");
    assert_eq!(hits(&mut engine, json!({ "find": "value", "mode": "whole_word" })).len(), 1, "a whole word");
    assert_eq!(hits(&mut engine, json!({ "find": "valu", "mode": "whole_word" })), [], "not a whole word");
    assert_eq!(hits(&mut engine, json!({ "find": "R?", "mode": "wildcard" })), [("footprint".to_owned(), "R1".to_owned())], "a wildcard matches the whole text");
    assert!(engine.apply_batch(&[call("board.find", json!({ "find": "" }))]).is_err());
    assert_eq!(engine.can_undo(), undoable, "a search changes nothing");
}

const NETLIST: &str = r#"(export (version "E")
  (components
    (comp (ref "R1") (value "22k") (footprint "") (libsource (lib "Device") (part "R"))
      (sheetpath (names "/") (tstamps "/")) (tstamps "aaaaaaaa-0000-4000-8000-000000000001"))))"#;

#[test]
fn import_netlist_reports_the_file_and_the_match_mode_and_a_dry_run_changes_nothing() {
    let mut engine = board("import-netlist", &footprint(""));
    let file = crate::test_ref::scratch("import-netlist").join("import-netlist.net");
    std::fs::write(&file, NETLIST).unwrap();
    let path = file.to_string_lossy().to_string();
    let undoable = engine.can_undo();
    let run = |engine: &mut super::Engine, args: Value| engine.apply_batch(&[call("board.import_netlist", args)]);
    let by_reference = run(&mut engine, json!({ "netlist": path, "match": "reference", "dry_run": true })).unwrap().output[0].clone();
    let messages: Vec<&str> = by_reference["report"].as_array().unwrap().iter().filter_map(|row| row["message"].as_str()).collect();
    assert!(messages[0].starts_with("Reading netlist file '") && messages[0].contains("kelvin-import-netlist-"), "{messages:?}");
    assert_eq!(messages[1], "Using reference designators to match symbols and footprints.");
    let by_stamp = run(&mut engine, json!({ "netlist": path, "dry_run": true })).unwrap().output[0].clone();
    assert_eq!(by_stamp["report"][1]["message"], "Using tstamps (unique IDs) to match symbols and footprints.");
    assert_eq!(engine.can_undo(), undoable, "a dry run changes nothing");
    let value = |engine: &super::Engine| engine.design().board.as_ref().unwrap().1.footprints[0].value().to_owned();
    assert_eq!(value(&engine), "10k");
    run(&mut engine, json!({ "netlist": path, "match": "reference" })).unwrap();
    assert_eq!(value(&engine), "22k", "the import follows the netlist");
    assert!(run(&mut engine, json!({ "netlist": "no/such/file.net" })).is_err());
    let _ = std::fs::remove_file(&file);
}
