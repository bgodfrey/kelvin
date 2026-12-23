use std::path::{Path, PathBuf};

use rune::TextEdit;

use super::keymap::{Action, Scope};
use super::palette::form;
use super::plot_board_tests::board_copy;
use super::State;

fn row_of(s: &State, action: Action) -> (&'static str, Scope) {
    let binding = s.keymap.binding(action);
    (binding.id, binding.scope)
}

fn point_at(s: &mut State, file: &Path) {
    s.palette.form.as_mut().expect("the dialog is open").export.as_mut().expect("it is an export dialog").path = TextEdit::new(file.to_string_lossy().as_ref());
    form::check(s);
}

fn write(s: &mut State, file: &Path) {
    point_at(s, file);
    form::apply(s);
}

fn out(directory: &Path, name: &str) -> PathBuf {
    directory.join("out").join(name)
}


#[test]
#[ignore = "release: rescue E; D-356 output is covered by netlist/export gates."]
fn pcbnew_editorcontrol_generated356file_writes_the_netlist_and_the_option_drops_the_unconnected_pads() {
    let (directory, mut s) = board_copy("act-d356");
    assert_eq!(row_of(&s, Action::GenerateD356), ("pcbnew.EditorControl.generateD356File", Scope::Board));
    let all = out(&directory, "all.d356");
    s.run(Action::GenerateD356);
    write(&mut s, &all);
    let text = std::fs::read_to_string(&all).expect("the netlist file is written");
    assert!(text.lines().any(|line| line.starts_with("317") || line.starts_with("327")), "the file holds test point records: {}", &text[..text.len().min(200)]);
    let connected = out(&directory, "connected.d356");
    s.run(Action::GenerateD356);
    s.palette.form.as_mut().unwrap().toggle("do_not_export_unconnected_pads", true);
    write(&mut s, &connected);
    let kept = std::fs::read_to_string(&connected).expect("the second file is written");
    assert!(kept.lines().count() <= text.lines().count() && !kept.contains("N/C"), "no unconnected pad stays");
    let _ = std::fs::remove_dir_all(&directory);
}


#[test]
fn the_gencad_dialog_asks_before_it_replaces_a_file_and_replaces_it_on_the_second_press() {
    let (directory, mut s) = board_copy("act-gencad-replace");
    let file = out(&directory, "again.cad");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "KEEP").unwrap();
    s.run(Action::ExportGencad);
    write(&mut s, &file);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "KEEP", "the first press does not write");
    let message = match &s.palette.form.as_ref().unwrap().outcome {
        form::Outcome::Failed(message) => message.clone(),
        _ => String::new(),
    };
    assert!(message.contains("already exists"), "{message}");
    form::apply(&mut s);
    assert!(std::fs::read_to_string(&file).unwrap().starts_with("$HEADER"), "the second press replaces the file");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
#[ignore = "release: rescue E; Footprint report writer is covered by export gates."]
fn pcbnew_editorcontrol_generatereportfile_writes_the_footprint_report_in_the_chosen_folder() {
    let (directory, mut s) = board_copy("act-report");
    assert_eq!(row_of(&s, Action::GenerateReport), ("pcbnew.EditorControl.generateReportFile", Scope::Board));
    s.run(Action::GenerateReport);
    let folder = directory.join("out");
    point_at(&mut s, &folder);
    form::apply(&mut s);
    let report = std::fs::read_to_string(folder.join("pic_programmer.rpt")).expect("the report is written next to the name of the board");
    assert!(report.starts_with("## Footprint report - date") && report.contains("$BeginDESCRIPTION") && report.contains("$EndDESCRIPTION"), "{}", &report[..report.len().min(120)]);
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
#[ignore = "release: rescue E; CMP writer is covered by export gates."]
fn pcbnew_editorcontrol_exportfootprintassociations_writes_the_cmp_file() {
    let (directory, mut s) = board_copy("act-cmp");
    assert_eq!(row_of(&s, Action::ExportCmp), ("pcbnew.EditorControl.exportFootprintAssociations", Scope::Board));
    let cmp = out(&directory, "board.cmp");
    s.run(Action::ExportCmp);
    write(&mut s, &cmp);
    let text = std::fs::read_to_string(&cmp).expect("the association file is written");
    assert!(text.starts_with("Cmp-Mod V01 Created by PcbNew") && text.contains("BeginCmp") && text.trim_end().ends_with("EndListe"));
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
#[ignore = "release: rescue E; PCB BOM writer is covered by export gates."]
fn pcbnew_editorcontrol_generatebom_writes_one_line_for_each_value_and_footprint() {
    let (directory, mut s) = board_copy("act-pcbbom");
    assert_eq!(row_of(&s, Action::GeneratePcbBom), ("pcbnew.EditorControl.generateBOM", Scope::Board));
    let bom = out(&directory, "board.csv");
    s.run(Action::GeneratePcbBom);
    write(&mut s, &bom);
    let text = std::fs::read_to_string(&bom).expect("the bill of materials is written");
    assert!(text.starts_with("\"Id\";\"Designator\";\"Footprint\";\"Quantity\";\"Designation\";\"Supplier and ref\";"));
    assert!(text.lines().count() > 2, "the footprints of the board are listed");
    let _ = std::fs::remove_dir_all(&directory);
}
