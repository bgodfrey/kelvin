use crate::geom::V2;
use crate::pcb::layer::F_CU;
use crate::pcb::pad::Pad;
use crate::pcb::text::FieldId;

use super::super::library_copy;
use super::super::super::pcb_tests::board;

#[test]
fn a_library_copy_of_a_back_side_footprint_is_on_the_front_with_every_copper_layer_and_no_trace_of_the_board() {
    let text = "(footprint \"Test:Q\" (layer \"B.Cu\") (uuid \"dddddddd-0000-4000-8000-000000000a01\") (at 20 10 90) (locked yes) (path \"/dddddddd-0000-4000-8000-000000000a09\") (sheetname \"/a/\") (sheetfile \"a.kicad_sch\") (property \"Reference\" \"Q1\" (at 0 -2 90) (layer \"B.SilkS\") (uuid \"dddddddd-0000-4000-8000-000000000a03\") (effects (font (size 1 1) (thickness 0.15)))) (pad \"1\" thru_hole circle (at 1 0 90) (size 2 2) (drill 1) (layers \"*.Cu\" \"*.Mask\") (net \"N1\") (uuid \"dddddddd-0000-4000-8000-000000000a02\")))";
    let engine = board("library-copy", text);
    let copy = library_copy(&engine.design().pcb().footprints[0], "New");
    assert_eq!((copy.pos, copy.orient.0, copy.layer, copy.locked), (V2::new(0, 0), 0.0, F_CU, false));
    assert_eq!((copy.path.as_str(), copy.sheetname.as_str(), copy.sheetfile.as_str(), copy.pads[0].net), ("", "", "", 0));
    assert_eq!(copy.pads[0].padstack.layer_set, Pad::pth_mask());
    let text = |id| copy.fields.iter().find(|field| field.id == id).map(|field| (field.text.base.text.as_str(), field.text.base.angle.0));
    assert_eq!(text(FieldId::Reference), Some(("REF**", 0.0)));
    assert_eq!(text(FieldId::Value), Some(("New", 0.0)));
}
