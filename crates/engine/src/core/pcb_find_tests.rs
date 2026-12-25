use serde_json::{Value, json};

use super::pcb_tests::{board, call, footprint};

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
