use super::{State, TextEdit, View, open, open_blocks, search_again, step, toggle_library, toggle_units, tools};
use serde_json::json;

pub fn browse_scene(s: &mut State, nickname: &str) {
    if let Some(chooser) = s.chooser.as_mut() {
        chooser.filter = TextEdit::new("");
    }
    search_again(s);
    toggle_library(s, nickname);
    step(s, 3);
}

pub fn scene(s: &mut State, text: &str, power: bool) {
    s.set_view(View::Schematic);
    open(s, power);
    if let Some(chooser) = s.chooser.as_mut() {
        chooser.filter = TextEdit::new(text);
    }
    search_again(s);
}

pub fn tree_scene(s: &mut State, nickname: &str) {
    scene(s, "", false);
    toggle_library(s, nickname);
    step(s, 2);
}

pub fn units_scene(s: &mut State) {
    scene(s, "LM358", false);
    toggle_units(s, "Amplifier_Operational:LM358");
    step(s, 2);
}

pub fn place_scene(s: &mut State, lib_id: &str, at: (i32, i32)) {
    s.set_view(View::Schematic);
    s.ui.pointer = None;
    tools::start_symbol_place(s, lib_id.to_owned(), false);
    tools::sheet_draw_scene_cursor(s, at);
}

pub fn make_blocks(s: &mut State) {
    s.set_view(View::Schematic);
    let path = s.engine.as_ref().and_then(|engine| engine.design().schematic().hierarchy.get(1).map(|sheet| sheet.path.as_string()));
    let Some(path) = path else { return };
    for (command, args) in [
        ("design_block.create_library", json!({ "path": "Blocks.kicad_blocks", "description": "Scene blocks", "overwrite": true })),
        ("design_block.save_sheet", json!({ "sheet": path, "library": "Blocks", "name": "Sockets", "description": "The sockets of the programmer", "keywords": "socket connector", "overwrite": true })),
    ] {
        s.run_command(command, args);
    }
}

pub fn blocks_scene(s: &mut State) {
    make_blocks(s);
    open_blocks(s, false);
}
