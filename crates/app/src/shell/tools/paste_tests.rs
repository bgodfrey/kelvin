
use super::super::{State, View, open, select_footprints};

use crate::test_ref::pic_project as pic_path;

fn board() -> State {
    let path = std::path::Path::new(pic_path());
    let mut s = State::blank();
    s.install(open::open(path, s.look(), None).unwrap());
    s.ui.view = View::Board;
    s
}

fn count(s: &State) -> usize {
    s.engine.as_ref().unwrap().design().pcb().footprints.len()
}

fn pasted_origin(s: &State, reference: &str) -> kelvin_engine::geom::V2 {
    let engine = s.engine.as_ref().unwrap();
    let footprint = engine.design().pcb().footprints.iter().find(|footprint| footprint.reference() == reference).unwrap();
    footprint.pos
}

#[test]
fn paste_special_asks_what_happens_to_the_references_and_pastes_the_clipboard_that_way() {
    let mut s = board();
    let before = count(&s);
    select_footprints(&mut s, &["U1"]);
    let reference = pasted_origin(&s, "U1");
    let text = s.selection_text_at(Some(reference)).expect("the selection copies");
    s.open_paste_special(&text, None);
    let form = s.palette.form.as_mut().expect("the dialog opens");
    assert_eq!(form.dialog.map(|dialog| dialog.title), Some("Paste Special"));
    assert!(form.fields.iter().any(|field| field.def.name == "clear_nets"));
    form.preset_choice("mode", "remove");
    super::super::palette::form::apply(&mut s);
    assert!(s.palette.form.is_none());
    assert_eq!(count(&s), before + 1);
    let engine = s.engine.as_ref().unwrap();
    assert_eq!(engine.design().pcb().footprints.last().unwrap().reference(), "REF**", "the references are cleared");
}
