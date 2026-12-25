use serde_json::{Value, json};

use crate::pcb::barcode::{Barcode, BarcodeEcc, BarcodeKind};
use crate::pcb::item::Drawing;

use super::pcb_tests::{board, call, footprint};
use super::*;

fn last_barcode(engine: &Engine) -> Barcode {
    match engine.design().pcb().drawings.last().unwrap() {
        Drawing::Barcode(barcode) => barcode.clone(),
        other => panic!("not a barcode: {other:?}"),
    }
}

fn run(engine: &mut Engine, command: &str, args: Value) -> Result<(), BatchError> {
    engine.apply_batch(&[call(command, args)]).map(|_| ())
}

#[test]
fn add_barcode_takes_the_dialog_defaults_and_refuses_what_the_encoder_refuses() {
    let mut engine = board("barcode", &footprint(""));
    let before = engine.design().render(DocId::Board);
    run(&mut engine, "board.add_barcode", json!({ "layer": "F.SilkS", "at": [1_000_000, 2_000_000], "text": "12345" })).unwrap();
    let barcode = last_barcode(&engine);
    assert_eq!((barcode.width, barcode.height, barcode.text_size), (40_000_000, 40_000_000, 1_000_000));
    assert_eq!((barcode.kind, barcode.error_correction, barcode.show_text), (BarcodeKind::QrCode, BarcodeEcc::L, true));

    let refused = run(&mut engine, "board.add_barcode", json!({ "layer": "F.SilkS", "at": [0, 0], "text": "é", "kind": "code_39" }));
    assert!(format!("{refused:?}").contains("does not support international characters"), "{refused:?}");

    run(&mut engine, "board.add_barcode", json!({ "layer": "F.SilkS", "at": [0, 0], "text": "12345", "kind": "micro_qr_code", "error_correction": "h", "width": 3_000_001, "height": 3_000_001 })).unwrap();
    let micro = last_barcode(&engine);
    assert_eq!((micro.kind, micro.error_correction, micro.width, micro.height), (BarcodeKind::MicroQrCode, BarcodeEcc::Q, 3_000_000, 3_000_000));
    engine.undo().unwrap();
    engine.undo().unwrap();
    assert_eq!(engine.design().render(DocId::Board), before);
}

#[test]
fn edit_barcode_changes_the_named_fields_only() {
    let mut engine = board("barcode-edit", &footprint(""));
    run(&mut engine, "board.add_barcode", json!({ "layer": "F.SilkS", "at": [0, 0], "text": "AB" })).unwrap();
    let id = last_barcode(&engine).uuid.to_string();
    run(&mut engine, "board.edit_barcode", json!({ "id": id, "knockout": true, "orientation": 90, "margin_x": 2_000_000, "text": "ABC" })).unwrap();
    let barcode = last_barcode(&engine);
    assert_eq!((barcode.knockout, barcode.angle.0, barcode.margin.x, barcode.text.as_str()), (true, 90.0, 2_000_000, "ABC"));
    assert_eq!((barcode.width, barcode.kind), (40_000_000, BarcodeKind::QrCode));
    let refused = run(&mut engine, "board.edit_barcode", json!({ "id": id, "kind": "code_39", "text": "é" }));
    assert!(refused.is_err());
    assert_eq!(last_barcode(&engine).text, "ABC");
    assert!(run(&mut engine, "board.edit_barcode", json!({ "id": "cccccccc-0000-4000-8000-0000000000ff" })).is_err());
}
