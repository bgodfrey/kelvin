use crate::geom::V2;
use crate::pcb::footprint::{FP_BOARD_ONLY, FP_DNP, Footprint};
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::text::Text;

use super::item::{Cx, ItemMut, ItemRef};
use super::value::{PropError, Value};
use super::{available, get, set};

#[test]
fn availability_follows_the_item() {
    let cx = Cx::default();
    let mut pad = Pad::new(V2 { x: 0, y: 0 }, 2);
    let listed = |pad: &Pad| -> Vec<&'static str> { available(&cx, &ItemRef::Pad(pad)).iter().map(|l| l.prop.name).collect() };
    assert!(listed(&pad).contains(&"Pad Number"));
    pad.set_attribute(PadAttrib::Npth);
    assert!(!listed(&pad).contains(&"Pad Number"));
    assert!(!listed(&pad).contains(&"Net"));
}

#[test]
fn set_checks_the_type_and_the_validator() {
    let cx = Cx::default();
    let mut pad = Pad::new(V2 { x: 0, y: 0 }, 2);
    let mut item = ItemMut::Pad(&mut pad);
    assert!(matches!(set(&cx, &mut item, "Hole Size X", Value::Double(1.0)), Err(PropError::WrongType { .. })));
    assert!(matches!(set(&cx, &mut item, "Hole Size X", Value::Int(-5)), Err(PropError::TooSmall { .. })));
    assert_eq!(set(&cx, &mut item, "Hole Size X", Value::Int(400_000)), Ok(()));
    assert!(matches!(set(&cx, &mut item, "Pad Type", Value::Enum(9)), Err(PropError::NotAChoice(9))));
    assert!(matches!(set(&cx, &mut item, "No Such", Value::Int(1)), Err(PropError::NoSuchProperty(_))));
    assert_eq!(get(&cx, &item.as_ref(), "Hole Size X"), Ok(Value::Int(400_000)));
}

#[test]
fn a_pad_made_smd_loses_its_hole_and_back_layers() {
    let cx = Cx::default();
    let mut pad = Pad::new(V2 { x: 0, y: 0 }, 2);
    assert!(pad.padstack.drill.size.x > 0);
    set(&cx, &mut ItemMut::Pad(&mut pad), "Pad Type", Value::Enum(1)).unwrap();
    assert_eq!(pad.attribute, PadAttrib::Smd);
    assert_eq!(pad.padstack.drill.size, V2 { x: 0, y: 0 });
}

#[test]
fn a_pad_made_npth_loses_number_and_net() {
    let cx = Cx::default();
    let mut pad = Pad::new(V2 { x: 0, y: 0 }, 2);
    pad.number = "7".into();
    pad.net = 3;
    set(&cx, &mut ItemMut::Pad(&mut pad), "Pad Type", Value::Enum(3)).unwrap();
    assert_eq!(pad.number, "");
    assert_eq!(pad.net, 0);
}

#[test]
fn text_width_is_clamped_to_the_text_size_limits() {
    let cx = Cx::default();
    let mut text = Text::new_on_board();
    set(&cx, &mut ItemMut::PcbText(&mut text), "Width", Value::Int(0)).unwrap();
    assert_eq!(text.base.size.x, 1_000);
    set(&cx, &mut ItemMut::PcbText(&mut text), "Width", Value::Int(500_000_000)).unwrap();
    assert_eq!(text.base.size.x, 250_000_000);
}

#[test]
fn auto_thickness_stores_zero_and_back_the_effective_pen_width() {
    let cx = Cx::default();
    let mut text = Text::new_on_board();
    text.base.size = V2 { x: 1_000_000, y: 1_000_000 };
    text.base.stroke_width = 150_000;
    assert_eq!(get(&cx, &ItemRef::PcbText(&text), "Auto Thickness"), Ok(Value::Bool(false)));
    set(&cx, &mut ItemMut::PcbText(&mut text), "Auto Thickness", Value::Bool(true)).unwrap();
    assert_eq!(text.base.stroke_width, 0);
    assert_eq!(get(&cx, &ItemRef::PcbText(&text), "Auto Thickness"), Ok(Value::Bool(true)));
    set(&cx, &mut ItemMut::PcbText(&mut text), "Auto Thickness", Value::Bool(false)).unwrap();
    assert_eq!(text.base.stroke_width, text.base.effective_pen_width());
}

