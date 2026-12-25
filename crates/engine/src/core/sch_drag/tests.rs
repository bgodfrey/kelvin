use serde_json::json;

use crate::geom::V2;
use crate::sch::screen::SchItem;

use super::super::sheet_fixture_tests::{open_sheet, root_items, write_sheet};
use super::super::{Call, Engine};

const G: i32 = 12_700;
const W1: &str = "cccccccc-0000-4000-8000-000000000001";
const W2: &str = "cccccccc-0000-4000-8000-000000000002";
const W3: &str = "cccccccc-0000-4000-8000-000000000003";
const NC: &str = "cccccccc-0000-4000-8000-000000000004";
const LABEL: &str = "cccccccc-0000-4000-8000-000000000005";
const JUNCTION: &str = "cccccccc-0000-4000-8000-000000000006";

fn mm(iu: i32) -> f64 {
    f64::from(iu) / 10_000.0
}

fn engine(name: &str, items: &[String]) -> Engine {
    let dir = crate::test_ref::scratch(&format!("sch-drag-{name}"));
    open_sheet(&dir.join("t.kicad_sch"), "cccccccc-0000-4000-8000-0000000000ff", "", &items.join(" "))
}

fn wire(id: &str, start: (i32, i32), end: (i32, i32)) -> String {
    format!(
        "(wire (pts (xy {} {}) (xy {} {})) (stroke (width 0) (type default)) (uuid \"{id}\"))",
        mm(start.0 * G),
        mm(start.1 * G),
        mm(end.0 * G),
        mm(end.1 * G)
    )
}

fn drag(engine: &mut Engine, ids: &[&str], dx: i32, dy: i32) {
    let args = json!({ "ids": ids, "dx": i64::from(dx * G) * 100, "dy": i64::from(dy * G) * 100 });
    engine.apply_batch(&[Call { command: "item.drag".to_string(), args }]).unwrap();
}

fn wires(engine: &Engine) -> Vec<((i32, i32), (i32, i32))> {
    let grid = |p: V2| (p.x / G, p.y / G);
    let mut found: Vec<_> = root_items(engine)
        .iter()
        .filter_map(|item| match item {
            SchItem::Line(line) => Some((grid(line.start), grid(line.end))),
            _ => None,
        })
        .collect();
    found.sort();
    found
}

fn line_ends(engine: &Engine, id: &str) -> ((i32, i32), (i32, i32)) {
    let grid = |p: V2| (p.x / G, p.y / G);
    root_items(engine)
        .iter()
        .find_map(|item| match item {
            SchItem::Line(line) if line.uuid.to_string() == id => Some((grid(line.start), grid(line.end))),
            _ => None,
        })
        .unwrap()
}

#[test]
fn wire_drag_cases() {
    let cases: [(&str, fn()); 2] = [("wire_to_a_no_connect_bends", || {
                let no_connect = format!("(no_connect (at {} {}) (uuid \"{NC}\"))", mm(4 * G), mm(4 * G));
                let mut engine = engine("bend", &[wire(W1, (0, 0), (4, 0)), wire(W2, (4, 0), (4, 4)), no_connect]);
                drag(&mut engine, &[W1], 2, 0);
                assert_eq!(line_ends(&engine, W1), ((2, 0), (6, 0)));
                assert_eq!(line_ends(&engine, W2), ((6, 0), (6, 1)));
                assert_eq!(wires(&engine), vec![((2, 0), (6, 0)), ((4, 1), (4, 4)), ((6, 0), (6, 1)), ((6, 1), (4, 1))]);
                assert!(!root_items(&engine).iter().any(|item| matches!(item, SchItem::Junction(_))));
                        }),
        ("wire_in_the_move_direction_slides", || {
                let mut engine = engine("slide", &[wire(W1, (0, 0), (4, 0)), wire(W2, (4, 0), (4, 4)), wire(W3, (4, 4), (8, 4))]);
                drag(&mut engine, &[W1], 2, 0);
                assert_eq!(wires(&engine), vec![((2, 0), (6, 0)), ((6, 0), (6, 4)), ((6, 4), (8, 4))]);
                assert_eq!(line_ends(&engine, W3), ((6, 4), (8, 4)));
                        }),
    ];
    crate::test_ref::run_cases(&cases);
}


