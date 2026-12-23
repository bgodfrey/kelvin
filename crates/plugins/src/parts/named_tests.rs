use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use kelvin_engine::core::Engine;
use kelvin_engine::pcb::parse_footprint;
use serde_json::Value;

use crate::tests::{BOARD, error, go, value};
use crate::{Mode, Permission, Permissions, Script, run};

const HEADER: &str = "{library: 'Local', register: true, name: 'Hdr', reference: 'J', pad: {size_mm: [1.6, 1.6], drill_mm: 0.8}, pins: [{number: 1, name: 'A', type: 'passive', at_mm: [0, 0]}, {number: 2, name: 'B', type: 'passive', at_mm: [2.54, 0]}]}";
const CONNECTOR: &str = "{type: 'connector', rows: 1, columns: 2, pitch: 2.54, body: [5, 3], pad: [1.7, 1.7], drill: 1}";

fn project(name: &str) -> (Engine, PathBuf) {
    let folder = crate::testing::scratch(name);
    std::fs::write(folder.join("t.kicad_pro"), "{}").unwrap();
    std::fs::write(folder.join("t.kicad_pcb"), BOARD).unwrap();
    let engine = Engine::open(&folder.join("t.kicad_pcb")).unwrap();
    (engine, folder)
}

fn tree(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fn walk(dir: &Path, into: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                into.insert(path.clone(), Vec::new());
                walk(&path, into);
            } else {
                into.insert(path.clone(), std::fs::read(&path).unwrap());
            }
        }
    }
    let mut files = BTreeMap::new();
    walk(root, &mut files);
    files
}

fn read(folder: &Path, relative: &str) -> String {
    std::fs::read_to_string(folder.join(relative)).unwrap()
}

fn create(engine: &mut Engine, spec: &str) -> Value {
    value(go(engine, &format!("return kelvin.lib.create({spec})"), Mode::Apply))
}

fn refused(engine: &mut Engine, folder: &Path, spec: &str, said: &str) {
    let before = tree(folder);
    let text = error(go(engine, &format!("return kelvin.lib.create({spec})"), Mode::Apply));
    assert!(text.contains(said), "{text}");
    assert_eq!(tree(folder), before, "a refused call changes nothing");
}

const OBD_PACKAGE: &str = "{type: 'connector', rows: 1, columns: 5, pitch: 2.54, body: [12.7, 2.54], pad: [1.7, 1.7], drill: 1.0}";
const OBD_PINS: [&str; 5] = ["16:+12V", "6:CAN_H", "14:CAN_L", "4:GND1", "5:GND2"];

fn pins_of(rows: &[&str]) -> String {
    let each: Vec<String> = rows.iter().map(|row| row.split_once(':').unwrap()).map(|(number, name)| format!("{{number: {number}, name: '{name}', type: 'passive'}}")).collect();
    format!("[{}]", each.join(", "))
}

fn pad_numbers(folder: &Path, name: &str) -> Vec<String> {
    let mut pads = parse_footprint(&read(folder, &format!("libs/Local.pretty/{name}.kicad_mod"))).unwrap().pads;
    pads.sort_by_key(|pad| (pad.pos.x, pad.pos.y));
    pads.into_iter().map(|pad| pad.number).collect()
}

#[test]
fn issue_41_pins_numbered_other_than_1_to_n_number_the_pads_of_a_package_in_the_order_listed() {
    let (mut engine, folder) = project("named-package-numbers");
    let part = |name: &str, rows: &[&str]| format!("library: 'Local', name: '{name}', reference: 'J', package: {OBD_PACKAGE}, pins: {}", pins_of(rows));
    create(&mut engine, &format!("{{register: true, {}}}", part("OBD", &OBD_PINS)));
    assert_eq!(pad_numbers(&folder, "OBD"), ["16", "6", "14", "4", "5"]);

    create(&mut engine, &format!("{{register: true, {}}}", part("Perm", &["3:C", "1:A", "2:B"]).replace("columns: 5", "columns: 3")));
    assert_eq!(pad_numbers(&folder, "Perm"), ["1", "2", "3"], "numbers 1 to N keep their pads");

    let four = part("Four", &OBD_PINS[..4]);
    refused(&mut engine, &folder, &format!("{{register: true, {four}}}"), "give pads");

    let script = format!(
        "const made = kelvin.lib.create({{{}}}); return {{made, pads: [...kelvin.find({{kind: 'pad', document: 'Local:OBD2'}})].sort((a, b) => a.x - b.x || a.y - b.y).map((pad) => pad.number)}}",
        part("OBD2", &OBD_PINS)
    );
    let both = value(go(&mut engine, &script, Mode::Apply));
    assert_eq!(both["pads"], serde_json::json!(["16", "6", "14", "4", "5"]), "{both}");
    let text = error(go(&mut engine, &format!("return kelvin.lib.create({{{four}}})"), Mode::Apply));
    assert!(text.contains("give pads"), "{text}");
}

