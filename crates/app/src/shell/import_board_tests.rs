use std::path::Path;

use kelvin_engine::core::DocId;

use super::confirm::{self, Reply};
use super::dialog_tests::project_copy;
use super::keymap::Action;
use super::palette::form::{self, Outcome};
use super::{State, View};

fn import_file(s: &mut State, file: &Path) -> String {
    s.run(Action::OpenNonKicadBoard);
    s.palette.form.as_mut().expect("File > Import > Non-KiCad Board File opens its form").export.as_mut().unwrap().path = rune::TextEdit::new(file.to_string_lossy().as_ref());
    form::check(s);
    form::apply(s);
    if s.palette.form.as_ref().is_some_and(|form| form.dialog.is_some_and(|dialog| dialog.command == "board.import_layers")) {
        form::apply(s);
    }
    match s.palette.form.as_ref() {
        Some(form) => match &form.outcome {
            Outcome::Failed(message) | Outcome::Ready(message) => message.clone(),
            _ => String::new(),
        },
        None => s.ui.toasts.last().map(|toast| toast.detail.clone()).unwrap_or_default(),
    }
}

#[test]
fn an_import_into_the_open_project_asks_about_unsaved_edits_before_it_writes() {
    let eagle = Path::new(crate::test_ref::corpus("kicad/qa/data/pcbnew/plugins/eagle/Adafruit-AHT20-PCB/Adafruit AHT20 Temperature & Humidity.brd"));
    let (directory, mut s) = project_copy("board-import-unsaved");
    s.set_view(View::Board);
    let board = directory.join("pic_programmer.kicad_pcb");
    let before = std::fs::read(&board).unwrap();
    s.engine.as_mut().unwrap().mark_unsaved(DocId::Screen(0));

    import_file(&mut s, eagle);
    assert!(s.confirm.is_open(), "the import asks");
    assert_eq!(std::fs::read(&board).unwrap(), before);
    confirm::answer(&mut s, Reply::Cancel);
    assert_eq!(std::fs::read(&board).unwrap(), before);
    assert!(s.pending.is_none() && s.engine.is_some());

    import_file(&mut s, eagle);
    confirm::answer(&mut s, Reply::No);
    assert_ne!(std::fs::read(&board).unwrap(), before, "the import runs after the answer");
    assert!(!s.confirm.is_open(), "asked once: a Save after the import would write the old board over it");
    assert!(s.pending.is_some());
    let _ = std::fs::remove_dir_all(&directory);
}
