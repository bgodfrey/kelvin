use serde_json::{Value, json};

use crate::geom::V2;
use crate::pcb::item::Drawing;
use crate::pcb::shape::ShapeType;

use super::design::DocId;
use super::pcb_tests::{FOOTPRINT, PAD, board, call, footprint};
use super::Engine;

const LINE: &str = "dddddddd-0000-4000-8000-000000000001";
const SEGMENT: &str = "dddddddd-0000-4000-8000-000000000002";

fn items() -> String {
    let pad = format!("(pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (uuid \"{PAD}\"))");
    let line = format!("(gr_line (start 0 0) (end 10 0) (stroke (width 0.2) (type solid)) (layer \"F.SilkS\") (uuid \"{LINE}\"))");
    let track = format!("(segment (start 0 5) (end 10 5) (width 0.25) (layer \"F.Cu\") (net \"GND\") (uuid \"{SEGMENT}\"))");
    format!("{}\n{line}\n{track}", footprint(&pad))
}

fn copy(engine: &Engine, ids: &[&str], reference: Option<[i64; 2]>) -> String {
    let mut args = json!({ "ids": ids });
    if let Some(reference) = reference {
        args["reference"] = json!(reference);
    }
    engine.query("clipboard.copy", &args).unwrap()["text"].as_str().unwrap().to_string()
}

fn paste(engine: &mut Engine, args: Value) -> Result<Vec<Value>, String> {
    let document = engine.design().name(DocId::Board).to_string();
    let mut args = args;
    args["document"] = json!(document);
    engine.apply_batch(&[call("clipboard.paste", args)]).map(|result| result.output).map_err(|error| format!("{error:?}"))
}

#[test]
fn one_footprint_copies_unlocked_and_at_the_reference_point_and_pastes_as_a_new_footprint() {
    let mut engine = board("clip-footprint", &items());
    let text = copy(&engine, &[FOOTPRINT], Some([10_000_000, 10_000_000]));
    assert!(text.starts_with("(footprint"), "{text}");
    assert!(text.contains("(at 0 0)"), "{text}");
    paste(&mut engine, json!({ "text": text, "at": [30_000_000, 20_000_000] })).unwrap();
    let footprints = &engine.design().pcb().footprints;
    assert_eq!(footprints.len(), 2);
    assert_eq!(footprints[1].pos, V2::new(30_000_000, 20_000_000));
    assert_ne!(footprints[1].uuid, footprints[0].uuid);
    assert_ne!(footprints[1].pads[0].uuid, footprints[0].pads[0].uuid);
    assert_eq!(footprints[1].reference(), "R1", "a plain paste keeps the reference");
    engine.undo().unwrap();
    assert_eq!(engine.design().pcb().footprints.len(), 1, "one undo step");
}

#[test]
fn paste_special_reannotates_or_clears_the_references() {
    let mut engine = board("clip-special", &items());
    let text = copy(&engine, &[FOOTPRINT], None);
    paste(&mut engine, json!({ "text": text, "mode": "unique" })).unwrap();
    paste(&mut engine, json!({ "text": text, "mode": "remove" })).unwrap();
    let references: Vec<&str> = engine.design().pcb().footprints.iter().map(|footprint| footprint.reference()).collect();
    assert_eq!(references, ["R1", "R2", "REF**"]);
}

#[test]
fn a_selection_copies_as_a_board_with_its_members_and_pastes_with_or_without_nets() {
    let mut engine = board("clip-board", &items());
    let text = copy(&engine, &[LINE, SEGMENT], None);
    assert!(text.starts_with("(kicad_pcb"), "{text}");
    assert!(text.contains("(layers") && text.contains("gr_line") && text.contains("(segment"), "{text}");
    paste(&mut engine, json!({ "text": text, "at": [0, 20_000_000], "clear_nets": true })).unwrap();
    let pcb = engine.design().pcb();
    assert_eq!(pcb.tracks.len(), 2);
    assert_eq!(pcb.drawings.len(), 2);
    let crate::pcb::track::BoardTrack::Track(pasted) = &pcb.tracks[1] else { panic!("a track") };
    assert_eq!((pasted.net, pasted.start), (0, V2::new(0, 25_000_000)));
    paste(&mut engine, json!({ "text": text })).unwrap();
    let crate::pcb::track::BoardTrack::Track(kept) = &engine.design().pcb().tracks[2] else { panic!("a track") };
    assert_eq!(engine.design().pcb().nets[kept.net as usize], "GND");
    assert!(engine.design().pcb().drawings.iter().all(|drawing| matches!(drawing, Drawing::Shape(shape) if shape.base.shape == ShapeType::Segment)));
}

const SHAPE_1: &str = "eeeeeeee-0000-4000-8000-000000000001";
const SHAPE_2: &str = "eeeeeeee-0000-4000-8000-000000000002";
const SHAPE_3: &str = "eeeeeeee-0000-4000-8000-000000000003";
const INNER: &str = "eeeeeeee-1000-4000-8000-000000000001";
const OUTER: &str = "eeeeeeee-1000-4000-8000-000000000002";

fn silk_line(uuid: &str, length: i32) -> String {
    format!("(gr_line (start 0 0) (end {length} 0) (stroke (width 0.1) (type solid)) (layer \"F.SilkS\") (uuid \"{uuid}\"))")
}

fn group(name: &str, uuid: &str, members: &[&str]) -> String {
    let members: Vec<String> = members.iter().map(|member| format!("\"{member}\"")).collect();
    format!("(group \"{name}\" (uuid \"{uuid}\") (members {}))", members.join(" "))
}

fn clipboard_board(engine: &Engine, ids: &[&str]) -> crate::pcb::board::Board {
    super::pcb_clipboard::parse(&copy(engine, ids, None)).expect("the clipboard text is a board")
}

#[test]
fn copy_paste_nested_group_preserves_membership() {
    let text = format!(
        "{}\n{}\n{}\n{}\n{}",
        silk_line(SHAPE_1, 1),
        silk_line(SHAPE_2, 2),
        group("InnerGroup", INNER, &[SHAPE_1, SHAPE_2]),
        silk_line(SHAPE_3, 3),
        group("OuterGroup", OUTER, &[INNER, SHAPE_3])
    );
    let engine = board("clip-nested-group", &text);
    let pasted = clipboard_board(&engine, &[OUTER]);
    assert_eq!(pasted.groups.len(), 2);
    let find = |name: &str| pasted.groups.iter().find(|group| group.name == name).expect("the group survives with its name");
    let (outer, inner) = (find("OuterGroup"), find("InnerGroup"));
    assert_eq!(outer.members.len(), 2);
    assert_eq!(inner.members.len(), 2);
    assert!(outer.members.contains(&inner.uuid), "the inner group is a member of the outer group");
}