#[test]
fn footprint_attributes_are_flag_bits() {
    let cx = Cx::default();
    let mut footprint = Footprint::new();
    set(&cx, &mut ItemMut::Footprint(&mut footprint), "Do not Populate", Value::Bool(true)).unwrap();
    set(&cx, &mut ItemMut::Footprint(&mut footprint), "Not in Schematic", Value::Bool(true)).unwrap();
    assert_eq!(footprint.attributes & (FP_DNP | FP_BOARD_ONLY), FP_DNP | FP_BOARD_ONLY);
    set(&cx, &mut ItemMut::Footprint(&mut footprint), "Do not Populate", Value::Bool(false)).unwrap();
    assert_eq!(footprint.attributes & FP_DNP, 0);
    assert_eq!(footprint.attributes & FP_BOARD_ONLY, FP_BOARD_ONLY);
}

#[test]
fn footprint_position_moves_its_fields() {
    let cx = Cx::default();
    let mut footprint = Footprint::new();
    footprint.fields[0].text.base.pos = V2 { x: 1_000_000, y: 2_000_000 };
    set(&cx, &mut ItemMut::Footprint(&mut footprint), "Position X", Value::Int(5_000_000)).unwrap();
    assert_eq!(footprint.pos.x, 5_000_000);
    assert_eq!(footprint.fields[0].text.base.pos, V2 { x: 6_000_000, y: 2_000_000 });
}

#[test]
fn teardrop_prefer_zone_connections_is_the_inverse_of_on_pads_in_zones() {
    let cx = Cx { has_board: true, legacy_teardrops: false, ..Cx::default() };
    let mut pad = Pad::new(V2 { x: 0, y: 0 }, 2);
    pad.teardrop.on_pads_in_zones = false;
    assert_eq!(get(&cx, &ItemRef::Pad(&pad), "Prefer Zone Connections"), Ok(Value::Bool(true)));
    set(&cx, &mut ItemMut::Pad(&mut pad), "Prefer Zone Connections", Value::Bool(false)).unwrap();
    assert!(pad.teardrop.on_pads_in_zones);
}

fn barcode_cx() -> Cx<'static> {
    Cx { has_board: true, ..Cx::default() }
}

#[test]
fn a_square_barcode_keeps_its_width_and_height_equal() {
    use crate::pcb::barcode::{Barcode, BarcodeKind};
    let cx = barcode_cx();
    let mut barcode = Barcode { kind: BarcodeKind::QrCode, ..Barcode::default() };
    set(&cx, &mut ItemMut::Barcode(&mut barcode), "Width", Value::Int(10_000_000)).unwrap();
    assert_eq!((barcode.width, barcode.height), (10_000_000, 10_000_000));
    set(&cx, &mut ItemMut::Barcode(&mut barcode), "Height", Value::Int(6_000_000)).unwrap();
    assert_eq!((barcode.width, barcode.height), (6_000_000, 6_000_000));
    let mut code = Barcode { kind: BarcodeKind::Code128, width: 40_000_000, height: 8_000_000, ..Barcode::default() };
    set(&cx, &mut ItemMut::Barcode(&mut code), "Width", Value::Int(20_000_000)).unwrap();
    assert_eq!((code.width, code.height), (20_000_000, 8_000_000));
}

#[test]
fn a_barcode_that_becomes_a_micro_qr_code_drops_high_error_correction_to_quartile() {
    use crate::pcb::barcode::{Barcode, BarcodeEcc, BarcodeKind};
    let cx = barcode_cx();
    let mut barcode = Barcode { kind: BarcodeKind::QrCode, error_correction: BarcodeEcc::H, ..Barcode::default() };
    set(&cx, &mut ItemMut::Barcode(&mut barcode), "Barcode Type", Value::Enum(BarcodeKind::MicroQrCode as i32)).unwrap();
    assert_eq!((barcode.kind, barcode.error_correction), (BarcodeKind::MicroQrCode, BarcodeEcc::Q));
}

#[test]
fn a_component_class_reads_the_combined_class_else_the_static_classes_in_name_order() {
    let mut footprint = Footprint::new();
    footprint.component_classes = vec!["b".into(), "A".into()];
    let alone = Cx { has_board: true, ..Cx::default() };
    assert_eq!(get(&alone, &ItemRef::Footprint(&footprint), "Component Class"), Ok(Value::Str("A,b".into())));
    let with_rules = Cx { has_board: true, component_class: Some("A,Rule,b"), ..Cx::default() };
    assert_eq!(get(&with_rules, &ItemRef::Footprint(&footprint), "Component Class"), Ok(Value::Str("A,Rule,b".into())));
    assert_eq!(get(&alone, &ItemRef::Footprint(&Footprint::new()), "Component Class"), Ok(Value::Str(String::new())));
}
