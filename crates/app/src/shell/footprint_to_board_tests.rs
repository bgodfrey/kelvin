use std::path::Path;

use kelvin_engine::core::Call;
use serde_json::json;

use super::{State, View, open};

use crate::test_ref::pic_project as pic_path;

fn loaded() -> (State, String) {
    let path = Path::new(pic_path());
    let mut s = State::blank();
    s.install(open::open(path, s.look(), None).unwrap());
    let (id, name) = {
        let board = s.engine.as_ref().unwrap().design().pcb();
        let footprint = board.footprints.iter().find(|footprint| footprint.reference() == "U1").unwrap();
        (footprint.uuid.to_string(), format!("{}:{}", footprint.fpid.library, footprint.fpid.item))
    };
    s.engine_call(Call { command: "footprint.load_from_board".into(), args: json!({ "footprint": id }) });
    s.show_footprint_editor();
    s.open_library_footprint(name, true);
    (s, id)
}

fn first_pad_width(s: &State, id: &str) -> i32 {
    let footprint = s.engine.as_ref().unwrap().design().pcb().footprints.iter().find(|footprint| footprint.uuid.to_string() == id).unwrap();
    footprint.pads[0].size(kelvin_engine::pcb::layer::F_CU).x
}

#[test]
fn saving_a_footprint_loaded_from_the_board_updates_the_board_and_insert_adds_a_selected_copy() {
    let (mut s, id) = loaded();
    let before = first_pad_width(&s, &id);
    let document = s.footprint_editor.open.clone().unwrap();
    let pad = s.footprint_editor.board.as_ref().unwrap().footprints[0].pads[0].uuid.to_string();
    s.engine_call(Call { command: "footprint.set_pad_properties".into(), args: json!({ "selection": [pad], "size_x": before + 100_000 }) });
    assert_eq!(first_pad_width(&s, &id), before, "the board waits for the save");
    s.save_open_footprint();
    assert_eq!(first_pad_width(&s, &id), before + 100_000, "Save writes the footprint back to the board");
    let count = s.engine.as_ref().unwrap().design().pcb().footprints.len();
    assert_eq!(s.footprint_editor.open.as_deref(), Some(document.as_str()));
    s.save_footprint_to_board(true);
    assert_eq!(s.engine.as_ref().unwrap().design().pcb().footprints.len(), count + 1);
    assert_eq!(s.ui.view, View::Board);
    assert_eq!(s.shown_selection().len(), 1, "the inserted footprint is selected");
}
