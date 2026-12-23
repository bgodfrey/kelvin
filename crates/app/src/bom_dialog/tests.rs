use std::path::PathBuf;

use crate::shell::{State, View};

const FONT: &str = "(effects (font (size 1.27 1.27)))";

fn project(name: &str, second: &str, duplicate_sheets: bool) -> (PathBuf, State) {
    let dir = crate::test_ref::scratch(&format!("bom-dialog-{name}"));
    std::fs::write(
        dir.join("s.kicad_sch"),
        "(kicad_sch (version 20260306) (generator \"eeschema\") (generator_version \"10.0\") (uuid \"cccccccc-0000-4000-8000-0000000000ff\") (paper \"A4\") (lib_symbols) (embedded_fonts no))\n",
    )
    .unwrap();
    let symbol = |reference: &str, y: u32, uuid: u32| {
        format!(
            "(symbol (lib_id \"Device:R\") (at 50.8 {y} 0) (unit 1) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no) \
             (uuid \"aaaaaaaa-0000-4000-8000-0000000000{uuid:02}\") (property \"Reference\" \"{reference}\" (at 53.34 {y} 90) {FONT}) \
             (property \"Value\" \"10k\" (at 50.8 {y} 90) {FONT}) \
             (instances (project \"t\" (path \"/aaaaaaaa-0000-4000-8000-0000000000ff\" (reference \"{reference}\") (unit 1)))))"
        )
    };
    let sheet = |name: &str, uuid: u32, y: u32, page: u32| {
        format!(
            "(sheet (at 100 {y}) (size 20 10) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no) (fields_autoplaced yes) \
             (stroke (width 0.1) (type solid)) (fill (color 0 0 0 0)) (uuid \"bbbbbbbb-0000-4000-8000-0000000000{uuid:02}\") \
             (property \"Sheetname\" \"{name}\" (at 100 {y} 0) {FONT}) (property \"Sheetfile\" \"s.kicad_sch\" (at 100 {y} 0) {FONT}) \
             (instances (project \"t\" (path \"/aaaaaaaa-0000-4000-8000-0000000000ff\" (page \"{page}\")))))"
        )
    };
    let sheets = if duplicate_sheets { format!("{} {}", sheet("Power", 30, 100, 2), sheet("Power", 31, 130, 3)) } else { String::new() };
    std::fs::write(
        dir.join("t.kicad_sch"),
        format!(
            "(kicad_sch (version 20260306) (generator \"eeschema\") (generator_version \"10.0\") \
             (uuid \"aaaaaaaa-0000-4000-8000-0000000000ff\") (paper \"A4\") (lib_symbols (symbol \"Device:R\" \
             (exclude_from_sim no) (in_bom yes) (on_board yes) (property \"Reference\" \"R\" (at 0 0 0) {FONT}) \
             (property \"Value\" \"R\" (at 0 0 0) {FONT}))) {} {} {sheets} (embedded_fonts no))\n",
            symbol("R1", 50, 20),
            symbol(second, 60, 21),
        ),
    )
    .unwrap();
    let mut s = State::blank();
    s.open_for_test(&dir.join("t.kicad_sch"));
    s.set_view(View::Schematic);
    s.open_bom_dialog();
    s.bom_dialog.as_mut().unwrap().command = rune::TextEdit::new(if cfg!(windows) { "cmd /c echo %B" } else { "echo %B" });
    (dir, s)
}



#[test]
fn continue_after_the_question_writes_the_netlist_and_runs_the_generator_and_one_name_does_not_ask() {
    let (dir, mut s) = project("duplicate-continue", "R2", true);
    s.bom_dialog_generate();
    s.bom_dialog_continue(true);
    let dialog = s.bom_dialog.as_ref().unwrap();
    assert!(!dialog.asking && dialog.error.is_none(), "{:?}", dialog.error);
    assert!(dialog.messages.contains("Done."), "{:?}", dialog.messages);
    assert!(dir.join("t.xml").is_file());
    let (other, mut s) = project("single-sheet", "R2", false);
    s.bom_dialog_generate();
    assert!(!s.bom_dialog.as_ref().unwrap().asking && s.bom_dialog.as_ref().unwrap().messages.contains("Done."));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&other);
}
