use serde_json::json;

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::item::Drawing;
use crate::pcb::layer::{B_SILKS, F_SILKS};
use crate::pcb::shape::ShapeType;
use crate::pcb::track::BoardTrack;

use super::super::Engine;
use super::tests::{call, project};

const MM: i32 = 1_000_000;

fn uuid(kind: u32, id: u32) -> String {
    format!("dddddddd-0000-4000-8000-{kind:04}{id:08}")
}

fn kiid(kind: u32, id: u32) -> Kiid {
    Kiid::parse(&uuid(kind, id)).expect("a uuid")
}

fn silk_texts(layers: &[&str], id: u32) -> String {
    layers
        .iter()
        .enumerate()
        .map(|(at, layer)| format!("(fp_text user \"${{REFERENCE}}\" (at 0 -8) (layer \"{layer}\") (uuid \"{}\") (effects (font (size 1 1) (thickness 0.15))))", uuid(5, id * 10 + at as u32)))
        .collect()
}

fn footprint(name: &str, reference: &str, at: (i32, i32), id: u32, net: Option<&str>, path: Option<&str>, texts: &str) -> String {
    footprint_valued(name, reference, "v", (f64::from(at.0), f64::from(at.1)), id, net, path, texts)
}

fn track(from: (f64, f64), to: (f64, f64), net: Option<&str>, locked: bool, id: u32) -> String {
    let net = net.map(|net| format!("(net \"{net}\")")).unwrap_or_default();
    let locked = if locked { "(locked yes)" } else { "" };
    format!("(segment (start {} {}) (end {} {}) (width 0.25) (layer \"F.Cu\") {net} {locked} (uuid \"{}\"))", from.0, from.1, to.0, to.1, uuid(7, id))
}

#[allow(clippy::too_many_arguments)]
fn footprint_valued(name: &str, reference: &str, value: &str, at: (f64, f64), id: u32, net: Option<&str>, path: Option<&str>, texts: &str) -> String {
    let net = net.map(|net| format!("(net \"{net}\")")).unwrap_or_default();
    let path = path.map(|path| format!("(path \"{path}\")")).unwrap_or_default();
    format!(
        "(footprint \"TestLib:{name}\" (layer \"F.Cu\") (uuid \"{}\") (at {} {}) {path} \
         (property \"Reference\" \"{reference}\" (at 0 -2 0) (layer \"F.Fab\") (uuid \"{}\") (effects (font (size 1 1) (thickness 0.15)))) \
         (property \"Value\" \"{value}\" (at 0 2 0) (layer \"F.Fab\") (uuid \"{}\") (effects (font (size 1 1) (thickness 0.15)))) \
         {texts} (pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") {net} (uuid \"{}\")))",
        uuid(1, id),
        at.0,
        at.1,
        uuid(2, id),
        uuid(3, id),
        uuid(4, id),
    )
}

fn silk_rectangle(from: (i32, i32), to: (i32, i32), id: u32) -> String {
    format!(
        "(gr_rect (start {} {}) (end {} {}) (stroke (width 0.15) (type solid)) (fill no) (layer \"F.SilkS\") (uuid \"{}\"))",
        from.0,
        from.1,
        to.0,
        to.1,
        uuid(6, id)
    )
}

fn silk_line(from: (i32, i32), to: (i32, i32), id: u32) -> String {
    format!("(gr_line (start {} {}) (end {} {}) (stroke (width 0.15) (type solid)) (layer \"F.SilkS\") (uuid \"{}\"))", from.0, from.1, to.0, to.1, uuid(6, id))
}

fn add(engine: &mut Engine, text: &str) {
    engine.apply_batch(&[call("item.add", json!({ "document": "p.kicad_pcb", "text": text }))]).unwrap();
}

fn save_block(engine: &mut Engine, ids: &[Kiid]) {
    let ids: Vec<String> = ids.iter().map(ToString::to_string).collect();
    engine.apply_batch(&[call("design_block.save_selection", json!({ "ids": ids, "library": "Blocks", "name": "blk" }))]).unwrap();
}