#[test]
fn manual_pads_in_a_named_library_write_the_pair_and_register_the_library_in_one_call() {
    let (mut engine, folder) = project("named-manual");
    let made = create(&mut engine, HEADER);
    assert_eq!(made["symbol_id"], "Local:Hdr");
    assert_eq!(made["footprint_id"], "Local:Hdr");
    assert_eq!(made["library_created"], true);
    assert_eq!(made["symbol_file"], "libs/Local.kicad_sym");
    assert_eq!(made["footprint_folder"], "libs/Local.pretty");
    let footprint = parse_footprint(&read(&folder, "libs/Local.pretty/Hdr.kicad_mod")).unwrap();
    let pad = footprint.pads.iter().find(|pad| pad.number == "2").expect("pad 2 is drawn");
    assert_eq!((pad.pos.x, pad.pos.y), (2_540_000, 0));
    let symbols = read(&folder, "libs/Local.kicad_sym");
    assert!(symbols.contains("(symbol \"Hdr\"") && symbols.contains("Local:Hdr"), "{symbols}");
    for (table, uri) in [("sym-lib-table", "${KIPRJMOD}/libs/Local.kicad_sym"), ("fp-lib-table", "${KIPRJMOD}/libs/Local.pretty")] {
        let text = read(&folder, table);
        assert_eq!(text.matches("(name \"Local\")").count(), 1, "{text}");
        assert!(text.contains(uri), "{text}");
    }
    assert!(!folder.join("libs/kelvin-parts.kicad_sym").exists());
}

#[test]
fn a_second_part_joins_the_library_and_leaves_the_first_part_and_both_tables_as_they_were() {
    let (mut engine, folder) = project("named-second");
    create(&mut engine, HEADER);
    let first = read(&folder, "libs/Local.pretty/Hdr.kicad_mod");
    let tables = [read(&folder, "sym-lib-table"), read(&folder, "fp-lib-table")];
    let second = create(&mut engine, &HEADER.replace("name: 'Hdr'", "name: 'Hdr2'"));
    assert_eq!(second["library_created"], false);
    assert_eq!(read(&folder, "libs/Local.pretty/Hdr.kicad_mod"), first);
    assert_eq!([read(&folder, "sym-lib-table"), read(&folder, "fp-lib-table")], tables);
    let symbols = read(&folder, "libs/Local.kicad_sym");
    assert!(symbols.contains("(symbol \"Hdr\"") && symbols.contains("(symbol \"Hdr2\""), "{symbols}");
}

#[test]
fn a_registered_library_row_of_another_name_and_its_text_survive_the_registration() {
    let (mut engine, folder) = project("named-other-rows");
    let other = "(sym_lib_table\n  (version 7)\n  (lib (name \"Other\")(type \"KiCad\")(uri \"${KIPRJMOD}/other.kicad_sym\")(options \"\")(descr \"mine\"))\n)\n";
    std::fs::write(folder.join("sym-lib-table"), other).unwrap();
    create(&mut engine, HEADER);
    let text = read(&folder, "sym-lib-table");
    assert!(text.contains("(name \"Other\")") && text.contains("other.kicad_sym") && text.contains("(descr \"mine\")"), "{text}");
    assert_eq!(text.matches("(name \"Local\")").count(), 1, "{text}");
}

#[test]
fn a_name_that_exists_is_never_replaced_and_nothing_changes() {
    let (mut engine, folder) = project("named-conflicts");
    create(&mut engine, HEADER);
    refused(&mut engine, &folder, HEADER, "already exists");
    refused(&mut engine, &folder, &HEADER.replace("name: 'Hdr'", "name: 'Other', footprint_name: 'Hdr'"), "Local:Hdr already exists");
    refused(&mut engine, &folder, &HEADER.replace("name: 'Hdr'", "name: 'hdr', footprint_name: 'Fresh'"), "already exists");
    refused(&mut engine, &folder, &HEADER.replace("name: 'Hdr'", "name: 'Other', footprint_name: 'HDR'"), "already exists");
}

