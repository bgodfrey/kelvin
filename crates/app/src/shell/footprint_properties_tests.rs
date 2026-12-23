use std::path::Path;

use serde_json::{Value, json};

use super::keymap::Action;
use super::palette::form;
use super::{State, open};

use crate::test_ref::pic_project as pic_path;
fn editor() -> State {
    let path = Path::new(pic_path());
    let mut s = State::blank();
    s.install(open::open(path, s.look(), None).unwrap());
    s.show_footprint_editor();
    s.open_library_footprint("Package_SO:SOIC-8_3.9x4.9mm_P1.27mm".into(), true);
    s.run(Action::FootprintProperties);
    s
}

fn args(s: &State) -> Value {
    s.palette.form.as_ref().expect("the dialog is open").call().args
}

fn fill(s: &mut State, name: &str, text: &str) {
    assert!(s.palette.form.as_mut().unwrap().fill(name, text), "{name} is a text field");
    form::check(s);
}

fn footprint(s: &State) -> &kelvin_engine::pcb::footprint::Footprint {
    &s.footprint_editor.board.as_ref().unwrap().footprints[0]
}

#[test]
fn the_values_typed_in_the_dialog_survive_the_fields_and_3d_models_pages() {
    let mut s = editor();
    fill(&mut s, "description", "typed before the pages");
    s.open_fp_fields();
    assert!(s.palette.form.is_none() && s.fp_fields.is_some(), "the Fields page takes the place of the dialog");
    s.close_fp_fields();
    assert_eq!(args(&s)["description"], json!("typed before the pages"), "the dialog comes back with its values");
    s.open_document_models();
    assert!(s.palette.form.is_none() && s.viewer3d.models_panel.is_some());
    s.close_footprint_models();
    assert_eq!(args(&s)["description"], json!("typed before the pages"));
    form::apply(&mut s);
    assert_eq!(footprint(&s).lib_description, "typed before the pages");
}