fn linked_group(engine: &mut Engine, members: &[Kiid]) -> Kiid {
    let ids: Vec<String> = members.iter().map(ToString::to_string).collect();
    engine.apply_batch(&[call("board_item.group", json!({ "ids": ids }))]).unwrap();
    let group = engine.design().pcb().groups.iter().find(|group| members.iter().all(|member| group.members.contains(member)) && group.lib_id.is_none()).unwrap().uuid;
    engine.apply_batch(&[call("board_group.set", json!({ "id": group.to_string(), "name": "design-block-dest", "library_link": "Blocks:blk" }))]).unwrap();
    group
}

fn apply(engine: &mut Engine, group: Kiid) -> serde_json::Value {
    let result = engine.apply_batch(&[call("design_block.apply_layout", json!({ "ids": [group.to_string()] }))]);
    result.map(|done| done.output[0].clone()).unwrap_or_else(|error| json!({ "error": error.error.to_string() }))
}

fn silk_shapes(engine: &Engine) -> Vec<(Kiid, ShapeType, V2)> {
    engine
        .design()
        .pcb()
        .drawings
        .iter()
        .filter_map(|drawing| match drawing {
            Drawing::Shape(shape) if shape.layer == F_SILKS => Some((shape.uuid, shape.base.shape, shape.base.start)),
            _ => None,
        })
        .collect()
}

fn members(engine: &Engine, group: Kiid) -> Vec<Kiid> {
    engine.design().pcb().groups.iter().find(|candidate| candidate.uuid == group).unwrap().members.clone()
}

#[test]
fn qa_apply_design_block_layout_copies_silkscreen_that_belongs_to_no_footprint_and_keeps_an_unrelated_drawing() {
    let (_dir, mut engine) = project("qa-silk");
    let text = [
        footprint("R", "R1", (0, 0), 1, Some("NET1"), None, ""),
        footprint("R", "R2", (10, 0), 2, Some("NET1"), None, ""),
        silk_rectangle((-2, -2), (12, 2), 1),
        footprint("R", "R3", (50, 50), 3, Some("NET1"), None, ""),
        footprint("R", "R4", (60, 50), 4, Some("NET1"), None, ""),
        silk_line((52, 52), (58, 52), 2),
    ]
    .join(" ");
    add(&mut engine, &text);
    save_block(&mut engine, &[kiid(1, 1), kiid(1, 2), kiid(6, 1)]);
    let group = linked_group(&mut engine, &[kiid(1, 3), kiid(1, 4)]);
    assert_eq!(silk_shapes(&engine).len(), 2);
    let output = apply(&mut engine, group);
    assert_eq!(output["applied"], json!(1), "{output}");
    let shapes = silk_shapes(&engine);
    assert_eq!(shapes.len(), 3, "2 original + 1 copy (issue 24372)");
    let held = members(&engine, group);
    let in_group: Vec<_> = shapes.iter().filter(|(id, _, _)| held.contains(id)).collect();
    assert_eq!(in_group.len(), 1, "one silkscreen shape in the destination group");
    assert_eq!(in_group[0].1, ShapeType::Rectangle);
    assert!(shapes.iter().any(|(id, _, _)| *id == kiid(6, 2)), "the unrelated drawing survives");
    assert!(in_group[0].2.x > 30 * MM, "the copy sits near the destination footprints");
}

#[test]
fn qa_apply_design_block_layout_maps_footprints_by_symbol_path_when_the_topology_differs() {
    let (_dir, mut engine) = project("qa-path");
    let (sym_a, sym_b) = ("/aaaaaaaa-0000-4000-8000-00000000000a", "/aaaaaaaa-0000-4000-8000-00000000000b");
    let text = [
        footprint("Receptacle", "J5", (0, 0), 1, None, Some(sym_a), ""),
        footprint("Receptacle", "J6", (10, 0), 2, None, Some(sym_b), ""),
        footprint("Receptacle", "J1", (50, 50), 3, Some("Net-(J1-Pin_1)"), Some(sym_a), ""),
        footprint("Receptacle", "J2", (80, 80), 4, Some("Net-(J1-Pin_1)"), Some(sym_b), ""),
    ]
    .join(" ");
    add(&mut engine, &text);
    save_block(&mut engine, &[kiid(1, 1), kiid(1, 2)]);
    let group = linked_group(&mut engine, &[kiid(1, 3), kiid(1, 4)]);
    let output = apply(&mut engine, group);
    assert_eq!(output["applied"], json!(1), "No compatible component regression: {output}");
    let pcb = engine.design().pcb();
    let at = |id: u32| pcb.footprints.iter().find(|footprint| footprint.uuid == kiid(1, id)).unwrap().pos;
    assert_eq!((at(4).x - at(3).x, at(4).y - at(3).y), (10 * MM, 0), "the pairing J5 to J1 and J6 to J2 reproduces the 10 mm spacing");
}