#[test]
fn a_preview_plans_the_part_and_writes_nothing_then_the_same_call_writes() {
    let (mut engine, folder) = project("named-preview");
    let before = tree(&folder);
    let planned = value(go(&mut engine, &format!("return kelvin.lib.create({HEADER})"), Mode::Preview));
    assert_eq!(planned["symbol_id"], "Local:Hdr");
    assert_eq!(planned["written"], serde_json::json!([]));
    assert_eq!(tree(&folder), before);
    let made = create(&mut engine, HEADER);
    assert_eq!(made["symbol_id"], planned["symbol_id"]);
    assert!(folder.join("libs/Local.kicad_sym").is_file());
}

#[test]
fn files_the_project_did_not_register_are_not_adopted_and_an_empty_leftover_folder_is_reused() {
    let (mut engine, folder) = project("named-stray");
    std::fs::create_dir_all(folder.join("libs")).unwrap();
    std::fs::write(folder.join("libs/Local.kicad_sym"), "not mine").unwrap();
    refused(&mut engine, &folder, HEADER, "does not adopt");
    assert_eq!(read(&folder, "libs/Local.kicad_sym"), "not mine");
    std::fs::remove_file(folder.join("libs/Local.kicad_sym")).unwrap();
    std::fs::create_dir_all(folder.join("libs/Local.pretty")).unwrap();
    create(&mut engine, HEADER);
    assert!(folder.join("libs/Local.pretty/Hdr.kicad_mod").is_file());
    std::fs::create_dir_all(folder.join("libs/Stray.pretty")).unwrap();
    std::fs::write(folder.join("libs/Stray.pretty/Old.kicad_mod"), "old").unwrap();
    refused(&mut engine, &folder, &HEADER.replace("'Local'", "'Stray'"), "does not adopt");
}

#[test]
fn a_nickname_that_a_table_points_elsewhere_or_registers_in_one_table_only_is_refused() {
    let (mut engine, folder) = project("named-elsewhere");
    let row = |uri: &str| format!("(lib (name \"Local\")(type \"KiCad\")(uri \"{uri}\")(options \"\")(descr \"\"))");
    std::fs::write(folder.join("fp-lib-table"), format!("(fp_lib_table\n  (version 7)\n  {}\n)\n", row("${KIPRJMOD}/other.pretty"))).unwrap();
    refused(&mut engine, &folder, HEADER, "already names the library Local");
    std::fs::write(folder.join("fp-lib-table"), format!("(fp_lib_table\n  (version 7)\n  {}\n)\n", row("${KIPRJMOD}/libs/Local.pretty"))).unwrap();
    refused(&mut engine, &folder, HEADER, "registers the library Local and sym-lib-table does not");
    std::fs::remove_file(folder.join("fp-lib-table")).unwrap();
    std::fs::write(folder.join("sym-lib-table"), format!("(sym_lib_table\n  (version 7)\n  {}\n)\n", row("${KIPRJMOD}/libs/Local.kicad_sym").replace("\"KiCad\"", "\"Legacy\""))).unwrap();
    refused(&mut engine, &folder, HEADER, "already names the library Local");
    std::fs::write(folder.join("sym-lib-table"), format!("(sym_lib_table\n  (version 7)\n  {}\n)\n", row("${KIPRJMOD}/libs/Local.kicad_sym").replace("(descr", "(disabled)(descr"))).unwrap();
    refused(&mut engine, &folder, HEADER, "already names the library Local");
}

#[test]
fn a_name_that_leaves_the_libs_folder_is_refused_by_the_engine_even_when_the_script_layer_lets_it_through() {
    let (mut engine, folder) = project("named-escape");
    let pads = "pads: [{number: 1, at_mm: [0, 0], size_mm: [1, 1]}], pins: [{number: 1, name: 'A', type: 'passive'}]";
    for (field, said) in [("library: '../escape'", "must be 1 to 64 letters"), ("library: 'a/b'", "must be 1 to 64 letters"), ("library: 'Local', footprint_name: '../x'", "footprint name"), ("library: 'Local', footprint_name: 'CON'", "footprint name"), ("library: 'kelvin-parts'", "belongs to register:true without library")] {
        let before = tree(&folder);
        let source = format!("return kelvin.parts.create({{spec: {{{field}, name: 'X', {pads}}}}})");
        let text = error(go(&mut engine, &source, Mode::Apply));
        assert!(text.contains(said), "{field}: {text}");
        assert_eq!(tree(&folder), before, "{field}");
    }
    assert!(!folder.parent().unwrap().join("escape.kicad_sym").exists());
}

