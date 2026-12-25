use std::fs;

use crate::sch::eeschema_helpers::load_schematic;
use crate::sch::screen::SchItem;

const ROOT: &str = "746f5742-ce3c-46e4-ab77-e2b0fd446c7e";
const EFFECTS: &str = "(effects (font (size 1.27 1.27)))";

fn schematic(subtype: &str) -> String {
    format!(
        "(kicad_sch (version 20260306) (generator \"eeschema\") (generator_version \"10.0\") (uuid \"{ROOT}\") (paper \"A4\") \
         (lib_symbols (symbol \"P\" (pin_names (offset 0) (hide yes)) (exclude_from_sim no) (in_bom yes) (on_board yes) \
         (property \"Reference\" \"R\" (at 0 0 0) {EFFECTS}) (property \"Value\" \"P\" (at 0 0 0) {EFFECTS}) \
         (symbol \"P_1_1\" (pin passive line (at 0 0 0) (length 0) (name \"P\" {EFFECTS}) (number \"1\" {EFFECTS}))))) \
         (symbol (lib_id \"P\") (at 100 100 0) (unit 1) (body_style 1) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no) \
         (uuid \"00000000-0000-4000-8000-000000000001\") \
         (property \"Reference\" \"R1\" (at 100 98 0) {EFFECTS}) (property \"Value\" \"P\" (at 100 102 0) {EFFECTS}) \
         (property \"Kind\" \"pot\" (at 100 104 0) {EFFECTS}) \
         (property \"Sim.Device\" \"R\" (at 100 106 0) {EFFECTS}) (property \"Sim.Type\" \"{subtype}\" (at 100 108 0) {EFFECTS}) \
         (property \"Sim.Pins\" \"1=+ 2=-\" (at 100 110 0) {EFFECTS}) \
         (pin \"1\" (uuid \"00000000-0000-4000-8000-000000000101\")) \
         (instances (project \"migration\" (path \"/{ROOT}\" (reference \"R1\") (unit 1))))) \
         (sheet_instances (path \"/\" (page \"1\"))) (embedded_fonts no))"
    )
}

fn pins_after_loading(name: &str, subtype: &str) -> String {
    let dir = crate::test_ref::scratch(&format!("sim-migration-{name}"));
    let path = dir.join("migration.kicad_sch");
    fs::write(&path, schematic(subtype)).expect("write the schematic");
    let loaded = load_schematic(&path).expect("the schematic loads");
    let _ = fs::remove_dir_all(&dir);
    loaded.schematic.screens[0]
        .screen
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => symbol.fields.iter().find(|field| field.display_name() == "Sim.Pins").map(|field| field.text.text.clone()),
            _ => None,
        })
        .expect("the symbol keeps its pin field")
}

#[test]
fn sim_model_migration_cases() {
    let cases: [(&str, fn()); 2] = [
        ("a_potentiometer_subtype_is_found_after_the_text_variable_is_resolved", || {
            assert_eq!(pins_after_loading("variable", "${KIND}"), "1=r1 2=r0");
        }),
        ("a_subtype_of_another_kind_leaves_the_pin_field_alone", || {
            assert_eq!(pins_after_loading("other", "-"), "1=+ 2=-");
        }),
    ];
    crate::test_ref::run_cases(&cases);
}