#[test]
fn qa_apply_design_block_layout_keeps_the_footprint_texts_that_have_the_same_string() {
    let (_dir, mut engine) = project("qa-text");
    let texts = |id: u32| silk_texts(&["F.SilkS", "B.SilkS"], id);
    let text = [
        footprint("SW", "SW1", (0, 0), 1, Some("NET1"), None, &texts(1)),
        footprint("SW", "SW2", (10, 0), 2, Some("NET1"), None, &texts(2)),
        footprint("SW", "SW3", (50, 50), 3, Some("NET1"), None, &texts(3)),
        footprint("SW", "SW4", (60, 50), 4, Some("NET1"), None, &texts(4)),
    ]
    .join(" ");
    add(&mut engine, &text);
    save_block(&mut engine, &[kiid(1, 1), kiid(1, 2)]);
    let group = linked_group(&mut engine, &[kiid(1, 3), kiid(1, 4)]);
    let output = apply(&mut engine, group);
    assert_eq!(output["applied"], json!(1), "{output}");
    for id in [3, 4] {
        let footprint = engine.design().pcb().footprints.iter().find(|footprint| footprint.uuid == kiid(1, id)).unwrap();
        let count = |layer| footprint.drawings.iter().filter(|drawing| matches!(drawing, Drawing::Text(text) if text.layer == layer)).count();
        assert_eq!(count(F_SILKS), 1, "SW{id} keeps its F.Silkscreen text (issue 24583)");
        assert_eq!(count(B_SILKS), 1, "SW{id} keeps its B.Silkscreen text");
    }
}

#[test]
fn qa_apply_design_block_layout_copies_footprint_free_copper_with_no_net() {
    let (_dir, mut engine) = project("qa-copper");
    let track = format!("(segment (start -2 0) (end 2 0) (width 0.25) (layer \"F.Cu\") (net \"NET1\") (uuid \"{}\"))", uuid(7, 1));
    let text = [track, silk_line((49, 49), (51, 49), 2), silk_line((49, 51), (51, 51), 3)].join(" ");
    add(&mut engine, &text);
    save_block(&mut engine, &[kiid(7, 1)]);
    let group = linked_group(&mut engine, &[kiid(6, 2), kiid(6, 3)]);
    let output = apply(&mut engine, group);
    assert_eq!(output["applied"], json!(1), "a footprint-free copper block applies (issue 24592): {output}");
    let pcb = engine.design().pcb();
    let tracks: Vec<_> = pcb
        .tracks
        .iter()
        .filter_map(|track| match track {
            BoardTrack::Track(track) => Some(track),
            _ => None,
        })
        .collect();
    let copied = tracks.iter().find(|track| track.uuid != kiid(7, 1)).expect("the track is copied");
    assert_eq!(copied.net, 0, "the copied copper has no net");
    assert!(members(&engine, group).contains(&copied.uuid), "the copied copper joins the destination group");
    assert!(copied.start.x > 30 * MM);
    let source = tracks.iter().find(|track| track.uuid == kiid(7, 1)).unwrap();
    assert_eq!(pcb.nets[source.net as usize], "NET1", "the source track keeps its net");
}

fn rectangles(engine: &Engine) -> usize {
    silk_shapes(engine).iter().filter(|(_, shape, _)| *shape == ShapeType::Rectangle).count()
}

fn tracks_by_y(engine: &Engine, from: f64, to: f64) -> usize {
    engine
        .design()
        .pcb()
        .tracks
        .iter()
        .filter(|track| matches!(track, BoardTrack::Track(track) if f64::from(track.start.y) > from * f64::from(MM) && f64::from(track.start.y) < to * f64::from(MM)))
        .count()
}

fn corners(first: u32) -> String {
    [silk_line((45, 45), (46, 45), first), silk_line((54, 45), (55, 45), first + 1), silk_line((45, 55), (46, 55), first + 2), silk_line((54, 55), (55, 55), first + 3)].join(" ")
}

