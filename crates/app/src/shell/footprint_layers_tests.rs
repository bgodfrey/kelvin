use kelvin_engine::geom::V2;
use kelvin_engine::pcb::item::Drawing;
use kelvin_engine::pcb::layer::{F_CU, F_FAB, F_SILKS};
use kelvin_engine::settings::layer_ids::{LAYER_FP_REFERENCES, LAYER_FP_TEXT, LAYER_PADS};

use super::keymap::Action;
use super::layers_panel::presets;
use super::model::LayerId;
use super::{State, View, tools};

fn opened() -> State {
    let mut s = crate::shell::test_support::opened(crate::test_ref::demo("pic_programmer/pic_programmer.kicad_pro"));
    s.set_view(crate::shell::View::Board);
    s
}

#[test]
fn the_footprint_editor_keeps_its_layers_apart_from_the_board_and_draws_on_its_own_active_layer() {
    let mut s = opened();
    let board = (s.doc.layers.clone(), s.doc.active_layer);
    s.show_footprint_editor();
    s.open_library_footprint("Package_SO:SOIC-8_3.9x4.9mm_P1.27mm".into(), true);
    assert_eq!(s.ui.view, View::Footprint);
    assert_eq!(s.active_layer(), LayerId(F_CU.0 as u8));

    let fab = LayerId(F_FAB.0 as u8);
    let silk = LayerId(F_SILKS.0 as u8);
    s.set_active_layer(fab);
    s.shown_layers_mut().iter_mut().find(|row| row.id == silk).expect("a silkscreen row").visible = false;
    s.redraw_layers();
    let shapes = |s: &State, layer| s.footprint_editor.board.as_ref().unwrap().footprints[0].drawings.iter().filter(|drawing| matches!(drawing, Drawing::Shape(shape) if shape.layer == layer)).count();
    let before = shapes(&s, F_FAB);
    tools::draw_scene(&mut s, "rectangle", "started");
    s.set_active_layer(fab);
    s.ui.pointer = Some([640.0, 360.0]);
    s.run(Action::CursorClick);
    assert_eq!(shapes(&s, F_FAB), before + 1, "the rectangle goes on the layer chosen in the footprint editor");
    assert!(!s.shown_layer(silk).unwrap().visible, "a hidden layer stays hidden after the edit rebuilds the canvas");

    tools::selection_tool(&mut s);
    s.run(Action::FlipBoard);
    s.ui.pointer = Some(s.canvases[super::FOOTPRINT].screen_at([-3.0e6, 0.0]).map(|v| v as f32));
    s.paste_text("note");
    let pasted = s.footprint_editor.board.as_ref().unwrap().footprints[0].drawings.iter().rev().find_map(|drawing| if let Drawing::Text(text) = drawing { Some((text.layer, text.base.pos.x)) } else { None }).unwrap();
    assert_eq!(pasted.0, F_FAB, "pasted text goes on the layer chosen in the footprint editor");
    assert!(pasted.1 > 2_000_000, "in the flipped view the text lands under the pointer, not on the other side: {}", pasted.1);

    tools::selection_tool(&mut s);
    s.run(Action::PlacePad);
    s.run(Action::CursorClick);
    let placed = s.footprint_editor.board.as_ref().unwrap().footprints[0].pads.last().unwrap().pos.x;
    assert!(placed > 2_000_000, "in the flipped view a pad lands under the pointer, not on the other side: {placed}");

    tools::selection_tool(&mut s);
    let boxed = |s: &State| {
        let whole = tools::select::Area::Rect { lo: V2::new(-50_000_000, -50_000_000), hi: V2::new(50_000_000, 50_000_000), touching: true };
        let taken = tools::board::area(s, &whole);
        s.footprint_editor.board.as_ref().unwrap().footprints[0].drawings.iter().filter(|drawing| matches!(drawing, Drawing::Shape(shape) if shape.layer == F_SILKS && taken.contains(&shape.uuid))).count()
    };
    assert_eq!(boxed(&s), 0, "a selection box leaves the graphics of a hidden layer alone");
    s.shown_layers_mut().iter_mut().find(|row| row.id == silk).unwrap().visible = true;
    s.redraw_layers();
    assert!(boxed(&s) > 0, "the same box takes them when the layer is shown");

    s.set_active_layer(fab);
    let before = s.shown_layer(fab).unwrap().opacity;
    s.run(Action::OpacityDown);
    assert!(s.shown_layer(fab).unwrap().opacity < before, "the layer row shows the new opacity");

    s.run(Action::LayerBottom);
    assert_eq!(s.active_layer(), LayerId::B_CU);
    s.show_footprint_editor();
    assert!(!s.appearance.flipped, "the board view is not flipped");
    assert_eq!((s.doc.layers.clone(), s.doc.active_layer), board, "the board keeps its visibility and active layer");

    s.show_footprint_editor();
    presets::apply(&mut s, "Front Layers");
    s.shown_appearance_mut().set_visible(LAYER_FP_REFERENCES, false);
    s.shown_appearance_mut().preset_name = rune::TextEdit::new("Mine");
    presets::save_current(&mut s);
    s.shown_appearance_mut().set_visible(LAYER_FP_REFERENCES, true);
    presets::apply(&mut s, "Mine");
    assert!(!s.shown_appearance().visible(LAYER_FP_REFERENCES) && s.shown_appearance().visible(LAYER_FP_TEXT), "a preset brings back the objects as they were saved");
    presets::apply(&mut s, "All Layers");
    s.shown_appearance_mut().set_visible(LAYER_PADS, false);
    presets::apply(&mut s, "Back Layers");
    assert_eq!(s.ui.footprint_editor.pcb_display_layer_presets[0]["name"], "Mine", "a preset saved here goes to the settings of the footprint editor");
    assert!(s.engine.as_ref().unwrap().project.as_ref().unwrap().file.layer_presets().is_empty(), "and not to the project");
    s.show_footprint_editor();
    assert_eq!((s.doc.layers.clone(), s.doc.active_layer, s.appearance.flipped), (board.0, board.1, false), "the presets of the footprint editor leave the board as it was");

    *s.footprint_editor = Default::default();
    s.show_footprint_editor();
    s.open_library_footprint("Package_SO:SOIC-8_3.9x4.9mm_P1.27mm".into(), true);
    assert_eq!(presets::current(&s).as_deref(), Some("Back Layers"), "the next session opens with the preset of the last one");
    assert!(s.shown_appearance().flipped && !s.shown_layer(silk).unwrap().visible);
}
