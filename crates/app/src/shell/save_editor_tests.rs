use kelvin_engine::core::Editor;

use super::View;

#[test]
fn a_save_writes_the_files_of_the_editor_it_names_not_of_the_view_that_shows() {
    let (directory, mut s) = super::dialog_tests::project_copy("save-editor");
    let sheets = ["pic_programmer.kicad_sch", "pic_sockets.kicad_sch"].map(|name| directory.join(name));
    let read = || sheets.iter().map(|sheet| std::fs::read_to_string(sheet).unwrap()).collect::<Vec<_>>();
    let before = read();
    s.set_view(View::Schematic);
    assert!(s.save_now_from(Editor::Board));
    assert_eq!(read(), before, "pcbnew's save writes no sheet while the schematic shows");
    s.set_view(View::Board);
    assert!(s.save_now_from(Editor::Schematic));
    let version = format!("(version {})", kelvin_engine::sch::SEXPR_SCHEMATIC_FILE_VERSION);
    assert!(read().iter().all(|sheet| sheet.contains(&version)), "eeschema's save writes every sheet in the current format while the board shows");
    let _ = std::fs::remove_dir_all(&directory);
}
