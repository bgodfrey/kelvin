use std::path::Path;

use super::layers_panel::presets;
use super::{State, View, open};

use crate::test_ref::pic_project as pic_path;

fn opened() -> State {
    let mut s = State::blank();
    s.install(open::open(Path::new(pic_path()), s.look(), None).unwrap());
    s.set_view(View::Board);
    s.appearance.hidden = std::collections::HashSet::from([kelvin_engine::settings::layer_ids::LAYER_DRC_EXCLUSION, kelvin_engine::settings::layer_ids::LAYER_BOARD_OUTLINE_AREA]);
    s
}

#[test]
fn a_saved_preset_holds_every_layer_bit_of_the_visible_set_including_layers_that_the_board_does_not_enable() {
    let mut s = opened();
    let enabled: Vec<i64> = s.doc.layers.iter().map(|row| i64::from(row.id.0)).collect();
    assert!(enabled.len() < 60, "the board does not enable every layer");
    s.appearance.preset_name = rune::TextEdit::new("Everything");
    presets::save_current(&mut s);
    let stored = |s: &State, name: &str| s.engine.as_ref().unwrap().project.as_ref().unwrap().file.layer_presets().into_iter().find(|preset| preset.name == name).unwrap().layers;
    let all = stored(&s, "Everything");
    assert!(all.len() > enabled.len() && enabled.iter().all(|id| all.contains(id)), "the visible set of a new project holds every layer, enabled or not: {all:?}");
    assert_eq!(presets::current(&s).as_deref(), Some("All Layers"), "the saved bits equal those of All Layers, which sorts before Everything");
    presets::apply(&mut s, "Front Layers");
    s.appearance.preset_name = rune::TextEdit::new("Front only");
    presets::save_current(&mut s);
    let front = stored(&s, "Front only");
    assert!(front.iter().all(|id| enabled.contains(id) || kelvin_engine::pcb::layer::Lset::front_mask().contains(kelvin_engine::pcb::layer::PcbLayerId(*id as i32))), "a built-in preset clears the bits of layers that the board does not enable: {front:?}");
    assert!(front.len() < all.len());
    presets::apply(&mut s, "Everything");
    assert_eq!(stored(&s, "Everything"), all);
    assert_eq!(presets::current(&s).as_deref(), Some("All Layers"), "the first preset with these bits is the built-in All Layers: it sorts before Everything");
}
