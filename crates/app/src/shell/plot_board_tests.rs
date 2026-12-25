use std::path::{Path, PathBuf};

use super::palette::form::{self, Input};
use super::{State, View};

use crate::test_ref::pic_project as pic_path;
pub(crate) fn board_copy(tag: &str) -> (PathBuf, State) {
    let source = Path::new(pic_path()).parent().unwrap();
    let directory = crate::test_ref::scratch(&format!("plot-board-test-{tag}"));
    crate::shell::scene_dir::copy_files(source, &directory).unwrap();
    let mut s = crate::shell::test_support::opened(directory.join("pic_programmer.kicad_pro"));
    s.set_view(View::Board);
    (directory, s)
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