fn split(engine: &mut Engine, command: &str, at: (i32, i32), dx: i32, dy: i32) {
    let nm = |grid: i32| i64::from(grid * G) * 100;
    let args = json!({ "ids": [W1], "at": [nm(at.0), nm(at.1)], "dx": nm(dx), "dy": nm(dy) });
    engine.apply_batch(&[Call { command: command.to_string(), args }]).unwrap();
}

#[test]
fn wire_split_cases() {
    let cases: [(&str, fn()); 3] = [("break_moves_the_corner", || {
                let mut engine = engine("break", &[wire(W1, (0, 0), (4, 0))]);
                split(&mut engine, "wire.break", (2, 0), 0, 2);
                assert_eq!(line_ends(&engine, W1), ((0, 0), (2, 2)));
                assert_eq!(wires(&engine), vec![((0, 0), (2, 2)), ((2, 2), (4, 0))]);
                        }),
        ("break_in_place_merges_again", || {
                let mut engine = engine("break-zero", &[wire(W1, (0, 0), (4, 0))]);
                split(&mut engine, "wire.break", (2, 0), 0, 0);
                assert_eq!(wires(&engine), vec![((0, 0), (4, 0))]);
                        }),
        ("slice_leaves_a_gap", || {
                let mut engine = engine("slice", &[wire(W1, (0, 0), (4, 0))]);
                split(&mut engine, "wire.slice", (2, 0), -1, 0);
                assert_eq!(wires(&engine), vec![((0, 0), (1, 0)), ((2, 0), (4, 0))]);
                        }),
    ];
    crate::test_ref::run_cases(&cases);
}



#[test]
fn label_off_a_junction_gets_a_wire() {
    let label = format!("(label \"N1\" (at {} 0 0) (effects (font (size 1.27 1.27))) (uuid \"{LABEL}\"))", mm(4 * G));
    let junction = format!("(junction (at {} 0) (diameter 0) (color 0 0 0 0) (uuid \"{JUNCTION}\"))", mm(4 * G));
    let mut engine = engine("label", &[label, junction]);
    drag(&mut engine, &[LABEL], 2, 0);
    assert_eq!(wires(&engine), vec![((6, 0), (4, 0))]);
    let labels: Vec<V2> = root_items(&engine)
        .iter()
        .filter_map(|item| match item {
            SchItem::Label(label) => Some(label.text.pos),
            _ => None,
        })
        .collect();
    assert_eq!(labels, vec![V2::new(6 * G, 0)]);
    assert!(!root_items(&engine).iter().any(|item| matches!(item, SchItem::Junction(_))));
}

const OFF: i32 = 2_540;
const TEXT: &str = "cccccccc-0000-4000-8000-000000000007";
const SHEET: &str = "cccccccc-0000-4000-8000-000000000008";

fn wire_at(id: &str, start: V2, end: V2) -> String {
    format!(
        "(wire (pts (xy {} {}) (xy {} {})) (stroke (width 0) (type default)) (uuid \"{id}\"))",
        mm(start.x),
        mm(start.y),
        mm(end.x),
        mm(end.y)
    )
}

fn align(engine: &mut Engine, ids: &[&str]) {
    engine.apply_batch(&[Call { command: "item.align_to_grid".to_string(), args: json!({ "ids": ids }) }]).unwrap();
}

fn ends(engine: &Engine, id: &str) -> (V2, V2) {
    root_items(engine)
        .iter()
        .find_map(|item| match item {
            SchItem::Line(line) if line.uuid.to_string() == id => Some((line.start, line.end)),
            _ => None,
        })
        .unwrap()
}

