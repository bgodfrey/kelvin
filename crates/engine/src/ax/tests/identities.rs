use serde_json::json;

use super::*;
use crate::library::LibraryManager;
use crate::project::env_vars::Environment;

const BOARD: &str = r#"(kicad_pcb (version 20241229) (generator "pcbnew") (generator_version "9.0")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (5 "F.SilkS" user "F.Silkscreen") (25 "Edge.Cuts" user) (35 "F.Fab" user))
  (net 0 "")
  (footprint "R" (layer "F.Cu") (uuid "aaaaaaaa-0000-4000-8000-000000000001") (at 110 100)
    (property "Reference" "R1" (at 0 -2 0) (layer "F.SilkS") (uuid "aaaaaaaa-0000-4000-8000-000000000011") (effects (font (size 1 1) (thickness 0.15))))
    (sheetname "/Power/")
  )
  (footprint "R" (layer "F.Cu") (uuid "bbbbbbbb-0000-4000-8000-000000000002") (at 120 100)
    (property "Reference" "R1" (at 0 -2 0) (layer "F.SilkS") (hide yes) (uuid "bbbbbbbb-0000-4000-8000-000000000012") (effects (font (size 1 1) (thickness 0.15))))
    (sheetname "/Logic/")
  )
  (footprint "C" (layer "F.Cu") (uuid "cccccccc-0000-4000-8000-000000000003") (at 130 100)
    (property "Reference" "C1" (at 0 -2 0) (layer "F.SilkS") (uuid "cccccccc-0000-4000-8000-000000000013") (effects (font (size 1 1) (thickness 0.15))))
    (fp_text user "PIN ONE" (at 0 3 0) (layer "F.SilkS") (uuid "cccccccc-0000-4000-8000-000000000023") (effects (font (size 1 1) (thickness 0.15))))
  )
  (gr_text "REV A" (at 105 106 0) (layer "F.SilkS") (uuid "dddddddd-0000-4000-8000-000000000004") (effects (font (size 1 1) (thickness 0.15))))
)
"#;

const SHEET: &str = r#"(kicad_sch (version 20250114) (generator "eeschema") (generator_version "9.0") (uuid "eeeeeeee-0000-4000-8000-0000000000ff") (paper "A4")
  (lib_symbols)
  (symbol (lib_id "Device:R") (at 50 50 0) (unit 1) (uuid "eeeeeeee-0000-4000-8000-000000000001") (property "Reference" "R1" (at 50 48 0)) (property "Value" "1k" (at 50 52 0)))
  (symbol (lib_id "Device:R") (at 70 50 0) (unit 1) (uuid "eeeeeeee-0000-4000-8000-000000000002") (property "Reference" "R1" (at 70 48 0)) (property "Value" "2k" (at 70 52 0)))
  (symbol (lib_id "Amp:Dual") (at 90 50 0) (unit 1) (uuid "eeeeeeee-0000-4000-8000-000000000003") (property "Reference" "U1" (at 90 48 0)) (property "Value" "Dual" (at 90 52 0)))
  (symbol (lib_id "Amp:Dual") (at 110 50 0) (unit 2) (uuid "eeeeeeee-0000-4000-8000-000000000004") (property "Reference" "U1" (at 110 48 0)) (property "Value" "Dual" (at 110 52 0)))
  (sheet_instances (path "/" (page "1")))
)
"#;

fn opened(name: &str, text: &str) -> Engine {
    let file = scratch("identities").join(name);
    std::fs::write(&file, text).unwrap();
    Engine::open(&file).unwrap()
}

#[test]
fn field_search_lists_board_labels_and_board_text_with_an_identity_for_each_duplicate() {
    let engine = opened("t.kicad_pcb", BOARD);
    let label = |sheet: &str, x: f64, shown: bool, id: &str| json!({ "x": x, "y": 98.0, "on": "board", "ref": "R1", "field": "Reference", "text": "R1", "sheet": sheet, "shown": shown, "selector": id });
    assert_eq!(
        rows(&engine, json!({ "kind": "field", "ref": "R1", "field": "Reference" })),
        json!([label("/Power/", 110.0, true, "id:aaaaaaaa-0000-4000-8000-000000000001"), label("/Logic/", 120.0, false, "id:bbbbbbbb-0000-4000-8000-000000000002")])
    );
    assert_eq!(
        rows(&engine, json!({ "kind": "field", "text": "REV A" })),
        json!([{ "on": "board", "ref": "", "field": "text", "text": "REV A", "x": 105.0, "y": 106.0, "sheet": "", "shown": true, "selector": "id:dddddddd-0000-4000-8000-000000000004" }])
    );
    assert_eq!(
        rows(&engine, json!({ "kind": "field", "text": "PIN ONE" })),
        json!([{ "on": "board", "ref": "C1", "field": "text", "text": "PIN ONE", "x": 130.0, "y": 103.0, "sheet": "", "shown": true }])
    );
}

#[test]
fn a_duplicate_board_reference_gives_selectors_that_resolve_to_one_part_each() {
    let engine = opened("t.kicad_pcb", BOARD);
    assert_eq!(
        rows(&engine, json!({ "kind": "part", "fields": ["ref"] })),
        json!([
            { "ref": "R1", "selector": "id:aaaaaaaa-0000-4000-8000-000000000001" },
            { "ref": "R1", "selector": "id:bbbbbbbb-0000-4000-8000-000000000002" },
            { "ref": "C1", "selector": null },
        ])
    );
    let ax = engine.ax();
    assert_eq!(ax.names().part("id:bbbbbbbb-0000-4000-8000-000000000002").unwrap(), 1);
    let refused = ax.names().part("R1").unwrap_err().cause;
    assert!(refused.contains("on sheet /Power/") && refused.contains("on sheet /Logic/"), "{refused}");
}

