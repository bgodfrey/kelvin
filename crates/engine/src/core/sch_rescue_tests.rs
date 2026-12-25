use serde_json::json;

use super::sheet_fixture_tests::{FONT, passive_pin, symbols, write_sheet};
use super::pcb_tests::call;
use super::Engine;

const SHEET: &str = "aaaaaaaa-0000-4000-8000-0000000000ff";

const CACHE: &str = "EESchema-LIBRARY Version 2.4\n#encoding utf-8\n#\n# Test-R\n#\nDEF Test-R R 0 0 N Y 1 F N\nF0 \"R\" 0 0 50 H V C CNN\n\
                     F1 \"Test-R\" 0 0 50 H I C CNN\nF2 \"\" 0 0 50 H I C CNN\nF3 \"\" 0 0 50 H I C CNN\nDRAW\n\
                     X ~ 1 0 100 50 D 50 50 1 1 P\nX ~ 2 0 -100 50 U 50 50 1 1 P\nENDDRAW\nENDDEF\n#\n#End Library\n";

fn open_with_r1(dir: &std::path::Path, lib_id: &str, cached: &str) -> Engine {
    write_sheet(
        &dir.join("t.kicad_sch"),
        SHEET,
        cached,
        &format!("(symbol (lib_id \"{lib_id}\") (at 50.8 50.8 0) (unit 1) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no) \
                  (uuid \"aaaaaaaa-0000-4000-8000-000000000020\") (property \"Reference\" \"R1\" (at 53 50.8 90) {FONT}) \
                  (property \"Value\" \"10k\" (at 50.8 50.8 90) {FONT}) (pin \"1\" (uuid \"dddddddd-0000-4000-8000-000000000021\")) \
                  (pin \"2\" (uuid \"dddddddd-0000-4000-8000-000000000022\")) (instances (project \"t\" (path \"/{SHEET}\" (reference \"R1\") \
                  (unit 1)))))"),
    );
    Engine::open(&dir.join("t.kicad_pro")).unwrap()
}

fn project(name: &str, with_cache: bool) -> Engine {
    let dir = crate::test_ref::scratch(&format!("rescue-{name}"));
    std::fs::write(dir.join("t.kicad_pro"), "{}").unwrap();
    let body = |pins: String| {
        format!(
            "(symbol \"R\" (exclude_from_sim no) (in_bom yes) (on_board yes) (property \"Reference\" \"R\" (at 0 0 0) {FONT}) \
             (property \"Value\" \"R\" (at 0 0 0) {FONT}) (symbol \"R_1_1\" {pins}))"
        )
    };
    let library = body(format!("{} {}", passive_pin("1", 2.54, 270), passive_pin("2", -3.81, 90)));
    std::fs::write(dir.join("test.kicad_sym"), format!("(kicad_symbol_lib (version 20241209) (generator \"kicad_symbol_editor\") (generator_version \"9.0\") {library})\n")).unwrap();
    std::fs::write(dir.join("sym-lib-table"), "(sym_lib_table (version 7) (lib (name \"Test\") (type \"KiCad\") (uri \"${KIPRJMOD}/test.kicad_sym\") (options \"\") (descr \"\")))\n").unwrap();
    if with_cache {
        std::fs::write(dir.join("t-cache.lib"), CACHE).unwrap();
    }
    let cached = body(format!("{} {}", passive_pin("1", 2.54, 270), passive_pin("2", -3.81, 90))).replacen("(symbol \"R\"", "(symbol \"Test:R\"", 1);
    open_with_r1(&dir, "Test:R", &cached)
}

pub(super) fn lib_ids(engine: &Engine) -> Vec<String> {
    symbols(engine).iter().map(|symbol| symbol.lib_id.format()).collect()
}

#[test]
fn a_project_without_a_cache_library_has_nothing_to_save() {
    let mut engine = project("none", false);
    assert_eq!(engine.query("project.rescue_candidates", &json!({})).unwrap()["candidates"], json!([]));
    let done = engine.apply_batch(&[call("project.rescue_symbols", json!({}))]).unwrap();
    assert_eq!(done.output[0]["messages"][0]["message"], "No symbols were rescued.");
    assert!(!engine.can_undo());
}