#[test]
fn qa_apply_design_block_layout_to_a_footprint_free_group_twice_replaces_the_copy() {
    let (_dir, mut engine) = project("qa-reapply");
    let text = [silk_rectangle((-2, -2), (2, 2), 1), silk_line((49, 49), (51, 49), 2), silk_line((49, 51), (51, 51), 3)].join(" ");
    add(&mut engine, &text);
    save_block(&mut engine, &[kiid(6, 1)]);
    let group = linked_group(&mut engine, &[kiid(6, 2), kiid(6, 3)]);
    assert_eq!(apply(&mut engine, group)["applied"], json!(1), "the first apply (issue 24592)");
    assert_eq!(apply(&mut engine, group)["applied"], json!(1), "the second apply (issue 24592)");
    assert_eq!(rectangles(&engine), 2, "the source and one copy: the second apply replaces the first copy");
}

#[test]
fn qa_apply_design_block_layout_keeps_the_routing_of_other_groups_and_loose_routing_without_a_net() {
    let (_dir, mut engine) = project("qa-other-group");
    let text = [
        track((-2.0, 0.0), (2.0, 0.0), Some("NET1"), false, 1),
        corners(10),
        track((47.0, 47.0), (49.0, 47.0), None, false, 2),
        silk_line((100, 100), (101, 100), 4),
        track((47.0, 53.0), (49.0, 53.0), None, false, 3),
    ]
    .join(" ");
    add(&mut engine, &text);
    save_block(&mut engine, &[kiid(7, 1)]);
    let group = linked_group(&mut engine, &[kiid(6, 10), kiid(6, 11), kiid(6, 12), kiid(6, 13)]);
    let sibling: Vec<String> = [kiid(7, 2), kiid(6, 4)].iter().map(ToString::to_string).collect();
    engine.apply_batch(&[call("board_item.group", json!({ "ids": sibling }))]).unwrap();
    let output = apply(&mut engine, group);
    assert_eq!(output["applied"], json!(1), "{output}");
    assert_eq!(tracks_by_y(&engine, 46.0, 48.0), 1, "the routing of the sibling group survives (issue 24767)");
    assert_eq!(tracks_by_y(&engine, 52.0, 54.0), 1, "loose routing without a net survives (issue 24944)");
}

#[test]
fn qa_apply_design_block_layout_replaces_the_routing_of_the_group_and_keeps_unrelated_and_locked_routing() {
    let (_dir, mut engine) = project("qa-unrelated");
    let text = [
        track((-2.0, 0.0), (2.0, 0.0), Some("NET1"), false, 1),
        track((46.0, 47.0), (48.0, 47.0), Some("NET2"), false, 2),
        track((46.0, 49.0), (48.0, 49.0), Some("NET1"), false, 3),
        track((46.0, 51.5), (48.0, 51.5), Some("NET1"), true, 4),
        track((46.0, 53.0), (48.0, 53.0), Some("NET1"), false, 5),
        corners(10),
    ]
    .join(" ");
    add(&mut engine, &text);
    save_block(&mut engine, &[kiid(7, 1)]);
    let group = linked_group(&mut engine, &[kiid(6, 10), kiid(6, 11), kiid(6, 12), kiid(6, 13), kiid(7, 3)]);
    let output = apply(&mut engine, group);
    assert_eq!(output["applied"], json!(1), "{output}");
    assert_eq!(tracks_by_y(&engine, 46.5, 47.5), 1, "the track on an unrelated net survives (issue 24944)");
    assert_eq!(tracks_by_y(&engine, 51.0, 52.0), 1, "the locked track survives");
    assert_eq!(tracks_by_y(&engine, 48.5, 49.5), 0, "the routing of the group is replaced");
    assert_eq!(tracks_by_y(&engine, 52.5, 53.5), 0, "loose routing on a net of the group is replaced");
    assert_eq!(tracks_by_y(&engine, 49.5, 50.5), 1, "the routing of the block is copied");
}

