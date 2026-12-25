use std::path::PathBuf;

use kelvin_engine::core::Engine;
use kelvin_engine::libeval::units::EdaUnits;
use rune::TextEdit;
use serde_json::json;

use super::{Body, Kind, Page, constraints, layout};
fn project(name: &str) -> PathBuf {
    PathBuf::from(crate::test_ref::demo(&format!("{name}/{name}.kicad_pro")))
}

fn four_layer_project() -> PathBuf {
    let directory = crate::test_ref::scratch("setup-four-layers");
    std::fs::copy(project("video"), directory.join("p.kicad_pro")).unwrap();
    std::fs::write(directory.join("p.kicad_sch"), "(kicad_sch (version 20250114) (generator \"eeschema\") (uuid \"11111111-1111-4111-8111-111111111111\") (paper \"A4\") (lib_symbols))\n").unwrap();
    std::fs::write(directory.join("p.kicad_pcb"), FOUR_LAYER_BOARD).unwrap();
    directory.join("p.kicad_pro")
}

const FOUR_LAYER_BOARD: &str = r#"(kicad_pcb (version 20260206) (generator "pcbnew") (generator_version "10.0")
  (general (thickness 1.600198) (legacy_teardrops no))
  (paper "A3")
  (layers (0 "F.Cu" signal "top_copper") (4 "In1.Cu" signal) (6 "In2.Cu" signal) (2 "B.Cu" signal) (13 "F.Paste" user) (15 "B.Paste" user) (5 "F.SilkS" user "F.Silkscreen") (7 "B.SilkS" user "B.Silkscreen") (1 "F.Mask" user) (3 "B.Mask" user) (25 "Edge.Cuts" user))
  (setup
    (stackup
      (layer "F.SilkS" (type "Top Silk Screen") (color "White"))
      (layer "F.Paste" (type "Top Solder Paste"))
      (layer "F.Mask" (type "Top Solder Mask") (color "Green") (thickness 0.01))
      (layer "F.Cu" (type "copper") (thickness 0.035))
      (layer "dielectric 1" (type "core") (thickness 0.480066) (material "FR4") (epsilon_r 4.5) (loss_tangent 0.02))
      (layer "In1.Cu" (type "copper") (thickness 0.035))
      (layer "dielectric 2" (type "prepreg") (thickness 0.480066) (material "FR4") (epsilon_r 4.5) (loss_tangent 0.02))
      (layer "In2.Cu" (type "copper") (thickness 0.035))
      (layer "dielectric 3" (type "core") (thickness 0.480066) (material "FR4") (epsilon_r 4.5) (loss_tangent 0.02))
      (layer "B.Cu" (type "copper") (thickness 0.035))
      (layer "B.Mask" (type "Bottom Solder Mask") (color "Green") (thickness 0.01))
      (layer "B.Paste" (type "Bottom Solder Paste"))
      (layer "B.SilkS" (type "Bottom Silk Screen") (color "White"))
      (copper_finish "HAL lead-free")
      (dielectric_constraints no))
    (pad_to_mask_clearance 0)
    (allow_soldermask_bridges_in_footprints no)
    (tenting (front yes) (back yes))
    (aux_axis_origin 40.9 173.1))
  (net 0 ""))
"#;

fn pages(engine: &Engine, kind: Kind, units: EdaUnits) -> Vec<Page> {
    layout(kind)
        .into_iter()
        .map(|page| {
            let value = super::page_value(engine, kind, page.2);
            Page::new(kind, page, &value, units)
        })
        .collect()
}

fn index(pages: &[Page], title: &str) -> usize {
    pages.iter().position(|page| page.title == title).unwrap()
}

#[test]
fn ok_on_pages_that_nobody_touched_sends_no_command() {
    for (name, path) in [("pic_programmer", project("pic_programmer")), ("four layers", four_layer_project()), ("complex_hierarchy", project("complex_hierarchy"))] {
        let engine = Engine::open(&path).unwrap();
        for kind in [Kind::Board, Kind::Schematic] {
            for units in [EdaUnits::Mm, EdaUnits::Mils] {
                for page in pages(&engine, kind, units) {
                    let call = page.call(units).unwrap();
                    assert!(call.is_none(), "{name} {kind:?} {units:?} {}: {call:?}", page.title);
                }
            }
        }
    }
}

