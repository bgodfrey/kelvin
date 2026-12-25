use serde_json::json;

use super::sch_import_tests::{call, project};

#[test]
fn a_directive_label_takes_the_netclass_and_the_component_class_of_the_dialog_fields() {
    use crate::sch::screen::SchItem;

    let (_dir, mut engine) = project("directive-fields");
    engine
        .apply_batch(&[
            call("label.add", json!({ "document": "p.kicad_sch", "kind": "netclass_flag", "text": "Power", "component_class": "Analog", "at": [0, 0] })),
            call("label.add", json!({ "document": "p.kicad_sch", "kind": "netclass_flag", "text": "Signal", "at": [12_700_000, 0] })),
        ])
        .unwrap();
    let design = engine.design();
    let fields: Vec<Vec<(String, String)>> = design
        .screen(design.documents()[0])
        .items
        .iter()
        .filter_map(|item| match item {
            SchItem::Label(label) => Some(label.fields.iter().map(|field| (field.name.clone(), field.text.text.clone())).collect()),
            _ => None,
        })
        .collect();
    let pairs = |netclass: &str, class: &str| vec![("Netclass".to_owned(), netclass.to_owned()), ("Component Class".to_owned(), class.to_owned())];
    assert_eq!(fields, [pairs("Power", "Analog"), pairs("Signal", "")]);
}

#[test]
fn a_global_label_with_auto_rotate_faces_away_from_the_wire_end_it_is_placed_on() {
    use crate::sch::label::{SpinStyle, spin_style};
    use crate::sch::screen::SchItem;

    let (_dir, mut engine) = project("auto-rotate");
    let label = |text: &str, kind: &str, at: [i64; 2], auto: bool| call("label.add", json!({ "document": "p.kicad_sch", "kind": kind, "text": text, "auto_rotate": auto, "at": at }));
    engine
        .apply_batch(&[
            call("wire.add", json!({ "document": "p.kicad_sch", "points": [[0, 0], [25_400_000, 0]] })),
            call("wire.add", json!({ "document": "p.kicad_sch", "points": [[50_800_000, 0], [50_800_000, 25_400_000]] })),
            label("END", "global_label", [25_400_000, 0], true),
            label("START", "global_label", [0, 0], true),
            label("DOWN", "hierarchical_label", [50_800_000, 25_400_000], true),
            label("UP", "hierarchical_label", [50_800_000, 0], true),
            label("PLAIN", "global_label", [25_400_000, 0], false),
            label("NET", "label", [0, 0], true),
        ])
        .unwrap();
    let design = engine.design();
    let spins: Vec<(String, SpinStyle)> = design
        .screen(design.documents()[0])
        .items
        .iter()
        .filter_map(|item| match item {
            SchItem::Label(label) => Some((label.text.text.clone(), spin_style(&label.text))),
            _ => None,
        })
        .collect();
    let spin_of = |name: &str| spins.iter().find(|(text, _)| text == name).unwrap().1;
    assert_eq!(
        [spin_of("END"), spin_of("START"), spin_of("DOWN"), spin_of("UP"), spin_of("PLAIN"), spin_of("NET")],
        [SpinStyle::Right, SpinStyle::Left, SpinStyle::Bottom, SpinStyle::Up, SpinStyle::Right, SpinStyle::Right]
    );
}