#[test]
fn a_package_in_a_named_library_writes_that_library_and_not_kelvin_parts() {
    let (mut engine, folder) = project("named-package");
    let made = create(&mut engine, &format!("{{library: 'Local', register: true, name: 'P', footprint_name: 'P_2x1', package: {CONNECTOR}, pin_type: 'passive', pins: ['A', 'B']}}"));
    assert_eq!(made["footprint_id"], "Local:P_2x1");
    let footprint = parse_footprint(&read(&folder, "libs/Local.pretty/P_2x1.kicad_mod")).unwrap();
    assert_eq!(footprint.pads.len(), 2);
    assert!(read(&folder, "libs/Local.kicad_sym").contains("Local:P_2x1"));
    assert!(!folder.join("libs/kelvin-parts.kicad_sym").exists() && !folder.join("libs/kelvin-parts.pretty").exists());
}

#[test]
fn register_without_library_still_writes_kelvin_parts_and_no_other_library() {
    let (mut engine, folder) = project("named-unchanged");
    let made = create(&mut engine, &format!("{{register: true, name: 'K', package: {CONNECTOR}, pin_type: 'passive', pins: ['A', 'B']}}"));
    assert_eq!(made["symbol_id"], "kelvin-parts:K");
    assert!(folder.join("libs/kelvin-parts.kicad_sym").is_file());
    for entry in std::fs::read_dir(folder.join("libs")).unwrap().flatten() {
        assert!(entry.file_name().to_string_lossy().starts_with("kelvin-parts."), "{:?}", entry.file_name());
    }
}

#[test]
fn a_pin_without_a_pad_is_refused_before_anything_is_written() {
    let (mut engine, folder) = project("named-mismatch");
    refused(
        &mut engine,
        &folder,
        "{library: 'Local', register: true, name: 'M', pad: {size_mm: [1, 1]}, pads: [{number: 1, at_mm: [0, 0]}], pins: [{number: 1, name: 'A', type: 'passive'}, {number: 2, name: 'B', type: 'passive'}]}",
        "have no pad",
    );
    assert!(!folder.join("libs").exists() && !folder.join("sym-lib-table").exists() && !folder.join("fp-lib-table").exists());
}

#[test]
fn a_run_that_fails_after_the_call_takes_the_files_and_the_registration_back() {
    let (mut engine, folder) = project("named-withdrawn");
    let lookup = "return kelvin.lib.libraries('Local')";
    let libraries = value(go(&mut engine, lookup, Mode::Apply));
    let before = tree(&folder);
    let text = error(go(&mut engine, &format!("kelvin.lib.create({HEADER}); throw new Error('later step failed')"), Mode::Apply));
    assert!(text.contains("later step failed"), "{text}");
    for file in ["libs/Local.kicad_sym", "libs/Local.pretty/Hdr.kicad_mod", "sym-lib-table", "fp-lib-table"] {
        assert!(!folder.join(file).exists(), "{file} is taken back");
    }
    let left: Vec<PathBuf> = tree(&folder).into_keys().filter(|path| !before.contains_key(path)).collect();
    assert!(left.iter().all(|path| path.is_dir()), "{left:?}");
    assert_eq!(value(go(&mut engine, lookup, Mode::Apply)), libraries);
    create(&mut engine, HEADER);
    assert!(folder.join("libs/Local.pretty/Hdr.kicad_mod").is_file());
}

