use std::fs;
use std::path::{Path, PathBuf};

use crate::sch::field::FieldId;
use crate::sch::screen::{SchItem, Screen};
use crate::sch::symbol::Symbol;

use super::{find_data_dir_in, load_with_data_dir, LoadedLtspice};

const RES_ASY: &str = "Version 4\nSymbolType CELL\nLINE Normal 16 16 16 40\nLINE Normal 16 72 16 96\nRECTANGLE Normal 32 72 0 40\nWINDOW 0 36 40 Left 2\nWINDOW 3 36 76 Left 2\nSYMATTR Prefix R\nSYMATTR Description Resistor\nPIN 16 16 NONE 0\nPINATTR PinName A\nPINATTR SpiceOrder 1\nPIN 16 96 NONE 0\nPINATTR PinName B\nPINATTR SpiceOrder 2\n";
const VOLTAGE_ASY: &str = "Version 4\nSymbolType CELL\nCIRCLE Normal -32 32 32 96\nWINDOW 0 24 16 Left 2\nWINDOW 3 24 96 Left 2\nSYMATTR Prefix V\nPIN 0 16 NONE 0\nPINATTR PinName +\nPINATTR SpiceOrder 1\nPIN 0 96 NONE 0\nPINATTR PinName -\nPINATTR SpiceOrder 2\n";
const BLK_ASY: &str = "Version 4\nSymbolType BLOCK\nRECTANGLE Normal 32 32 -32 -32\nPIN -32 0 LEFT 8\nPINATTR PinName in\nPIN 32 0 RIGHT 8\nPINATTR PinName out\nSYMATTR Prefix X\n";
const BLK_ASC: &str = "Version 4\nSHEET 1 880 680\nSYMBOL res 0 0 R0\nSYMATTR InstName R2\nSYMATTR Value 1k\nWIRE 0 16 16 16\nIOPIN 0 16 In\nIOPIN 16 96 Out\nFLAG 0 16 in\nFLAG 16 96 out\n";
const AMP_ASC: &str = "Version 4\nSHEET 1 880 680\nSYMBOL voltage 96 96 R0\nSYMATTR InstName V1\nSYMATTR Value 5\nSYMBOL res 192 80 R90\nSYMATTR InstName R1\nSYMATTR Value 10k\nSYMBOL blk 400 100 R0\nSYMATTR InstName X1\nWIRE 96 80 176 80\nFLAG 96 112 0\nFLAG 288 80 Out\nTEXT 16 200 Left 2 !.tran 1m\n";

fn scratch(name: &str) -> PathBuf {
    let dir = crate::test_ref::scratch(&format!("ltspice-{name}"));
    fs::create_dir_all(dir.join("lib").join("sym")).expect("create the scratch folder");
    dir
}

fn write(path: &Path, text: &str) {
    fs::write(path, text).expect("write a fixture file");
}

fn fixture(name: &str, asc: &str) -> (PathBuf, LoadedLtspice) {
    let dir = scratch(name);
    let sym = dir.join("lib").join("sym");
    write(&sym.join("res.asy"), RES_ASY);
    write(&sym.join("voltage.asy"), VOLTAGE_ASY);
    write(&dir.join("blk.asy"), BLK_ASY);
    write(&dir.join("blk.asc"), BLK_ASC);
    write(&dir.join("amp.asc"), asc);
    let project = dir.join("out");
    fs::create_dir_all(&project).expect("create the project folder");
    let loaded = load_with_data_dir(&dir.join("amp.asc"), &project, "amp", dir.join("lib"));
    (dir, loaded)
}

fn symbols(screen: &Screen) -> Vec<&Symbol> {
    screen.items.iter().filter_map(|item| if let SchItem::Symbol(symbol) = item { Some(symbol) } else { None }).collect()
}

fn field_text(symbol: &Symbol, name: &str) -> Option<String> {
    symbol.fields.iter().find(|field| field.display_name() == name).map(|field| field.text.text.clone())
}

fn id_text(symbol: &Symbol, id: FieldId) -> Option<String> {
    symbol.fields.iter().find(|field| field.id == id).map(|field| field.text.text.clone())
}

