use std::path::Path;

use crate::sch::screen::SchItem;
use crate::sch::symbol::Symbol;

use super::Engine;

pub(super) const FONT: &str = "(effects (font (size 1.27 1.27)))";

pub(super) fn write_sheet(path: &Path, uuid: &str, lib_symbols: &str, items: &str) {
    let text = format!(
        "(kicad_sch (version 20260306) (generator \"eeschema\") (generator_version \"10.0\") (uuid \"{uuid}\") \
         (paper \"A4\") (lib_symbols {lib_symbols}) {items} (embedded_fonts no))\n"
    );
    std::fs::write(path, text).unwrap();
}

pub(super) fn open_sheet(path: &Path, uuid: &str, lib_symbols: &str, items: &str) -> Engine {
    write_sheet(path, uuid, lib_symbols, items);
    Engine::open(path).unwrap()
}

pub(super) fn passive_pin(number: &str, y: f64, angle: i32) -> String {
    format!("(pin passive line (at 0 {y} {angle}) (length 1.27) (name \"~\" {FONT}) (number \"{number}\" {FONT}))")
}

pub(super) fn root_items(engine: &Engine) -> Vec<SchItem> {
    let design = engine.design();
    design.screen(design.documents()[0]).items.clone()
}

pub(super) fn symbols(engine: &Engine) -> Vec<Symbol> {
    root_items(engine).into_iter().filter_map(|item| if let SchItem::Symbol(symbol) = item { Some(symbol) } else { None }).collect()
}

pub(super) const R1: &str = "eeeeeeee-0000-4000-8000-000000000001";
const R2: &str = "eeeeeeee-0000-4000-8000-000000000002";

fn placed_resistor(id: &str, reference: &str, y: f64) -> String {
    format!(
        "(symbol (lib_id \"Lib:R\") (at 50.8 {y} 0) (unit 1) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no) \
         (uuid \"{id}\") (property \"Reference\" \"{reference}\" (at 53.34 {y} 90) {FONT}) \
         (property \"Value\" \"10k\" (at 50.8 {y} 90) {FONT}) (property \"Footprint\" \"\" (at 50.8 {y} 0) {FONT}) \
         (pin \"1\" (uuid \"{}\")) \
         (instances (project \"t\" (path \"/eeeeeeee-0000-4000-8000-0000000000ff\" (reference \"{reference}\") (unit 1)))))",
        id.replace("-00000000000", "-00000000001")
    )
}

pub(super) fn open_two_resistors(dir: &Path) -> Engine {
    open_sheet(
        &dir.join("t.kicad_sch"),
        "eeeeeeee-0000-4000-8000-0000000000ff",
        &format!("(symbol \"Lib:R\" (exclude_from_sim no) (in_bom yes) (on_board yes) (property \"Reference\" \"R\" (at 2.032 0 90) {FONT}) \
                  (property \"Value\" \"R\" (at 0 0 90) {FONT}) (symbol \"R_1_1\" {}))", passive_pin("1", 3.81, 270)),
        &format!("{} {}", placed_resistor(R1, "R1", 50.8), placed_resistor(R2, "R2", 63.5)),
    )
}