#[test]
fn a_typed_constraint_sends_only_that_field_through_the_evaluator() {
    let path = project("pic_programmer");
    let engine = Engine::open(&path).unwrap();
    let mut pages = pages(&engine, Kind::Board, EdaUnits::Mm);
    let at = index(&pages, "Constraints");
    let Body::Constraints(draft) = &mut pages[at].body else { panic!() };
    let Some(constraints::Field::Length(clearance)) = draft.fields.get_mut(constraints::index_of("rules.min_clearance")) else { panic!() };
    clearance.edit = TextEdit::new("0.1 + 0.1");
    let call = pages[at].call(EdaUnits::Mm).unwrap().unwrap();
    assert_eq!((call.command.as_str(), call.args), ("constraints.set", json!({ "min_clearance": 200_000 })));
}

#[test]
fn disabling_a_layer_that_holds_items_lists_them_in_a_warning_and_ok_deletes_them_and_cancel_keeps_them() {
    use crate::shell::confirm::{self, Reply};
    use kelvin_engine::pcb::layer::PcbLayerId;
    let directory = crate::test_ref::scratch("setup-removed-layer");
    std::fs::write(directory.join("p.kicad_pro"), "{}").unwrap();
    std::fs::write(directory.join("p.kicad_pcb"), "(kicad_pcb (version 20241229) (generator \"pcbnew\") (generator_version \"9.0\") (general (thickness 1.6)) (paper \"A4\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (17 \"Dwgs.User\" user \"User.Drawings\") (25 \"Edge.Cuts\" user)) (net 0 \"\"))\n").unwrap();
    let mut s = crate::shell::State::blank();
    s.open_for_test(&directory.join("p.kicad_pro"));
    s.set_view(crate::shell::View::Board);
    let items_on = |s: &crate::shell::State, layer: PcbLayerId| {
        let board = s.engine.as_ref().unwrap().design().pcb();
        board.drawings.iter().filter(|drawing| drawing.layer_set().contains(layer)).count() + board.zones.iter().filter(|zone| zone.layers.contains(layer)).count()
    };
    for (start, end) in [([1_000_000, 1_000_000], [9_000_000, 1_000_000]), ([1_000_000, 2_000_000], [9_000_000, 2_000_000])] {
        s.engine_apply(kelvin_engine::core::Call { command: "board.add_line".into(), args: json!({ "layer": "Dwgs.User", "start": start, "end": end }) }).expect("the line is added");
    }
    s.engine_apply(kelvin_engine::core::Call { command: "board.add_text".into(), args: json!({ "layer": "Dwgs.User", "at": [5_000_000, 5_000_000], "text": "note" }) }).expect("the text is added");
    let layer = kelvin_engine::pcb::layer::DWGS_USER;
    let before = items_on(&s, layer);
    assert_eq!(before, 3);

    s.open_setup(Kind::Board);
    let page = super::dialog(&mut s).page_index("Board Editor Layers");
    super::dialog(&mut s).current = page;
    let Body::Layers(draft) = &mut super::dialog(&mut s).pages[page].body else { panic!("the layers page") };
    draft.set_enabled(&layer.name(), false);
    s.apply_setup();
    assert!(s.setup.is_some() && s.confirm.is_open(), "OK on a layer with items asks first");
    assert_eq!(items_on(&s, layer), before, "nothing is deleted before the answer");
    confirm::answer(&mut s, Reply::Cancel);
    assert!(s.setup.is_some() && !s.confirm.is_open());
    assert_eq!(items_on(&s, layer), before, "Cancel keeps the items");
    assert!(s.engine.as_ref().unwrap().design().pcb().enabled_layers.contains(layer));

    s.apply_setup();
    assert!(s.confirm.is_open());
    confirm::answer(&mut s, Reply::Ok);
    assert!(s.setup.is_none(), "OK in the warning closes the setup dialog");
    assert_eq!(items_on(&s, layer), 0, "OK deletes the items of the removed layer");
    assert!(!s.engine.as_ref().unwrap().design().pcb().enabled_layers.contains(layer));
    let _ = std::fs::remove_dir_all(&directory);
}
