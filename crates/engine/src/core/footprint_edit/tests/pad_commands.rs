use serde_json::json;

use crate::geom::V2;

use super::{apply, footprint, project, project_with, refused};

#[test]
fn place_pad_takes_number_type_size_and_drill_in_one_call_and_leaves_the_master_pad() {
    use crate::pcb::layer::{F_CU, F_MASK, F_PASTE, Lset};
    use crate::pcb::pad::{Pad, PadAttrib};
    use crate::pcb::padstack::DrillShape;
    let (mut engine, library) = project("place-explicit");
    apply(&mut engine, "footprint.edit", json!({ "footprint": "Test:R" }));
    apply(&mut engine, "footprint.place_pad", json!({ "document": "Test:R", "at": [0, 3_000_000], "number": "A7", "type": "through_hole", "size": [1_600_000, 2_000_000], "drill": [800_000, 1_200_000] }));
    apply(&mut engine, "footprint.place_pad", json!({ "document": "Test:R", "at": [0, 5_000_000], "type": "smd", "size": [600_000, 900_000] }));
    apply(&mut engine, "footprint.place_pad", json!({ "document": "Test:R", "at": [0, 7_000_000] }));
    let pads = &footprint(&engine, "Test:R").pads;
    let through = &pads[2];
    assert_eq!((through.number.as_str(), through.pos, through.attribute, through.size(F_CU)), ("A7", V2::new(0, 3_000_000), PadAttrib::Pth, V2::new(1_600_000, 2_000_000)));
    assert_eq!((through.padstack.drill.size, through.padstack.drill.shape), (V2::new(800_000, 1_200_000), DrillShape::Oblong));
    let smd = &pads[3];
    assert_eq!((smd.number.as_str(), smd.attribute, smd.size(F_CU), smd.padstack.drill.size), ("3", PadAttrib::Smd, V2::new(600_000, 900_000), V2::new(0, 0)));
    assert_eq!(smd.padstack.layer_set, Lset::of(&[F_CU, F_PASTE, F_MASK]));
    let plain = &pads[4];
    assert_eq!((plain.attribute, plain.size(F_CU), plain.padstack.layer_set), (PadAttrib::Pth, V2::new(2_540_000, 1_270_000), Pad::pth_mask()));
    assert!(refused(&mut engine, "footprint.place_pad", json!({ "document": "Test:R", "at": [0, 0], "type": "npth", "number": "9" })).contains("has no number"));
    assert!(refused(&mut engine, "footprint.place_pad", json!({ "document": "Test:R", "at": [0, 0], "type": "smd", "drill": [500_000, 500_000] })).contains("have a hole"));
    assert!(refused(&mut engine, "footprint.place_pad", json!({ "document": "Test:R", "at": [0, 0], "size": [0, 500_000] })).contains("above zero"));
    assert_eq!(footprint(&engine, "Test:R").pads.len(), 5);
    let _ = std::fs::remove_dir_all(library.parent().unwrap());
}

#[test]
fn edit_pads_by_number_moves_only_an_unambiguous_unlocked_pad() {
    const GROUP: &str = "dddddddd-0000-4000-8000-000000000009";
    let pad = |number: &str, x: i32, last: u32| format!("(pad \"{number}\" smd roundrect (at {x} 0) (size 1 2) (layers \"F.Cu\") (roundrect_rratio 0.2) (die_length 0.5) (uuid \"dddddddd-0000-4000-8000-{last:012}\"))");
    let text = format!(
        "(footprint \"R\" (version 20241229) (generator \"pcbnew\") (layer \"F.Cu\") {} {} {} {} (group \"\" (uuid \"{GROUP}\") (locked yes) (members \"dddddddd-0000-4000-8000-000000000014\")))",
        pad("1", -3, 11),
        pad("2", -1, 12),
        pad("2", 1, 13),
        pad("4", 3, 14),
    );
    let (mut engine, library) = project_with("move-by-number", &text);
    apply(&mut engine, "footprint.edit", json!({ "footprint": "Test:R" }));
    let before = footprint(&engine, "Test:R").pads.clone();
    let rows = |rows: serde_json::Value| json!({ "document": "Test:R", "rows": rows });
    let first = before.iter().find(|pad| pad.number == "1").unwrap().uuid.to_string();
    for (edits, reason) in [
        (json!([{ "number": "2", "x": 0 }]), "more than one pad"),
        (json!([{ "number": "8", "x": 0 }]), "no pad has"),
        (json!([{ "number": "4", "x": 0 }]), "is locked"),
        (json!([{ "number": "1", "x": 0 }, { "number": "1", "y": 0 }]), "more than one row"),
        (json!([{ "id": first, "x": 0 }, { "number": "1", "y": 0 }]), "more than one row"),
        (json!([{ "number": "1", "x": 0, "size_x": 5 }]), "holds only"),
        (json!([{ "number": "1" }]), "needs `x` or `y`"),
    ] {
        let error = refused(&mut engine, "footprint.edit_pads", rows(edits.clone()));
        assert!(error.contains(reason), "{edits}: {error}");
    }
    assert_eq!(footprint(&engine, "Test:R").pads, before);
    apply(&mut engine, "footprint.edit_pads", rows(json!([{ "number": "1", "y": 4_000_000 }])));
    let mut moved = before.clone();
    moved.iter_mut().find(|pad| pad.number == "1").unwrap().pos = V2::new(-3_000_000, 4_000_000);
    assert_eq!(footprint(&engine, "Test:R").pads, moved);
    let _ = std::fs::remove_dir_all(library.parent().unwrap());
}