#[test]
fn qa_apply_design_block_layout_unmirrors_identical_receptacles() {
    let (_dir, mut engine) = project("qa-unmirror");
    let place = |reference: &str, value: &str, at: (f64, f64), id: u32, symbol: Option<&str>| {
        footprint_valued("Receptacle", reference, value, at, id, Some(&format!("net_{reference}")), symbol, "")
    };
    let path = |letter: char| format!("/bbbbbbbb-0000-4000-8000-00000000000{letter}");
    let text = [
        place("J3", "NC_0", (0.0, 0.0), 1, None),
        place("J5", "NC_1", (0.0, 7.9), 2, None),
        place("J6", "NO_0", (-3.58, 2.28), 3, None),
        place("J7", "NO_1", (3.58, 5.62), 4, None),
        place("J8", "NC_0", (40.0, 40.0), 5, Some(&path('a'))),
        place("J9", "NC_1", (40.0, 47.9), 6, Some(&path('b'))),
        place("J10", "NO_0", (43.58, 42.28), 7, Some(&path('c'))),
        place("J11", "NO_1", (36.42, 45.62), 8, Some(&path('d'))),
    ]
    .join(" ");
    add(&mut engine, &text);
    save_block(&mut engine, &[kiid(1, 1), kiid(1, 2), kiid(1, 3), kiid(1, 4)]);
    let group = linked_group(&mut engine, &[kiid(1, 5), kiid(1, 6), kiid(1, 7), kiid(1, 8)]);
    let position = |engine: &Engine, id: u32| engine.design().pcb().footprints.iter().find(|footprint| footprint.uuid == kiid(1, id)).unwrap().pos;
    let chirality = |engine: &Engine, ids: [u32; 3]| {
        let [first, second, third] = ids.map(|id| position(engine, id));
        f64::from(second.x - first.x) * f64::from(third.y - first.y) - f64::from(second.y - first.y) * f64::from(third.x - first.x)
    };
    let block = chirality(&engine, [1, 2, 3]);
    assert!(block * chirality(&engine, [5, 6, 7]) < 0.0, "the destination starts as a mirror of the block");
    let output = apply(&mut engine, group);
    assert_eq!(output["applied"], json!(1), "{output}");
    assert!(block * chirality(&engine, [5, 6, 7]) > 0.0, "the applied layout left the receptacles mirrored");
}

#[test]
fn apply_design_block_layout_copies_a_tuning_pattern_of_the_block_whole_and_replaces_the_one_of_the_group() {
    let (_dir, mut engine) = project("apply-generator");
    let generator = |id: u32, first: u32, second: u32| {
        format!(
            "(generated (uuid \"{}\") (type tuning_pattern) (name \"Tuning Pattern\") (layer \"F.Cu\") (members \"{}\" \"{}\"))",
            uuid(8, id),
            uuid(7, first),
            uuid(7, second)
        )
    };
    let text = [
        track((-2.0, 0.0), (0.0, 0.0), Some("NET1"), false, 1),
        track((0.0, 0.0), (2.0, 0.0), Some("NET1"), false, 2),
        generator(1, 1, 2),
        corners(10),
        track((48.0, 50.0), (50.0, 50.0), Some("NET1"), false, 3),
        track((50.0, 50.0), (52.0, 50.0), Some("NET1"), false, 4),
        generator(2, 3, 4),
    ]
    .join(" ");
    add(&mut engine, &text);
    let block: Vec<Kiid> = vec![kiid(7, 1), kiid(7, 2), kiid(8, 1)];
    save_block(&mut engine, &block);
    let group = linked_group(&mut engine, &[kiid(6, 10), kiid(6, 11), kiid(6, 12), kiid(6, 13), kiid(8, 2)]);
    let output = apply(&mut engine, group);
    assert_eq!(output["applied"], json!(1), "{output}");
    let pcb = engine.design().pcb();
    assert_eq!(pcb.generators.len(), 2, "the pattern of the block and one copy; the pattern of the group is replaced");
    assert!(pcb.generators.iter().all(|generator| generator.uuid != kiid(8, 2)), "the pattern of the group is gone");
    let copy = pcb.generators.iter().find(|generator| generator.uuid != kiid(8, 1)).unwrap();
    assert_eq!(copy.members.len(), 2, "the copy holds its own two tracks");
    assert!(copy.members.iter().all(|member| *member != kiid(7, 1) && *member != kiid(7, 2)));
    assert!(members(&engine, group).contains(&copy.uuid), "the copied pattern joins the group");
}
