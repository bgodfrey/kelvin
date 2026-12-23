use std::path::PathBuf;

use kelvin_engine::core::Engine;
use kelvin_engine::libeval::units::EdaUnits;
use rune::TextEdit;
use serde_json::json;

use super::{Body, Kind, Page, constraints, layout};
fn project(name: &str) -> PathBuf {
    PathBuf::from(crate::test_ref::demo(&format!("{name}/{name}.kicad_pro")))
}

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
    for name in ["pic_programmer", "video", "complex_hierarchy"] {
        let path = project(name);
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
    let (directory, mut s) = crate::shell::plot_board_tests::board_copy("setup-removed-layer");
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
    confirm::toggle_details(&mut s);
    confirm::select_list(&mut s, 2);
    assert_eq!(s.selected.len(), 1, "a click on a listed item selects it on the canvas");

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

#[test]
fn a_constraint_length_that_is_not_a_length_is_an_error_not_zero() {
    let path = project("pic_programmer");
    let engine = Engine::open(&path).unwrap();
    let mut pages = pages(&engine, Kind::Board, EdaUnits::Mm);
    let at = index(&pages, "Constraints");
    let Body::Constraints(draft) = &mut pages[at].body else { panic!() };
    let Some(constraints::Field::Length(clearance)) = draft.fields.get_mut(constraints::index_of("rules.min_clearance")) else { panic!() };
    clearance.edit = TextEdit::new("abc");
    assert_eq!(pages[at].call(EdaUnits::Mm), Err(("min_clearance".to_owned(), "The text is not a length.".to_owned())));
    let Body::Constraints(draft) = &mut pages[at].body else { panic!() };
    let Some(constraints::Field::Length(clearance)) = draft.fields.get_mut(constraints::index_of("rules.min_clearance")) else { panic!() };
    clearance.edit = TextEdit::new("0.2");
    clearance.edit = TextEdit::new("");
    assert_eq!(pages[at].call(EdaUnits::Mm), Err(("min_clearance".to_owned(), "Enter a length.".to_owned())));
}
