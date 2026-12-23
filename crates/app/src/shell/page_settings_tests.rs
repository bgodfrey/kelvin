use std::path::Path;

use serde_json::json;

use super::palette::form::{self};
use super::{State, View, open};
use crate::dialogs::page_settings::BOARD;

use crate::test_ref::pic_project as pic_path;

fn project(view: View) -> State {
    let path = Path::new(pic_path());
    let mut s = State::blank();
    s.install(open::open(path, s.look(), None).unwrap());
    s.set_view(view);
    s
}

fn fill(s: &mut State, name: &str, text: &str) {
    assert!(s.palette.form.as_mut().unwrap().fill(name, text), "{name} is a text field");
    form::check(s);
}

#[test]
fn a_drawing_sheet_file_chosen_in_the_dialog_is_the_drawing_sheet_of_the_project_after_ok_and_the_empty_choice_resets_it() {
    let mut s = project(View::Board);
    let file = crate::test_ref::scratch("own-sheet").join("own-sheet.kicad_wks");
    std::fs::write(&file, kelvin_engine::project::drawing_sheet::EMPTY_DRAWING_SHEET).unwrap();
    let name = file.to_string_lossy().replace('\\', "/");
    crate::dialogs::open(&mut s, &BOARD);
    assert_eq!(s.palette.form.as_ref().unwrap().values()["drawing_sheet"], json!(""));
    fill(&mut s, "drawing_sheet", &name);
    form::apply(&mut s);
    let project = s.engine.as_ref().unwrap().project.as_ref().unwrap();
    assert_eq!(project.file.board_drawing_sheet_file(), name);
    assert_eq!(project.board_drawing_sheet_file.as_deref(), Some(file.as_path()));
    crate::dialogs::open(&mut s, &BOARD);
    assert_eq!(s.palette.form.as_ref().unwrap().values()["drawing_sheet"], json!(name), "the dialog opens with the file of the project");
    fill(&mut s, "drawing_sheet", "");
    form::apply(&mut s);
    assert_eq!(s.engine.as_ref().unwrap().project.as_ref().unwrap().board_drawing_sheet_file, None);
    let _ = std::fs::remove_file(&file);
}
