use serde_json::{Value, json};

use crate::geom::V2;
use crate::geom::shape::FlipDirection;
use crate::pcb::item::{Drawing, PCB_PAD_T};
use crate::pcb::track::BoardTrack;
use crate::pcb::padstack::PadstackMode;
use crate::pcb::shape::{FillType, LineStyle};
use crate::pcb::trigo::EdaAngle;

use super::pcb_item::{BoardItem, move_item, position};
use super::pcb_transform::{FlipContext, flip_item, refusal, rotate_item};
use super::*;

pub(super) const FOOTPRINT: &str = "cccccccc-0000-4000-8000-000000000001";
pub(super) const PAD: &str = "cccccccc-0000-4000-8000-000000000002";

pub(super) fn call(command: &str, args: Value) -> Call {
    Call { command: command.to_string(), args }
}

pub(super) fn footprint(pads: &str) -> String {
    format!(
        "(footprint \"R\" (layer \"F.Cu\") (uuid \"{FOOTPRINT}\") (at 10 10) \
         (property \"Reference\" \"R1\" (at 0 -2 0) (layer \"F.Fab\") (uuid \"cccccccc-0000-4000-8000-000000000004\") (effects (font (size 1 1) (thickness 0.15)))) \
         (property \"Value\" \"10k\" (at 0 2 0) (layer \"F.Fab\") (uuid \"cccccccc-0000-4000-8000-000000000005\") (effects (font (size 1 1) (thickness 0.15)))) {pads})"
    )
}

pub(super) fn board(name: &str, text: &str) -> Engine {
    open_board(name, text, false)
}

pub(super) fn board_with_project(name: &str, text: &str) -> Engine {
    open_board(name, text, true)
}

fn open_board(name: &str, text: &str, with_project: bool) -> Engine {
    static OPENED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let index = OPENED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = crate::test_ref::scratch(&format!("pcb-{name}-{index}"));
    let file = dir.join("b.kicad_pcb");
    std::fs::write(&file, crate::pcb::write_board(&crate::pcb::board::Board::default())).unwrap();
    if with_project {
        std::fs::write(dir.join("b.kicad_pro"), "{}").unwrap();
    }
    let mut engine = Engine::open(&file).unwrap();
    if !text.is_empty() {
        engine.apply_batch(&[call("item.add", json!({ "document": "b.kicad_pcb", "text": text }))]).unwrap();
    }
    let _ = std::fs::remove_dir_all(&dir);
    engine
}

fn net_pads(engine: &Engine, net: &str) -> usize {
    let design = engine.design();
    let code = design.pcb().find_net_by_name(net).unwrap();
    design.connectivity().unwrap().net_items(code, &[PCB_PAD_T]).len()
}

#[test]
fn command_names_are_unique() {
    let mut names: Vec<&str> = commands::COMMANDS.iter().map(|def| def.name).collect();
    names.sort_unstable();
    let count = names.len();
    names.dedup();
    assert_eq!(names.len(), count, "two commands share a name");
}

#[test]
fn removed_footprint_child_leaves_connectivity() {
    let pad = format!("(pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\") (net \"N1\") (uuid \"{PAD}\"))");
    let mut engine = board("child", &footprint(&pad));
    assert_eq!(net_pads(&engine, "N1"), 1);
    engine.apply_batch(&[call("item.replace", json!({ "id": FOOTPRINT, "text": footprint("") }))]).unwrap();
    assert_eq!(net_pads(&engine, "N1"), 0);
    engine.undo().unwrap();
    assert_eq!(net_pads(&engine, "N1"), 1);
}

fn kitchen_sink() -> (crate::pcb::board::Board, Vec<BoardItem>) {
    let reference = std::env::var("KELVIN_REF").expect("KELVIN_REF names the reference directory");
    let path = std::path::Path::new(&reference).join("kicad/qa/data/pcbnew/api_kitchen_sink.kicad_pcb");
    let board = crate::pcb::parse_board(&std::fs::read_to_string(path).unwrap()).unwrap();
    let mut items: Vec<BoardItem> = Vec::new();
    items.extend(board.footprints.iter().map(|footprint| BoardItem::Footprint(crate::pcb::footprint::Footprint::clone(footprint))));
    items.extend(board.drawings.iter().cloned().map(BoardItem::Drawing));
    items.extend(board.tracks.iter().cloned().map(BoardItem::Track));
    items.extend(board.zones.iter().map(|zone| crate::pcb::zone::Zone::clone(zone)).map(|mut zone| {
        zone.is_filled = false;
        zone.fills.clear();
        BoardItem::Zone(zone)
    }));
    items.extend(board.points.iter().cloned().map(BoardItem::Point));
    (board, items)
}

fn compared(item: &BoardItem) -> BoardItem {
    let mut item = item.clone();
    let clear_drawing = |drawing: &mut Drawing| match drawing {
        Drawing::Text(text) => text.base.render_cache = None,
        Drawing::TextBox(text_box) => text_box.text.render_cache = None,
        Drawing::Dimension(dimension) => dimension.text.base.render_cache = None,
        Drawing::Barcode(barcode) => barcode.angle = barcode.angle.normalized(),
        _ => {}
    };
    match &mut item {
        BoardItem::Footprint(footprint) => {
            footprint.fields.iter_mut().for_each(|field| field.text.base.render_cache = None);
            footprint.drawings.iter_mut().for_each(clear_drawing);
        }
        BoardItem::Drawing(drawing) => clear_drawing(drawing),
        _ => {}
    }
    item
}

fn positions_and_references() -> Vec<(V2, V2)> {
    let steps = |step: i32| [-step, 0, step];
    let points: Vec<V2> = steps(1_000_000).into_iter().flat_map(|x| steps(500_000).into_iter().map(move |y| V2::new(x, y))).collect();
    points.iter().flat_map(|&at| points.iter().map(move |&reference| (at, reference))).collect()
}

#[test]
fn board_item_transforms_are_identities() {
    let (board, items) = kitchen_sink();
    let context = FlipContext::new(&board);
    let mut checked = 0;
    for item in items.into_iter().filter(|item| refusal(item, Some(EdaAngle(90.0))).is_none()) {
        let Some(start) = position(item.as_ref()) else { continue };
        for (at, reference) in positions_and_references() {
            let mut original = item.clone();
            move_item(&mut original, at - start);
            let kind = original.as_ref().kind();
            let mut moved = original.clone();
            move_item(&mut moved, reference);
            assert_eq!(position(moved.as_ref()), Some(at + reference), "{kind} moves to {reference:?}");
            move_item(&mut moved, V2::ZERO - reference);
            assert_eq!(compared(&moved), compared(&original), "{kind} moves back");
            let check = |cycle: &str, transform: &dyn Fn(&mut BoardItem)| {
                let mut once = original.clone();
                transform(&mut once);
                assert_eq!(position(once.as_ref()), Some(at), "{kind} at {at:?}: {cycle} about {reference:?}");
                let mut twice = once.clone();
                transform(&mut twice);
                assert_eq!(compared(&twice), compared(&once), "{kind} at {at:?}: {cycle} about {reference:?}, twice");
            };
            check("four turns", &|item| (0..4).for_each(|_| rotate_item(item, reference, EdaAngle(90.0), board.design.max_error)));
            for direction in [FlipDirection::LeftRight, FlipDirection::TopBottom] {
                check(&format!("two flips {direction:?}"), &|item| {
                    flip_item(item, reference, direction, &context);
                    flip_item(item, reference, direction, &context);
                });
            }
            checked += 1;
        }
    }
    assert!(checked > 40 * 81, "{checked} checks");
}

#[test]
fn custom_padstack_flip_keeps_a_shape() {
    let pad = "(pad \"1\" smd circle (at 0 0) (size 0.5 0.5) (layers \"F.Cu\") (uuid \"cccccccc-0000-4000-8000-000000000002\"))";
    let board = crate::pcb::board::Board::default();
    let (mut items, _) = super::pcb_item::parse_text(&board, &footprint(pad)).unwrap();
    let BoardItem::Footprint(footprint) = &mut items[0] else { panic!("a footprint") };
    footprint.pads[0].padstack.mode = PadstackMode::Custom;
    flip_item(&mut items[0], V2::ZERO, FlipDirection::TopBottom, &FlipContext::new(&board));
    let BoardItem::Footprint(footprint) = &items[0] else { panic!("a footprint") };
    let padstack = &footprint.pads[0].padstack;
    assert_eq!(padstack.copper_props.keys().copied().collect::<Vec<_>>(), vec![crate::pcb::layer::B_CU]);
    assert_eq!(padstack.effective_layer_for(crate::pcb::layer::F_CU), crate::pcb::layer::B_CU);
    assert_eq!(padstack.copper_layer(crate::pcb::layer::F_CU).shape.shape, crate::pcb::padstack::PadShape::Circle);
}

const TRACK: &str = "cccccccc-0000-4000-8000-000000000010";

pub(super) fn track() -> String {
    format!("(segment (start 0 0) (end 10 0) (width 0.25) (layer \"F.Cu\") (net \"N1\") (uuid \"{TRACK}\"))")
}

fn the_footprint(engine: &Engine) -> &crate::pcb::footprint::Footprint {
    &engine.design().pcb().footprints[0]
}

#[test]
fn duplicate_gives_new_uuids_and_keeps_the_original() {
    let pad = format!("(pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\") (net \"N1\") (uuid \"{PAD}\"))");
    let mut engine = board("duplicate", &footprint(&pad));
    let before = engine.design().render(DocId::Board);
    engine.apply_batch(&[call("board_item.duplicate", json!({ "ids": [FOOTPRINT], "dx": 2_000_000 }))]).unwrap();
    let footprints = &engine.design().pcb().footprints;
    assert_eq!(footprints.len(), 2);
    let copy = footprints.iter().find(|footprint| footprint.uuid.to_string() != FOOTPRINT).unwrap();
    assert_eq!(copy.pos, V2::new(12_000_000, 10_000_000));
    assert_eq!(copy.fields[0].text.base.text, "R1");
    assert_ne!(copy.pads[0].uuid.to_string(), PAD);
    assert_eq!(net_pads(&engine, "N1"), 2);
    engine.undo().unwrap();
    assert_eq!(engine.design().render(DocId::Board), before);
}