#[test]
fn a_returned_build_failure_withdraws_the_new_part_before_a_retry() {
    let (_, folder) = project("named-failed-build");
    std::fs::write(folder.join("t.kicad_sch"), r#"(kicad_sch (version 20260306) (generator "eeschema") (uuid "eeeeeeee-0000-4000-8000-0000000000ff") (paper "A4") (lib_symbols))"#).unwrap();
    let mut engine = Engine::open(&folder.join("t.kicad_pro")).unwrap();
    let bad = "kelvin.build({parts:[{ref:'U9',symbol:'Nope_Kelvin_Test:Nope'}],nets:{}})";
    let run = go(&mut engine, &format!("kelvin.lib.create({HEADER}); return {bad}"), Mode::Apply);
    let failure = run.outputs.build_failure.as_ref().unwrap_or_else(|| panic!("{:?}", run.result));
    assert!(failure.reason.contains("Nope_Kelvin_Test"), "{failure:?}");
    assert!(!folder.join("libs/Local.kicad_sym").exists());
    assert_eq!(create(&mut engine, HEADER)["symbol_id"], "Local:Hdr");
}

#[test]
fn without_the_files_write_permission_nothing_is_written() {
    let (mut engine, folder) = project("named-permission");
    let before = tree(&folder);
    let mut script = Script::agent(&format!("return kelvin.lib.create({HEADER})"), crate::Caller::User);
    script.permissions = Permissions::of(&[Permission::BoardRead, Permission::SchematicRead]);
    let text = error(run(&mut engine, script, Mode::Apply));
    assert!(text.contains("files.write"), "{text}");
    assert_eq!(tree(&folder), before);
}

#[test]
fn the_registered_library_takes_the_existing_edit_path_afterwards() {
    let (mut engine, _folder) = project("named-then-edit");
    create(&mut engine, HEADER);
    let made = value(go(&mut engine, "return kelvin.lib.create({library: 'Local', name: 'Second', reference: 'J', pad: {size_mm: [1.6, 1.6], drill_mm: 0.8}, pins: [{number: 1, type: 'passive', at_mm: [0, 0]}]}).symbol", Mode::Apply));
    assert_eq!(made, "Local:Second");
}

#[test]
fn brief_on_an_existing_part_library_leaves_the_pair_in_the_draft_until_save() {
    let (mut engine, folder) = project("existing-brief");
    create(&mut engine, HEADER);
    let before = tree(&folder);
    let made = create(&mut engine, "{library:'Local', name:'Edit', brief:true, pins:[{number:1,type:'input',side:'left',at_mm:[0,0],size_mm:[1,1]}]}");
    assert_eq!(made["symbol"], "Local:Edit");
    assert_eq!(made["footprint"], "Local:Edit");
    assert_eq!(made["pads"], 1);
    assert_eq!(tree(&folder), before);
    assert!(engine.library_has_unsaved_edits("Local"));
}

#[test]
fn conflicting_pin_and_pad_locations_are_explained_together_before_writing_a_library() {
    let (mut engine, folder) = project("pin-pad-mix");
    let before = tree(&folder);
    let failure = go(&mut engine, "return kelvin.lib.create({library:'Local', register:true, name:'Test', pins:[{number:1,type:'passive',at_mm:[0,0]},{number:2,typ:'passive'}],pads:[{number:1,at_mm:[1,2],size_mm:[1,1]},{number:2,at_mm:[3,4],size_mm:[1,1]}]})", Mode::Apply).result.expect_err("a pin location would be ignored");
    let detail = failure.detail.expect("all bad keys");
    let mut paths = detail.problems.iter().map(|problem| problem.path.as_str()).collect::<Vec<_>>();
    paths.sort();
    assert_eq!(paths, ["pins[0].at_mm", "pins[1].typ", "pins[1].type"]);
    assert_eq!(tree(&folder), before);
}

#[test]
fn a_library_file_that_kelvin_would_reformat_is_left_alone() {
    let (mut engine, folder) = project("named-reformat");
    create(&mut engine, HEADER);
    let file = folder.join("libs/Local.kicad_sym");
    let mut text = std::fs::read_to_string(&file).unwrap();
    text.push('\n');
    std::fs::write(&file, text).unwrap();
    refused(&mut engine, &folder, &HEADER.replace("name: 'Hdr'", "name: 'Hdr2'"), "is not in the layout that Kelvin writes");
}

#[test]
fn a_library_with_unsaved_edits_open_in_the_editor_is_not_written_under() {
    let (mut engine, folder) = project("named-unsaved");
    create(&mut engine, HEADER);
    value(go(&mut engine, "return kelvin.lib.create({library: 'Local', name: 'Second', reference: 'J', pad: {size_mm: [1.6, 1.6], drill_mm: 0.8}, pins: [{number: 1, type: 'passive', at_mm: [0, 0]}]}).symbol", Mode::Apply));
    refused(&mut engine, &folder, &HEADER.replace("name: 'Hdr'", "name: 'Third'"), "is open with changes");
}
