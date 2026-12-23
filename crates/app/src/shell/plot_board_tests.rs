use std::path::{Path, PathBuf};

use super::palette::form::{self, Input};
use super::{State, View, open};

use crate::test_ref::pic_project as pic_path;
const ALL_LAYERS: &str = "layers_to_include_on_all_layers";

pub(crate) fn board_copy(tag: &str) -> (PathBuf, State) {
    let source = Path::new(pic_path()).parent().unwrap();
    let directory = crate::test_ref::scratch(&format!("plot-board-test-{tag}"));
    for entry in std::fs::read_dir(source).unwrap().filter_map(Result::ok).filter(|e| e.path().is_file()) {
        std::fs::copy(entry.path(), directory.join(entry.file_name())).unwrap();
    }
    let mut s = State::blank();
    s.install(open::open(&directory.join("pic_programmer.kicad_pro"), s.look(), None).unwrap());
    s.set_view(View::Board);
    (directory, s)
}

fn list_at(s: &State) -> usize {
    s.palette.form.as_ref().unwrap().fields.iter().position(|field| field.def.name == ALL_LAYERS).expect("the plot on all layers list")
}

fn tick(s: &mut State, layer: &str, on: bool) {
    let at = list_at(s);
    let field = &mut s.palette.form.as_mut().unwrap().fields[at];
    let pick = field.picks.iter().position(|pick| pick.value == layer).expect("the layer is in the list");
    if let Input::Many(ticked) = &mut field.input {
        ticked[pick] = on;
    }
}

#[test]
fn plotting_writes_the_plot_settings_into_the_board_and_undo_takes_them_back() {
    let (directory, mut s) = board_copy("remember");
    let out = directory.join("fab-out");
    s.plot_board();
    let form = s.palette.form.as_mut().unwrap();
    form.export.as_mut().unwrap().path = rune::TextEdit::new(out.to_string_lossy().as_ref());
    form.toggle("use_x2_format", false);
    form.toggle("plot_pad_numbers", true);
    form.choose("drill_shape", "full");
    tick(&mut s, "Edge.Cuts", true);
    form::check(&mut s);
    form::apply(&mut s);
    assert!(s.palette.form.is_none(), "the plot ran and closed the form");
    let plot = &s.engine.as_ref().unwrap().design().pcb().plot_params;
    assert!(!plot.use_gerber_x2_format && plot.plot_pad_numbers, "the options of the form are in the board");
    assert_eq!(plot.output_directory, "fab-out", "an output directory below the board file is written relative to it");
    assert!(plot.plot_on_all_layers.contains(kelvin_engine::pcb::layer::EDGE_CUTS) && plot.plot_on_all_layers_sequence == [kelvin_engine::pcb::layer::EDGE_CUTS]);
    s.plot_board();
    assert_eq!(s.palette.form.as_ref().unwrap().export.as_ref().unwrap().path.text, out.to_string_lossy(), "the next dialog starts in the last plot path of the project");
    form::close(&mut s);
    s.engine.as_mut().unwrap().undo().unwrap();
    let plot = &s.engine.as_ref().unwrap().design().pcb().plot_params;
    assert!(plot.use_gerber_x2_format && plot.output_directory.is_empty() && plot.plot_on_all_layers_sequence.is_empty(), "undo restores the plot settings");
    let _ = std::fs::remove_dir_all(&directory);
}

fn pdf_pages(path: &Path) -> usize {
    let bytes = std::fs::read(path).expect("the PDF file is written");
    let text = String::from_utf8_lossy(&bytes);
    text.match_indices("/Type /Page").filter(|(at, _)| !text[at + "/Type /Page".len()..].starts_with('s')).count()
}

fn tick_layers(s: &mut State, wanted: &[&str]) {
    let form = s.palette.form.as_mut().unwrap();
    form.tick_all("layers", false);
    let at = form.fields.iter().position(|field| field.def.name == "layers").expect("the layer list");
    for name in wanted {
        let pick = form.fields[at].picks.iter().position(|pick| pick.value == *name).expect("the layer is in the list");
        if let Input::Many(ticked) = &mut form.fields[at].input {
            ticked[pick] = true;
        }
    }
}

#[test]
#[ignore = "release: prints the board of pic_programmer on the printer Microsoft Print to PDF with an output file in the scratch folder: it runs the print job of the system, which needs the desktop session"]
fn interactive_print_hands_the_pdf_to_the_system_printer() {
    const PRINTER: &str = "Microsoft Print to PDF";
    let (printers, _) = kelvin_engine::print::printer_list::get_printer_list();
    assert!(printers.iter().any(|name| name == PRINTER), "the printer {PRINTER} does not exist; printers: {printers:?}");
    let (directory, mut s) = board_copy("print-system");
    s.print_board();
    tick_layers(&mut s, &["F.Cu", "B.Cu", "Edge.Cuts"]);
    let out = directory.join("system");
    let printed = directory.join("printed.pdf");
    let form = s.palette.form.as_mut().unwrap();
    form.export.as_mut().unwrap().path = rune::TextEdit::new(out.to_string_lossy().as_ref());
    form.toggle("print_page_per_layer", true);
    form.toggle("send_to_printer", true);
    assert!(form.fill("printer_name", PRINTER) && form.fill("print_output_file", printed.to_string_lossy().as_ref()), "the form names the printer and the output file of the job");
    form::check(&mut s);
    form::apply(&mut s);
    assert!(s.palette.form.is_none(), "the print ran and closed the form");
    assert_eq!(pdf_pages(&out.join("pic_programmer.pdf")), 3, "the PDF that the print job takes");
    assert_eq!(pdf_pages(&printed), 3, "the file that the printer wrote");
}