#[test]
fn a_cached_symbol_that_differs_from_its_library_symbol_goes_into_the_new_library_in_one_undo_step() {
    let mut engine = project("modified", true);
    let listed = engine.query("project.rescue_candidates", &json!({})).unwrap();
    assert_eq!(listed["candidates"][0]["action"], "Rescue modified symbol Test:R to t-rescue:R-Test");
    assert_eq!(listed["candidates"][0]["instances"], json!([{ "reference": "R1", "value": "10k" }]));
    assert!(!engine.can_undo(), "the query changes nothing");

    let none = engine.apply_batch(&[call("project.rescue_symbols", json!({ "symbols": ["Other:X"] }))]).unwrap();
    assert_eq!(none.output[0]["messages"][0]["message"], "No symbols were rescued.");

    let done = engine.apply_batch(&[call("project.rescue_symbols", json!({}))]).unwrap();
    assert_eq!(done.output[0]["rescued"], 1);
    assert_eq!(lib_ids(&engine), ["t-rescue:R-Test"]);
    assert_eq!(engine.query("project.rescue_candidates", &json!({})).unwrap()["candidates"], json!([]), "the symbol is in a library now");

    engine.save().unwrap();
    let dir = engine.design().dir.clone();
    let library = std::fs::read_to_string(dir.join("t-rescue.kicad_sym")).unwrap();
    assert!(library.contains("(symbol \"R-Test\""), "{library}");
    assert!(std::fs::read_to_string(dir.join("sym-lib-table")).unwrap().contains("t-rescue"));

    engine.undo().unwrap();
    assert_eq!(lib_ids(&engine), ["Test:R"], "the undo takes the new library id back");
}

pub(super) const LEGACY_R: &str = "EESchema-LIBRARY Version 2.4\n#encoding utf-8\n#\n# R\n#\nDEF R R 0 0 N Y 1 F N\nF0 \"R\" 0 0 50 H V C CNN\n\
                        F1 \"R\" 0 0 50 H I C CNN\nF2 \"\" 0 0 50 H I C CNN\nF3 \"\" 0 0 50 H I C CNN\nDRAW\n\
                        X ~ 1 0 100 50 D 50 50 1 1 P\nX ~ 2 0 -100 50 U 50 50 1 1 P\nENDDRAW\nENDDEF\n#\n#End Library\n";