#[test]
fn set_property_edits_as_the_properties_panel() {
    let pad = format!("(pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\") (net \"N1\") (uuid \"{PAD}\"))");
    let mut engine = board("property", &format!("{}
{}", footprint(&pad), track()));
    let set = |engine: &mut Engine, id: &str, name: &str, value: Value| {
        engine.apply_batch(&[call("item.set", json!({ "id": id, "property": name, "value": value }))])
    };
    set(&mut engine, TRACK, "Width", json!(400_000)).unwrap();
    let BoardTrack::Track(segment) = &engine.design().pcb().tracks[0] else { panic!("a segment") };
    assert_eq!(segment.width, 400_000);
    set(&mut engine, PAD, "Position X", json!(0)).unwrap();
    assert_eq!(the_footprint(&engine).pos, V2::new(1_000_000, 10_000_000));
    assert_eq!(the_footprint(&engine).pads[0].pos, V2::new(0, 10_000_000));
    set(&mut engine, FOOTPRINT, "Orientation", json!(90.0)).unwrap();
    assert_eq!(the_footprint(&engine).pads[0].pos, V2::new(1_000_000, 11_000_000));
    set(&mut engine, FOOTPRINT, "Layer", json!("B.Cu")).unwrap();
    assert_eq!(the_footprint(&engine).layer, crate::pcb::layer::B_CU);
    assert_eq!(the_footprint(&engine).pads[0].pos, V2::new(1_000_000, 11_000_000));
    assert!(set(&mut engine, FOOTPRINT, "Layer", json!("F.SilkS")).is_err());
    let listed = engine.query("item.properties", &json!({ "id": FOOTPRINT })).unwrap();
    let writable = |name: &str| listed["properties"].as_array().unwrap().iter().any(|property| property["name"] == name && property["writable"] == true);
    assert!(writable("Position X") && writable("Orientation") && writable("Layer"));
    set(&mut engine, TRACK, "Net", json!("")).unwrap();
    let properties = engine.query("item.properties", &json!({ "id": TRACK })).unwrap();
    let net = properties["properties"].as_array().unwrap().iter().find(|property| property["name"] == "Net").unwrap();
    assert_eq!(net["value"]["name"], json!(""));
}

#[test]
fn layer_properties_take_the_layers_that_the_properties_panel_offers() {
    let mut engine = board("layer-limits", &format!("{}
{}", track(), "(gr_line (start 1 2) (end 3 4) (stroke (width 0.1) (type solid)) (layer \"F.SilkS\") (uuid \"cccccccc-0000-4000-8000-000000000030\"))"));
    let set = |engine: &mut Engine, id: &str, value: Value| engine.apply_batch(&[call("item.set", json!({ "id": id, "property": "Layer", "value": value }))]);
    let offered = |engine: &Engine, id: &str| -> Vec<String> {
        let listed = engine.query("item.properties", &json!({ "id": id })).unwrap();
        let layer = listed["properties"].as_array().unwrap().iter().find(|property| property["name"] == "Layer").unwrap();
        layer["choices"].as_array().unwrap().iter().map(|choice| choice["name"].as_str().unwrap().to_string()).collect()
    };
    assert_eq!(offered(&engine, TRACK), ["F.Cu", "B.Cu"]);
    assert!(set(&mut engine, TRACK, json!("B.SilkS")).is_err());
    assert!(set(&mut engine, TRACK, json!("In1.Cu")).is_err());
    set(&mut engine, TRACK, json!("B.Cu")).unwrap();
    let shape = "cccccccc-0000-4000-8000-000000000030";
    let shape_layers = offered(&engine, shape);
    assert!(shape_layers.contains(&"F.SilkS".to_string()) && shape_layers.contains(&"F.Cu".to_string()));
    assert!(!shape_layers.contains(&"In1.Cu".to_string()));
    assert!(set(&mut engine, shape, json!("In1.Cu")).is_err());
    set(&mut engine, shape, json!("B.SilkS")).unwrap();
}

const SHAPE: &str = "cccccccc-0000-4000-8000-000000000020";
const GROUP: &str = "cccccccc-0000-4000-8000-000000000021";
const DIMENSION: &str = "cccccccc-0000-4000-8000-000000000022";

fn mirrored_group(members: &str, extra: &str) -> Engine {
    let shape = format!("(gr_line (start 1 2) (end 3 4) (stroke (width 0.1) (type solid)) (layer \"F.SilkS\") (uuid \"{SHAPE}\"))");
    let group = format!("(group \"\" (uuid \"{GROUP}\") (members \"{SHAPE}\" {members}))");
    let mut engine = board("mirror", &format!("{shape}\n{extra}\n{group}"));
    engine.apply_batch(&[call("board_item.mirror", json!({ "ids": [GROUP], "flip": "left_right", "center": [0, 0] }))]).unwrap();
    engine
}

fn the_shape(engine: &Engine) -> (V2, V2) {
    let Drawing::Shape(shape) = &engine.design().pcb().drawings[0] else { panic!("a shape") };
    (shape.base.start, shape.base.end)
}

#[test]
fn group_mirror_cases() {
    let cases: [(&str, fn()); 3] = [("group_with_footprint_is_left_intact", || {
                let engine = mirrored_group(&format!("\"{FOOTPRINT}\""), &footprint(""));
                assert_eq!(the_shape(&engine), (V2::new(1_000_000, 2_000_000), V2::new(3_000_000, 4_000_000)));
                assert_eq!(the_footprint(&engine).pos, V2::new(10_000_000, 10_000_000));
                        }),
        ("group_without_footprint_still_mirrors", || {
                let engine = mirrored_group("", "");
                assert_eq!(the_shape(&engine), (V2::new(-1_000_000, 2_000_000), V2::new(-3_000_000, 4_000_000)));
                        }),
        ("group_with_dimension_still_mirrors", || {
                let dimension = format!(
                    "(dimension (type aligned) (layer \"F.SilkS\") (uuid \"{DIMENSION}\") (pts (xy 1 0) (xy 5 0)) (height 0) \
                     (gr_text \"4.0000 mm\" (at 3 -1 0) (layer \"F.SilkS\") \
                     (effects (font (size 1 1) (thickness 0.15)))) (format (prefix \"\") (suffix \"\") (units 3) (units_format 1) \
                     (precision 4)) (style (thickness 0.1) (arrow_length 1.27) (text_position_mode 0) (extension_height 0.58642) \
                     (extension_offset 0.5) (keep_text_aligned yes)))"
                );
                let engine = mirrored_group(&format!("\"{DIMENSION}\""), &dimension);
                assert_eq!(the_shape(&engine).0, V2::new(-1_000_000, 2_000_000));
                let Some(Drawing::Dimension(dimension)) = engine.design().pcb().drawings.iter().find(|d| matches!(d, Drawing::Dimension(_))) else {
                    panic!("a dimension")
                };
                assert_eq!((dimension.start, dimension.end), (V2::new(-1_000_000, 0), V2::new(-5_000_000, 0)));
                        }),
    ];
    for (label, case) in cases {
        if let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(case)) {
            panic!("case {label}: {}", payload.downcast_ref::<String>().map_or_else(|| payload.downcast_ref::<&str>().map_or("panic".to_owned(), |m| (*m).to_owned()), Clone::clone));
        }
    }
}

#[test]
fn footprint_box_without_mandatory_fields() {
    let rect = "(fp_rect (start 0 0) (end 3 3) (stroke (width 0.1) (type solid)) (fill no) (layer \"F.Cu\") \
                (uuid \"cccccccc-0000-4000-8000-000000000030\"))";
    let board = crate::pcb::board::Board::default();
    let (mut items, _) = super::pcb_item::parse_text(&board, &footprint(rect)).unwrap();
    let BoardItem::Footprint(footprint) = &mut items[0] else { panic!("a footprint") };
    footprint.fields.iter_mut().for_each(|field| field.text.base.visible = false);
    let with_fields = crate::pcb::item_bbox::footprint_bbox(&board, footprint, true).unwrap();
    footprint.fields.retain(|field| !matches!(field.id, crate::pcb::text::FieldId::Reference | crate::pcb::text::FieldId::Value));
    assert_eq!(crate::pcb::item_bbox::footprint_bbox(&board, footprint, true).unwrap(), with_fields);
    let corner = crate::geom::V2::new(10_000_000 + 3_000_000, 10_000_000 + 3_000_000);
    assert!(crate::pcb::item_hit::footprint_hit_point(&board, footprint, corner, 0).unwrap());
    assert!(!crate::pcb::item_hit::footprint_hit_point(&board, footprint, corner + V2::new(200_000, 0), 0).unwrap());
}

const SEGMENTS: [&str; 3] =
    ["cccccccc-0000-4000-8000-000000000040", "cccccccc-0000-4000-8000-000000000041", "cccccccc-0000-4000-8000-000000000042"];

fn chain() -> Engine {
    let segments: Vec<String> = SEGMENTS
        .iter()
        .enumerate()
        .map(|(i, id)| format!("(segment (start {i} 0) (end {} 0) (width 0.25) (layer \"F.Cu\") (uuid \"{id}\"))", i + 1))
        .collect();
    let group = format!("(group \"\" (uuid \"{GROUP}\") (members \"{}\"))", SEGMENTS[1]);
    board("chain", &format!("{}\n{group}", segments.join("\n")))
}

fn ids(result: &Value) -> Vec<String> {
    result["ids"].as_array().unwrap().iter().map(|id| id.as_str().unwrap().to_string()).collect()
}

#[test]
fn expansion_group_cases() {
    let cases: [(&str, fn()); 2] = [("expansion_stays_inside_entered_group", || {
                let engine = chain();
                let result = engine.query("board.expand_connection", &json!({ "ids": [SEGMENTS[1]], "pixel": 1000.0, "entered_group": GROUP })).unwrap();
                assert_eq!(ids(&result), [SEGMENTS[1]]);
                        }),
        ("expansion_from_outside_leaves_group_intact", || {
                let engine = chain();
                let result = engine.query("board.expand_connection", &json!({ "ids": [SEGMENTS[0]], "pixel": 1000.0 })).unwrap();
                assert_eq!(ids(&result), [SEGMENTS[0], SEGMENTS[2]]);
                        }),
    ];
    for (label, case) in cases {
        if let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(case)) {
            panic!("case {label}: {}", payload.downcast_ref::<String>().map_or_else(|| payload.downcast_ref::<&str>().map_or("panic".to_owned(), |m| (*m).to_owned()), Clone::clone));
        }
    }
}

#[test]
fn expansion_follows_touching_graphic_lines_of_one_layer() {
    let fp_line = "(fp_line (start 20 -10) (end 25 -10) (stroke (width 0.1) (type solid)) (layer \"F.SilkS\") \
                   (uuid \"dddddddd-0000-4000-8000-000000000006\"))";
    let fab = "(gr_line (start 0 0) (end 0 10) (stroke (width 0.2) (type solid)) (layer \"F.Fab\") \
               (uuid \"dddddddd-0000-4000-8000-000000000005\"))";
    let rect = "(gr_rect (start 0 0) (end -5 -5) (stroke (width 0.2) (type solid)) (fill no) (layer \"F.SilkS\") \
                (uuid \"dddddddd-0000-4000-8000-000000000007\"))";
    let lines = [line(1, 0.0, 10.0, 0.0), line(2, 10.0, 20.0, 0.0), line(3, 20.0, 30.0, 0.0), line(4, 40.0, 50.0, 0.0)];
    let engine = board("expand-graphics", &format!("{}\n{fab}\n{rect}\n{}", lines.join("\n"), footprint(fp_line)));
    let expand = |id: String| engine.query("board.expand_connection", &json!({ "ids": [id], "pixel": 1000.0 }));
    assert_eq!(ids(&expand(line_id(1)).unwrap()), [line_id(1), line_id(2), line_id(3), line_id(6)]);
    assert!(expand(line_id(7)).is_err(), "a rectangle does not expand");
}

#[test]
fn box_selection_promotes_and_filters() {
    let pad = format!("(pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\") (net \"N1\") (uuid \"{PAD}\"))");
    let shape = format!("(gr_line (start 20 20) (end 22 20) (stroke (width 0.1) (type solid)) (layer \"F.SilkS\") (uuid \"{SHAPE}\"))");
    let group = format!("(group \"\" (uuid \"{GROUP}\") (members \"{SHAPE}\"))");
    let engine = board("box", &format!("{}\n{}\n{shape}\n{group}", footprint(&pad), track()));
    let select = |args: Value| ids(&engine.query("board.select_box", &args).unwrap());
    let around_footprint = json!([5_000_000, 5_000_000, 15_000_000, 15_000_000]);
    assert_eq!(select(json!({ "box": around_footprint })), [FOOTPRINT]);
    assert_eq!(select(json!({ "box": around_footprint, "filter": { "footprints": false, "text": false } })), [PAD]);
    let inside_pad = json!([9_200_000, 9_900_000, 9_400_000, 10_100_000]);
    assert!(select(json!({ "box": inside_pad, "mode": "crossing" })).is_empty());
    let on_pad_centre = json!([8_900_000, 9_900_000, 9_100_000, 10_100_000]);
    assert_eq!(select(json!({ "box": on_pad_centre, "mode": "crossing" })), [FOOTPRINT]);
    let on_pad_edge = json!([9_400_000, 9_900_000, 9_700_000, 10_100_000]);
    assert_eq!(select(json!({ "box": on_pad_edge, "mode": "crossing" })), [FOOTPRINT]);
    assert!(select(json!({ "box": on_pad_edge })).is_empty());
    let everything = json!([-1_000_000, -1_000_000, 30_000_000, 30_000_000]);
    assert_eq!(select(json!({ "box": everything })), [TRACK, FOOTPRINT, GROUP]);
    assert_eq!(select(json!({ "box": everything, "entered_group": GROUP })), [SHAPE]);
    assert_eq!(select(json!({ "box": everything, "filter": { "tracks": false } })), [FOOTPRINT, GROUP]);
}

#[test]
fn lasso_selection_takes_its_mode_from_the_winding() {
    let pad = format!("(pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\") (net \"N1\") (uuid \"{PAD}\"))");
    let shape = format!("(gr_line (start 20 20) (end 22 20) (stroke (width 0.1) (type solid)) (layer \"F.SilkS\") (uuid \"{SHAPE}\"))");
    let group = format!("(group \"\" (uuid \"{GROUP}\") (members \"{SHAPE}\"))");
    let engine = board("lasso", &format!("{}
{}
{shape}
{group}", footprint(&pad), track()));
    let mm = |x: f64, y: f64| json!([(x * 1e6).round() as i64, (y * 1e6).round() as i64]);
    let lasso = |points: Vec<Value>| engine.query("board.select_lasso", &json!({ "points": points })).unwrap();
    let mode = |result: &Value| result["mode"].as_str().unwrap().to_string();
    let around = vec![mm(-1.0, -1.0), mm(30.0, -1.0), mm(30.0, 30.0), mm(-1.0, 30.0)];
    let inside = lasso(around.clone());
    assert_eq!((ids(&inside), mode(&inside)), (vec![TRACK.to_string(), FOOTPRINT.to_string(), GROUP.to_string()], "inside".to_string()));
    let touching = lasso(around.into_iter().rev().collect());
    assert_eq!((ids(&touching), mode(&touching)), (vec![TRACK.to_string(), FOOTPRINT.to_string(), GROUP.to_string()], "touching".to_string()));
    let on_pad_edge = vec![mm(9.4, 9.9), mm(9.7, 9.9), mm(9.7, 10.1)];
    assert!(ids(&lasso(on_pad_edge.clone())).is_empty());
    assert_eq!(ids(&lasso(on_pad_edge.into_iter().rev().collect())), [FOOTPRINT]);
}

#[test]
fn net_sheet_and_ratsnest_queries() {
    let pad = format!("(pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\") (net \"N1\") (uuid \"{PAD}\"))");
    let path = "(path \"/aaaaaaaa-0000-4000-8000-000000000001/bbbbbbbb-0000-4000-8000-000000000001\")";
    let placed = footprint(&format!("{path} {pad}"));
    let engine = board("nets", &format!("{placed}\n{}", track()));
    assert_eq!(ids(&engine.query("board.select_net", &json!({ "net": "N1" })).unwrap()), [TRACK]);
    let sheet = engine.query("board.select_sheet", &json!({ "sheet": "/aaaaaaaa-0000-4000-8000-000000000001" })).unwrap();
    assert_eq!(ids(&sheet), [FOOTPRINT, TRACK]);
    let same = engine.query("board.select_sheet", &json!({ "footprint": FOOTPRINT })).unwrap();
    assert_eq!(ids(&same), ids(&sheet));
    let nets = engine.query("board.nets", &json!({})).unwrap();
    let n1 = nets["nets"].as_array().unwrap().iter().find(|net| net["name"] == "N1").unwrap().clone();
    assert_eq!((n1["pads"].clone(), n1["unconnected"].clone()), (json!(1), json!(1)));
    let edges = engine.query("board.ratsnest", &json!({ "footprint": FOOTPRINT })).unwrap()["edges"].clone();
    let ends: Vec<&str> = ["source", "target"].iter().map(|end| edges[0][end]["id"].as_str().unwrap()).collect();
    assert!(ends.contains(&PAD) && ends.contains(&TRACK), "{edges}");
    let items = engine.query("board.net_items", &json!({ "net": "N1" })).unwrap();
    assert_eq!(items["items"].as_array().unwrap().len(), 2);
}

fn project_with_library() -> Engine {
    project_with_library_and("")
}

pub(super) fn project_with_library_and(extra: &str) -> Engine {
    let dir = crate::test_ref::scratch("pcb-place");
    std::fs::create_dir_all(dir.join("test.pretty")).unwrap();
    std::fs::write(dir.join("p.kicad_pro"), "{}").unwrap();
    std::fs::write(
        dir.join("fp-lib-table"),
        "(fp_lib_table (version 7) (lib (name \"Test\") (type \"KiCad\") (uri \"${KIPRJMOD}/test.pretty\") (options \"\") (descr \"\")))",
    )
    .unwrap();
    std::fs::write(
        dir.join("test.pretty").join("R.kicad_mod"),
        "(footprint \"R\" (version 20241229) (generator \"pcbnew\") (layer \"F.Cu\") \
         (property \"Reference\" \"REF**\" (at 0 -2 0) (layer \"F.SilkS\") (uuid \"dddddddd-0000-4000-8000-000000000001\") \
         (effects (font (size 1 1) (thickness 0.15)))) \
         (property \"Value\" \"R\" (at 0 2 0) (layer \"F.Fab\") (uuid \"dddddddd-0000-4000-8000-000000000002\") \
         (effects (font (size 1 1) (thickness 0.15)))) \
         (pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\") (uuid \"dddddddd-0000-4000-8000-000000000003\")))",
    )
    .unwrap();
    let file = dir.join("p.kicad_pcb");
    let text = crate::pcb::write_board(&crate::pcb::board::Board::default());
    let end = text.trim_end().len() - 1;
    std::fs::write(&file, format!("{}{extra}{}", &text[..end], &text[end..])).unwrap();
    Engine::open(&file).unwrap()
}

#[test]
fn place_footprint_from_library() {
    let mut engine = project_with_library();
    let before = engine.design().render(DocId::Board);
    let place = |engine: &mut Engine, footprint: &str| {
        engine.apply_batch(&[call("board.place_footprint", json!({ "footprint": footprint, "at": [5_000_000, 6_000_000] }))])
    };
    place(&mut engine, "Test:R").unwrap();
    let placed = the_footprint(&engine);
    assert_eq!((placed.pos, placed.pads[0].pos), (V2::new(5_000_000, 6_000_000), V2::new(4_000_000, 6_000_000)));
    assert_eq!(placed.fpid.format(), "Test:R");
    assert_ne!(placed.pads[0].uuid.to_string(), "dddddddd-0000-4000-8000-000000000003");
    assert_eq!(placed.fields[0].text.base.text, "REF**");
    place(&mut engine, "R").unwrap();
    assert_eq!(engine.design().pcb().footprints.len(), 2);
    assert!(place(&mut engine, "Test:C").is_err());
    assert!(place(&mut engine, "Other:R").is_err());
    engine.undo().unwrap();
    engine.undo().unwrap();
    assert_eq!(engine.design().render(DocId::Board), before);
}

#[test]
fn a_placed_footprint_takes_its_reference_value_pad_nets_orientation_and_side_in_one_step() {
    let mut engine = project_with_library_and("(segment (start 0 0) (end 1 0) (width 0.2) (layer \"F.Cu\") (net \"GND\") (uuid \"dddddddd-0000-4000-8000-000000000099\"))");
    let gnd = engine.design().pcb().find_net_by_name("GND").unwrap();
    let args = json!({ "footprint": "Test:R", "at": [5_000_000, 6_000_000], "reference": "R7", "value": "10k", "nets": { "1": "GND" }, "orientation": 90, "side": "back" });
    engine.apply_batch(&[call("board.place_footprint", args)]).unwrap();
    let placed = the_footprint(&engine);
    assert_eq!((placed.reference(), placed.value()), ("R7", "10k"));
    assert_eq!(placed.pads[0].net, gnd);
    assert_eq!(placed.layer, crate::pcb::layer::B_CU);
    assert_eq!(placed.pos, V2::new(5_000_000, 6_000_000));
    assert!((placed.orient.degrees() - 90.0).abs() < 1e-9, "{}", placed.orient.degrees());
    engine.undo().unwrap();
    assert!(engine.design().pcb().footprints.is_empty(), "one undo step");
    let refused = |engine: &mut Engine, nets: Value| format!("{:?}", engine.apply_batch(&[call("board.place_footprint", json!({ "footprint": "Test:R", "at": [0, 0], "nets": nets }))]).unwrap_err());
    assert!(refused(&mut engine, json!({ "1": "VCC" })).contains("the board has no net"));
    assert!(refused(&mut engine, json!({ "9": "GND" })).contains("no pad 9"));
}

fn filled_zone(net: &str, layer: &str, x: i32, uuid: &str) -> String {
    let pts = format!("(pts (xy {x} 20) (xy {} 20) (xy {} 30) (xy {x} 30))", x + 10, x + 10);
    format!(
        "(zone (net \"{net}\") (layer \"{layer}\") (uuid \"{uuid}\") (hatch edge 0.5) (connect_pads (clearance 0.5)) \
         (min_thickness 0.25) (fill yes (thermal_gap 0.5) (thermal_bridge_width 0.5)) (polygon {pts}) \
         (filled_polygon (layer \"{layer}\") {pts}))"
    )
}

fn the_vias(engine: &Engine) -> Vec<crate::pcb::track::Via> {
    let vias = engine.design().pcb().tracks.iter().filter_map(|track| match track {
        BoardTrack::Via(via) => Some(via.clone()),
        BoardTrack::Track(_) => None,
    });
    vias.collect()
}

#[test]
fn add_via_takes_nets_and_splits_tracks() {
    let pad = format!("(pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\") (net \"N2\") (uuid \"{PAD}\"))");
    let zones = [
        filled_zone("N3", "F.Cu", 20, "cccccccc-0000-4000-8000-000000000050"),
        filled_zone("N4", "B.Cu", 25, "cccccccc-0000-4000-8000-000000000051"),
    ];
    let mut engine = board("via", &format!("{}\n{}\n{}\n{}", footprint(&pad), track(), zones[0], zones[1]));
    let before = engine.design().render(DocId::Board);
    let mm = |value: i64| value * 1_000_000;
    let place = |engine: &mut Engine, args: Value| engine.apply_batch(&[call("board.add_via", args)]);
    let last = |engine: &Engine| {
        let via = the_vias(engine).pop().unwrap();
        (engine.design().pcb().net_name(via.net).to_string(), via.is_free)
    };
    place(&mut engine, json!({ "at": [mm(5), 0] })).unwrap();
    let pcb = engine.design().pcb();
    let segments: Vec<(V2, V2)> = pcb.tracks.iter().filter_map(|track| match track {
        BoardTrack::Track(track) => Some((track.start, track.end)),
        BoardTrack::Via(_) => None,
    }).collect();
    assert_eq!(segments, [(V2::new(0, 0), V2::new(5_000_000, 0)), (V2::new(5_000_000, 0), V2::new(10_000_000, 0))]);
    let via = the_vias(&engine).pop().unwrap();
    assert_eq!((via.width(crate::pcb::layer::F_CU), via.padstack.drill.size.x), (600_000, 300_000));
    assert_eq!(last(&engine), ("N1".to_string(), false));
    place(&mut engine, json!({ "at": [mm(10), 0] })).unwrap();
    assert_eq!(engine.design().pcb().tracks.len(), 4);
    place(&mut engine, json!({ "at": [mm(9), mm(10)] })).unwrap();
    assert_eq!(last(&engine), ("N2".to_string(), false));
    place(&mut engine, json!({ "at": [mm(22), mm(25)] })).unwrap();
    assert_eq!(last(&engine), ("N3".to_string(), true));
    place(&mut engine, json!({ "at": [mm(23), mm(25)], "net": "N3" })).unwrap();
    assert_eq!(last(&engine), ("N3".to_string(), true));
    engine.undo().unwrap();
    assert!(place(&mut engine, json!({ "at": [mm(23), mm(25)], "net": "N1" })).is_err());
    assert_eq!(engine.via_zone_nets(V2::new(mm(27) as i32, mm(25) as i32)), ["N3", "N4"]);
    assert!(engine.via_zone_nets(V2::new(mm(22) as i32, mm(25) as i32)).is_empty(), "one zone net: no question");
    assert!(engine.via_zone_nets(V2::new(mm(5) as i32, 0)).is_empty(), "a track gives the net");
    assert!(place(&mut engine, json!({ "at": [mm(27), mm(25)] })).is_err());
    assert!(place(&mut engine, json!({ "at": [mm(27), mm(25)], "net": "N1" })).is_err());
    place(&mut engine, json!({ "at": [mm(27), mm(25)], "net": "N4" })).unwrap();
    assert_eq!(last(&engine), ("N4".to_string(), true));
    assert!(place(&mut engine, json!({ "at": [mm(50), mm(50)], "net": "NOPE" })).is_err());
    place(&mut engine, json!({ "at": [mm(50), mm(50)], "net": "N4" })).unwrap();
    assert_eq!(last(&engine), ("N4".to_string(), true));
    engine.undo().unwrap();
    place(&mut engine, json!({ "at": [mm(50), mm(50)], "diameter": 800_000, "drill": 400_000 })).unwrap();
    let via = the_vias(&engine).pop().unwrap();
    assert_eq!((via.net, via.is_free, via.width(crate::pcb::layer::F_CU), via.padstack.drill.size.x), (0, false, 800_000, 400_000));
    assert!(place(&mut engine, json!({ "at": [mm(60), mm(60)], "diameter": 800_000 })).is_err());
    let refused = place(&mut engine, json!({ "at": [mm(9), mm(10) + 800_000] })).unwrap_err().error.to_string();
    assert!(refused.contains("violates DRC") && refused.contains("pad ") && refused.contains("on F.Cu") && refused.contains("mm short"), "{refused}");
    place(&mut engine, json!({ "at": [mm(9), mm(10) + 800_000], "allow_drc_violations": true })).unwrap();
    engine.undo().unwrap();
    place(&mut engine, json!({ "at": [mm(9), mm(12)] })).unwrap();
    engine.undo().unwrap();
    assert!(place(&mut engine, json!({ "at": [mm(60), mm(60)], "diameter": 400_000, "drill": 400_000 })).is_err());
    for _ in 0..6 {
        engine.undo().unwrap();
    }
    assert_eq!(engine.design().render(DocId::Board), before);
}

fn last_shape(engine: &Engine) -> crate::pcb::shape::Shape {
    match engine.design().pcb().drawings.last().unwrap() {
        Drawing::Shape(shape) => shape.clone(),
        other => panic!("not a shape: {other:?}"),
    }
}

#[test]
fn drawing_commands_follow_the_drawing_tool() {
    let file = crate::test_ref::scratch("pcb-draw").join("b.kicad_pcb");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, crate::pcb::write_board(&crate::pcb::board::Board::default())).unwrap();
    let mut engine = Engine::open(&file).unwrap();
    let before = engine.design().render(DocId::Board);
    let mm = |value: i64| value * 1_000_000;
    let draw = |engine: &mut Engine, command: &str, args: Value| engine.apply_batch(&[call(command, args)]);
    draw(&mut engine, "board.add_line", json!({ "layer": "F.SilkS", "start": [0, 0], "end": [mm(10), 0] })).unwrap();
    let line = last_shape(&engine);
    assert_eq!((line.base.start, line.base.end, line.base.stroke.width), (V2::new(0, 0), V2::new(10_000_000, 0), 100_000));
    assert!(draw(&mut engine, "board.add_line", json!({ "layer": "F.SilkS", "start": [0, 0], "end": [0, 0] })).is_err());
    assert!(draw(&mut engine, "board.add_line", json!({ "layer": "In5.Cu", "start": [0, 0], "end": [mm(1), 0] })).is_err());
    let rect = json!({ "layer": "F.Cu", "start": [mm(10), mm(10)], "end": [0, 0], "width": 250_000 });
    draw(&mut engine, "board.add_rectangle", rect).unwrap();
    let rect = last_shape(&engine);
    assert_eq!((rect.base.start, rect.base.end, rect.base.stroke.width), (V2::new(0, 0), V2::new(10_000_000, 10_000_000), 250_000));
    draw(&mut engine, "board.add_circle", json!({ "layer": "Edge.Cuts", "center": [0, 0], "point": [mm(5), 0] })).unwrap();
    let circle = last_shape(&engine);
    assert_eq!((circle.base.start, circle.base.end, circle.base.stroke.width), (V2::new(0, 0), V2::new(5_000_000, 0), 50_000));
    let arc = |clockwise: bool| json!({ "layer": "F.Fab", "center": [0, 0], "start": [mm(10), 0], "end": [0, mm(10)], "clockwise": clockwise });
    draw(&mut engine, "board.add_arc", arc(true)).unwrap();
    let quarter = last_shape(&engine);
    assert_eq!((quarter.base.start, quarter.base.end), (V2::new(10_000_000, 0), V2::new(0, 10_000_000)));
    assert_eq!(quarter.base.arc_mid(), V2::new(7_071_068, 7_071_068));
    draw(&mut engine, "board.add_arc", arc(false)).unwrap();
    let three_quarters = last_shape(&engine);
    assert_eq!((three_quarters.base.start, three_quarters.base.end), (V2::new(0, 10_000_000), V2::new(10_000_000, 0)));
    assert_eq!(three_quarters.base.arc_mid(), V2::new(-7_071_068, -7_071_068));
    let on_start_ray = json!({ "layer": "F.Fab", "center": [0, 0], "start": [mm(10), 0], "end": [mm(3), 0], "clockwise": true });
    assert!(draw(&mut engine, "board.add_arc", on_start_ray).is_err());
    for _ in 0..5 {
        engine.undo().unwrap();
    }
    assert_eq!(engine.design().render(DocId::Board), before);
}

#[test]
fn add_text_takes_the_layer_defaults_and_cross_references() {
    let mut engine = board("text", &footprint(""));
    let before = engine.design().render(DocId::Board);
    let place = |engine: &mut Engine, layer: &str, text: &str| {
        engine.apply_batch(&[call("board.add_text", json!({ "layer": layer, "at": [1_000_000, 2_000_000], "text": text }))])
    };
    let last_text = |engine: &Engine| match engine.design().pcb().drawings.last().unwrap() {
        Drawing::Text(text) => text.clone(),
        other => panic!("not a text: {other:?}"),
    };
    place(&mut engine, "F.SilkS", "say \"${R1:VALUE}\" and ${R9:VALUE}").unwrap();
    let silk = last_text(&engine);
    assert_eq!(silk.base.text, format!("say {{dblquote}}${{{FOOTPRINT}:VALUE}}{{dblquote}} and ${{R9:VALUE}}"));
    assert_eq!((silk.base.size, silk.base.stroke_width), (V2::new(1_000_000, 1_000_000), 100_000));
    assert_eq!((silk.base.bold, silk.base.italic, silk.base.keep_upright, silk.base.mirrored), (false, false, true, false));
    assert_eq!((silk.base.h_align, silk.base.v_align, silk.base.pos), (crate::pcb::text::HAlign::Left, crate::pcb::text::VAlign::Bottom, V2::new(1_000_000, 2_000_000)));
    place(&mut engine, "B.Cu", "copper").unwrap();
    let copper = last_text(&engine);
    assert_eq!((copper.base.size.x, copper.base.stroke_width, copper.base.bold, copper.base.mirrored), (1_500_000, 300_000, true, true));
    assert!(place(&mut engine, "F.SilkS", " \n ").is_err());
    engine.undo().unwrap();
    engine.undo().unwrap();
    assert_eq!(engine.design().render(DocId::Board), before);
}

#[test]
fn add_text_box_normalizes_the_corners_and_takes_the_layer_defaults() {
    let mut engine = board("text_box", &footprint(""));
    let before = engine.design().render(DocId::Board);
    let args = json!({ "layer": "F.SilkS", "start": [5_000_000, 4_000_000], "end": [1_000_000, 1_000_000], "text": "note ${R1:VALUE}" });
    engine.apply_batch(&[call("board.add_text_box", args)]).unwrap();
    let Drawing::TextBox(text_box) = engine.design().pcb().drawings.last().unwrap().clone() else { panic!("not a text box") };
    assert_eq!((text_box.shape.start, text_box.shape.end), (V2::new(1_000_000, 1_000_000), V2::new(5_000_000, 4_000_000)));
    assert_eq!(text_box.text.text, format!("note ${{{FOOTPRINT}:VALUE}}"));
    assert_eq!((text_box.shape.stroke.width, text_box.text.size, text_box.text.stroke_width), (100_000, V2::new(1_000_000, 1_000_000), 100_000));
    assert_eq!((text_box.text.h_align, text_box.text.v_align), (crate::pcb::text::HAlign::Left, crate::pcb::text::VAlign::Top));
    let same = json!({ "layer": "F.SilkS", "start": [0, 0], "end": [0, 0] });
    assert!(engine.apply_batch(&[call("board.add_text_box", same)]).is_err());
    engine.undo().unwrap();
    assert_eq!(engine.design().render(DocId::Board), before);
}

#[test]
fn add_track_takes_the_start_net_and_width_and_splits() {
    let pad = format!("(pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\") (net \"N2\") (uuid \"{PAD}\"))");
    let mut engine = board("track", &format!("{}\n{}", footprint(&pad), track()));
    let before = engine.design().render(DocId::Board);
    let mm = |value: i32| value * 1_000_000;
    let place = |engine: &mut Engine, command: &str, args: Value| engine.apply_batch(&[call(command, args)]);
    let segment = |engine: &Engine, start: V2, end: V2| {
        let pcb = engine.design().pcb();
        pcb.tracks.iter().find_map(|track| match track {
            BoardTrack::Track(track) if track.start == start && track.end == end => {
                Some((pcb.net_name(track.net).to_string(), track.width))
            }
            _ => None,
        })
    };
    place(&mut engine, "board.add_track", json!({ "layer": "F.Cu", "start": [mm(5), 0], "end": [mm(5), mm(5)] })).unwrap();
    let n1 = Some(("N1".to_string(), 250_000));
    assert_eq!(segment(&engine, V2::new(mm(5), 0), V2::new(mm(5), mm(5))), n1);
    assert_eq!(segment(&engine, V2::new(0, 0), V2::new(mm(5), 0)), n1);
    assert_eq!(segment(&engine, V2::new(mm(5), 0), V2::new(mm(10), 0)), n1);
    place(&mut engine, "board.add_track", json!({ "layer": "F.Cu", "start": [mm(9), mm(10)], "end": [mm(9), mm(15)] })).unwrap();
    assert_eq!(segment(&engine, V2::new(mm(9), mm(10)), V2::new(mm(9), mm(15))), Some(("N2".to_string(), 200_000)));
    place(&mut engine, "board.add_track", json!({ "layer": "F.Cu", "start": [mm(9), mm(15)], "end": [mm(12), mm(15)], "width": 300_000 })).unwrap();
    assert_eq!(segment(&engine, V2::new(mm(9), mm(15)), V2::new(mm(12), mm(15))), Some(("N2".to_string(), 300_000)));
    place(&mut engine, "board.add_track", json!({ "layer": "B.Cu", "start": [mm(30), mm(30)], "end": [mm(35), mm(30)] })).unwrap();
    assert_eq!(segment(&engine, V2::new(mm(30), mm(30)), V2::new(mm(35), mm(30))), Some((String::new(), 200_000)));
    place(&mut engine, "board.add_track_arc", json!({ "layer": "F.Cu", "start": [0, 0], "mid": [-mm(1), mm(1)], "end": [0, mm(2)] })).unwrap();
    let pcb = engine.design().pcb();
    let arc = pcb.tracks.iter().find_map(|track| match track {
        BoardTrack::Track(track) if track.mid.is_some() => Some(track.clone()),
        _ => None,
    });
    assert_eq!(arc.map(|arc| (pcb.net_name(arc.net).to_string(), arc.width)), n1);
    for (command, args) in [
        ("board.add_track", json!({ "layer": "F.SilkS", "start": [0, 0], "end": [mm(1), 0] })),
        ("board.add_track", json!({ "layer": "F.Cu", "start": [0, 0], "end": [0, 0] })),
        ("board.add_track", json!({ "layer": "F.Cu", "start": [0, 0], "end": [mm(1), 0], "width": 0 })),
        ("board.add_track_arc", json!({ "layer": "F.Cu", "start": [0, 0], "mid": [mm(1), 0], "end": [mm(2), 0] })),
    ] {
        assert!(place(&mut engine, command, args).is_err(), "{command} was not refused");
    }
    for _ in 0..5 {
        engine.undo().unwrap();
    }
    assert_eq!(engine.design().render(DocId::Board), before);
}

#[test]
fn add_polygon_closes_and_simplifies_the_outline() {
    let mut engine = board("polygon", &footprint(""));
    let before = engine.design().render(DocId::Board);
    let mm = |value: i64| value * 1_000_000;
    let corners = json!([[mm(5), 0], [mm(10), 0], [mm(10), mm(10)], [mm(10), mm(10)], [0, mm(10)], [0, 0]]);
    let place = |engine: &mut Engine, layer: &str, points: &Value| {
        engine.apply_batch(&[call("board.add_polygon", json!({ "layer": layer, "points": points }))])
    };
    place(&mut engine, "F.SilkS", &corners).unwrap();
    let silk = last_shape(&engine);
    let mut points = silk.base.poly[0][0].points.clone();
    points.sort_by_key(|point| (point.x, point.y));
    let m = 10_000_000;
    assert_eq!(points, [V2::new(0, 0), V2::new(0, m), V2::new(m, 0), V2::new(m, m)]);
    assert!(silk.base.poly[0][0].closed);
    assert_eq!((silk.base.fill, silk.base.stroke.width, silk.base.stroke.style), (FillType::FilledShape, 100_000, LineStyle::Solid));
    place(&mut engine, "Edge.Cuts", &corners).unwrap();
    let edge = last_shape(&engine);
    assert_eq!((edge.base.fill, edge.base.stroke.width), (FillType::NoFill, 50_000));
    assert!(place(&mut engine, "F.SilkS", &json!([[0, 0], [mm(1), 0]])).is_err());
    engine.undo().unwrap();
    engine.undo().unwrap();
    assert_eq!(engine.design().render(DocId::Board), before);
}

#[test]
fn add_bezier_keeps_the_control_points() {
    let mut engine = board("bezier", &footprint(""));
    let points = |end: [i32; 2]| json!({ "layer": "F.Fab", "start": [0, 0], "c1": [0, 1_000_000], "c2": [2_000_000, 1_000_000], "end": end });
    engine.apply_batch(&[call("board.add_bezier", points([2_000_000, 0]))]).unwrap();
    let bezier = last_shape(&engine);
    assert_eq!(bezier.base.shape, crate::pcb::shape::ShapeType::Bezier);
    assert_eq!((bezier.base.bezier_c1, bezier.base.bezier_c2, bezier.base.end), (V2::new(0, 1_000_000), V2::new(2_000_000, 1_000_000), V2::new(2_000_000, 0)));
    assert_eq!((bezier.base.stroke.width, bezier.base.stroke.style), (100_000, LineStyle::Default));
    assert!(engine.apply_batch(&[call("board.add_bezier", points([0, 0]))]).is_err());
}

#[test]
fn add_table_sizes_its_cells_from_the_text_size_and_the_second_corner() {
    let mut engine = board("table", &footprint(""));
    let before = engine.design().render(DocId::Board);
    let mm = |value: i32| value * 1_000_000;
    let args = json!({ "layer": "F.SilkS", "start": [0, 0], "end": [mm(50), mm(12)] });
    let preview = engine.table_preview(&args).unwrap();
    engine.apply_batch(&[call("board.add_table", args)]).unwrap();
    let table = match engine.design().pcb().drawings.last().unwrap() {
        Drawing::Table(table) => table.clone(),
        other => panic!("not a table: {other:?}"),
    };
    assert_eq!((table.col_count, table.row_count(), table.cells.len()), (3, 4, 12));
    assert_eq!((table.col_width(0), table.row_height(0)), (16_666_666, mm(3)));
    assert_eq!(table.cells[0].textbox.shape.start, V2::new(0, 0));
    assert_eq!((table.border_stroke.width, table.separators_stroke.width), (100_000, 100_000));
    assert_eq!(preview.cells.len(), table.cells.len());
    let grid = json!({ "layer": "F.SilkS", "start": [0, 0], "end": [mm(50), mm(12)], "grid": [500_000, 500_000] });
    assert_eq!(engine.table_preview(&grid).unwrap().col_width(0), 16_500_000);
    let small = json!({ "layer": "F.SilkS", "start": [0, 0], "end": [mm(-3), mm(-2)] });
    let small = engine.table_preview(&small).unwrap();
    assert_eq!((small.col_count, small.row_count(), small.col_width(0), small.row_height(0)), (1, 1, mm(5), mm(3)));
    engine.undo().unwrap();
    assert_eq!(engine.design().render(DocId::Board), before);
}

#[test]
fn add_point_places_a_default_size_point_on_the_layer() {
    let mut engine = board("point", &footprint(""));
    let before = engine.design().render(DocId::Board);
    engine.apply_batch(&[call("board.add_point", json!({ "layer": "Cmts.User", "at": [3_000_000, 4_000_000] }))]).unwrap();
    let point = engine.design().pcb().points.last().unwrap().clone();
    assert_eq!((point.pos, point.size, point.locked), (V2::new(3_000_000, 4_000_000), 1_000_000, false));
    assert!(engine.apply_batch(&[call("board.add_point", json!({ "layer": "Nope", "at": [0, 0] }))]).is_err());
    engine.undo().unwrap();
    assert_eq!(engine.design().render(DocId::Board), before);
}

#[test]
fn zone_cutout_and_similar_zone_derive_from_a_source_zone() {
    let zone_id = "cccccccc-0000-4000-8000-000000000050";
    let zone = filled_zone("N3", "F.Cu", 20, zone_id).replace("(uuid ", "(name \"GND\") (priority 2) (uuid ");
    let mut engine = board("zone-derived", &format!("{}
{zone}", footprint("")));
    let before = engine.design().render(DocId::Board);
    let mm = |value: i32| value * 1_000_000;
    let rect = |x0: i32, y0: i32, x1: i32, y1: i32| json!([[mm(x0), mm(y0)], [mm(x1), mm(y0)], [mm(x1), mm(y1)], [mm(x0), mm(y1)]]);
    let place = |engine: &mut Engine, command: &str, args: Value| engine.apply_batch(&[call(command, args)]);
    place(&mut engine, "board.add_zone_similar", json!({ "zone": zone_id, "points": rect(0, 0, 5, 5) })).unwrap();
    let similar = engine.design().pcb().zones.last().unwrap().clone();
    assert_eq!((engine.design().pcb().net_name(similar.net), similar.priority, similar.name.as_str(), similar.is_filled), ("N3", 2, "GND_1", false));
    assert!(similar.is_on_copper_layer());
    place(&mut engine, "board.add_zone_similar", json!({ "zone": similar.uuid.to_string(), "points": rect(0, 0, 5, 5) })).unwrap();
    assert_eq!(engine.design().pcb().zones.last().unwrap().name, "GND_2");
    engine.undo().unwrap();
    engine.undo().unwrap();
    let count = engine.design().pcb().zones.len();
    place(&mut engine, "board.add_zone_cutout", json!({ "zone": zone_id, "points": rect(23, 23, 27, 27) })).unwrap();
    let zones = &engine.design().pcb().zones;
    assert_eq!(zones.len(), count);
    let holed = zones.last().unwrap();
    assert_eq!((holed.outline.len(), holed.is_filled, holed.priority), (2, false, 2));
    let holed_id = holed.uuid;
    place(&mut engine, "board.add_zone_cutout", json!({ "zone": holed_id.to_string(), "points": rect(24, 15, 26, 35) })).unwrap();
    assert_eq!(engine.design().pcb().zones.len(), count + 1);
    assert!(place(&mut engine, "board.add_zone_cutout", json!({ "zone": zone_id, "points": rect(0, 0, 5, 5) })).is_err());
    engine.undo().unwrap();
    engine.undo().unwrap();
    assert_eq!(engine.design().render(DocId::Board), before);
}

#[test]
fn add_zone_settings_cases() {
    let cases: [(&str, fn()); 2] = [("add_zone_and_rule_area_take_the_zone_defaults_and_a_free_priority", || {
                let pad = format!("(pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\") (net \"N2\") (uuid \"{PAD}\"))");
                let zone = filled_zone("N3", "F.Cu", 20, "cccccccc-0000-4000-8000-000000000050");
                let mut engine = board("zone", &format!("{}\n{zone}", footprint(&pad)));
                let before = engine.design().render(DocId::Board);
                let square = json!([[0, 0], [5_000_000, 0], [5_000_000, 5_000_000], [0, 5_000_000]]);
                let place = |engine: &mut Engine, command: &str, args: Value| engine.apply_batch(&[call(command, args)]);
                let last_zone = |engine: &Engine| engine.design().pcb().zones.last().unwrap().clone();
                place(&mut engine, "board.add_zone", json!({ "layer": "F.Cu", "points": square, "net": "N2", "name": "GND fill" })).unwrap();
                let copper = last_zone(&engine);
                assert_eq!((engine.design().pcb().net_name(copper.net), copper.priority, copper.name.as_str()), ("N2", 1, "GND fill"));
                assert_eq!((copper.clearance, copper.min_thickness, copper.hatch_pitch, copper.is_filled, copper.is_rule_area), (500_000, 250_000, 500_000, false, false));
                assert_eq!(copper.outline[0].points.len(), 4);
                place(&mut engine, "board.add_rule_area", json!({ "layer": "F.Cu", "points": square })).unwrap();
                let keepout = last_zone(&engine);
                assert_eq!((keepout.is_rule_area, keepout.priority, keepout.net), (true, 2, 0));
                assert!(keepout.do_not_allow_tracks && keepout.do_not_allow_vias && keepout.do_not_allow_pads && !keepout.do_not_allow_zone_fills);
                assert!(place(&mut engine, "board.add_zone", json!({ "layer": "F.SilkS", "points": square, "net": "N2" })).is_err());
                assert!(place(&mut engine, "board.add_zone", json!({ "layer": "F.Cu", "points": square, "net": "N9" })).is_err());
                place(&mut engine, "board.add_zone", json!({ "layer": "F.SilkS", "points": square })).unwrap();
                assert_eq!((last_zone(&engine).priority, last_zone(&engine).net), (0, 0));
                for _ in 0..3 {
                    engine.undo().unwrap();
                }
                assert_eq!(engine.design().render(DocId::Board), before);
                        }),
        ("add_zone_and_rule_area_take_the_settings_of_the_dialog_in_one_step", || {
                let pad = format!("(pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\") (net \"N2\") (uuid \"{PAD}\"))");
                let mut engine = board("zone_settings", &footprint(&pad));
                let before = engine.design().render(DocId::Board);
                let square = json!([[0, 0], [5_000_000, 0], [5_000_000, 5_000_000], [0, 5_000_000]]);
                let settings = json!({ "name": "Shield", "net": "N2", "clearance": 300_000, "fill_mode": "hatched", "hatch_width": 400_000, "hatch_gap": 800_000, "locked": true });
                engine.apply_batch(&[call("board.add_zone", json!({ "layer": "F.Cu", "points": square, "settings": settings }))]).unwrap();
                let zone = engine.design().pcb().zones.last().unwrap().clone();
                assert_eq!((zone.name.as_str(), engine.design().pcb().net_name(zone.net), zone.clearance, zone.fill_mode, zone.locked), ("Shield", "N2", 300_000, crate::pcb::zone::ZoneFillMode::HatchPattern, true));
                engine.apply_batch(&[call("board.add_rule_area", json!({ "layer": "F.Cu", "points": square, "settings": { "keepout_vias": false, "keepout_zone_fills": true } }))]).unwrap();
                let keepout = engine.design().pcb().zones.last().unwrap().clone();
                assert!(keepout.is_rule_area && !keepout.do_not_allow_vias && keepout.do_not_allow_zone_fills && keepout.do_not_allow_tracks);
                assert!(engine.apply_batch(&[call("board.add_zone", json!({ "layer": "F.Cu", "points": square, "settings": { "clearance": 99_000_000 } }))]).is_err());
                let template = engine.zone_template(crate::pcb::layer::PcbLayerId(0), false).unwrap();
                assert_eq!((template.clearance, template.is_rule_area, template.priority), (500_000, false, 1));
                engine.undo().unwrap();
                engine.undo().unwrap();
                assert_eq!(engine.design().render(DocId::Board), before);
                        }),
    ];
    for (label, case) in cases {
        if let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(case)) {
            panic!("case {label}: {}", payload.downcast_ref::<String>().map_or_else(|| payload.downcast_ref::<&str>().map_or("panic".to_owned(), |m| (*m).to_owned()), Clone::clone));
        }
    }
}

#[test]
fn dimension_commands_take_the_board_defaults() {
    let mut engine = board("dimension", &footprint(""));
    let before = engine.design().render(DocId::Board);
    let mm = |value: i32| value * 1_000_000;
    let place = |engine: &mut Engine, command: &str, args: Value| engine.apply_batch(&[call(command, args)]);
    let last_dimension = |engine: &Engine| match engine.design().pcb().drawings.last().unwrap() {
        Drawing::Dimension(dimension) => (**dimension).clone(),
        other => panic!("not a dimension: {other:?}"),
    };
    let aligned_args = json!({ "layer": "Cmts.User", "start": [0, 0], "end": [mm(10), 0], "height": mm(2) });
    let preview = engine.dimension_preview("board.add_dimension_aligned", &aligned_args).unwrap();
    place(&mut engine, "board.add_dimension_aligned", aligned_args).unwrap();
    let aligned = last_dimension(&engine);
    let mut preview = preview;
    preview.text.uuid = aligned.text.uuid;
    assert_eq!(preview, aligned, "the preview is the dimension that the command commits");
    assert!(engine.dimension_preview("board.add_track", &json!({})).is_err());
    assert!(matches!(aligned.kind, crate::pcb::dimension::DimensionKind::Aligned { height, .. } if height == mm(2)));
    assert!(aligned.text.base.text.contains("10"), "{}", aligned.text.base.text);
    assert_eq!((aligned.line_thickness, aligned.text.base.size.x, aligned.precision, aligned.suppress_zeroes), (100_000, 1_000_000, 4, true));
    place(&mut engine, "board.add_dimension_orthogonal", json!({ "layer": "Cmts.User", "start": [0, 0], "end": [mm(3), mm(4)], "height": mm(1), "vertical": true })).unwrap();
    assert!(last_dimension(&engine).text.base.text.contains('4'), "{}", last_dimension(&engine).text.base.text);
    place(&mut engine, "board.add_dimension_center", json!({ "layer": "Cmts.User", "center": [0, 0], "end": [mm(5), mm(1)] })).unwrap();
    assert_eq!(last_dimension(&engine).end, V2::new(mm(5), 0));
    place(&mut engine, "board.add_dimension_radial", json!({ "layer": "Cmts.User", "center": [0, 0], "end": [mm(3), 0] })).unwrap();
    let radial = last_dimension(&engine);
    assert_eq!(radial.text.base.pos, V2::new(3_000_000 + 3_810_000 + 12_700_000, 0));
    assert!(radial.text.base.text.starts_with("R "), "{}", radial.text.base.text);
    place(&mut engine, "board.add_dimension_leader", json!({ "layer": "Cmts.User", "start": [mm(5), 0], "end": [0, mm(2)] })).unwrap();
    let leader = last_dimension(&engine);
    assert_eq!(leader.text.base.pos, V2::new(-12_700_000, mm(2)), "the text sits beyond the end, away from the start");
    assert_eq!((leader.text.base.text.as_str(), leader.units_format, leader.keep_text_aligned), ("Leader", 0, false));
    place(&mut engine, "board.add_dimension_leader", json!({ "layer": "Cmts.User", "start": [0, 0], "end": [mm(5), 0], "text": "J1" })).unwrap();
    assert_eq!(last_dimension(&engine).text.base.text, "J1");
    assert!(place(&mut engine, "board.add_dimension_aligned", json!({ "layer": "Cmts.User", "start": [0, 0], "end": [0, 0], "height": 0 })).is_err());
    assert_eq!(aligned.arrow_direction, crate::pcb::dimension::ArrowDirection::Outward);
    place(&mut engine, "board.add_dimension_aligned", json!({ "layer": "Cmts.User", "start": [0, 0], "end": [mm(10), 0], "height": mm(2), "arrow_direction": "inward" })).unwrap();
    assert_eq!(last_dimension(&engine).arrow_direction, crate::pcb::dimension::ArrowDirection::Inward);
    assert!(place(&mut engine, "board.add_dimension_aligned", json!({ "layer": "Cmts.User", "start": [0, 0], "end": [mm(10), 0], "height": 0, "arrow_direction": "up" })).is_err());
    for _ in 0..7 {
        engine.undo().unwrap();
    }
    assert_eq!(engine.design().render(DocId::Board), before);
}

#[test]
fn lock_follows_modify_lock_selected() {
    let pad = format!("(pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\") (net \"N1\") (uuid \"{PAD}\"))");
    let mut engine = board("lock", &format!("{}\n{}", footprint(&pad), track()));
    let before = engine.design().render(DocId::Board);
    let lock = |engine: &mut Engine, ids: &[&str], mode: &str| {
        engine.apply_batch(&[call("board_item.lock", json!({ "ids": ids, "mode": mode }))]).unwrap();
    };
    let locks = |engine: &Engine| {
        let pcb = engine.design().pcb();
        let BoardTrack::Track(track) = &pcb.tracks[0] else { panic!("a track") };
        (pcb.footprints[0].locked, pcb.footprints[0].fields[0].text.locked, track.locked)
    };
    lock(&mut engine, &[TRACK], "lock");
    assert_eq!(locks(&engine), (false, false, true));
    lock(&mut engine, &[TRACK, FOOTPRINT], "toggle");
    assert_eq!(locks(&engine), (false, false, false));
    lock(&mut engine, &[FOOTPRINT, "cccccccc-0000-4000-8000-000000000004", PAD], "toggle");
    assert_eq!(locks(&engine), (true, true, false));
    lock(&mut engine, &[FOOTPRINT], "unlock");
    assert_eq!(locks(&engine), (false, false, false));
    for _ in 0..4 {
        engine.undo().unwrap();
    }
    assert_eq!(engine.design().render(DocId::Board), before);
}

#[test]
fn group_takes_items_from_their_groups_and_ungroup_frees_them() {
    let mut engine = chain();
    let before = engine.design().render(DocId::Board);
    let parent = |engine: &Engine, id: &str| engine.design().parent_group(DocId::Board, Kiid::parse(id).unwrap());
    engine.apply_batch(&[call("board_item.group", json!({ "ids": [SEGMENTS[0], SEGMENTS[1]] }))]).unwrap();
    let group = parent(&engine, SEGMENTS[0]).unwrap();
    assert_eq!(parent(&engine, SEGMENTS[1]), Some(group));
    assert_ne!(group.to_string(), GROUP);
    assert!(engine.apply_batch(&[call("board_item.group", json!({ "ids": [SEGMENTS[2]] }))]).is_err());
    engine.apply_batch(&[call("board_item.ungroup", json!({ "ids": [group.to_string(), SEGMENTS[2]] }))]).unwrap();
    assert_eq!((parent(&engine, SEGMENTS[0]), parent(&engine, SEGMENTS[1])), (None, None));
    engine.undo().unwrap();
    engine.undo().unwrap();
    assert_eq!(engine.design().render(DocId::Board), before);
}

pub(super) fn line(id: u32, start: f64, end: f64, y: f64) -> String {
    format!(
        "(gr_line (start {start} {y}) (end {end} {y}) (stroke (width 0.2) (type solid)) (layer \"F.SilkS\") \
         (uuid \"dddddddd-0000-4000-8000-{id:012}\"))"
    )
}

pub(super) fn line_id(id: u32) -> String {
    format!("dddddddd-0000-4000-8000-{id:012}")
}

fn line_start(engine: &Engine, id: u32) -> V2 {
    let id = Kiid::parse(&line_id(id)).unwrap();
    match engine.design().pcb().drawings.iter().find(|drawing| drawing.uuid() == id) {
        Some(Drawing::Shape(shape)) => shape.base.start,
        _ => panic!("no line {id}"),
    }
}

#[test]
fn align_lines_up_on_the_first_locked_or_cursor_item() {
    let lines = [line(1, 0.0, 2.0, 0.0), line(2, 5.0, 7.0, 3.0), line(3, 9.0, 11.0, 6.0)].concat();
    let mut engine = board("align", &lines);
    let ids = json!([line_id(2), line_id(3), line_id(1)]);
    let starts = |engine: &Engine| [1, 2, 3].map(|id| line_start(engine, id).x);
    engine.apply_batch(&[call("board_item.align", json!({ "ids": ids, "edge": "left" }))]).unwrap();
    assert_eq!(starts(&engine), [0, 0, 0]);
    engine.undo().unwrap();
    engine.apply_batch(&[call("board_item.align", json!({ "ids": ids, "edge": "right", "cursor": [6_000_000, 3_000_000] }))]).unwrap();
    assert_eq!(starts(&engine), [5_000_000; 3]);
    engine.undo().unwrap();
    engine.apply_batch(&[call("board_item.lock", json!({ "ids": [line_id(3)], "mode": "lock" }))]).unwrap();
    engine.apply_batch(&[call("board_item.align", json!({ "ids": ids, "edge": "left", "cursor": [1_000_000, 0] }))]).unwrap();
    assert_eq!(starts(&engine), [9_000_000; 3]);
    engine.apply_batch(&[call("board_item.align", json!({ "ids": ids, "edge": "center_y" }))]).unwrap();
    assert_eq!([1, 2, 3].map(|id| line_start(&engine, id).y), [6_000_000; 3]);
}

#[test]
fn align_moves_the_footprint_of_a_pad() {
    let pad = format!("(pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\") (uuid \"{PAD}\"))");
    let mut engine = board("align-pad", &format!("{}{}", footprint(&pad), line(1, 0.0, 2.0, 0.0)));
    engine.apply_batch(&[call("board_item.align", json!({ "ids": [PAD, line_id(1)], "edge": "left" }))]).unwrap();
    assert_eq!(engine.design().pcb().footprints[0].pos, V2::new(1_400_000, 10_000_000));
    assert_eq!(line_start(&engine, 1).x, 0);
}

#[test]
fn free_pads_let_the_position_of_a_pad_and_the_align_tool_move_the_pad_alone() {
    let pad = format!("(pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\") (uuid \"{PAD}\"))");
    let mut engine = board("free-pads", &format!("{}{}", footprint(&pad), line(1, 0.0, 2.0, 0.0)));
    engine.set_free_pads(true);
    engine.apply_batch(&[call("item.set", json!({ "id": PAD, "property": "Position X", "value": 12_000_000 }))]).unwrap();
    assert_eq!((the_footprint(&engine).pos, the_footprint(&engine).pads[0].pos), (V2::new(10_000_000, 10_000_000), V2::new(12_000_000, 10_000_000)));
    engine.undo().unwrap();
    engine.apply_batch(&[call("board_item.align", json!({ "ids": [PAD, line_id(1)], "edge": "left" }))]).unwrap();
    assert_eq!(the_footprint(&engine).pos, V2::new(10_000_000, 10_000_000), "the footprint stays");
    assert_eq!(the_footprint(&engine).pads[0].pos.x, 400_000, "the left edge of the pad lines up with the left edge of the line, which its stroke puts at -0.1 mm");
    engine.set_free_pads(false);
    engine.undo().unwrap();
    engine.apply_batch(&[call("item.set", json!({ "id": PAD, "property": "Position X", "value": 12_000_000 }))]).unwrap();
    assert_eq!(the_footprint(&engine).pos, V2::new(13_000_000, 10_000_000), "with the setting off the footprint moves");
}

#[test]
fn free_pads_let_distribute_move_a_middle_pad_alone_and_without_the_setting_it_refuses_the_pad() {
    let ids = ["aaaaaaaa-0000-4000-8000-0000000000a1", "aaaaaaaa-0000-4000-8000-0000000000a2", "aaaaaaaa-0000-4000-8000-0000000000a3"];
    let pads = [("1", -3, ids[0]), ("2", -2, ids[1]), ("3", 1, ids[2])]
        .map(|(number, x, uuid)| format!("(pad \"{number}\" smd rect (at {x} 0) (size 1 1) (layers \"F.Cu\") (uuid \"{uuid}\"))"))
        .concat();
    let mut engine = board("free-pads-distribute", &footprint(&pads));
    let distribute = call("board_item.distribute", json!({ "ids": ids, "axis": "horizontal", "spacing": "centers" }));
    assert!(engine.apply_batch(std::slice::from_ref(&distribute)).is_err(), "the setting is off");
    engine.set_free_pads(true);
    engine.apply_batch(&[distribute]).unwrap();
    let footprint = the_footprint(&engine);
    assert_eq!(footprint.pos, V2::new(10_000_000, 10_000_000), "the footprint stays");
    assert_eq!(footprint.pads.iter().map(|pad| pad.pos.x).collect::<Vec<_>>(), [7_000_000, 9_000_000, 11_000_000], "the middle pad moved to the middle between the two ends");
}

#[test]
fn distribute_spaces_gaps_or_centres_and_refuses_locked_items() {
    let lines = [line(1, 0.0, 2.0, 0.0), line(2, 1.0, 5.0, 3.0), line(3, 10.0, 16.0, 6.0)].concat();
    let mut engine = board("distribute", &lines);
    let ids = json!([line_id(3), line_id(1), line_id(2)]);
    let distribute = |spacing: &str| call("board_item.distribute", json!({ "ids": ids, "axis": "horizontal", "spacing": spacing }));
    engine.apply_batch(&[distribute("gaps")]).unwrap();
    assert_eq!([1, 2, 3].map(|id| line_start(&engine, id).x), [0, 4_000_000, 10_000_000]);
    engine.undo().unwrap();
    engine.apply_batch(&[distribute("centers")]).unwrap();
    assert_eq!([1, 2, 3].map(|id| line_start(&engine, id).x), [0, 5_000_000, 10_000_000]);
    engine.undo().unwrap();
    let pair = call("board_item.distribute", json!({ "ids": [line_id(1), line_id(2)], "axis": "vertical", "spacing": "gaps" }));
    assert!(engine.apply_batch(&[pair]).is_err());
    engine.apply_batch(&[call("board_item.lock", json!({ "ids": [line_id(1)], "mode": "lock" }))]).unwrap();
    assert!(engine.apply_batch(&[distribute("gaps")]).is_err());
}

#[test]
fn swap_exchanges_positions_sides_orientations_and_layers() {
    let first = "eeeeeeee-0000-4000-8000-000000000001";
    let second = "eeeeeeee-0000-4000-8000-000000000002";
    let footprints = format!(
        "(footprint \"A\" (layer \"F.Cu\") (uuid \"{first}\") (at 10 10 90)) (footprint \"B\" (layer \"B.Cu\") (uuid \"{second}\") (at 20 30))"
    );
    let other = "(gr_line (start 5 5) (end 6 5) (stroke (width 0.2) (type solid)) (layer \"B.SilkS\") (uuid \"dddddddd-0000-4000-8000-000000000009\"))";
    let track = "(segment (start 0 0) (end 1 0) (width 0.25) (layer \"F.Cu\") (uuid \"dddddddd-0000-4000-8000-000000000008\"))";
    let mut engine = board("swap", &format!("{footprints}{}{other}{track}", line(1, 0.0, 2.0, 0.0)));
    engine.apply_batch(&[call("board_item.swap", json!({ "ids": [first, second] }))]).unwrap();
    let state = |engine: &Engine, at: usize| {
        let footprint = &engine.design().pcb().footprints[at];
        (footprint.pos, footprint.layer, footprint.orient.0)
    };
    assert_eq!(state(&engine, 0), (V2::new(20_000_000, 30_000_000), crate::pcb::layer::B_CU, 0.0));
    assert_eq!(state(&engine, 1), (V2::new(10_000_000, 10_000_000), crate::pcb::layer::F_CU, 90.0));
    engine.apply_batch(&[call("board_item.swap", json!({ "ids": [line_id(1), line_id(9), line_id(8)] }))]).unwrap();
    assert_eq!((line_start(&engine, 1), line_start(&engine, 9)), (V2::new(5_000_000, 5_000_000), V2::new(0, 0)));
    let layer = |engine: &Engine, id: u32| {
        let id = Kiid::parse(&line_id(id)).unwrap();
        engine.design().pcb().drawings.iter().find(|drawing| drawing.uuid() == id).unwrap().layer()
    };
    assert_eq!((layer(&engine, 1), layer(&engine, 9)), (crate::pcb::layer::B_SILKS, crate::pcb::layer::F_SILKS));
    assert!(engine.apply_batch(&[call("board_item.swap", json!({ "ids": [line_id(1), line_id(8)] }))]).is_err());
    engine.apply_batch(&[call("board_item.lock", json!({ "ids": [line_id(9)], "mode": "lock" }))]).unwrap();
    assert!(engine.apply_batch(&[call("board_item.swap", json!({ "ids": [line_id(1), line_id(9)] }))]).is_err());
}

#[test]
fn justify_track_width_and_footprint_attribute_edits() {
    let text = "(gr_text \"T\" (at 1 1) (layer \"F.SilkS\") (uuid \"dddddddd-0000-4000-8000-000000000007\") (effects (font (size 1 1) (thickness 0.15))))";
    let track = "(segment (start 0 0) (end 1 0) (width 0.25) (layer \"F.Cu\") (uuid \"dddddddd-0000-4000-8000-000000000008\"))";
    let via = "(via (at 5 5) (size 0.8) (drill 0.4) (layers \"F.Cu\" \"B.Cu\") (uuid \"dddddddd-0000-4000-8000-000000000006\"))";
    let mut engine = board("attributes", &format!("{}{text}{track}{via}", footprint("")));
    let reference = "cccccccc-0000-4000-8000-000000000004";
    engine.apply_batch(&[call("board_item.justify_text", json!({ "ids": [line_id(7), reference, line_id(8)], "justify": "right" }))]).unwrap();
    let pcb = engine.design().pcb();
    let Some(Drawing::Text(text)) = pcb.drawings.first() else { panic!("no text") };
    assert_eq!(text.base.h_align, crate::pcb::text::HAlign::Right);
    assert_eq!(pcb.footprints[0].fields[0].text.base.h_align, crate::pcb::text::HAlign::Right);
    engine.apply_batch(&[call("board_item.change_track_width", json!({ "ids": [line_id(8), line_id(6), FOOTPRINT] }))]).unwrap();
    let pcb = engine.design().pcb();
    let [BoardTrack::Track(track), BoardTrack::Via(via)] = &pcb.tracks[..] else { panic!("a track and a via") };
    assert_eq!(track.width, 200_000);
    assert_eq!((via.padstack.copper_layer(crate::pcb::layer::F_CU).shape.size.x, via.padstack.drill.size.x), (600_000, 300_000));
    let toggle = call("board_item.toggle_footprint_attribute", json!({ "ids": [FOOTPRINT, line_id(8)], "attribute": "exclude_from_bom" }));
    engine.apply_batch(std::slice::from_ref(&toggle)).unwrap();
    assert_ne!(engine.design().pcb().footprints[0].attributes & crate::pcb::footprint::FP_EXCLUDE_FROM_BOM, 0);
    engine.apply_batch(&[toggle]).unwrap();
    assert_eq!(engine.design().pcb().footprints[0].attributes & crate::pcb::footprint::FP_EXCLUDE_FROM_BOM, 0);
    engine.apply_batch(&[call("board_item.lock", json!({ "ids": [line_id(8)], "mode": "lock" }))]).unwrap();
    assert!(engine.apply_batch(&[call("board_item.change_track_width", json!({ "ids": [line_id(8)] }))]).is_err());
}

#[test]
fn move_exact_moves_then_turns_about_the_anchor() {
    let lines = [line(1, 0.0, 2.0, 0.0), line(2, 0.0, 2.0, 4.0)].concat();
    let mut engine = board("move-exact", &lines);
    let end = |engine: &Engine, id: u32| {
        let id = Kiid::parse(&line_id(id)).unwrap();
        match engine.design().pcb().drawings.iter().find(|drawing| drawing.uuid() == id) {
            Some(Drawing::Shape(shape)) => shape.base.end,
            _ => panic!("no line"),
        }
    };
    engine.apply_batch(&[call("board_item.move_exact", json!({ "ids": [line_id(1)], "dx": 1_000_000, "angle": 90.0 }))]).unwrap();
    assert_eq!((line_start(&engine, 1), end(&engine, 1)), (V2::new(1_000_000, 0), V2::new(1_000_000, -2_000_000)));
    engine.undo().unwrap();
    engine.apply_batch(&[call("board_item.move_exact", json!({ "ids": [line_id(1)], "angle": 90.0, "anchor": "point", "anchor_x": 1_000_000, "anchor_y": 0 }))]).unwrap();
    assert_eq!((line_start(&engine, 1), end(&engine, 1)), (V2::new(1_000_000, 1_000_000), V2::new(1_000_000, -1_000_000)), "a turn of 90 degrees about the local origin (1 mm, 0)");
    engine.undo().unwrap();
    engine.apply_batch(&[call("board_item.move_exact", json!({ "ids": [line_id(1), line_id(2)], "angle": 180.0 }))]).unwrap();
    assert_eq!((line_start(&engine, 1), end(&engine, 2)), (V2::new(2_000_000, 4_000_000), V2::new(0, 0)));
    engine.apply_batch(&[call("board_item.lock", json!({ "ids": [line_id(2)], "mode": "lock" }))]).unwrap();
    assert!(engine.apply_batch(&[call("board_item.move_exact", json!({ "ids": [line_id(1), line_id(2)], "dx": 5 }))]).is_err());
}

#[test]
fn a_locked_group_saves_its_members_locked() {
    let lines = [line(1, 0.0, 2.0, 0.0), line(2, 0.0, 2.0, 4.0)].concat();
    let mut engine = board("group-lock", &lines);
    engine.apply_batch(&[call("board_item.lock", json!({ "ids": [line_id(1)], "mode": "lock" }))]).unwrap();
    engine.apply_batch(&[call("board_item.group", json!({ "ids": [line_id(1), line_id(2)] }))]).unwrap();
    assert_eq!(engine.design().render(DocId::Board).matches("(locked yes)").count(), 3);
    engine.apply_batch(&[call("board_item.ungroup", json!({ "ids": [engine.design().pcb().groups[0].uuid.to_string()] }))]).unwrap();
    assert_eq!(engine.design().render(DocId::Board).matches("(locked yes)").count(), 1);
}

#[test]
fn locking_a_group_locks_its_members() {
    let lines = [line(1, 0.0, 2.0, 0.0), line(2, 0.0, 2.0, 4.0)].concat();
    let mut engine = board("group-members-lock", &lines);
    engine.apply_batch(&[call("board_item.group", json!({ "ids": [line_id(1), line_id(2)] }))]).unwrap();
    let group = engine.design().pcb().groups[0].uuid.to_string();
    let locks = |engine: &Engine| {
        let pcb = engine.design().pcb();
        let shapes = pcb.drawings.iter().map(|drawing| matches!(drawing, Drawing::Shape(shape) if shape.locked));
        (pcb.groups[0].locked, shapes.collect::<Vec<_>>())
    };
    engine.apply_batch(&[call("board_item.lock", json!({ "ids": [group], "mode": "lock" }))]).unwrap();
    assert_eq!(locks(&engine), (true, vec![true, true]));
    engine.apply_batch(&[call("item.set", json!({ "id": group, "property": "Locked", "value": false }))]).unwrap();
    assert_eq!(locks(&engine), (false, vec![false, false]));
    engine.undo().unwrap();
    assert_eq!(locks(&engine), (true, vec![true, true]));
}

#[test]
fn item_properties_lists_a_footprint_child() {
    let pad = format!("(pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\") (net \"N1\") (uuid \"{PAD}\"))");
    let engine = board("child-properties", &footprint(&pad));
    let listed = engine.query("item.properties", &json!({ "id": PAD })).unwrap();
    assert_eq!(listed["kind"], json!("pad"));
    let property = |name: &str| listed["properties"].as_array().unwrap().iter().find(|property| property["name"] == name).cloned().unwrap();
    assert_eq!((property("Position X")["value"].clone(), property("Position X")["writable"].clone()), (json!(9_000_000), json!(true)));
}

#[test]
fn edit_text_graphics_scope_cases() {
    let cases: [(&str, fn()); 4] = [("edit_text_and_graphics_sets_values_by_scope_and_filter_and_falls_back_to_the_layer_defaults", || {
                let text = "(gr_text \"A\" (at 0 0) (layer \"F.SilkS\") (uuid \"cccccccc-0000-4000-8000-000000000031\") (effects (font (size 2 2) (thickness 0.3))))";
                let other = "(gr_text \"B\" (at 5 5) (layer \"F.Fab\") (uuid \"cccccccc-0000-4000-8000-000000000032\") (effects (font (size 2 2) (thickness 0.3))))";
                let line = "(gr_line (start 0 0) (end 5 0) (stroke (width 0.5) (type solid)) (layer \"F.SilkS\") (uuid \"cccccccc-0000-4000-8000-000000000033\"))";
                let mut engine = board("global-edit", &footprint(""));
                for item in [text, other, line] {
                    engine.apply_batch(&[call("item.add", json!({ "document": "b.kicad_pcb", "text": item }))]).unwrap();
                }
                let size_of = |engine: &Engine, at: usize| match &engine.design().pcb().drawings[at] {
                    Drawing::Text(text) => (text.base.size, text.base.stroke_width),
                    other => panic!("not a text: {other:?}"),
                };
                let width_of = |engine: &Engine| match &engine.design().pcb().drawings[2] {
                    Drawing::Shape(shape) => shape.base.stroke.width,
                    other => panic!("not a shape: {other:?}"),
                };
                let reference = |engine: &Engine| the_footprint(engine).fields.iter().find(|field| field.id == crate::pcb::text::FieldId::Reference).map(|field| field.text.base.size).unwrap();
                engine
                    .apply_batch(&[call(
                        "board.edit_text_and_graphics",
                        json!({ "references": false, "values": false, "other_fields": false, "filter_layer": "F.SilkS", "text_width": 1_200_000, "thickness": 150_000, "line_width": 200_000 }),
                    )])
                    .unwrap();
                assert_eq!(size_of(&engine, 0), (V2::new(1_200_000, 2_000_000), 150_000), "the silk text takes the width and the thickness");
                assert_eq!(size_of(&engine, 1), (V2::new(2_000_000, 2_000_000), 300_000), "the fab text is outside the layer filter");
                assert_eq!(width_of(&engine), 200_000);
                assert_eq!(reference(&engine), V2::new(1_000_000, 1_000_000), "the reference is outside the scope");
                engine.apply_batch(&[call("board.edit_text_and_graphics", json!({ "board_text": false, "filter_reference": "Q*", "text_height": 3_000_000 }))]).unwrap();
                assert_eq!(reference(&engine), V2::new(1_000_000, 1_000_000), "no footprint matches Q*");
                engine.apply_batch(&[call("board.edit_text_and_graphics", json!({ "board_text": false, "filter_reference": "R*", "text_height": 3_000_000, "bold": true }))]).unwrap();
                assert_eq!(reference(&engine).y, 3_000_000);
                assert!(engine.apply_batch(&[call("board.edit_text_and_graphics", json!({ "text_height": 10 }))]).is_err(), "a text height under the minimum is refused");
                engine.apply_batch(&[call("board.edit_text_and_graphics", json!({ "action": "defaults", "references": false, "values": false, "other_fields": false }))]).unwrap();
                assert_eq!(size_of(&engine, 0), (V2::new(1_000_000, 1_000_000), 100_000), "silk defaults of the board setup");
                assert_eq!(size_of(&engine, 1), (V2::new(1_000_000, 1_000_000), 150_000), "fab defaults of the board setup");
                assert_eq!(width_of(&engine), 100_000);
                        }),
        ("edit_text_and_graphics_sets_and_resets_the_text_size_of_a_text_box", || {
                let text_box = "(gr_text_box \"T\" (start 0 0) (end 10 5) (layer \"F.SilkS\") (effects (font (size 2 2) (thickness 0.3))) (stroke (width 0.2) (type solid)) (uuid \"cccccccc-0000-4000-8000-000000000041\"))";
                let mut engine = board("global-edit-box", &footprint(""));
                engine.apply_batch(&[call("item.add", json!({ "document": "b.kicad_pcb", "text": text_box }))]).unwrap();
                let size = |engine: &Engine| match &engine.design().pcb().drawings[0] {
                    Drawing::TextBox(text_box) => text_box.text.size,
                    other => panic!("not a text box: {other:?}"),
                };
                engine.apply_batch(&[call("board.edit_text_and_graphics", json!({ "references": false, "values": false, "other_fields": false, "text_width": 1_500_000, "text_height": 1_800_000 }))]).unwrap();
                assert_eq!(size(&engine), V2::new(1_500_000, 1_800_000), "the text box takes the text size");
                engine.apply_batch(&[call("board.edit_text_and_graphics", json!({ "action": "defaults", "references": false, "values": false, "other_fields": false }))]).unwrap();
                assert_eq!(size(&engine), V2::new(1_000_000, 1_000_000), "the text box takes the silk default size of the board setup");
                        }),
        ("edit_text_and_graphics_sets_the_text_size_of_table_cells_with_the_board_text", || {
                let mut engine = board("global-edit-table", &footprint(""));
                let mm = |value: i32| value * 1_000_000;
                engine.apply_batch(&[call("board.add_table", json!({ "layer": "F.SilkS", "start": [0, 0], "end": [mm(50), mm(12)] }))]).unwrap();
                let sizes = |engine: &Engine| match engine.design().pcb().drawings.last().unwrap() {
                    Drawing::Table(table) => table.cells.iter().map(|cell| cell.textbox.text.size).collect::<Vec<_>>(),
                    other => panic!("not a table: {other:?}"),
                };
                let args = |board_text: bool| json!({ "references": false, "values": false, "other_fields": false, "board_text": board_text, "text_width": 1_400_000, "text_height": 1_600_000 });
                engine.apply_batch(&[call("board.edit_text_and_graphics", args(false))]).unwrap();
                assert!(sizes(&engine).iter().all(|size| *size != V2::new(1_400_000, 1_600_000)), "board text is out of the scope");
                engine.apply_batch(&[call("board.edit_text_and_graphics", args(true))]).unwrap();
                assert!(sizes(&engine).iter().all(|size| *size == V2::new(1_400_000, 1_600_000)), "{:?}", sizes(&engine));
                        }),
        ("edit_text_and_graphics_sets_the_text_size_of_barcodes_with_the_graphics_and_moves_them_to_a_layer", || {
                let mut engine = board("global-edit-barcode", &footprint(""));
                engine.apply_batch(&[call("board.add_barcode", json!({ "layer": "F.SilkS", "at": [0, 0], "text": "ABC" }))]).unwrap();
                let barcode = |engine: &Engine| match engine.design().pcb().drawings.last().unwrap() {
                    Drawing::Barcode(barcode) => (barcode.text_size, barcode.layer),
                    other => panic!("not a barcode: {other:?}"),
                };
                let args = |graphics: bool| json!({ "references": false, "values": false, "other_fields": false, "board_graphics": graphics, "text_height": 2_200_000, "layer": "F.Fab" });
                engine.apply_batch(&[call("board.edit_text_and_graphics", args(false))]).unwrap();
                assert_ne!(barcode(&engine).0, 2_200_000, "board graphics are out of the scope");
                engine.apply_batch(&[call("board.edit_text_and_graphics", args(true))]).unwrap();
                let (size, layer) = barcode(&engine);
                assert_eq!(size, 2_200_000);
                assert_eq!(layer, crate::pcb::layer::F_FAB);
                engine.apply_batch(&[call("board.edit_text_and_graphics", json!({ "action": "defaults", "references": false, "values": false, "other_fields": false }))]).unwrap();
                assert_eq!(barcode(&engine).0, 1_000_000, "the barcode takes the fab default text height of the board setup");
                        }),
    ];
    for (label, case) in cases {
        if let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(case)) {
            panic!("case {label}: {}", payload.downcast_ref::<String>().map_or_else(|| payload.downcast_ref::<&str>().map_or("panic".to_owned(), |m| (*m).to_owned()), Clone::clone));
        }
    }
}

#[test]
fn edit_text_and_graphics_resets_a_dimension_to_the_measurement_defaults_of_the_board_setup() {
    let mut engine = board_with_project("global-edit-dimension", &footprint(""));
    engine.apply_batch(&[call("board.add_dimension_aligned", json!({ "layer": "F.SilkS", "start": [0, 0], "end": [10_000_000, 0], "height": 2_000_000 }))]).unwrap();
    engine.apply_batch(&[call("board_defaults.set", json!({ "dimension_precision": 2, "dimension_units_format": 2 }))]).unwrap();
    let measured = |engine: &Engine| match engine.design().pcb().drawings.last().unwrap() {
        Drawing::Dimension(dimension) => (dimension.precision, dimension.units_format),
        other => panic!("not a dimension: {other:?}"),
    };
    assert_ne!(measured(&engine), (2, 2));
    engine.apply_batch(&[call("board.edit_text_and_graphics", json!({ "action": "defaults", "references": false, "values": false, "other_fields": false, "board_dimensions": true }))]).unwrap();
    assert_eq!(measured(&engine), (2, 2), "the dimension takes the precision and the units format of the board setup");
}

#[test]
fn edit_text_and_graphics_centers_the_text_of_a_footprint_on_the_footprint() {
    let pad = format!("(pad \"1\" smd rect (at -2 0) (size 1 1) (layers \"F.Cu\") (net \"N1\") (uuid \"{PAD}\"))");
    let mut engine = board("global-edit-center", &footprint(&pad));
    let position = |engine: &Engine| the_footprint(engine).fields.iter().find(|field| field.id == crate::pcb::text::FieldId::Reference).map(|field| field.text.base.pos).unwrap();
    let before = position(&engine);
    engine.apply_batch(&[call("board.edit_text_and_graphics", json!({ "values": false, "other_fields": false, "center_on_footprint": true }))]).unwrap();
    let centre = crate::pcb::item_bbox::footprint_bbox(engine.design().pcb(), the_footprint(&engine), false).unwrap().center();
    assert_eq!(position(&engine), centre, "the reference is on the centre of the footprint");
    assert_ne!(position(&engine), before);
    engine.undo().unwrap();
    assert_eq!(position(&engine), before);
}

#[test]
fn delete_items_removes_by_kind_state_and_layer() {
    let line = |layer: &str, locked: &str, uuid: &str| format!("(gr_line (start 0 0) (end 5 0) (stroke (width 0.1) (type solid)) (layer \"{layer}\") {locked} (uuid \"cccccccc-0000-4000-8000-0000000000{uuid}\"))");
    let text = "(gr_text \"A\" (at 0 0) (layer \"F.SilkS\") (uuid \"cccccccc-0000-4000-8000-000000000041\") (effects (font (size 1 1) (thickness 0.15))))";
    let build = || {
        let mut engine = board("global-delete", &footprint(""));
        for item in [track(), line("F.SilkS", "", "42"), line("F.SilkS", "(locked yes)", "43"), line("B.SilkS", "", "44"), line("Edge.Cuts", "", "45"), text.to_string()] {
            engine.apply_batch(&[call("item.add", json!({ "document": "b.kicad_pcb", "text": item }))]).unwrap();
        }
        engine
    };
    let counts = |engine: &Engine| {
        let board = engine.design().pcb();
        (board.drawings.len(), board.tracks.len(), board.footprints.len())
    };
    let run = |engine: &mut Engine, args: Value| engine.apply_batch(&[call("board.delete_items", args)]).unwrap();
    let mut engine = build();
    assert_eq!(counts(&engine), (5, 1, 1));
    run(&mut engine, json!({}));
    assert_eq!(counts(&engine), (5, 1, 1), "nothing is chosen");
    run(&mut engine, json!({ "graphics": true }));
    assert_eq!(counts(&engine), (3, 1, 1), "the unlocked graphics go; the locked one, the board edge and the text stay");
    run(&mut engine, json!({ "graphics": true, "locked_graphics": true, "board_edges": true }));
    assert_eq!(counts(&engine), (1, 1, 1), "only the text is left");
    let mut engine = build();
    run(&mut engine, json!({ "graphics": true, "layer": "B.SilkS" }));
    assert_eq!(counts(&engine), (4, 1, 1), "one layer");
    run(&mut engine, json!({ "tracks": true, "footprints": true, "layer": "B.Cu" }));
    assert_eq!(counts(&engine), (4, 1, 1), "the track and the footprint are on F.Cu");
    run(&mut engine, json!({ "text": true, "graphics": true, "locked_graphics": true, "board_edges": true }));
    assert_eq!(counts(&engine).0, 1, "every shape went and the text stays: graphics win over text, as in KiCad");
    run(&mut engine, json!({ "tracks": true, "footprints": true }));
    assert_eq!(counts(&engine), (1, 0, 0));
    run(&mut engine, json!({ "all": true }));
    assert_eq!(counts(&engine), (0, 0, 0));
    engine.undo().unwrap();
    assert_eq!(counts(&engine), (1, 0, 0));
}

#[test]
fn swap_layers_moves_tracks_zones_and_drawings_of_the_board_between_copper_layers() {
    let text = "(gr_text \"A\" (at 0 0) (layer \"F.Cu\") (uuid \"cccccccc-0000-4000-8000-000000000051\") (effects (font (size 1 1) (thickness 0.15))))";
    let silk = "(gr_text \"S\" (at 0 0) (layer \"F.SilkS\") (uuid \"cccccccc-0000-4000-8000-000000000052\") (effects (font (size 1 1) (thickness 0.15))))";
    let mut engine = board("swap-layers", &footprint(""));
    for item in [track(), text.to_string(), silk.to_string()] {
        engine.apply_batch(&[call("item.add", json!({ "document": "b.kicad_pcb", "text": item }))]).unwrap();
    }
    let layers = |engine: &Engine| {
        let board = engine.design().pcb();
        let BoardTrack::Track(track) = &board.tracks[0] else { panic!("a track") };
        (track.layer, board.drawings[0].layer(), board.drawings[1].layer())
    };
    let before = layers(&engine);
    assert_eq!((before.0, before.1), (crate::pcb::layer::F_CU, crate::pcb::layer::F_CU));
    engine.apply_batch(&[call("board.swap_layers", json!({ "map": { "F.Cu": "B.Cu", "B.Cu": "F.Cu" } }))]).unwrap();
    assert_eq!(layers(&engine), (crate::pcb::layer::B_CU, crate::pcb::layer::B_CU, crate::pcb::layer::F_SILKS), "copper items move and the silk text stays");
    assert!(engine.apply_batch(&[call("board.swap_layers", json!({ "map": { "F.Cu": "F.SilkS" } }))]).is_err(), "a destination that is not copper is refused");
    assert!(engine.apply_batch(&[call("board.swap_layers", json!({ "map": { "In1.Cu": "F.Cu" } }))]).is_err(), "a layer that the board does not have is refused");
    engine.undo().unwrap();
    assert_eq!(layers(&engine), before);
}

#[test]
fn edit_tracks_and_vias_sets_widths_and_via_sizes_by_scope_and_filter() {
    let via = "(via (at 5 5) (size 0.8) (drill 0.4) (layers \"F.Cu\" \"B.Cu\") (net \"N1\") (uuid \"cccccccc-0000-4000-8000-000000000061\"))";
    let second = "(segment (start 0 1) (end 10 1) (width 0.3) (layer \"B.Cu\") (net \"N1\") (uuid \"cccccccc-0000-4000-8000-000000000062\"))";
    let mut engine = board("global-tracks", &footprint(""));
    for item in [track(), via.to_string(), second.to_string()] {
        engine.apply_batch(&[call("item.add", json!({ "document": "b.kicad_pcb", "text": item }))]).unwrap();
    }
    let state = |engine: &Engine| {
        let board = engine.design().pcb();
        let width = |at: usize| match &board.tracks[at] {
            BoardTrack::Track(track) => (track.width, track.layer),
            BoardTrack::Via(_) => panic!("a track"),
        };
        let BoardTrack::Via(via) = &board.tracks[1] else { panic!("a via") };
        (width(0), width(2), via.padstack.copper_layer(crate::pcb::layer::F_CU).shape.size.x, via.padstack.drill.size.x, via.padstack.unconnected_layer_mode)
    };
    let run = |engine: &mut Engine, args: Value| engine.apply_batch(&[call("board.edit_tracks_and_vias", args)]);
    run(&mut engine, json!({ "tracks": true, "through_vias": false, "filter_track_width": 250_000, "track_width": 400_000 })).unwrap();
    let after = state(&engine);
    assert_eq!((after.0.0, after.1.0, after.2), (400_000, 300_000, 800_000), "only the track of the filtered width changed");
    run(&mut engine, json!({ "tracks": false, "via_diameter": 700_000, "via_drill": 350_000, "annular_rings": "start_and_end_only" })).unwrap();
    let after = state(&engine);
    assert_eq!((after.2, after.3, after.4), (700_000, 350_000, crate::pcb::padstack::UnconnectedLayerMode::StartEndOnly));
    run(&mut engine, json!({ "through_vias": false, "filter_layer": "B.Cu", "track_width": 500_000, "layer": "F.Cu" })).unwrap();
    let after = state(&engine);
    assert_eq!((after.1, after.0.1), ((500_000, crate::pcb::layer::F_CU), crate::pcb::layer::F_CU), "the B.Cu track changed and moved to F.Cu");
    assert!(run(&mut engine, json!({ "filter_net": "NOPE" })).is_err());
    assert!(run(&mut engine, json!({ "layer": "F.SilkS" })).is_err(), "a track moves to a copper layer only");
    let preset = |engine: &Engine| match &engine.design().pcb().tracks[1] {
        BoardTrack::Via(via) => crate::pcb::via_protection::preset_of(via),
        BoardTrack::Track(_) => panic!("a via"),
    };
    run(&mut engine, json!({ "tracks": false, "protection": "ib" })).unwrap();
    assert_eq!(preset(&engine), "ib", "the via takes the IPC-4761 preset");
    run(&mut engine, json!({ "tracks": false, "action": "netclass", "protection": "none" })).unwrap();
    assert_eq!(preset(&engine), "ib", "a net class action leaves the protection alone");
    assert!(run(&mut engine, json!({ "protection": "nonsense" })).is_err());
}

#[test]
fn remove_unused_pad_layers_sets_the_mode_of_through_hole_pads_and_restores_it() {
    use crate::pcb::padstack::UnconnectedLayerMode as Mode;
    let pad = "(pad \"1\" thru_hole circle (at 0 0) (size 1.6 1.6) (drill 0.8) (layers \"*.Cu\" \"*.Mask\") (uuid \"cccccccc-0000-4000-8000-000000000071\"))";
    let smd = "(pad \"2\" smd rect (at 2 0) (size 1 1) (layers \"F.Cu\" \"F.Mask\") (uuid \"cccccccc-0000-4000-8000-000000000072\"))";
    let mut engine = board("unused-pads", &footprint(&format!("{pad} {smd}")));
    let modes = |engine: &Engine| the_footprint(engine).pads.iter().map(|pad| pad.padstack.unconnected_layer_mode).collect::<Vec<_>>();
    let run = |engine: &mut Engine, args: Value| engine.apply_batch(&[call("board.remove_unused_pad_layers", args)]).unwrap();
    let before = modes(&engine);
    run(&mut engine, json!({}));
    assert_eq!(modes(&engine), [Mode::RemoveExceptStartAndEnd, before[1]], "the through-hole pad keeps its external layers, the SMD pad stays");
    run(&mut engine, json!({ "preserve_external": false }));
    assert_eq!(modes(&engine)[0], Mode::RemoveAll);
    run(&mut engine, json!({ "pads": false, "action": "remove" }));
    assert_eq!(modes(&engine)[0], Mode::RemoveAll, "pads are out of the scope");
    run(&mut engine, json!({ "action": "restore" }));
    assert_eq!(modes(&engine)[0], Mode::KeepAll);
    run(&mut engine, json!({ "selection": ["cccccccc-0000-4000-8000-000000000099"] }));
    assert_eq!(modes(&engine)[0], Mode::KeepAll, "a selection that holds no pad changes nothing");
}

#[test]
fn edit_zone_sets_the_dialog_values_checks_them_and_is_one_undo_step() {
    use crate::pcb::layer::{B_CU, F_CU, Lset};
    use crate::pcb::zone::{CornerSmoothing, HatchStyle, ZoneConnection, ZoneFillMode};
    const ZONE: &str = "cccccccc-0000-4000-8000-000000000060";
    let pad = format!("(pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\") (net \"N2\") (uuid \"{PAD}\"))");
    let mut engine = board("edit-zone", &format!("{}\n{}", footprint(&pad), filled_zone("N3", "F.Cu", 20, ZONE)));
    let before = engine.design().render(DocId::Board);
    let edit = |engine: &mut Engine, args: Value| {
        let mut args = args;
        args["selection"] = json!([ZONE]);
        engine.apply_batch(&[call("board.edit_zone", args)])
    };
    let zone = |engine: &Engine| engine.design().pcb().zones[0].clone();
    edit(
        &mut engine,
        json!({
            "layers": ["F.Cu", "B.Cu"], "name": "Ground", "net": "N2", "locked": true, "fill_mode": "hatched", "hatch_width": 1_000_000, "hatch_gap": 1_500_000,
            "clearance": 300_000, "min_width": 200_000, "pad_connection": "full", "spoke_width": 400_000, "island_removal": "area", "min_island_area": 2.0,
            "corner_smoothing": "fillet", "corner_radius": 800_000, "outline_style": "full", "outline_hatch_pitch": 1_000_000,
        }),
    )
    .unwrap();
    let edited = zone(&engine);
    assert_eq!((edited.layers, edited.name.as_str(), engine.design().pcb().net_name(edited.net), edited.locked), (Lset::of(&[F_CU, B_CU]), "Ground", "N2", true));
    assert_eq!((edited.fill_mode, edited.pad_connection, edited.corner_smoothing), (ZoneFillMode::HatchPattern, ZoneConnection::Full, CornerSmoothing::Fillet));
    assert_eq!((edited.clearance, edited.min_thickness, edited.thermal_spoke_width, edited.corner_radius, edited.hatch_pitch), (300_000, 200_000, 400_000, 800_000, 1_000_000));
    assert_eq!((edited.hatch_style, edited.min_island_area), (HatchStyle::DiagonalFull, 2_000_000_000_000));
    edit(&mut engine, json!({ "corner_smoothing": "none" })).unwrap();
    assert_eq!(zone(&engine).corner_radius, 0, "no smoothing has no radius");
    for bad in [
        json!({ "layers": [] }),
        json!({ "layers": ["Nowhere"] }),
        json!({ "net": "N9" }),
        json!({ "clearance": 26_000_000 }),
        json!({ "min_width": 10_000 }),
        json!({ "spoke_width": 100_000 }),
        json!({ "hatch_gap": 100_000 }),
        json!({ "outline_hatch_pitch": 50_000 }),
    ] {
        assert!(edit(&mut engine, bad.clone()).is_err(), "{bad} is refused");
    }
    engine.undo().unwrap();
    engine.undo().unwrap();
    assert_eq!(engine.design().render(DocId::Board), before);
}

#[test]
fn edit_zone_normalizes_the_hatch_orientation_to_the_half_turn_around_zero() {
    const ZONE: &str = "cccccccc-0000-4000-8000-000000000062";
    let mut engine = board("edit-zone-orientation", &filled_zone("N3", "F.Cu", 20, ZONE));
    for (given, kept) in [(270.0, -90.0), (-180.0, 180.0), (180.0, 180.0), (725.0, 5.0), (45.0, 45.0)] {
        engine.apply_batch(&[call("board.edit_zone", json!({ "selection": [ZONE], "hatch_orientation": given }))]).unwrap();
        assert_eq!(engine.design().pcb().zones[0].hatch_orientation, kept, "{given}");
    }
}

#[test]
fn edit_zone_sets_the_hatch_offsets_of_the_layers_and_clears_the_layers_it_does_not_name() {
    use crate::geom::V2;
    use crate::pcb::layer::{B_CU, F_CU};
    const ZONE: &str = "cccccccc-0000-4000-8000-000000000061";
    let mut engine = board("edit-zone-offsets", &filled_zone("N3", "F.Cu", 20, ZONE));
    let edit = |engine: &mut Engine, args: Value| {
        let mut args = args;
        args["selection"] = json!([ZONE]);
        engine.apply_batch(&[call("board.edit_zone", args)])
    };
    let offsets = |engine: &Engine| engine.design().pcb().zones[0].layer_properties.clone();
    edit(&mut engine, json!({ "layers": ["F.Cu", "B.Cu"], "fill_mode": "hatched", "hatch_offsets": { "F.Cu": [100_000, 200_000], "B.Cu": [0, 50_000] } })).unwrap();
    assert_eq!(offsets(&engine).get(&F_CU), Some(&Some(V2::new(100_000, 200_000))));
    assert_eq!(offsets(&engine).get(&B_CU), Some(&Some(V2::new(0, 50_000))));
    edit(&mut engine, json!({ "hatch_offsets": { "F.Cu": [5, 6] } })).unwrap();
    assert_eq!((offsets(&engine).get(&F_CU).cloned(), offsets(&engine).get(&B_CU).cloned()), (Some(Some(V2::new(5, 6))), Some(None)), "the layer that the table no longer names loses its offset");
    for bad in [json!({ "hatch_offsets": { "Nowhere": [0, 0] } }), json!({ "hatch_offsets": { "F.SilkS": [0, 0] } }), json!({ "hatch_offsets": { "F.Cu": [1] } }), json!({ "hatch_offsets": [1, 2] })] {
        assert!(edit(&mut engine, bad.clone()).is_err(), "{bad} is refused");
    }
}

#[test]
fn board_tables_are_sized_to_their_text_and_start_at_the_point() {
    let mut engine = board("boardtables", &footprint(""));
    let before = engine.design().render(DocId::Board);
    let at = [10_000_000, 20_000_000];
    let last_table = |engine: &Engine| match engine.design().pcb().drawings.last().unwrap() {
        Drawing::Table(table) => table.clone(),
        other => panic!("not a table: {other:?}"),
    };
    let args = json!({ "layer": "Cmts.User", "at": at });
    assert_eq!(engine.board_table_preview("board.add_board_characteristics", &args).unwrap().cells.len(), 28);
    engine.apply_batch(&[call("board.add_board_characteristics", args.clone())]).unwrap();
    let characteristics = last_table(&engine);
    assert_eq!((characteristics.col_count, characteristics.cells.len() % 4), (4, 0));
    let header = &characteristics.cells[0];
    assert_eq!((header.textbox.text.text.as_str(), header.col_span, header.textbox.shape.start), ("BOARD CHARACTERISTICS", 4, V2::new(10_000_000, 20_000_000)));
    assert_eq!(characteristics.cells[4].textbox.text.text, "Copper layer count: ");
    assert!(characteristics.cells[5].textbox.text.text.parse::<i32>().is_ok());
    assert!(characteristics.cells[7].textbox.text.text.ends_with(" mm"), "{}", characteristics.cells[7].textbox.text.text);
    assert!((0..4).all(|column| characteristics.col_width(column) > 0) && !characteristics.stroke_external && !characteristics.stroke_rows);
    let width: i32 = (0..4).map(|column| characteristics.col_width(column)).sum();
    assert_eq!(characteristics.cells[0].textbox.shape.end.x - characteristics.cells[0].textbox.shape.start.x, width, "the header spans the four columns");
    engine.apply_batch(&[call("board.add_stackup_table", json!({ "layer": "Cmts.User", "at": at, "units": "inch" }))]).unwrap();
    let stackup = last_table(&engine);
    assert_eq!((stackup.col_count, stackup.cells.len() % 7, stackup.cells[0].textbox.text.text.as_str()), (7, 0, "Layer Name"));
    assert!(stackup.cells.len() > 7 && stackup.cells.iter().any(|cell| cell.textbox.text.text.starts_with("Dielectric 1")));
    assert!(stackup.cells.iter().any(|cell| cell.textbox.text.text.ends_with(" in")), "inch units");
    assert!(engine.apply_batch(&[call("board.add_stackup_table", json!({ "layer": "Nope", "at": at }))]).is_err());
    engine.undo().unwrap();
    engine.undo().unwrap();
    assert_eq!(engine.design().render(DocId::Board), before);
}

#[test]
fn set_footprint_properties_sets_the_dialog_values_in_one_undo_step() {
    use crate::pcb::footprint::{FP_DNP, FP_SMD};
    let pad = format!("(pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\") (net \"N2\") (uuid \"{PAD}\"))");
    let mut engine = board("footprint-properties", &footprint(&pad));
    let before = engine.design().render(DocId::Board);
    let id = the_footprint(&engine).uuid.to_string();
    let run = |engine: &mut Engine, args: Value| {
        let mut args = args;
        args["selection"] = json!([id]);
        engine.apply_batch(&[call("board.set_footprint_properties", args)])
    };
    run(
        &mut engine,
        json!({
            "x": 20_000_000, "y": 30_000_000, "orientation": 90.0, "side": "back", "locked": true, "type": "smd", "dnp": true,
            "clearance": 200_000, "solder_mask_margin": 50_000, "solder_paste_margin_ratio": 10.0, "allow_solder_mask_bridges": true, "zone_connection": "full",
        }),
    )
    .unwrap();
    let edited = the_footprint(&engine);
    assert_eq!((edited.pos, edited.layer.name().as_str(), edited.locked), (V2::new(20_000_000, 30_000_000), "B.Cu", true));
    assert_eq!(edited.orient.degrees(), 90.0);
    assert_eq!(edited.attributes & (FP_SMD | FP_DNP), FP_SMD | FP_DNP);
    assert_eq!((edited.clearance, edited.solder_mask_margin, edited.solder_paste_margin_ratio, edited.zone_connection, edited.allow_solder_mask_bridges), (Some(200_000), Some(50_000), Some(0.1), 2, true));
    run(&mut engine, json!({ "clearance": null, "dnp": false })).unwrap();
    assert_eq!((the_footprint(&engine).clearance, the_footprint(&engine).attributes & FP_DNP), (None, 0));
    assert!(run(&mut engine, json!({ "clearance": -1 })).is_err());
    engine.undo().unwrap();
    engine.undo().unwrap();
    assert_eq!(engine.design().render(DocId::Board), before);
}

#[test]
fn edit_teardrops_follows_the_dialog_filters_and_values_in_one_undo_step() {
    const VIA: &str = "cccccccc-0000-4000-8000-000000000070";
    const OTHER_VIA: &str = "cccccccc-0000-4000-8000-000000000071";
    let pad = format!("(pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\") (net \"N2\") (uuid \"{PAD}\"))");
    let via = |at: i32, net: &str, uuid: &str| format!("(via (at {at} 20) (size 0.8) (drill 0.4) (layers \"F.Cu\" \"B.Cu\") (net \"{net}\") (uuid \"{uuid}\"))");
    let items = format!("{}\n{}\n{}", footprint(&pad), via(30, "N2", VIA), via(40, "N3", OTHER_VIA));
    let mut engine = open_board("edit-teardrops", &items, true);
    let before = engine.design().render(DocId::Board);
    let enabled = |engine: &Engine| {
        let board = engine.design().pcb();
        let vias: Vec<bool> = board.tracks.iter().filter_map(|track| if let BoardTrack::Via(via) = track { Some(via.teardrop.enabled) } else { None }).collect();
        (board.footprints[0].pads[0].teardrop.enabled, vias)
    };
    assert_eq!(enabled(&engine), (false, vec![false, false]));
    engine.apply_batch(&[call("board.edit_teardrops", json!({ "action": "add", "net": "N3" }))]).unwrap();
    assert_eq!(enabled(&engine), (false, vec![false, true]), "the net filter keeps the other items");
    engine.apply_batch(&[call("board.edit_teardrops", json!({ "action": "add", "round_pads_only": true }))]).unwrap();
    assert_eq!(enabled(&engine), (false, vec![true, true]), "the round filter skips the rectangular pad");
    engine.apply_batch(&[call("board.edit_teardrops", json!({ "action": "add", "round_pads_only": false }))]).unwrap();
    assert_eq!(enabled(&engine), (true, vec![true, true]));
    engine.apply_batch(&[call("board.edit_teardrops", json!({ "action": "remove", "vias": false, "net": "N2" }))]).unwrap();
    assert_eq!(enabled(&engine), (false, vec![true, true]), "remove touches the pads of the net only, because vias are off");
    engine
        .apply_batch(&[call("board.edit_teardrops", json!({ "action": "specified", "vias": true, "selected_only": true, "selection": [VIA], "max_length": 2_500_000, "length_percent": 80, "curved_edges": true }))])
        .unwrap();
    let board_after = engine.design().pcb();
    let teardrops: Vec<_> = board_after.tracks.iter().filter_map(|track| if let BoardTrack::Via(via) = track { Some(via.teardrop) } else { None }).collect();
    assert_eq!((teardrops[0].max_len, teardrops[0].best_length_ratio, teardrops[0].curved_edges), (2_500_000, 0.8, true));
    assert_ne!(teardrops[1].max_len, 2_500_000, "the other via is not selected");
    engine.apply_batch(&[call("board.edit_teardrops", json!({ "action": "remove_all", "net": "N9x" }))]).unwrap_err();
    engine.apply_batch(&[call("board.edit_teardrops", json!({ "action": "remove_all" }))]).unwrap();
    assert_eq!(enabled(&engine), (false, vec![false, false]), "remove all ignores the filters");
    assert!(engine.apply_batch(&[call("board.edit_teardrops", json!({ "action": "specified", "track_to_track": true }))]).is_err());
    for _ in 0..6 {
        engine.undo().unwrap();
    }
    assert_eq!(engine.design().render(DocId::Board), before);
}

#[test]
fn set_pad_properties_applies_the_dialog_values_with_its_checks_in_one_undo_step() {
    use crate::pcb::layer::{B_CU, B_MASK, F_CU, F_MASK, F_PASTE, Lset};
    use crate::pcb::pad::PadAttrib;
    use crate::pcb::padstack::{DrillShape, PadShape};
    const THROUGH: &str = "cccccccc-0000-4000-8000-000000000081";
    const SURFACE: &str = "cccccccc-0000-4000-8000-000000000082";
    let pads = format!(
        "(pad \"1\" thru_hole circle (at 0 0) (size 1.6 1.6) (drill 0.8) (layers \"*.Cu\" \"*.Mask\") (net \"N2\") (uuid \"{THROUGH}\"))\n\
         (pad \"2\" smd rect (at 2 0) (size 1 1) (layers \"F.Cu\" \"F.Mask\" \"F.Paste\") (net \"N3\") (uuid \"{SURFACE}\"))"
    );
    let mut engine = board("pad-properties", &footprint(&pads));
    let before = engine.design().render(DocId::Board);
    let edit = |engine: &mut Engine, id: &str, args: Value| {
        let mut args = args;
        args["selection"] = json!([id]);
        engine.apply_batch(&[call("board.set_pad_properties", args)])
    };
    let pad = |engine: &Engine, id: &str| engine.design().pcb().footprints[0].pads.iter().find(|pad| pad.uuid.to_string() == id).unwrap().clone();
    edit(
        &mut engine,
        SURFACE,
        json!({
            "shape": "roundrect", "size_x": 2_000_000, "size_y": 1_500_000, "corner_ratio": 25, "number": "7", "net": "N2", "orientation": 90,
            "clearance": 200_000, "solder_paste_margin_ratio": -10, "zone_connection": "thermal", "spoke_width": 300_000, "teardrops": true, "teardrop_max_length": 1_800_000,
            "technical_layers": ["F.Mask", "F.Paste", "Eco1.User"], "fabrication_property": "testpoint",
        }),
    )
    .unwrap();
    let edited = pad(&engine, SURFACE);
    let props = &edited.padstack.copper_layer(F_CU).shape;
    assert_eq!((props.shape, props.size, props.round_rect_radius_ratio), (PadShape::RoundRect, V2::new(2_000_000, 1_500_000), 0.25));
    assert_eq!((edited.number.as_str(), engine.design().pcb().net_name(edited.net), edited.padstack.orientation.degrees()), ("7", "N2", 90.0));
    assert_eq!((edited.padstack.copper_layer(F_CU).clearance, edited.padstack.solder_paste_margin_ratio, edited.padstack.copper_layer(F_CU).zone_connection), (Some(200_000), Some(-0.1), Some(1)));
    assert!(edited.teardrop.enabled && edited.teardrop.max_len == 1_800_000);
    assert!(edited.padstack.layer_set.contains(F_CU) && edited.padstack.layer_set.contains(F_MASK) && edited.padstack.layer_set.contains(F_PASTE) && !edited.padstack.layer_set.contains(B_MASK));
    edit(&mut engine, SURFACE, json!({ "clearance": null, "copper_layers": "back" })).unwrap();
    let moved = pad(&engine, SURFACE);
    assert_eq!((moved.padstack.copper_layer(F_CU).clearance, moved.padstack.layer_set.and(Lset::all_cu()) == Lset::of(&[B_CU])), (None, true));
    edit(&mut engine, THROUGH, json!({ "hole_shape": "oblong", "hole_x": 1_000_000, "hole_y": 1_600_000, "shape": "oval", "size_y": 2_400_000, "offset_x": 100_000 })).unwrap();
    let through = pad(&engine, THROUGH);
    assert_eq!((through.padstack.drill.shape, through.padstack.drill.size, through.padstack.copper_layer(F_CU).shape.offset.x), (DrillShape::Oblong, V2::new(1_000_000, 1_600_000), 100_000));
    edit(&mut engine, THROUGH, json!({ "type": "npth" })).unwrap();
    let plain = pad(&engine, THROUGH);
    assert_eq!((plain.attribute, plain.number.as_str(), plain.net), (PadAttrib::Npth, "", 0), "a pad that is not plated has no number and no net");
    for (id, bad) in [
        (SURFACE, json!({ "corner_ratio": 60 })),
        (SURFACE, json!({ "size_x": 0 })),
        (SURFACE, json!({ "type": "through_hole" })),
        (SURFACE, json!({ "net": "N9" })),
        (SURFACE, json!({ "shape": "trapezoid", "trapezoid_delta": 9_000_000 })),
        (SURFACE, json!({ "copper_layers": "all" })),
    ] {
        assert!(edit(&mut engine, id, bad.clone()).is_err(), "{bad} is refused");
    }
    let both = engine.apply_batch(&[call("board.set_pad_properties", json!({ "selection": [THROUGH, SURFACE], "number": "3" }))]);
    assert!(both.is_err(), "a number is set on one pad at a time");
    for _ in 0..4 {
        engine.undo().unwrap();
    }
    assert_eq!(engine.design().render(DocId::Board), before);
}

#[test]
fn set_pad_properties_edits_a_pad_of_a_back_footprint_as_seen_from_the_front() {
    use crate::pcb::layer::{B_CU, B_MASK, F_CU, F_MASK, Lset};
    const BACK: &str = "cccccccc-0000-4000-8000-000000000091";
    let pad = format!("(pad \"1\" smd rect (at 0 0) (size 1 2) (layers \"B.Cu\" \"B.Mask\") (uuid \"{BACK}\"))");
    let text = footprint(&pad).replacen("(layer \"F.Cu\")", "(layer \"B.Cu\")", 1);
    let mut engine = board("pad-properties-back", &text);
    let stored = |engine: &Engine| engine.design().pcb().footprints[0].pads[0].clone();
    let before = stored(&engine);
    engine.apply_batch(&[call("board.set_pad_properties", json!({ "selection": [BACK], "number": "5" }))]).unwrap();
    let renumbered = stored(&engine);
    assert_eq!((renumbered.number.as_str(), renumbered.padstack.layer_set, renumbered.padstack.orientation), ("5", before.padstack.layer_set, before.padstack.orientation), "an edit that leaves the side alone keeps the stored pad");
    assert!(renumbered.padstack.layer_set.contains(B_CU) && renumbered.padstack.layer_set.contains(B_MASK));
    engine.apply_batch(&[call("board.set_pad_properties", json!({ "selection": [BACK], "orientation": 30, "copper_layers": "back", "technical_layers": ["F.Mask"], "offset_y": 100_000 }))]).unwrap();
    let edited = stored(&engine);
    assert_eq!(edited.padstack.layer_set.and(Lset::all_cu()), Lset::of(&[F_CU]), "the dialog's back side is the front for a pad of a back footprint");
    assert!(edited.padstack.layer_set.contains(B_MASK) && !edited.padstack.layer_set.contains(F_MASK));
    assert_eq!(edited.padstack.orientation.degrees(), 330.0);
    assert_eq!(edited.padstack.copper_layer(F_CU).shape.offset.y, -100_000);
}

#[test]
fn set_pad_properties_edits_the_layers_of_a_front_inner_back_padstack_and_leaves_the_others_as_they_are() {
    use crate::pcb::layer::{B_CU, F_CU};
    use crate::pcb::padstack::{INNER_LAYERS, PadShape, PadstackMode};
    const THROUGH: &str = "cccccccc-0000-4000-8000-000000000095";
    let pad = format!("(pad \"1\" thru_hole circle (at 0 0) (size 1.6 1.6) (drill 0.8) (layers \"*.Cu\" \"*.Mask\") (uuid \"{THROUGH}\"))");
    let mut engine = board("pad-properties-padstack", &footprint(&pad));
    let before = engine.design().render(DocId::Board);
    let edit = |engine: &mut Engine, args: Value| {
        let mut args = args;
        args["selection"] = json!([THROUGH]);
        engine.apply_batch(&[call("board.set_pad_properties", args)])
    };
    let size = |engine: &Engine, layer| {
        let pad = &engine.design().pcb().footprints[0].pads[0];
        (pad.padstack.mode, pad.padstack.copper_layer(layer).shape.shape, pad.padstack.copper_layer(layer).shape.size)
    };
    edit(&mut engine, json!({ "padstack_mode": "front_inner_back", "edit_layer": "B.Cu", "size_x": 2_400_000 })).unwrap();
    assert_eq!(size(&engine, B_CU), (PadstackMode::FrontInnerBack, PadShape::Circle, V2::new(2_400_000, 2_400_000)));
    assert_eq!(size(&engine, F_CU).2, V2::new(1_600_000, 1_600_000), "the front layer keeps its size");
    assert_eq!(size(&engine, INNER_LAYERS).2, V2::new(1_600_000, 1_600_000), "a new layer starts as a copy of the front layer");
    edit(&mut engine, json!({ "edit_layer": "In3.Cu", "shape": "oval", "size_x": 2_000_000, "size_y": 1_200_000 })).unwrap();
    assert_eq!(size(&engine, INNER_LAYERS), (PadstackMode::FrontInnerBack, PadShape::Oval, V2::new(2_000_000, 1_200_000)), "an inner layer edits the inner layers");
    assert_eq!(size(&engine, F_CU).1, PadShape::Circle);
    assert_eq!(size(&engine, B_CU).2, V2::new(2_400_000, 2_400_000));
    edit(&mut engine, json!({ "edit_layer": "F.Cu", "size_x": 1_500_000, "layers": { "B.Cu": { "size_x": 3_000_000 }, "In1.Cu": { "shape": "rectangle", "size_x": 1_000_000, "size_y": 900_000 } } })).unwrap();
    assert_eq!((size(&engine, F_CU).2.x, size(&engine, B_CU).2.x, size(&engine, INNER_LAYERS).1), (1_500_000, 3_000_000, PadShape::Rectangle), "one call sets the shape of several layers");
    edit(&mut engine, json!({ "padstack_mode": "normal", "size_x": 1_700_000 })).unwrap();
    assert_eq!(size(&engine, B_CU), (PadstackMode::Normal, PadShape::Circle, V2::new(1_700_000, 1_700_000)), "the normal mode has one size");
    assert!(edit(&mut engine, json!({ "padstack_mode": "stacked" })).is_err());
    assert!(edit(&mut engine, json!({ "edit_layer": "F.Mask" })).is_err());
    for _ in 0..4 {
        engine.undo().unwrap();
    }
    assert_eq!(engine.design().render(DocId::Board), before);
}

#[test]
fn set_pad_properties_sets_the_backdrill_and_the_post_machining_of_the_hole() {
    use crate::pcb::layer::PcbLayerId;
    use crate::pcb::padstack::PostMachiningMode;
    use crate::pcb::padstack_backdrill::BackdrillMode;
    const THROUGH: &str = "cccccccc-0000-4000-8000-000000000097";
    let pad = format!("(pad \"1\" thru_hole circle (at 0 0) (size 1.6 1.6) (drill 0.8) (layers \"*.Cu\" \"*.Mask\") (uuid \"{THROUGH}\"))");
    let mut engine = board("pad-properties-drill", &footprint(&pad));
    let before = engine.design().render(DocId::Board);
    let edit = |engine: &mut Engine, args: Value| {
        let mut args = args;
        args["selection"] = json!([THROUGH]);
        engine.apply_batch(&[call("board.set_pad_properties", args)])
    };
    let padstack = |engine: &Engine| engine.design().pcb().footprints[0].pads[0].padstack.clone();
    edit(&mut engine, json!({ "backdrill": "both", "top_backdrill_size": 1_000_000, "top_backdrill_layer": "In2.Cu", "bottom_backdrill_size": 1_100_000, "top_post_machining": "countersink", "top_post_machining_size": 1_500_000, "top_post_machining_angle": 90, "bottom_post_machining": "counterbore", "bottom_post_machining_size": 1_400_000, "bottom_post_machining_depth": 300_000 })).unwrap();
    let stack = padstack(&engine);
    assert_eq!((stack.backdrill_mode(), stack.backdrill_size(true), stack.backdrill_size(false), stack.backdrill_end_layer(true)), (BackdrillMode::BackdrillBoth, Some(1_000_000), Some(1_100_000), PcbLayerId(6)));
    assert_eq!((stack.front_post_machining.mode, stack.front_post_machining.size, stack.front_post_machining.angle), (Some(PostMachiningMode::Countersink), 1_500_000, 900));
    assert_eq!((stack.back_post_machining.mode, stack.back_post_machining.depth), (Some(PostMachiningMode::Counterbore), 300_000));
    edit(&mut engine, json!({ "backdrill": "bottom", "top_post_machining": "none" })).unwrap();
    let stack = padstack(&engine);
    assert_eq!((stack.backdrill_mode(), stack.backdrill_size(false), stack.front_post_machining.mode), (BackdrillMode::BackdrillBottom, Some(1_100_000), None));
    assert!(edit(&mut engine, json!({ "backdrill": "top", "top_backdrill_layer": "F.Mask" })).is_err());
    for _ in 0..2 {
        engine.undo().unwrap();
    }
    assert_eq!(engine.design().render(DocId::Board), before);
}

#[test]
fn set_pad_properties_replaces_the_primitives_of_a_custom_pad_and_clears_them_for_other_shapes() {
    use crate::pcb::layer::F_CU;
    use crate::pcb::shape::ShapeType;
    const SURFACE: &str = "cccccccc-0000-4000-8000-000000000099";
    let pad = format!("(pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\" \"F.Mask\") (uuid \"{SURFACE}\"))");
    let mut engine = board("pad-properties-primitives", &footprint(&pad));
    let before = engine.design().render(DocId::Board);
    let edit = |engine: &mut Engine, args: Value| {
        let mut args = args;
        args["selection"] = json!([SURFACE]);
        engine.apply_batch(&[call("board.set_pad_properties", args)])
    };
    let shapes = |engine: &Engine| engine.design().pcb().footprints[0].pads[0].padstack.copper_layer(F_CU).custom_shapes.iter().map(|primitive| primitive.shape.base.shape).collect::<Vec<_>>();
    let list = json!([
        { "type": "circle", "center": [0, 0], "end": [500_000, 0], "width": 0, "filled": true },
        { "type": "polygon", "points": [[0, 0], [1_000_000, 0], [0, 1_000_000]], "width": 100_000, "filled": true },
        { "type": "segment", "start": [0, 0], "end": [2_000_000, 0], "width": 200_000 },
    ]);
    edit(&mut engine, json!({ "shape": "custom_circle", "size_x": 1_000_000, "primitives": list })).unwrap();
    assert_eq!(shapes(&engine), [ShapeType::Circle, ShapeType::Poly, ShapeType::Segment]);
    edit(&mut engine, json!({ "number": "2" })).unwrap();
    assert_eq!(shapes(&engine).len(), 3, "a custom pad keeps its primitives when none are given");
    assert!(edit(&mut engine, json!({ "primitives": [{ "type": "polygon", "points": [[0, 0], [1, 1]] }] })).is_err());
    assert!(edit(&mut engine, json!({ "primitives": [{ "type": "hexagon" }] })).is_err());
    edit(&mut engine, json!({ "shape": "rectangle" })).unwrap();
    assert!(shapes(&engine).is_empty(), "a pad that is not custom has no primitives");
    for _ in 0..3 {
        engine.undo().unwrap();
    }
    assert_eq!(engine.design().render(DocId::Board), before);
}

#[test]
fn edit_zone_sets_the_keepout_and_placement_of_a_rule_area_and_keeps_its_name_unique() {
    use crate::pcb::layer::{B_CU, F_CU, Lset};
    use crate::pcb::zone::PlacementSource;
    let mut engine = board("edit-rule-area", &filled_zone("N3", "F.Cu", 20, "cccccccc-0000-4000-8000-000000000060"));
    let square = json!([[0, 0], [5_000_000, 0], [5_000_000, 5_000_000], [0, 5_000_000]]);
    for name in ["Keep", "Other"] {
        engine.apply_batch(&[call("board.add_rule_area", json!({ "layer": "F.Cu", "points": square, "name": name }))]).unwrap();
    }
    let before = engine.design().render(DocId::Board);
    let keepout = engine.design().pcb().zones.iter().find(|zone| zone.name == "Keep").unwrap().uuid.to_string();
    let edit = |engine: &mut Engine, args: Value| {
        let mut args = args;
        args["selection"] = json!([keepout]);
        engine.apply_batch(&[call("board.edit_zone", args)])
    };
    let area = |engine: &Engine| engine.design().pcb().zones.iter().find(|zone| zone.uuid.to_string() == keepout).unwrap().clone();
    edit(
        &mut engine,
        json!({
            "layers": ["F.Cu", "B.Cu"], "keepout_tracks": false, "keepout_vias": true, "keepout_pads": false, "keepout_zone_fills": true, "keepout_footprints": true,
            "placement": "group", "placement_source": "Left", "name": "Other",
        }),
    )
    .unwrap();
    let edited = area(&engine);
    assert_eq!(edited.layers, Lset::of(&[F_CU, B_CU]));
    assert_eq!((edited.do_not_allow_tracks, edited.do_not_allow_vias, edited.do_not_allow_pads, edited.do_not_allow_zone_fills, edited.do_not_allow_footprints), (false, true, false, true, true));
    assert_eq!((edited.placement_enabled, edited.placement_source_type, edited.placement_source.as_str()), (true, PlacementSource::GroupPlacement, "Left"));
    assert_eq!(edited.name, "Other_1", "a changed name that is taken is made unique");
    edit(&mut engine, json!({ "name": "Other_1", "placement": "none" })).unwrap();
    let cleared = area(&engine);
    assert_eq!((cleared.name.as_str(), cleared.placement_enabled, cleared.placement_source.as_str(), cleared.placement_source_type), ("Other_1", false, "", PlacementSource::GroupPlacement));
    assert!(edit(&mut engine, json!({ "layers": [] })).is_err());
    let copper = engine.design().pcb().zones.iter().find(|zone| !zone.is_rule_area).unwrap().uuid.to_string();
    let copper_vias = |engine: &Engine| engine.design().pcb().zones.iter().find(|zone| !zone.is_rule_area).unwrap().do_not_allow_vias;
    let held = copper_vias(&engine);
    engine.apply_batch(&[call("board.edit_zone", json!({ "selection": [copper], "keepout_vias": !held }))]).unwrap();
    assert_eq!(copper_vias(&engine), held, "a copper zone ignores the keepout arguments");
    engine.undo().unwrap();
    engine.undo().unwrap();
    assert_eq!(engine.design().render(DocId::Board), before);
}

#[test]
fn exchange_footprints_follows_the_dialog_scope_flags_and_report_in_one_undo_step() {
    let mut engine = project_with_library();
    let library = engine.design().dir.join("test.pretty");
    std::fs::write(
        library.join("C.kicad_mod"),
        "(footprint \"C\" (version 20241229) (generator \"pcbnew\") (layer \"F.Cu\") \
         (property \"Reference\" \"REF**\" (at 0 -2 0) (layer \"F.SilkS\") (uuid \"dddddddd-0000-4000-8000-000000000011\") \
         (effects (font (size 1 1) (thickness 0.15)))) \
         (property \"Value\" \"C\" (at 0 2 0) (layer \"F.Fab\") (uuid \"dddddddd-0000-4000-8000-000000000012\") \
         (effects (font (size 1 1) (thickness 0.15)))) \
         (pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\") (uuid \"dddddddd-0000-4000-8000-000000000013\")) \
         (pad \"2\" smd rect (at 1 0) (size 1 1) (layers \"F.Cu\") (uuid \"dddddddd-0000-4000-8000-000000000014\")))",
    )
    .unwrap();
    let run = |engine: &mut Engine, command: &str, args: Value| engine.apply_batch(&[call(command, args)]);
    run(&mut engine, "board.place_footprint", json!({ "footprint": "Test:R", "at": [5_000_000, 6_000_000] })).unwrap();
    let id = the_footprint(&engine).uuid.to_string();
    run(&mut engine, "board.set_footprint_properties", json!({ "selection": [id], "orientation": 90.0, "locked": true, "clearance": 200_000 })).unwrap();
    let before = engine.design().render(DocId::Board);
    let pad_id = the_footprint(&engine).pads[0].uuid;

    let kept = run(&mut engine, "board.exchange_footprints", json!({ "mode": "change", "match": "all", "footprint": "Test:C", "reset_clearance_overrides": false })).unwrap();
    let changed = the_footprint(&engine);
    assert_eq!((changed.fpid.format().as_str(), changed.uuid.to_string(), changed.pos, changed.locked, changed.orient.degrees()), ("Test:C", id.clone(), V2::new(5_000_000, 6_000_000), true, 90.0));
    assert_eq!((changed.pads.len(), changed.pads[0].uuid, changed.clearance), (2, pad_id, Some(200_000)), "the first pad keeps its identity, the clearance override stays");
    assert_eq!(kept.output[0]["report"][0]["severity"], "action");
    assert_eq!(kept.output[0]["report"][0]["message"].as_str().map(|m| m.contains("from 'Test:R' to 'Test:C'")), Some(true), "{kept:?}");

    run(&mut engine, "board.exchange_footprints", json!({ "mode": "change", "match": "selected", "selection": [id], "footprint": "Test:R" })).unwrap();
    assert_eq!((the_footprint(&engine).pads.len(), the_footprint(&engine).clearance), (1, None), "the clearance override comes from the library by default");

    let again = run(&mut engine, "board.exchange_footprints", json!({ "mode": "update", "match": "reference", "pattern": "ref*" })).unwrap();
    assert_eq!(again.output[0]["report"][0]["severity"], "info", "a footprint equal to its library item has no changes: {again:?}");
    let none = run(&mut engine, "board.exchange_footprints", json!({ "mode": "update", "match": "library_id", "pattern": "Test:Z" })).unwrap();
    assert!(none.output[0]["report"].as_array().unwrap().is_empty() && none.output[0]["left"][0]["what"] == "Test:Z" && none.output[0]["left"][0]["why"].as_str().unwrap().contains("no footprint has library id"), "{none:?}");
    let missing = run(&mut engine, "board.exchange_footprints", json!({ "mode": "change", "match": "all", "footprint": "Test:Z" })).unwrap();
    assert_eq!(missing.output[0]["report"][0]["severity"], "error");
    assert_eq!(the_footprint(&engine).fpid.format(), "Test:R", "a missing library footprint changes nothing");
    assert!(run(&mut engine, "board.exchange_footprints", json!({ "mode": "change", "match": "all", "footprint": "R" })).is_err());

    for _ in 0..3 {
        engine.undo().unwrap();
    }
    assert_eq!(engine.design().render(DocId::Board), before);
    let _ = std::fs::remove_file(library.join("C.kicad_mod"));
}

#[test]
fn set_zone_priorities_sets_copper_zones_only_in_one_undo_step_and_changes_nothing_twice() {
    const A: &str = "cccccccc-0000-4000-8000-0000000000a1";
    const B: &str = "cccccccc-0000-4000-8000-0000000000b1";
    let mut engine = board("zone-priorities", &format!("{}\n{}", filled_zone("N3", "F.Cu", 20, A), filled_zone("N2", "F.Cu", 40, B)));
    let square = json!([[0, 0], [5_000_000, 0], [5_000_000, 5_000_000], [0, 5_000_000]]);
    engine.apply_batch(&[call("board.add_rule_area", json!({ "layer": "F.Cu", "points": square }))]).unwrap();
    let rule_area = engine.design().pcb().zones.iter().find(|zone| zone.is_rule_area).unwrap().uuid.to_string();
    let before = engine.design().render(DocId::Board);
    let priority = |engine: &Engine, id: &str| engine.design().pcb().zones.iter().find(|zone| zone.uuid.to_string() == id).unwrap().priority;
    let set = |engine: &mut Engine, priorities: Value| engine.apply_batch(&[call("zone.set_priorities", json!({ "priorities": priorities }))]);
    set(&mut engine, json!({ A: 3, B: 7 })).unwrap();
    assert_eq!((priority(&engine, A), priority(&engine, B)), (3, 7));
    set(&mut engine, json!({ A: 9 })).unwrap();
    assert_eq!((priority(&engine, A), priority(&engine, B)), (9, 7), "a zone that is not named keeps its priority");
    for bad in [json!({ rule_area.clone(): 1 }), json!({ "cccccccc-0000-4000-8000-0000000000ff": 1 }), json!({ A: -1 }), json!({ A: 1.5 }), json!([A])] {
        assert!(set(&mut engine, bad.clone()).is_err(), "{bad} is refused");
    }
    engine.undo().unwrap();
    engine.undo().unwrap();
    assert_eq!(engine.design().render(DocId::Board), before);
}

#[test]
fn the_zone_manager_ok_sequence_edits_settings_priorities_and_deletes_in_one_undo_step() {
    const A: &str = "cccccccc-0000-4000-8000-0000000000a1";
    const B: &str = "cccccccc-0000-4000-8000-0000000000b1";
    const C: &str = "cccccccc-0000-4000-8000-0000000000c1";
    let zones = format!("{}
{}
{}", filled_zone("N3", "F.Cu", 20, A), filled_zone("N2", "F.Cu", 40, B), filled_zone("N1", "B.Cu", 60, C));
    let mut engine = board("zone-manager-ok", &zones);
    let before = engine.design().render(DocId::Board);
    engine
        .apply_batch(&[
            call("item.set", json!({ "id": A, "property": "Name", "value": "power" })),
            call("item.set", json!({ "id": A, "property": "Minimum Width", "value": 300_000 })),
            call("zone.set_priorities", json!({ "priorities": { A: 2, B: 5 } })),
            call("board_item.delete", json!({ "ids": [C] })),
        ])
        .unwrap();
    let find = |engine: &Engine, id: &str| engine.design().pcb().zones.iter().find(|zone| zone.uuid.to_string() == id).cloned();
    let a = find(&engine, A).unwrap();
    assert_eq!((a.name.as_str(), a.min_thickness, a.priority), ("power", 300_000, 2));
    assert_eq!(find(&engine, B).unwrap().priority, 5);
    assert!(find(&engine, C).is_none(), "the zone that the dialog deletes is gone");
    engine.undo().unwrap();
    assert_eq!(engine.design().render(DocId::Board), before, "the whole sequence is one undo step");
}

#[test]
fn cleanup_graphics_removes_null_and_duplicate_shapes_merges_rectangles_and_joins_the_outline() {
    use crate::pcb::item::Drawing;
    use crate::pcb::shape::ShapeType;
    let line = |n: u32, (x1, y1): (f64, f64), (x2, y2): (f64, f64), layer: &str| {
        format!("(gr_line (start {x1} {y1}) (end {x2} {y2}) (layer \"{layer}\") (stroke (width 0.2) (type default)) (uuid \"cccccccc-0000-4000-8000-0000000001{n:02}\"))")
    };
    let items = [
        line(1, (40.0, 0.0), (40.0, 0.0), "F.SilkS"),
        line(2, (20.0, 0.0), (30.0, 0.0), "F.SilkS"),
        line(3, (20.0, 0.0), (30.0, 0.0), "F.SilkS"),
        line(4, (0.0, 0.0), (10.0, 0.0), "F.SilkS"),
        line(5, (10.0, 0.0), (10.0, 10.0), "F.SilkS"),
        line(6, (0.0, 10.0), (10.0, 10.0), "F.SilkS"),
        line(7, (0.0, 0.0), (0.0, 10.0), "F.SilkS"),
        line(8, (0.0, 50.0), (5.0, 50.0), "Edge.Cuts"),
        line(9, (5.5, 50.5), (5.5, 56.0), "Edge.Cuts"),
    ]
    .join("\n");
    let mut engine = board("cleanup-graphics", &items);
    let before = engine.design().render(DocId::Board);
    let shapes = |engine: &Engine| engine.design().pcb().drawings.iter().filter_map(|d| if let Drawing::Shape(s) = d { Some(s.clone()) } else { None }).collect::<Vec<_>>();
    let clean = |engine: &mut Engine, args: Value| engine.apply_batch(&[call("board.cleanup_graphics", args)]).unwrap();

    let nothing = clean(&mut engine, json!({}));
    assert!(nothing.output[0]["report"].as_array().unwrap().is_empty(), "no option is on");
    let dry = clean(&mut engine, json!({ "delete_redundant": true, "merge_rects": true, "fix_board_outlines": true, "dry_run": true }));
    let messages: Vec<&str> = dry.output[0]["report"].as_array().unwrap().iter().map(|row| row["message"].as_str().unwrap()).collect();
    assert_eq!(messages, ["Remove zero-size graphic", "Remove duplicated graphic", "Convert lines to rectangle"]);
    assert_eq!(dry.output[0]["report"][2]["items"].as_array().map(Vec::len), Some(4));
    assert_eq!(engine.design().render(DocId::Board), before, "a dry run changes nothing");

    clean(&mut engine, json!({ "delete_redundant": true, "merge_rects": true, "fix_board_outlines": true }));
    let after = shapes(&engine);
    assert_eq!(after.iter().filter(|s| s.base.shape == ShapeType::Rectangle).count(), 1, "four lines became one rectangle");
    assert_eq!(after.iter().filter(|s| s.base.shape == ShapeType::Segment && s.layer == crate::pcb::layer::F_SILKS).count(), 1, "the duplicate and the null line are gone");
    let edge: Vec<_> = after.iter().filter(|s| s.layer == crate::pcb::layer::EDGE_CUTS).collect();
    assert_eq!(edge.len(), 2);
    assert!(edge[0].base.end == edge[1].base.start || edge[0].base.start == edge[1].base.end || edge[0].base.end == edge[1].base.end, "the gap of the outline is closed");
    engine.undo().unwrap();
    assert_eq!(engine.design().render(DocId::Board), before, "one undo step");
    assert!(engine.apply_batch(&[call("board.cleanup_graphics", json!({ "tolerance": -1 }))]).is_err());
}

#[test]
fn group_properties_set_name_lock_link_and_members_and_refuse_a_cycle() {
    let lines = [line(1, 0.0, 2.0, 0.0), line(2, 0.0, 2.0, 4.0), line(3, 0.0, 2.0, 8.0)].concat();
    let mut engine = board("group-properties", &lines);
    engine.apply_batch(&[call("board_item.group", json!({ "ids": [line_id(1), line_id(2)] }))]).unwrap();
    let inner = engine.design().pcb().groups[0].uuid.to_string();
    engine.apply_batch(&[call("board_item.group", json!({ "ids": [inner, line_id(3)] }))]).unwrap();
    let outer = engine.design().pcb().groups.iter().find(|group| group.members.len() == 2 && group.uuid.to_string() != inner).unwrap().uuid.to_string();
    let refused = engine.apply_batch(&[call("board_group.set", json!({ "id": inner, "members": [outer] }))]);
    assert!(refused.unwrap_err().error.to_string().contains("already contains the current group"));
    let refused = engine.apply_batch(&[call("board_group.set", json!({ "id": inner, "members": [inner] }))]);
    assert!(refused.unwrap_err().error.to_string().contains("cannot contain itself"));
    engine.apply_batch(&[call("board_group.set", json!({ "id": inner, "name": "Block", "locked": true, "library_link": "Blocks:Power<1>", "members": [line_id(1)] }))]).unwrap();
    let pcb = engine.design().pcb();
    let group = pcb.groups.iter().find(|group| group.uuid.to_string() == inner).unwrap();
    assert_eq!((group.name.as_str(), group.locked, group.lib_id.as_deref(), group.members.len()), ("Block", true, Some("Blocks:Power_1_"), 1));
    let locked: Vec<bool> = pcb.drawings.iter().map(|drawing| matches!(drawing, Drawing::Shape(shape) if shape.locked)).collect();
    assert_eq!(locked, vec![true, true, false], "the old members take the lock, the line left out keeps it");
    engine.apply_batch(&[call("board_group.set", json!({ "id": inner, "library_link": "" }))]).unwrap();
    assert_eq!(engine.design().pcb().groups.iter().find(|group| group.uuid.to_string() == inner).unwrap().lib_id, None);
    engine.apply_batch(&[call("board_group.set", json!({ "id": outer, "members": [line_id(3), line_id(2)] }))]).unwrap();
    let outer_group = engine.design().pcb().groups.iter().find(|group| group.uuid.to_string() == outer).unwrap();
    assert_eq!(outer_group.members.len(), 2);
}

#[test]
fn track_and_via_properties_set_the_dialog_fields_of_the_selection_and_leave_absent_ones() {
    use crate::pcb::padstack::UnconnectedLayerMode;
    let via_id = "cccccccc-0000-4000-8000-000000000061";
    let via = format!("(via (at 5 5) (size 0.8) (drill 0.4) (layers \"F.Cu\" \"B.Cu\") (net \"N1\") (uuid \"{via_id}\"))");
    let mut engine = board("track-via-properties", &footprint(""));
    for item in [track(), via] {
        engine.apply_batch(&[call("item.add", json!({ "document": "b.kicad_pcb", "text": item }))]).unwrap();
    }
    let run = |engine: &mut Engine, args: Value| engine.apply_batch(&[call("board_item.set_track_via_properties", args)]);
    let the_track = |engine: &Engine| match &engine.design().pcb().tracks[0] {
        BoardTrack::Track(track) => track.clone(),
        BoardTrack::Via(_) => panic!("a track"),
    };
    let the_via = |engine: &Engine| match &engine.design().pcb().tracks[1] {
        BoardTrack::Via(via) => via.clone(),
        BoardTrack::Track(_) => panic!("a via"),
    };
    let width = the_track(&engine).width;
    run(&mut engine, json!({ "selection": [TRACK, via_id], "start_x": 1_000_000, "end_y": 2_000_000, "layer": "B.Cu", "solder_mask": true, "solder_mask_margin": 50_000, "x": 6_000_000, "diameter": 900_000, "drill": 450_000, "via_type": "blind", "annular_rings": "remove_all_unused", "teardrops": true, "teardrop_length_percent": 60.0, "locked": true })).unwrap();
    let moved = the_track(&engine);
    assert_eq!((moved.start.x, moved.end.y, moved.layer, moved.width), (1_000_000, 2_000_000, crate::pcb::layer::B_CU, width), "the width was absent");
    assert!(moved.has_solder_mask && moved.local_solder_mask_margin == Some(50_000) && moved.locked);
    let changed = the_via(&engine);
    assert_eq!((changed.pos.x, changed.pos.y), (6_000_000, 5_000_000));
    assert_eq!((changed.padstack.copper_layer(crate::pcb::layer::F_CU).shape.size.x, changed.padstack.drill.size.x), (900_000, 450_000));
    assert_eq!((changed.via_type, changed.padstack.unconnected_layer_mode, changed.locked), (crate::pcb::track::ViaType::Blind, UnconnectedLayerMode::RemoveAll, true));
    assert!(changed.teardrop.enabled && (changed.teardrop.best_length_ratio - 0.6).abs() < 1e-9);
    run(&mut engine, json!({ "selection": [TRACK], "solder_mask_margin": null, "net": "" })).unwrap();
    assert_eq!(the_track(&engine).local_solder_mask_margin, None, "null clears the override");
    run(&mut engine, json!({ "selection": [TRACK], "solder_mask_margin": null })).unwrap();
    assert_eq!(the_track(&engine).local_solder_mask_margin, None, "null on a track without the override leaves it without");
    assert!(run(&mut engine, json!({ "selection": ["cccccccc-0000-4000-8000-0000000000ff"] })).is_err());
}

#[test]
fn a_preview_lists_an_item_as_modified_only_when_its_value_differs_from_before() {
    let mut engine = board("preview-untouched", &footprint(""));
    engine.apply_batch(&[call("item.add", json!({ "document": "b.kicad_pcb", "text": track() }))]).unwrap();
    let preview = |engine: &mut Engine, args: Value| engine.preview_batch(&[call("board_item.set_track_via_properties", args)]).unwrap();
    assert!(preview(&mut engine, json!({ "selection": [TRACK] })).modified.is_empty(), "nothing set, nothing changed");
    let width = match &engine.design().pcb().tracks[0] {
        BoardTrack::Track(track) => track.width,
        BoardTrack::Via(_) => panic!("a track"),
    };
    assert!(preview(&mut engine, json!({ "selection": [TRACK], "width": width })).modified.is_empty(), "the loaded value set again changes nothing");
    assert_eq!(preview(&mut engine, json!({ "selection": [TRACK], "width": width + 1000 })).modified.len(), 1);
}

#[test]
fn via_protection_presets_set_and_read_back_the_tenting_plugging_covering_filling_and_capping() {
    let via_id = "cccccccc-0000-4000-8000-000000000061";
    let via = format!("(via (at 5 5) (size 0.8) (drill 0.4) (layers \"F.Cu\" \"B.Cu\") (net \"N1\") (uuid \"{via_id}\"))");
    let mut engine = board("via-protection", &footprint(""));
    engine.apply_batch(&[call("item.add", json!({ "document": "b.kicad_pcb", "text": via }))]).unwrap();
    let preset = |engine: &Engine| match &engine.design().pcb().tracks[0] {
        BoardTrack::Via(via) => crate::pcb::via_protection::preset_of(via),
        BoardTrack::Track(_) => panic!("a via"),
    };
    assert_eq!(preset(&engine), "from_board");
    for key in ["ib", "iiia_inverted", "iva", "via_inverted", "vii", "none", "from_board"] {
        engine.apply_batch(&[call("board_item.set_track_via_properties", json!({ "selection": [via_id], "protection": key }))]).unwrap();
        assert_eq!(preset(&engine), key);
    }
}

#[test]
fn track_and_via_properties_replace_the_padstack_with_the_mode_and_layer_diameters_and_edit_one_layer() {
    use crate::pcb::layer::{B_CU, F_CU, IN1_CU};
    use crate::pcb::padstack::PadstackMode;
    let ids = ["cccccccc-0000-4000-8000-000000000061", "cccccccc-0000-4000-8000-000000000062"];
    let mut engine = board("via-padstack-mode", &footprint(""));
    for (id, size) in ids.iter().zip(["0.8", "0.6"]) {
        let via = format!("(via (at 5 5) (size {size}) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (net \"N1\") (uuid \"{id}\"))");
        engine.apply_batch(&[call("item.add", json!({ "document": "b.kicad_pcb", "text": via }))]).unwrap();
    }
    let stack = |engine: &Engine, at: usize| match &engine.design().pcb().tracks[at] {
        BoardTrack::Via(via) => via.padstack.clone(),
        BoardTrack::Track(_) => panic!("a via"),
    };
    let run = |engine: &mut Engine, args: Value| engine.apply_batch(&[call("board_item.set_track_via_properties", args)]);
    run(&mut engine, json!({ "selection": ids, "padstack_mode": "front_inner_back", "layer_diameters": "F.Cu=800000,In1.Cu=500000,B.Cu=700000", "edit_layer": "B.Cu", "diameter": 750_000 })).unwrap();
    for at in 0..2 {
        let changed = stack(&engine, at);
        assert_eq!(changed.mode, PadstackMode::FrontInnerBack, "every via takes the mode");
        let sizes = [F_CU, IN1_CU, B_CU].map(|layer| changed.copper_layer(layer).shape.size.x);
        assert_eq!(sizes, [800_000, 500_000, 750_000], "the stack of the first via, with the diameter on the edit layer");
    }
    run(&mut engine, json!({ "selection": [ids[1]], "edit_layer": "In1.Cu", "diameter": 450_000 })).unwrap();
    let second = stack(&engine, 1);
    assert_eq!([F_CU, IN1_CU, B_CU].map(|layer| second.copper_layer(layer).shape.size.x), [800_000, 450_000, 750_000]);
    assert_eq!(stack(&engine, 0).copper_layer(IN1_CU).shape.size.x, 500_000, "the other via keeps its inner diameter");
    assert!(run(&mut engine, json!({ "selection": ids, "padstack_mode": "stacked" })).is_err());
    assert!(run(&mut engine, json!({ "selection": ids, "padstack_mode": "custom", "layer_diameters": "F.Cu" })).is_err());
}

#[test]
fn track_net_change_follows_the_touching_tracks_and_asks_about_pads_and_shorts() {
    let pad = format!("(pad \"1\" smd rect (at 0 -10) (size 1 1) (layers \"F.Cu\") (net \"N1\") (uuid \"{PAD}\"))");
    let mut engine = board("track-net-change", &footprint(&pad));
    let segment = |id: u32, from: &str, to: &str, net: &str, width: &str| {
        format!("(segment (start {from}) (end {to}) (width {width}) (layer \"F.Cu\") (net \"{net}\") (uuid \"cccccccc-0000-4000-8000-0000000001{id:02}\"))")
    };
    for item in [track(), segment(1, "10 0", "20 0", "N1", "0.25"), segment(2, "0 5", "10 5", "N2", "0.25"), segment(3, "0 0.5", "8 0.5", "N3", "0.25"), segment(4, "0 50", "10 50", "N4", "0.25")] {
        engine.apply_batch(&[call("item.add", json!({ "document": "b.kicad_pcb", "text": item }))]).unwrap();
    }
    let run = |engine: &mut Engine, args: Value| engine.apply_batch(&[call("board_item.set_track_via_properties", args)]);
    let nets = |engine: &Engine| -> Vec<String> {
        let board = engine.design().pcb();
        let mut names: Vec<String> = board.tracks.iter().map(|track| match track {
            BoardTrack::Track(track) => board.nets[track.net as usize].clone(),
            BoardTrack::Via(via) => board.nets[via.net as usize].clone(),
        }).collect();
        names.push(board.nets[board.footprints[0].pads[0].net as usize].clone());
        names
    };
    assert_eq!(nets(&engine), ["N1", "N1", "N2", "N3", "N4", "N1"]);
    let refused = run(&mut engine, json!({ "selection": [TRACK], "net": "N4" })).unwrap_err().to_string();
    assert!(refused.contains("R1 pad 1") && refused.contains("N4"), "{refused}");
    run(&mut engine, json!({ "selection": [TRACK], "net": "N4", "connected_pads": "leave" })).unwrap();
    assert_eq!(nets(&engine), ["N1", "N1", "N2", "N3", "N4", "N1"], "leave keeps every net");
    let shorted = run(&mut engine, json!({ "selection": [TRACK], "width": 800_000, "net": "N4", "connected_pads": "change" })).unwrap_err().to_string();
    assert!(shorted.contains("short net N4 with N3"), "{shorted}");
    run(&mut engine, json!({ "selection": [TRACK], "width": 800_000, "net": "N4", "connected_pads": "change", "shorting_nets": "apply" })).unwrap();
    let after = nets(&engine);
    assert_eq!([&after[0], &after[1], &after[2], &after[4], &after[5]], ["N4", "N4", "N2", "N4", "N4"], "the touching track and the pad follow, the far track keeps its net");
    let equal = engine.preview_batch_output(&[call("board_item.set_track_via_properties", json!({ "selection": [TRACK], "net": "N4" }))]).unwrap().0;
    let ids: Vec<&str> = equal.modified.iter().map(|change| change.id.as_str()).collect();
    assert!(ids.iter().all(|id| *id == TRACK), "{ids:?}: the net that the track has already changes nothing beyond the selection");
}

#[test]
fn item_move_moves_a_pad_alone_and_a_selected_footprint_moves_its_pads_once() {
    let pad = format!("(pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\") (uuid \"{PAD}\"))");
    let mut engine = board("move-free-pad", &footprint(&pad));
    let before = (the_footprint(&engine).pos, the_footprint(&engine).pads[0].pos);
    engine.apply_batch(&[call("item.move", json!({ "ids": [PAD], "dx": 500_000, "dy": 250_000 }))]).unwrap();
    assert_eq!(the_footprint(&engine).pos, before.0);
    assert_eq!(the_footprint(&engine).pads[0].pos, before.1 + V2::new(500_000, 250_000));
    engine.undo().unwrap();
    assert_eq!(the_footprint(&engine).pads[0].pos, before.1);
    engine.apply_batch(&[call("item.move", json!({ "ids": [PAD, FOOTPRINT], "dx": 500_000, "dy": 0 }))]).unwrap();
    assert_eq!(the_footprint(&engine).pos, before.0 + V2::new(500_000, 0));
    assert_eq!(the_footprint(&engine).pads[0].pos, before.1 + V2::new(500_000, 0));
}

#[test]
fn rotate_flip_and_delete_take_a_footprint_field_inside_its_footprint_as_kicad_does() {
    const REFERENCE: &str = "cccccccc-0000-4000-8000-000000000004";
    let pad = format!("(pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\") (uuid \"{PAD}\"))");
    let mut engine = board("child-edits", &footprint(&pad));
    let (position, orient, field_at, fields) = (the_footprint(&engine).pos, the_footprint(&engine).orient, the_footprint(&engine).fields[0].text.base.pos, the_footprint(&engine).fields.len());
    engine.apply_batch(&[call("board_item.rotate", json!({ "ids": [REFERENCE], "angle": 90 }))]).unwrap();
    let footprint = the_footprint(&engine);
    assert_eq!((footprint.pos, footprint.orient), (position, orient), "the footprint stays");
    assert_eq!(footprint.fields[0].text.base.pos, field_at, "the field turns about its own position");
    assert_eq!(footprint.fields[0].text.base.angle, EdaAngle(90.0));
    engine.apply_batch(&[call("board_item.flip", json!({ "ids": [REFERENCE] }))]).unwrap();
    assert_eq!(the_footprint(&engine).fields[0].text.layer, crate::pcb::layer::B_FAB);
    assert_eq!(the_footprint(&engine).layer, crate::pcb::layer::F_CU, "the footprint keeps its side");
    engine.apply_batch(&[call("item.delete", json!({ "ids": [REFERENCE] }))]).unwrap();
    assert!(!the_footprint(&engine).fields[0].text.base.visible, "a deleted field is hidden");
    assert_eq!(the_footprint(&engine).fields.len(), fields, "and stays in the footprint");
    engine.apply_batch(&[call("board_item.rotate", json!({ "ids": [PAD], "angle": 90 }))]).unwrap();
    assert_eq!(the_footprint(&engine).orient, orient + EdaAngle(90.0), "a pad stands for its footprint");
    assert!(engine.apply_batch(&[call("item.delete", json!({ "ids": [PAD] }))]).is_err(), "a pad without free pads is refused");
    assert_eq!(the_footprint(&engine).pads.len(), 1, "a pad stays without free pads");
    engine.set_free_pads(true);
    engine.apply_batch(&[call("item.delete", json!({ "ids": [PAD] }))]).unwrap();
    assert!(the_footprint(&engine).pads.is_empty());
}

#[test]
fn move_takes_a_footprint_field_alone_as_kicad_does() {
    const REFERENCE: &str = "cccccccc-0000-4000-8000-000000000004";
    let mut engine = board("child-moves", &footprint(""));
    let (position, field_at) = (the_footprint(&engine).pos, the_footprint(&engine).fields[0].text.base.pos);
    let other = the_footprint(&engine).fields[1].text.base.pos;
    engine.apply_batch(&[call("item.move", json!({ "ids": [REFERENCE], "dx": 2_540_000, "dy": -1_270_000 }))]).unwrap();
    let footprint = the_footprint(&engine);
    assert_eq!(footprint.pos, position, "the footprint stays");
    assert_eq!(footprint.fields[0].text.base.pos, field_at + V2::new(2_540_000, -1_270_000), "the field moves alone");
    assert_eq!(footprint.fields[1].text.base.pos, other, "the other field stays");
    engine.undo().unwrap();
    assert_eq!(the_footprint(&engine).fields[0].text.base.pos, field_at, "one undo restores it");
}

#[test]
fn place_footprint_applies_the_default_styles_of_the_board_only_for_the_kinds_that_are_switched_on() {
    let mut engine = project_with_library();
    let library = engine.design().dir.join("test.pretty");
    std::fs::write(
        library.join("R.kicad_mod"),
        "(footprint \"R\" (version 20241229) (generator \"pcbnew\") (layer \"F.Cu\") \
         (property \"Reference\" \"REF**\" (at 0 -2 0) (layer \"F.SilkS\") (uuid \"dddddddd-0000-4000-8000-000000000021\") \
         (effects (font (size 2 2) (thickness 0.3)))) \
         (property \"Value\" \"R\" (at 0 2 0) (layer \"F.Fab\") (uuid \"dddddddd-0000-4000-8000-000000000022\") \
         (effects (font (size 2 2) (thickness 0.3)))) \
         (pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\") (uuid \"dddddddd-0000-4000-8000-000000000023\")))",
    )
    .unwrap();
    let apply = |engine: &mut Engine, command: &str, args: Value| engine.apply_batch(&[call(command, args)]).unwrap();
    let reference_size = |engine: &Engine| the_footprint(engine).fields[0].text.base.size.x;
    apply(&mut engine, "board.place_footprint", json!({ "footprint": "Test:R", "at": [5_000_000, 6_000_000] }));
    assert_eq!(reference_size(&engine), 2_000_000, "with every switch off the footprint keeps its own style");
    engine.undo().unwrap();
    apply(&mut engine, "board_formatting.set", json!({ "style_fp_fields": true }));
    apply(&mut engine, "board.place_footprint", json!({ "footprint": "Test:R", "at": [5_000_000, 6_000_000] }));
    assert_eq!(reference_size(&engine), 1_000_000, "the field takes the default of its layer once the switch is on");
}

#[test]
fn a_warm_courtyard_session_follows_an_exchange_of_footprints_as_a_fresh_engine_does() {
    let module = |name: &str, half: f64, uuid: u8| {
        format!(
            "(footprint \"{name}\" (version 20241229) (generator \"pcbnew\") (layer \"F.Cu\") \
             (property \"Reference\" \"REF**\" (at 0 -2 0) (layer \"F.SilkS\") (uuid \"dddddddd-0000-4000-8000-0000000001{uuid:02x}\") (effects (font (size 1 1) (thickness 0.15)))) \
             (property \"Value\" \"{name}\" (at 0 2 0) (layer \"F.Fab\") (uuid \"dddddddd-0000-4000-8000-0000000002{uuid:02x}\") (effects (font (size 1 1) (thickness 0.15)))) \
             (fp_rect (start -{half} -1) (end {half} 1) (stroke (width 0.05) (type solid)) (fill none) (layer \"F.CrtYd\") (uuid \"dddddddd-0000-4000-8000-0000000003{uuid:02x}\")) \
             (pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\") (uuid \"dddddddd-0000-4000-8000-0000000004{uuid:02x}\")))"
        )
    };
    let build = || {
        let engine = project_with_library();
        let library = engine.design().dir.join("test.pretty");
        std::fs::write(library.join("R.kicad_mod"), module("R", 1.0, 1)).unwrap();
        std::fs::write(library.join("C.kicad_mod"), module("C", 3.0, 2)).unwrap();
        engine
    };
    let place = |engine: &mut Engine, at: i32| {
        engine.apply_batch(&[call("board.place_footprint", json!({ "footprint": "Test:R", "at": [at, 0] }))]).unwrap();
    };
    let ask = |engine: &mut Engine| {
        let ids: Vec<String> = engine.design().pcb().footprints.iter().map(|footprint| footprint.uuid.to_string()).collect();
        let answer = engine.query("pcb.courtyard_conflicts", &json!({ "items": [ids[0].clone()], "offset": [0, 0], "highlight_moved": true })).unwrap();
        ids.iter().enumerate().fold(answer.to_string(), |text, (k, id)| text.replace(id.as_str(), &format!("footprint {k}")))
    };
    let (mut warm, mut fresh) = (build(), build());
    for engine in [&mut warm, &mut fresh] {
        place(engine, 0);
        place(engine, 4_000_000);
    }
    assert_eq!(warm.design().pcb().footprints.len(), 2);
    let apart = ask(&mut warm);
    for engine in [&mut warm, &mut fresh] {
        engine.apply_batch(&[call("board.exchange_footprints", json!({ "mode": "change", "match": "all", "footprint": "Test:C" }))]).unwrap();
    }
    let after = ask(&mut warm);
    assert_eq!(after, ask(&mut fresh));
    assert_ne!(after, apart, "the wider courtyard of the exchanged footprint reaches the other one");
}

#[test]
fn the_courtyard_facts_follow_placing_and_exchanging_footprints_as_a_fresh_build_does() {
    let module = |name: &str, half: f64, uuid: u8| {
        format!(
            "(footprint \"{name}\" (version 20241229) (generator \"pcbnew\") (layer \"F.Cu\") \
             (property \"Reference\" \"REF**\" (at 0 -2 0) (layer \"F.SilkS\") (uuid \"dddddddd-0000-4000-8000-0000000001{uuid:02x}\") (effects (font (size 1 1) (thickness 0.15)))) \
             (property \"Value\" \"{name}\" (at 0 2 0) (layer \"F.Fab\") (uuid \"dddddddd-0000-4000-8000-0000000002{uuid:02x}\") (effects (font (size 1 1) (thickness 0.15)))) \
             (fp_rect (start -{half} -1) (end {half} 1) (stroke (width 0.05) (type solid)) (fill none) (layer \"F.CrtYd\") (uuid \"dddddddd-0000-4000-8000-0000000003{uuid:02x}\")) \
             (pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\") (uuid \"dddddddd-0000-4000-8000-0000000004{uuid:02x}\")))"
        )
    };
    let mut engine = project_with_library();
    let library = engine.design().dir.join("test.pretty");
    std::fs::write(library.join("R.kicad_mod"), module("R", 1.0, 1)).unwrap();
    std::fs::write(library.join("C.kicad_mod"), module("C", 3.0, 2)).unwrap();
    let equal = |engine: &Engine, rebuilt: usize| {
        let facts = engine.courtyard_facts();
        let fresh = CourtyardFacts::build(engine.design().pcb(), facts.max_error());
        let text = |facts: &CourtyardFacts| facts.courtyards().map(|courtyard| format!("{courtyard:?}")).collect::<Vec<_>>();
        assert_eq!(text(&facts), text(&fresh));
        assert_eq!(facts.rebuilt, rebuilt);
    };
    equal(&engine, 0);
    for (placed, at) in [0, 4_000_000, 8_000_000].into_iter().enumerate() {
        engine.apply_batch(&[call("board.place_footprint", json!({ "footprint": "Test:R", "at": [at, 0] }))]).unwrap();
        equal(&engine, 1);
        assert_eq!(engine.courtyard_facts().courtyards().len(), placed + 1);
    }
    engine.apply_batch(&[call("board.exchange_footprints", json!({ "mode": "change", "match": "all", "footprint": "Test:C" }))]).unwrap();
    equal(&engine, 3);
    engine.undo().unwrap();
    equal(&engine, 3);
    engine.redo().unwrap();
    equal(&engine, 3);
}
