use std::collections::HashSet;
use std::path::Path;

use kelvin_engine::core::{Call, Engine};
use kelvin_engine::kiid::Kiid;
use kelvin_engine::libeval::units::EdaUnits;
use kelvin_engine::pcb::item::Drawing;
use kelvin_engine::pcb::layer::{B_CU, F_CU};
use kelvin_engine::pcb::track::BoardTrack;
use kelvin_engine::properties::Value;
use kelvin_engine::properties::value::Rgba;
use kelvin_engine::sch::screen::SchItem;
use serde_json::{Value as Json, json};

use super::super::props;
use super::edit;
use super::value::{self, Doc};

fn video_path() -> &'static str {
    crate::test_ref::demo("video/video.kicad_pro")
}

enum Input {
    Typed(&'static str),
    Picked(Value),
}

struct Case {
    item: Kiid,
    schematic: bool,
    property: &'static str,
    input: Input,
    json: Json,
}

fn first_track(engine: &Engine) -> (Kiid, i32, i32) {
    let (_, board) = engine.design().board.as_ref().unwrap();
    board.tracks.iter().find_map(|t| if let BoardTrack::Track(t) = t { Some((t.uuid, t.net, t.layer.0)) } else { None }).unwrap()
}

fn cases(engine: &Engine) -> Vec<Case> {
    let (_, board) = engine.design().board.as_ref().unwrap();
    let (track, net, layer) = first_track(engine);
    let via = board.tracks.iter().find_map(|t| if let BoardTrack::Via(v) = t { Some(v.uuid) } else { None }).unwrap();
    let footprint = super::scenes::lone_footprint(board, engine.design().schematic.as_ref()).unwrap();
    let zone = board.zones[0].uuid;
    let text = board.drawings.iter().find(|d| matches!(d, Drawing::Text(_))).map(Drawing::uuid).unwrap();
    let schematic = engine.design().schematic.as_ref().unwrap();
    let screen = &schematic.screens[schematic.hierarchy[0].screen].screen;
    let on_screen = |wanted: fn(&SchItem) -> bool| screen.items.iter().find(|i| wanted(i)).map(SchItem::uuid).unwrap();
    let footprints: HashSet<Kiid> = board.footprints.iter().map(|f| f.uuid).collect();
    let symbol = screen
        .items
        .iter()
        .find(|i| matches!(i, SchItem::Symbol(s) if !s.prefix.starts_with('#') && !footprints.contains(&s.uuid)))
        .map(SchItem::uuid)
        .unwrap();
    let label = on_screen(|i| matches!(i, SchItem::Label(_)));
    let sheet = on_screen(|i| matches!(i, SchItem::Sheet(_)));
    let new_net = if net == 1 { 2 } else { 1 };
    let new_layer = if layer == F_CU.0 { B_CU.0 } else { F_CU.0 };
    let color = Rgba { r: 0.2, g: 0.4, b: 0.6, a: 1.0 };
    let color_json = json!({ "r": 0.2, "g": 0.4, "b": 0.6, "a": 1.0 });
    let pcb = |item, property, input, json| Case { item, schematic: false, property, input, json };
    let sch = |item, property, input, json| Case { item, schematic: true, property, input, json };
    use Input::{Picked, Typed};
    vec![
        pcb(track, "Width", Typed("0.25"), json!(250_000)),
        pcb(track, "Start X", Typed("10mm + 2"), json!(12_000_000)),
        pcb(track, "End Y", Typed("100 mil"), json!(2_540_000)),
        pcb(track, "Soldermask", Picked(Value::Bool(true)), json!(true)),
        pcb(track, "Net", Picked(Value::Enum(new_net)), json!(new_net)),
        pcb(track, "Layer", Picked(Value::Enum(new_layer)), json!(new_layer)),
        pcb(via, "Diameter", Typed("0.8"), json!(800_000)),
        pcb(via, "Hole", Typed("0.5 mm"), json!(500_000)),
        pcb(footprint, "Solderpaste Margin Override", Typed("-0.05"), json!(-50_000)),
        pcb(footprint, "Do not Populate", Picked(Value::Bool(true)), json!(true)),
        pcb(footprint, "Clearance Override", Typed("0.2"), json!(200_000)),
        pcb(zone, "Priority", Typed("3"), json!(3)),
        pcb(zone, "Name", Typed("Kelvin fill"), json!("Kelvin fill")),
        pcb(text, "Text", Typed("Kelvin"), json!("Kelvin")),
        pcb(text, "Height", Typed("1.5"), json!(1_500_000)),
        sch(symbol, "Value", Typed("10k"), json!("10k")),
        sch(label, "Text", Typed("KELVIN_NET"), json!("KELVIN_NET")),
        sch(label, "Color", Picked(Value::Color(color)), color_json.clone()),
        sch(sheet, "Border Width", Typed("0.2"), json!(200_000)),
        sch(sheet, "Background Color", Picked(Value::Color(color)), color_json),
    ]
}

fn through_inspector(engine: &mut Engine, case: &Case) {
    let doc = Doc { schematic: case.schematic, units: EdaUnits::Mm, origin: None };
    let ids = [case.item];
    let tx = {
        let design = engine.design();
        let picked = if case.schematic {
            let schematic = design.schematic.as_ref().unwrap();
            props::screen_items(&schematic.screens[schematic.hierarchy[0].screen].screen, &ids, &schematic.hierarchy[0].path)
        } else {
            props::board_items(&design.board.as_ref().unwrap().1, &ids.iter().copied().collect::<HashSet<_>>())
        };
        let make = |prop: &'static kelvin_engine::properties::Property| match &case.input {
            Input::Typed(text) => value::parse(prop, text, doc),
            Input::Picked(v) => Ok(v.clone()),
        };
        edit::prepare(&picked, &ids, case.property, doc, make)
    };
    let tx = tx.unwrap_or_else(|e| panic!("{}: refused: {e}", case.property)).unwrap_or_else(|| panic!("{}: no change", case.property));
    assert_eq!(tx.label, edit::LABEL);
    engine.apply(tx).unwrap_or_else(|e| panic!("{}: {}", case.property, e.error));
}

fn through_kelvin(engine: &mut Engine, case: &Case) {
    let call = Call { command: "item.set".into(), args: json!({ "id": case.item.to_string(), "property": case.property, "value": case.json }) };
    let applied = engine.apply_batch(&[call]).unwrap_or_else(|e| panic!("{}: {}", case.property, e.error));
    assert!(!applied.diff.is_empty(), "{}: kelvin changed nothing", case.property);
}