pub(super) fn legacy_project(name: &str, lib_id: &str, libraries: &[(&str, &str)], listed: &[&str], cache: Option<&str>) -> Engine {
    let dir = crate::test_ref::scratch(&format!("rescue-legacy-{name}"));
    let list = listed.iter().map(|name| format!("{name:?}")).collect::<Vec<_>>().join(", ");
    std::fs::write(dir.join("t.kicad_pro"), format!(r#"{{"schematic": {{"legacy_lib_list": [{list}], "legacy_lib_dir": ""}}}}"#)).unwrap();
    for (file, text) in libraries {
        std::fs::write(dir.join(format!("{file}.lib")), text).unwrap();
    }
    if let Some(cache) = cache {
        std::fs::write(dir.join("t-cache.lib"), cache).unwrap();
    }
    let cached = format!(
        "(symbol \"{lib_id}\" (exclude_from_sim no) (in_bom yes) (on_board yes) (property \"Reference\" \"R\" (at 0 0 0) {FONT}) \
         (property \"Value\" \"R\" (at 0 0 0) {FONT}) (symbol \"{lib_id}_1_1\" {} {}))",
        passive_pin("1", 2.54, 270),
        passive_pin("2", -3.81, 90)
    );
    open_with_r1(&dir, lib_id, &cached)
}

fn pin_ys(lib: &crate::sch::SymbolLib, name: &str) -> Vec<i32> {
    lib.symbol(name)
        .unwrap()
        .items
        .iter()
        .filter_map(|item| match item {
            crate::sch::lib_symbol::LibItem::Pin(pin) => Some(pin.position.y),
            _ => None,
        })
        .collect()
}

#[test]
fn a_symbol_that_a_legacy_library_holds_under_another_case_is_renamed_through_the_rescue_library() {
    let mut engine = legacy_project("case", "r", &[("legacy", LEGACY_R)], &["legacy"], None);
    let listed = engine.query("project.rescue_candidates", &json!({})).unwrap();
    assert_eq!(listed["candidates"][0]["action"], "Rename r to R");
    assert_eq!(listed["candidates"].as_array().unwrap().len(), 1);
    let done = engine.apply_batch(&[call("project.rescue_symbols", json!({}))]).unwrap();
    assert_eq!(done.output[0]["rescued"], 1);
    assert_eq!(lib_ids(&engine), ["R"]);

    engine.save().unwrap();
    let dir = engine.design().dir.clone();
    let rescue = crate::sch::legacy_lib::LegacyLibCache::load(&dir.join("t-rescue.lib")).unwrap().symbol_lib();
    assert!(rescue.symbol("R").is_some(), "the rescue library holds the renamed symbol");
    let project = std::fs::read_to_string(dir.join("t.kicad_pro")).unwrap();
    assert!(project.find("t-rescue").unwrap() < project.find("\"legacy\"").unwrap(), "the rescue library leads the legacy list: {project}");
    assert_eq!(engine.query("project.rescue_candidates", &json!({})).unwrap()["candidates"], json!([]), "the renamed symbol is in a library now");

    engine.undo().unwrap();
    assert_eq!(lib_ids(&engine), ["r"]);
}

#[test]
fn a_cached_legacy_symbol_that_differs_from_the_library_symbol_goes_into_the_rescue_library() {
    let changed = LEGACY_R.replace("X ~ 2 0 -100 50 U", "X ~ 2 0 -200 50 U");
    let mut engine = legacy_project("cache", "R", &[("legacy", LEGACY_R)], &["legacy"], Some(&changed));
    let listed = engine.query("project.rescue_candidates", &json!({})).unwrap();
    assert_eq!(listed["candidates"][0]["action"], "Rescue modified symbol R to R");
    engine.apply_batch(&[call("project.rescue_symbols", json!({}))]).unwrap();
    assert_eq!(lib_ids(&engine), ["R"]);
    engine.save().unwrap();
    let dir = engine.design().dir.clone();
    let rescue = crate::sch::legacy_lib::LegacyLibCache::load(&dir.join("t-rescue.lib")).unwrap().symbol_lib();
    assert_eq!(pin_ys(&rescue, "R"), pin_ys(&crate::sch::legacy_lib::LegacyLibCache::load(&dir.join("t-cache.lib")).unwrap().symbol_lib(), "R"), "the cached symbol is the one that is rescued");
}


#[test]
fn a_symbol_that_no_library_and_no_cache_holds_is_offered_as_one_that_cannot_be_rescued() {
    let engine = legacy_project("missing", "Q", &[("legacy", LEGACY_R)], &["legacy"], None);
    assert_eq!(engine.query("project.rescue_candidates", &json!({})).unwrap()["candidates"][0]["action"], "Cannot rescue symbol Q which is not available in any library or the cache.");
}

#[test]
fn an_old_rescue_library_keeps_its_symbols_when_a_new_symbol_is_rescued() {
    let other = LEGACY_R.replace("DEF R R", "DEF Z Z").replace("# R
", "# Z
");
    let mut engine = legacy_project("keep", "r", &[("legacy", LEGACY_R), ("t-rescue", &other)], &["legacy", "t-rescue"], None);
    engine.apply_batch(&[call("project.rescue_symbols", json!({}))]).unwrap();
    engine.save().unwrap();
    let dir = engine.design().dir.clone();
    let rescue = crate::sch::legacy_lib::LegacyLibCache::load(&dir.join("t-rescue.lib")).unwrap().symbol_lib();
    assert!(rescue.symbol("Z").is_some() && rescue.symbol("R").is_some(), "the old symbol stays and the new one joins it");
    let project = std::fs::read_to_string(dir.join("t.kicad_pro")).unwrap();
    assert_eq!(project.matches("t-rescue").count(), 1, "the library is listed once: {project}");
}
