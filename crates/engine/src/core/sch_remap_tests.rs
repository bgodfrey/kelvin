use serde_json::json;

use super::pcb_tests::call;
use super::Engine;
use super::sch_rescue_tests::{LEGACY_R, legacy_project, lib_ids};

fn project(name: &str, legacy_libraries: bool) -> Engine {
    let listed: &[&str] = if legacy_libraries { &["legacy"] } else { &[] };
    legacy_project(&format!("remap-{name}"), "R", &[("legacy", LEGACY_R)], listed, None)
}

fn texts(done: &serde_json::Value) -> Vec<String> {
    done["messages"].as_array().unwrap().iter().map(|row| row["message"].as_str().unwrap().to_owned()).collect()
}

#[test]
fn a_symbol_without_a_nickname_gets_the_nickname_of_the_added_legacy_library_and_the_files_are_backed_up() {
    let mut engine = project("legacy", true);
    assert_eq!(lib_ids(&engine), ["R"]);
    let done = engine.apply_batch(&[call("project.remap_symbols", json!({}))]).unwrap();
    let messages = texts(&done.output[0]);
    assert!(messages.iter().any(|text| text == "Adding library 'legacy', file '${KIPRJMOD}/legacy.lib' to project symbol library table."), "{messages:?}");
    assert!(messages.iter().any(|text| text == "Symbol R mapped to symbol library 'legacy'."), "{messages:?}");
    assert_eq!(messages.last().unwrap(), "The symbols now use the new symbol library table.");
    assert_eq!(done.output[0]["remapped"], 1);
    assert_eq!(lib_ids(&engine), ["legacy:R"]);

    engine.save().unwrap();
    let dir = engine.design().dir.clone();
    let table = std::fs::read_to_string(dir.join("sym-lib-table")).unwrap();
    assert!(table.contains("(name \"legacy\")") && table.contains("(type \"Legacy\")"), "{table}");
    let project = std::fs::read_to_string(dir.join("t.kicad_pro")).unwrap();
    assert!(project.contains("\"legacy_lib_list\": []"), "{project}");
    let backups: Vec<String> = std::fs::read_dir(dir.join("rescue-backup")).unwrap().flatten().map(|entry| entry.file_name().to_string_lossy().into_owned()).collect();
    assert!(backups.iter().any(|name| name.starts_with("t-20") && name.ends_with(".kicad_sch")), "{backups:?}");
    assert!(backups.iter().any(|name| name.starts_with("t-20") && name.ends_with(".kicad_pro")), "{backups:?}");

    engine.undo().unwrap();
    assert_eq!(lib_ids(&engine), ["R"]);
}

#[test]
fn a_symbol_that_no_legacy_library_holds_is_reported_and_stays_without_a_nickname() {
    let mut engine = project("empty", false);
    let done = engine.apply_batch(&[call("project.remap_symbols", json!({}))]).unwrap();
    assert!(texts(&done.output[0]).iter().any(|text| text == "No symbol R found in symbol library table."));
    assert_eq!(done.output[0]["remapped"], 0);
    assert_eq!(lib_ids(&engine), ["R"]);
}

#[test]
fn the_remap_rescues_a_cached_symbol_first_and_maps_the_symbol_to_the_rescue_library() {
    let mut engine = project("rescue-first", true);
    let dir = engine.design().dir.clone();
    std::fs::write(dir.join("t-cache.lib"), LEGACY_R.replace("X ~ 2 0 -100 50 U", "X ~ 2 0 -200 50 U")).unwrap();
    engine = Engine::open(&dir.join("t.kicad_pro")).unwrap();
    let done = engine.apply_batch(&[call("project.remap_symbols", json!({}))]).unwrap();
    let messages = texts(&done.output[0]);
    assert!(messages.iter().any(|text| text == "Symbol R mapped to symbol library 't-rescue'."), "{messages:?}");
    assert_eq!(lib_ids(&engine), ["t-rescue:R"]);
    engine.save().unwrap();
    assert!(dir.join("t-rescue.lib").is_file(), "the rescue library file is written");
    let table = std::fs::read_to_string(dir.join("sym-lib-table")).unwrap();
    assert!(table.contains("(name \"t-rescue\")"), "{table}");
}
