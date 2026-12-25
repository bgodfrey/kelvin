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