#[test]
fn align_to_grid_cases() {
    let cases: [(&str, fn()); 4] = [("align_to_grid_moves_each_wire_end_with_the_wire_ends_there", || {
                let corner = V2::new(4 * G + OFF, 0);
                let mut engine = engine("align-wire", &[wire_at(W1, V2::ZERO, corner), wire_at(W2, corner, V2::new(4 * G + OFF, 4 * G))]);
                align(&mut engine, &[W1]);
                assert_eq!(ends(&engine, W1), (V2::ZERO, V2::new(4 * G, 0)));
                assert_eq!(ends(&engine, W2), (V2::new(4 * G, 0), V2::new(4 * G + OFF, 4 * G)));
                        }),
        ("align_to_grid_moves_a_label_and_the_wire_end_on_it", || {
                let at = V2::new(4 * G + OFF, 0);
                let label = format!("(label \"N1\" (at {} 0 0) (effects (font (size 1.27 1.27))) (uuid \"{LABEL}\"))", mm(at.x));
                let mut engine = engine("align-label", &[wire_at(W1, V2::ZERO, at), label]);
                align(&mut engine, &[LABEL]);
                assert_eq!(ends(&engine, W1), (V2::ZERO, V2::new(4 * G, 0)));
                let labels: Vec<V2> = root_items(&engine)
                    .iter()
                    .filter_map(|item| match item {
                        SchItem::Label(label) => Some(label.text.pos),
                        _ => None,
                    })
                    .collect();
                assert_eq!(labels, vec![V2::new(4 * G, 0)]);
                        }),
        ("align_to_grid_puts_a_text_on_the_text_grid", || {
                let text = format!(
                    "(text \"T\" (exclude_from_sim no) (at {} {} 0) (effects (font (size 1.27 1.27))) (uuid \"{TEXT}\"))",
                    mm(G + 1_000),
                    mm(1_000)
                );
                let mut engine = engine("align-text", &[text]);
                align(&mut engine, &[TEXT]);
                let texts: Vec<V2> = root_items(&engine)
                    .iter()
                    .filter_map(|item| match item {
                        SchItem::Text(text) => Some(text.text.pos),
                        _ => None,
                    })
                    .collect();
                assert_eq!(texts, vec![V2::new(G, 0)]);
                        }),
        ("align_to_grid_snaps_the_corners_and_the_pins_of_a_sheet", || {
                let dir = crate::test_ref::scratch("sch-drag-align-sheet");
                write_sheet(&dir.join("s.kicad_sch"), "cccccccc-0000-4000-8000-0000000000fe", "", "");
                let sheet = format!(
                    "(sheet (at {x} {y}) (size {w} {h}) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no) \
                     (stroke (width 0.1524) (type solid)) (fill (color 0 0 0 0.0000)) (uuid \"{SHEET}\") \
                     (property \"Sheetname\" \"S\" (at {x} {y} 0) (effects (font (size 1.27 1.27)) (justify left bottom))) \
                     (property \"Sheetfile\" \"s.kicad_sch\" (at {x} {h} 0) (effects (font (size 1.27 1.27)) (justify left top))) \
                     (pin \"P\" input (at {px} {py} 0) (uuid \"{W3}\") (effects (font (size 1.27 1.27)) (justify right))) \
                     (instances (project \"t\" (path \"/cccccccc-0000-4000-8000-0000000000ff\" (page \"2\")))))",
                    x = mm(G + OFF),
                    y = mm(G),
                    w = mm(10 * G),
                    h = mm(10 * G - OFF),
                    px = mm(11 * G + OFF),
                    py = mm(5 * G + 1_000),
                );
                let mut engine = engine("align-sheet", &[sheet]);
                align(&mut engine, &[SHEET]);
                let sheet = root_items(&engine).into_iter().find_map(|item| if let SchItem::Sheet(sheet) = item { Some(sheet) } else { None }).unwrap();
                assert_eq!((sheet.position, sheet.size), (V2::new(G, G), V2::new(10 * G, 10 * G)));
                assert_eq!(sheet.pins[0].text.pos, V2::new(11 * G, 5 * G));
                        }),
    ];
    crate::test_ref::run_cases(&cases);
}




#[test]
fn a_wire_with_only_its_end_point_selected_keeps_what_its_start_point_touches_in_a_drag() {
    let no_connect = |id: &str| format!("(no_connect (at {} {}) (uuid \"{id}\"))", mm(0), mm(0));
    let mut whole = engine("end-whole", &[wire(W1, (0, 0), (4, 0)), no_connect(NC)]);
    drag(&mut whole, &[W1], 0, 2);
    assert_eq!(wires(&whole), vec![((0, 2), (4, 2))], "both end points follow");

    let mut end_only = engine("end-only", &[wire(W1, (0, 0), (4, 0)), no_connect(NC)]);
    let args = json!({ "ids": [W1], "end_only": [W1], "dx": 0, "dy": i64::from(2 * G) * 100 });
    end_only.apply_batch(&[Call { command: "item.drag".to_string(), args }]).unwrap();
    let found = wires(&end_only);
    assert!(found.iter().any(|(start, end)| *start == (0, 0) || *end == (0, 0)), "a wire stays on the no-connect: {found:?}");
    assert!(found.iter().any(|(start, end)| *start == (4, 2) || *end == (4, 2)), "the end point follows: {found:?}");
    assert!(found.len() > 1 && !found.contains(&((0, 2), (4, 2))), "the start point stays and the wire bends: {found:?}");
}