const CAP_ASY: &str = "Version 4
SymbolType CELL
ARC Normal 0 0 32 32 32 16 16 32
TEXT 8 8 Left 2 cap
LINE Normal 0 0 8 8
WINDOW 0 0 0 Left 2
SYMATTR Prefix C
PIN 0 0 NONE 0
PINATTR PinName A
PINATTR SpiceOrder 1
";

fn one_pin_asy(prefix: &str) -> String {
    format!("Version 4
SymbolType CELL
RECTANGLE Normal 0 0 16 16
WINDOW 0 0 0 Left 2
SYMATTR Prefix {prefix}
PIN 0 0 NONE 0
PINATTR PinName A
PINATTR SpiceOrder 1
")
}

#[test]
fn every_element_kind_that_the_kicad_importer_reads_is_read() {
    let asc = "Version 4
SHEET 1 880 680
SYMBOL cap 0 0 R0
WINDOW 0 12 12 Right 3
SYMATTR InstName C1
SYMATTR Value 1u
SYMBOL ind 100 0 R0
SYMATTR InstName L1
SYMATTR Value 1m
SYMBOL tline 200 0 R0
SYMATTR InstName T1
SYMBOL bv 300 0 R0
SYMATTR InstName B1
SYMATTR Value V=1
SYMBOL gain 400 0 R0
SYMATTR InstName E1
SYMBOL current 500 0 R0
SYMATTR InstName I1
WIRE 0 100 64 100
BUSTAP 64 100 80 116
DATAFLAG 600 0 \"$$V(out)\"
LINE Normal 0 200 64 200 2
LINE Normal 0 216 64 216
RECTANGLE Normal 0 240 64 300
CIRCLE Normal 0 320 64 380
ARC Normal 0 400 64 460 32 400 0 430
TEXT 16 500 Left 2 ;a comment
TEXT 16 520 Left 2 !.param x=1
";
    let dir = scratch("kinds");
    let sym = dir.join("lib").join("sym");
    write(&sym.join("cap.asy"), CAP_ASY);
    for (name, prefix) in [("ind", "L"), ("tline", "T"), ("bv", "B"), ("gain", "E"), ("current", "I")] {
        write(&sym.join(format!("{name}.asy")), &one_pin_asy(prefix));
    }
    write(&dir.join("kinds.asc"), asc);
    let project = dir.join("out");
    fs::create_dir_all(&project).expect("create the project folder");
    let loaded = load_with_data_dir(&dir.join("kinds.asc"), &project, "kinds", dir.join("lib"));
    assert!(loaded.reports.is_empty(), "{:?}", loaded.reports);
    let root = &loaded.schematic.screens[0].screen;
    let count = |keep: fn(&SchItem) -> bool| root.items.iter().filter(|item| keep(item)).count();
    assert_eq!(count(|item| matches!(item, SchItem::BusEntry(_))), 1);
    let (shapes, lines) = (count(|item| matches!(item, SchItem::Shape(_))), count(|item| matches!(item, SchItem::Line(_))));
    assert_eq!((shapes, lines), (3, 3), "shapes and lines");
    let texts: Vec<String> = root.items.iter().filter_map(|item| if let SchItem::Text(text) = item { Some(text.text.text.clone()) } else { None }).collect();
    assert!(texts.iter().any(|text| text.contains("a comment")), "{texts:?}");
    assert!(texts.iter().any(|text| text.contains(".param x=1")), "{texts:?}");
    let device = |reference: &str| {
        symbols(root).into_iter().find(|symbol| id_text(symbol, FieldId::Reference).as_deref() == Some(reference)).and_then(|symbol| field_text(symbol, "Sim.Device"))
    };
    assert_eq!(device("C1").as_deref(), Some("C"));
    assert_eq!(device("L1").as_deref(), Some("L"));
    assert_eq!(device("T1").as_deref(), Some("TLINE"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn ltspice_amp_fixture() {
    let cases: &[(&str, fn())] = &[
        ("a_schematic_with_a_block_symbol_loads_as_two_pages", || {
    let (_dir, loaded) = fixture("two-pages", AMP_ASC);
    assert!(loaded.reports.is_empty(), "{:?}", loaded.reports);
    let schematic = &loaded.schematic;
    assert_eq!(schematic.screens.len(), 2);
    assert_eq!(schematic.screens[0].screen.root_page.as_deref(), Some("1"));
    assert_eq!(schematic.screens[1].file.file_name().and_then(|n| n.to_str()), Some("blk.kicad_sch"));
    let root = &schematic.screens[0].screen;
    assert_eq!(root.sheets().count(), 1);
    let sheet = root.sheets().next().expect("a sheet");
    assert_eq!(sheet.name(), "blk:X1");
    assert_eq!(sheet.file_name(), "blk.kicad_sch");
    assert_eq!(sheet.pins.len(), 2);
    assert_eq!(sheet.instances.len(), 1);
    assert_eq!(sheet.instances[0].page_number, "2");
}),
        ("symbols_get_their_references_values_and_simulation_fields", || {
    let (_dir, loaded) = fixture("fields", AMP_ASC);
    let root = &loaded.schematic.screens[0].screen;
    let all = symbols(root);
    let resistor = all.iter().find(|symbol| id_text(symbol, FieldId::Reference).as_deref() == Some("R1")).expect("R1");
    assert_eq!(id_text(resistor, FieldId::Value).as_deref(), Some("10k"));
    assert_eq!(field_text(resistor, "Sim.Device").as_deref(), Some("R"));
    assert_eq!(field_text(resistor, "Sim.Params").as_deref(), Some("R=${VALUE}"));
    let source = all.iter().find(|symbol| id_text(symbol, FieldId::Reference).as_deref() == Some("V1")).expect("V1");
    assert_eq!(field_text(source, "Sim.Device").as_deref(), Some("SPICE"));
    assert_eq!(field_text(source, "Sim.Params").as_deref(), Some("type=\"V\" model=\"${VALUE}\" "));
}),
        ("a_zero_flag_is_a_ground_symbol_and_another_flag_is_a_global_label", || {
    let (_dir, loaded) = fixture("flags", AMP_ASC);
    let root = &loaded.schematic.screens[0].screen;
    let ground: Vec<&Symbol> = symbols(root).into_iter().filter(|symbol| symbol.lib_id.item_name == "GND").collect();
    assert_eq!(ground.len(), 1);
    assert_eq!(id_text(ground[0], FieldId::Reference).as_deref(), Some("#GND000"));
    let labels: Vec<_> = root.items.iter().filter_map(|item| if let SchItem::Label(label) = item { Some(label) } else { None }).collect();
    assert_eq!(labels.len(), 1);
    assert_eq!(labels[0].kind, crate::sch::label::LabelKind::Global);
}),
        ("the_tran_directive_gets_a_time_step", || {
    let (_dir, loaded) = fixture("tran", AMP_ASC);
    let root = &loaded.schematic.screens[0].screen;
    let texts: Vec<String> = root.items.iter().filter_map(|item| if let SchItem::Text(text) = item { Some(text.text.text.clone()) } else { None }).collect();
    assert!(texts.iter().any(|text| text == ".tran 100n 1m"), "{texts:?}");
    assert!(texts.iter().any(|text| text.contains(".subckt pwl_file")));
}),
        ("a_symbol_in_a_sub_sheet_has_the_instance_path_suffix_in_its_reference", || {
    let (_dir, loaded) = fixture("suffix", AMP_ASC);
    let schematic = &loaded.schematic;
    let child = &schematic.screens[1].screen;
    let resistor = symbols(child).into_iter().next().expect("the resistor of the sub-sheet");
    assert_eq!(id_text(resistor, FieldId::Reference).as_deref(), Some("R2_X1"));
    assert_eq!(resistor.instances.len(), 1);
    assert_eq!(resistor.instances[0].reference, "R2_X1");
    assert_eq!(schematic.hierarchy.len(), 2);
}),
        ("the_sub_sheet_has_hierarchical_labels_with_the_names_of_its_flags", || {
    let (_dir, loaded) = fixture("iopins", AMP_ASC);
    let child = &loaded.schematic.screens[1].screen;
    let names: Vec<String> = child
        .items
        .iter()
        .filter_map(|item| if let SchItem::Label(label) = item { Some(label.text.text.clone()) } else { None })
        .collect();
    assert_eq!(names.len(), 2, "{names:?}");
    assert!(names.contains(&"in".to_string()) && names.contains(&"out".to_string()));
}),
    ];
    crate::test_ref::run_cases(cases);
}

#[test]
fn a_missing_symbol_file_is_reported_and_drawn_as_a_dummy_box() {
    let asc = "Version 4\nSHEET 1 880 680\nSYMBOL nothere 96 96 R0\nSYMATTR InstName U1\n";
    let (_dir, loaded) = fixture("missing", asc);
    assert_eq!(loaded.reports.len(), 1, "{:?}", loaded.reports);
    assert!(loaded.reports[0].starts_with("Missing symbol file 'nothere.asy', referenced from 'amp.asc' at line 3"), "{}", loaded.reports[0]);
    let root = &loaded.schematic.screens[0].screen;
    assert_eq!(symbols(root).len(), 1);
}

#[test]
fn a_line_with_a_bad_number_stops_the_import_and_is_reported() {
    let asc = "Version 4\nSHEET 1 880 abc\n";
    let (_dir, loaded) = fixture("bad-number", asc);
    assert_eq!(loaded.reports.len(), 1);
    assert!(loaded.reports[0].contains("Expecting integer at line 2"), "{}", loaded.reports[0]);
    assert_eq!(loaded.schematic.screens.len(), 1);
}

#[test]
fn the_library_folder_is_found_in_the_order_of_kicad() {
    let root = crate::test_ref::scratch("ltspice-order");
    let (local, roaming, documents) = (root.join("local"), root.join("roaming"), root.join("documents"));
    let schematic = root.join("project").join("a.asc");
    for folder in [&local, &roaming, &documents, &schematic.parent().expect("a folder").to_path_buf()] {
        fs::create_dir_all(folder).expect("create a folder");
    }
    let lookup = || find_data_dir_in(&schematic, Some(local.clone()), Some(roaming.clone()), None, Some(documents.clone()));

    let (missing, warning) = lookup();
    assert_eq!(missing, roaming.join("LTspice").join("lib"));
    assert!(warning.expect("a warning").starts_with("Unable to find LTspice symbols.
Install LTspice or put its library files into "));

    fs::create_dir_all(documents.join("LTspiceXVII").join("lib")).expect("create the old library");
    assert_eq!(lookup(), (documents.join("LTspiceXVII").join("lib"), None));

    fs::create_dir_all(roaming.join("LTspice").join("lib")).expect("create the roaming library");
    assert_eq!(lookup(), (roaming.join("LTspice").join("lib"), None));

    fs::create_dir_all(local.join("LTspice").join("lib")).expect("create the local library");
    assert_eq!(lookup(), (local.join("LTspice").join("lib"), None));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_device_library_that_cannot_be_copied_into_the_project_is_named() {
    let dir = scratch("cmp");
    fs::create_dir_all(dir.join("lib").join("cmp")).unwrap();
    write(&dir.join("lib").join("cmp").join("standard.dio"), ".model D D\n");
    write(&dir.join("a.asc"), "Version 4\nSHEET 1 880 680\nWIRE 0 16 16 16\n");
    let project = dir.join("out");
    fs::create_dir_all(&project).unwrap();
    write(&project.join("ltspice_cmp"), "a file where the folder belongs");
    let loaded = load_with_data_dir(&dir.join("a.asc"), &project, "a", dir.join("lib"));
    let lost = format!("Error: can't open file '{}' (error ", project.join("ltspice_cmp").join("standard.dio").display());
    assert!(loaded.reports.iter().any(|report| report.starts_with(&lost)), "{:?}", loaded.reports);
    let _ = fs::remove_dir_all(&dir);
}
