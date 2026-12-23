use std::collections::{HashMap, HashSet};

use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::layer::F_CU;

use super::color::Opacities;
use super::layers::{is_track_border_layer, track_border_layer_for, Visibility};
use super::paint::gal::Prim;
use super::paint::{paint_item, DisplayOptions, PaintState, Painter};
use super::{BoardScene, Inputs, ItemId, ViewOptions};
use crate::scene::Shape;

const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "test") (general (thickness 1.6)) (paper "A4")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
  (segment (start 10 10) (end 20 10) (width 0.25) (layer "F.Cu") (net 0) (uuid "00000000-0000-0000-0000-000000000001"))
  (arc (start 10 20) (mid 15 25) (end 20 20) (width 0.5) (layer "F.Cu") (net 0) (uuid "00000000-0000-0000-0000-000000000002"))
)"#;

fn board() -> Board {
    kelvin_engine::pcb::parse_board(BOARD).expect("the board parses")
}

fn painted(track: usize, translucent: bool, display: DisplayOptions) -> Vec<Prim> {
    let board = board();
    let (inputs, visibility, colors, selected) = (Inputs::default(), Visibility::all(), HashMap::new(), HashSet::new());
    let state = PaintState {
        board: &board,
        inputs: &inputs,
        display: &display,
        visibility: &visibility,
        active_layer: F_CU.0,
        high_contrast: super::HighContrastMode::Normal,
        flipped: false,
        net_color_index: &colors,
        selected_footprints: &selected,
        forced_transparency: &[],
        footprint_tints: &[],
        world_per_pixel: 0.0,
        net_labels: std::sync::Arc::new(HashSet::new()),
        translucent_tracks: translucent,
    };
    paint_item(&mut Painter::new(&state), ItemId::Track(track)).0
}

fn borders(prims: &[Prim]) -> Vec<&Prim> {
    prims.iter().filter(|p| is_track_border_layer(p.layer)).collect()
}

#[test]
fn a_translucent_segment_gets_two_hairline_edges_and_two_hairline_caps_that_hide_under_1_mm_wide_on_screen() {
    let prims = painted(0, true, DisplayOptions::default());
    let border = borders(&prims);
    assert_eq!(border.len(), 4);
    assert!(border.iter().all(|p| p.layer == track_border_layer_for(F_CU.0)));
    assert_eq!(border.iter().filter(|p| matches!(p.shape, Shape::Hairline { .. })).count(), 2);
    assert_eq!(border.iter().filter(|p| matches!(p.shape, Shape::HairlineArc { .. })).count(), 2);
    assert!(border.iter().all(|p| (p.lod - 4.0).abs() < 1e-9), "1 mm over a 0.25 mm track is 4");
}

#[test]
fn no_border_when_opaque_in_sketch_mode_when_printing_or_when_plotting() {
    assert!(borders(&painted(0, false, DisplayOptions::default())).is_empty());
    assert!(borders(&painted(0, true, DisplayOptions { track_fill: false, ..DisplayOptions::default() })).is_empty());
    assert!(borders(&painted(0, true, DisplayOptions { printing: true, ..DisplayOptions::default() })).is_empty());
    assert!(borders(&painted(0, true, DisplayOptions { plotting: true, printing: true, ..DisplayOptions::default() })).is_empty());
}

#[test]
fn crossing_full_opacity_adds_and_removes_the_borders_and_equals_a_fresh_build() {
    let board = board();
    let inputs = Inputs::default();
    let at = |track: f64| ViewOptions { opacity: Opacities { track, ..Opacities::default() }, ..ViewOptions::default() };
    let mut scene = BoardScene::build(&board, &inputs, at(1.0), 1e-5);
    let opaque: Vec<usize> = (0..2).map(|t| scene.handles(ItemId::Track(t)).len()).collect();
    scene.set_opacity(&board, &inputs, Opacities { track: 0.5, ..Opacities::default() });
    let translucent: Vec<usize> = (0..2).map(|t| scene.handles(ItemId::Track(t)).len()).collect();
    assert!(translucent.iter().zip(&opaque).all(|(after, before)| after > before));
    assert_eq!(scene.drawn_digest(), BoardScene::build(&board, &inputs, at(0.5), 1e-5).drawn_digest());
    scene.set_opacity(&board, &inputs, Opacities { track: 1.0, ..Opacities::default() });
    assert_eq!((0..2).map(|t| scene.handles(ItemId::Track(t)).len()).collect::<Vec<_>>(), opaque);
    assert_eq!(scene.drawn_digest(), BoardScene::build(&board, &inputs, at(1.0), 1e-5).drawn_digest());
}