#[test]
fn the_units_of_one_symbol_are_not_a_duplicate_reference_and_two_like_units_are() {
    let engine = opened("t.kicad_sch", SHEET);
    let found = rows(&engine, json!({ "kind": "symbol", "fields": ["ref"] }));
    let mut found: Vec<(String, Option<String>)> = found.as_array().unwrap().iter().map(|row| (row["ref"].as_str().unwrap().to_owned(), row["selector"].as_str().map(str::to_owned))).collect();
    found.sort();
    let held = |reference: &str, selector: Option<&str>| (reference.to_owned(), selector.map(str::to_owned));
    assert_eq!(
        found,
        [
            held("R1", Some("id:eeeeeeee-0000-4000-8000-000000000001")),
            held("R1", Some("id:eeeeeeee-0000-4000-8000-000000000002")),
            held("U1", None),
            held("U1", None),
        ]
    );
}

fn footprint(name: &str, pads: usize) -> String {
    let pads: String = (1..=pads).map(|n| format!("  (pad \"{n}\" smd rect (at {n} 0) (size 0.5 0.5) (layers \"F.Cu\"))\n")).collect();
    format!("(footprint \"{name}\" (version 20241229) (generator \"pcbnew\") (layer \"F.Cu\")\n{pads})\n")
}

fn table(tag: &str, nickname: &str, path: &std::path::Path) -> String {
    let uri = path.display().to_string().replace('\\', "/");
    format!("({tag}\n  (version 7)\n  (lib (name \"{nickname}\") (type \"KiCad\") (uri \"{uri}\") (options \"\") (descr \"\"))\n)\n")
}

#[test]
fn library_search_reads_the_project_override_pages_without_loss_and_says_what_is_missing() {
    let root = scratch("libraries");
    let (settings, project, stock, local) = (root.join("settings"), root.join("project"), root.join("global.pretty"), root.join("local.pretty"));
    for dir in [&settings, &project, &stock, &local] {
        std::fs::create_dir_all(dir).unwrap();
    }
    std::fs::write(stock.join("SOT.kicad_mod"), footprint("SOT", 3)).unwrap();
    for (name, pads) in [("SOT", 5), ("SOT_b", 6), ("SOT_c", 3), ("SOT_d", 8)] {
        std::fs::write(local.join(format!("{name}.kicad_mod")), footprint(name, pads)).unwrap();
    }
    let symbols = root.join("local.kicad_sym");
    std::fs::write(&symbols, "(kicad_symbol_lib (version 20241209) (generator \"kicad_symbol_editor\")\n  (symbol \"Chip\" (property \"Reference\" \"U\" (at 0 0 0)) (property \"Value\" \"Chip\" (at 0 0 0)) (property \"Footprint\" \"Parts:Gone\" (at 0 0 0))\n    (symbol \"Chip_1_1\" (pin passive line (at 0 0 0) (length 2.54) (name \"A\") (number \"1\"))))\n)\n").unwrap();
    std::fs::write(settings.join("fp-lib-table"), table("fp_lib_table", "Parts", &stock)).unwrap();
    std::fs::write(project.join("fp-lib-table"), table("fp_lib_table", "Parts", &local)).unwrap();
    std::fs::write(project.join("sym-lib-table"), table("sym_lib_table", "Local", &symbols)).unwrap();
    let manager = LibraryManager::new(Environment::default(), Some(&project), Some(&settings), None);

    let card = footprint_card(&manager, "Parts:SOT").unwrap();
    assert!(card.project);
    assert_eq!(card.pads.iter().map(|pad| pad.count).sum::<usize>(), 5);

    let first = find_cards(&manager, "footprint", "SOT", 0, 3, None).unwrap();
    let second = find_cards(&manager, "footprint", "SOT", first.next_from.expect("a second page"), 3, None).unwrap();
    assert_eq!((first.total, first.next_from, second.next_from), (4, Some(3), None));
    let mut ids: Vec<&str> = first.hits.iter().chain(&second.hits).map(|hit| hit.id.as_str()).collect();
    ids.sort_unstable();
    assert_eq!(ids, ["Parts:SOT", "Parts:SOT_b", "Parts:SOT_c", "Parts:SOT_d"]);

    assert_eq!(footprint_card(&manager, "Nope:SOT_b").unwrap_err().choices, ["Parts:SOT_b"]);
    assert!(symbol_card(&manager, "Local:Chip", None).unwrap().footprint_missing);
    assert!(find_cards(&manager, "symbol", "Chip", 0, 5, None).unwrap().hits[0].footprint_missing);

    let none = LibraryManager::new(Environment::default(), None, None, None);
    let found = find_cards(&none, "footprint", "SOT", 0, 5, None).unwrap();
    assert_eq!(found.total, 0);
    for note in [found.note, libraries_list(&none, Some("footprint"), None).unwrap().note] {
        assert!(note.contains("KICAD_STOCK_DATA_HOME") && note.contains("fp-lib-table"), "{note}");
    }
    assert_eq!(libraries_list(&manager, Some("footprint"), None).unwrap().note, "");
}
