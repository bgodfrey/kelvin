use std::path::{Path, PathBuf};

use rune::TextEdit;

use super::keymap::Action;
use super::palette::form;
use super::plot_board_tests::board_copy;
use super::State;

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
