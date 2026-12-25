// Port of KiCad 10.0.8 eeschema/tools/sch_point_editor.cpp (addCorner, removeCorner, removeCornerCondition).

use crate::core::ReadScope;
use serde_json::{Value, json};

use crate::geom::seg::Seg;
use crate::kiid::Kiid;
use crate::pcb::point_editor::{EditPoints, Edited};
use crate::sch::point_editor;
use crate::sch::screen::SchItem;
use crate::geom::V2;
use crate::sch::items::{Bitmap, Line, LineLayer, Table};
use crate::sch::point_editor_table::{move_table_cell_point, table_cell_points};
use crate::sch::sheet::Sheet;
use crate::sch::shape::{Shape, ShapeKind};
use crate::sch::text::TextBox;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{DocId, Item};
use super::pcb_corner::{ARC_MODES, arc_mode, edited_handle};
use super::queries::QueryDef;
use super::{CommandError, Engine, sch_create, sch_draw};

pub(super) const POINT: ArgDef = ArgDef::new("point", ArgKind::Integer, "Index, from 0, of an edit point as the matching edit_points query lists it. Give exactly one of point and line; omit this when line is given.");
pub(super) const LINE: ArgDef = ArgDef::new("line", ArgKind::Integer, "Index, from 0, of the side whose centre moves, as the matching edit_points query lists it. Give exactly one of point and line; omit this when point is given.");
pub(super) const TO: ArgDef = ArgDef::new("to", ArgKind::Point, "The new position [x, y] in nanometres, a multiple of 100; an arc edit also takes it as the cursor.").required();
pub(super) const ARC_MODE: ArgDef = ArgDef::new("arc_mode", ArgKind::Text, "How an arc follows its points, as KiCad's arc edit mode.")
    .default("\"keep_center_adjust_angle_radius\"")
    .values(ARC_MODES);

pub(super) const ITEM_EDIT_POINTS: QueryDef = QueryDef {
    name: "sch_item.edit_points",
    effects: &[],
    scope: ReadScope::Schematic,
    title: "Edit points of a schematic item",
    description: "The handles of KiCad's point editor on a graphic shape or line, image, rule area, text box, table cell or hierarchical sheet of a schematic sheet: the points,                   and the sides, each with its two points and the centre that sch_item.move_point moves, in nanometres.                   A rectangle has its four corners, its centre and its corner radius, an arc its start, midpoint, end and                   centre, a circle its centre and a point on it, a Bezier curve its ends and control points, a polyline                   and a rule area their corners. An indicator side has no centre.",
    args: &[ArgDef::new("id", ArgKind::Id, "Uuid of a graphic shape, graphic (non-wire) line, image, rule area, hierarchical sheet, text box or table cell.").required()],
    run: item_edit_points,
};

pub(super) const ITEM_MOVE_POINT: CommandDef = CommandDef {
    name: "sch_item.move_point",
    effects: &[],
    title: "Move a point of a schematic item",
    description: "One step of a drag of the point editor on a graphic shape or line, image, rule area, hierarchical sheet, text box or table cell of a schematic sheet: the edit                   point, or the centre of the side, goes to `to`, and the shape follows as KiCad's point editor updates                   it. A moved point of a polyline turns no arc into a corner, as the schematic has none.                   sch_item.edit_points lists the points and the sides.",
    args: &[ArgDef::new("id", ArgKind::Id, "Uuid of a graphic shape, graphic (non-wire) line, image, rule area, hierarchical sheet, text box or table cell.").required(), POINT, LINE, TO, ARC_MODE],
    kicad_actions: &["eeschema.PointEditor.addCorner", "pcbnew.PointEditor.arcKeepCenter", "pcbnew.PointEditor.arcKeepRadius", "pcbnew.PointEditor.arcKeepEndpoint"],
    run: item_move_point,
};

pub(super) fn edit_points_value(points: &EditPoints) -> Value {
    let nm = |value: i32| i64::from(value) * 100;
    let lines: Vec<Value> = points
        .lines
        .iter()
        .enumerate()
        .map(|(index, line)| {
            let center = line.has_center_point.then(|| points.position(Edited::Line(index))).map(|c| [nm(c.x), nm(c.y)]);
            json!({ "origin": line.origin, "end": line.end, "center": center })
        })
        .collect();
    json!({ "points": points.points.iter().map(|p| [nm(p.x), nm(p.y)]).collect::<Vec<_>>(), "lines": lines })
}

enum Target {
    Line(Line),
    Bitmap(Bitmap),
    Shape(Shape),
    TextBox(TextBox),
    Sheet(Sheet),
    TableCell(Table, usize),
}

fn table_cell_target(design: &super::design::Design, id: Kiid) -> Option<(DocId, Target)> {
    let Err(CommandError::InsideItem { parent, .. }) = design.find_one(id) else { return None };
    let (doc @ DocId::Screen(_), _) = design.find_one(parent).ok()? else { return None };
    let Some(SchItem::Table(table)) = design.sch_item(doc, parent) else { return None };
    let cell = table.cells.iter().position(|cell| cell.uuid == id)?;
    Some((doc, Target::TableCell(table.clone(), cell)))
}

fn sheet_target(design: &super::design::Design, id: Kiid) -> Result<(DocId, Target), CommandError> {
    if let Some(found) = table_cell_target(design, id) {
        return Ok(found);
    }
    let (doc, _) = design.find_one(id)?;
    let found = design.sch_item(doc, id);
    match found {
        Some(SchItem::Line(line)) if line.layer == LineLayer::Notes => Ok((doc, Target::Line(line.clone()))),
        Some(SchItem::Bitmap(bitmap)) => Ok((doc, Target::Bitmap(bitmap.clone()))),
        Some(SchItem::Shape(shape)) => Ok((doc, Target::Shape(shape.clone()))),
        Some(SchItem::RuleArea(area)) => Ok((doc, Target::Shape(area.polyline.clone()))),
        Some(SchItem::TextBox(text_box)) => Ok((doc, Target::TextBox(text_box.clone()))),
        Some(SchItem::Sheet(sheet)) => Ok((doc, Target::Sheet(sheet.clone()))),
        _ => Err(CommandError::Refused(format!("{id} is not a graphic shape, a graphic line, an image, a rule area, a text box or a sheet"))),
    }
}

fn item_edit_points(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let (_, target) = sheet_target(engine.design(), args.id("id"))?;
    Ok(edit_points_value(&match target {
        Target::Line(line) => point_editor::line_points(&line),
        Target::Bitmap(bitmap) => point_editor::bitmap_points(&bitmap),
        Target::Shape(shape) => point_editor::edit_points(&shape),
        Target::TextBox(text_box) => point_editor::text_box_points(&text_box),
        Target::Sheet(sheet) => point_editor::sheet_points(&sheet),
        Target::TableCell(table, cell) => table_cell_points(&table, cell),
    }))
}

fn item_move_point(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = args.id("id");
    let (doc, target) = sheet_target(commit.design(), id)?;
    let to = sch_create::point_iu("to", args.point("to"))?;
    let edited = edited_handle(args)?;
    let mut followers = Vec::new();
    let moved = match target {
        Target::Sheet(mut sheet) => {
            let old: Vec<V2> = sheet.pins.iter().map(|pin| pin.text.pos).collect();
            let moved = point_editor::move_sheet_point(&mut sheet, edited, to, &commit.design().drawing);
            followers = pin_followers(commit, doc, &old, &sheet);
            moved.then_some(Target::Sheet(sheet))
        }
        Target::Line(mut line) => {
            followers = line_followers(commit, doc, &line, edited, to);
            point_editor::move_line_point(&mut line, edited, to).then_some(Target::Line(line))
        }
        Target::Bitmap(mut bitmap) => point_editor::move_bitmap_point(&mut bitmap, edited, to).then_some(Target::Bitmap(bitmap)),
        Target::Shape(mut shape) => point_editor::move_point(&mut shape, edited, to, arc_mode(args.text("arc_mode"))).then_some(Target::Shape(shape)),
        Target::TextBox(mut text_box) => {
            let min_size = sch_draw::text_box_min_size(commit.design(), doc, &text_box);
            point_editor::move_text_box_point(&mut text_box, edited, to, min_size).then_some(Target::TextBox(text_box))
        }
        Target::TableCell(mut table, cell) => move_table_cell_point(&mut table, cell, edited, to).then_some(Target::TableCell(table, cell)),
    };
    let Some(moved) = moved else { return Err(CommandError::argument("point", format!("{id} has no movable handle {edited:?}"))) };
    if let Target::TableCell(table, _) = moved {
        return commit.modify(doc, table.uuid, |item| *item = Item::Sch(SchItem::Table(table)));
    }
    commit.modify(doc, id, |item| match (item, moved) {
        (Item::Sch(SchItem::Line(old)), Target::Line(line)) => *old = line,
        (Item::Sch(SchItem::Bitmap(old)), Target::Bitmap(bitmap)) => *old = bitmap,
        (Item::Sch(SchItem::Shape(old)), Target::Shape(shape)) => *old = shape,
        (Item::Sch(SchItem::RuleArea(area)), Target::Shape(shape)) => area.polyline = shape,
        (Item::Sch(SchItem::TextBox(old)), Target::TextBox(text_box)) => *old = text_box,
        (Item::Sch(SchItem::Sheet(old)), Target::Sheet(sheet)) => *old = sheet,
        _ => {}
    })?;
    for (follower, start, end, position) in followers {
        commit.modify(doc, follower, |item| match item {
            Item::Sch(SchItem::Line(line)) => {
                line.start = start.unwrap_or(line.start);
                line.end = end.unwrap_or(line.end);
            }
            Item::Sch(SchItem::NoConnect(no_connect)) => no_connect.position = position.unwrap_or(no_connect.position),
            _ => {}
        })?;
    }
    Ok(())
}

type Follower = (Kiid, Option<V2>, Option<V2>, Option<V2>);

fn line_followers(commit: &Commit, doc: DocId, line: &Line, edited: Edited, to: V2) -> Vec<Follower> {
    let (mut at_start, mut at_end): (Option<(Kiid, bool)>, Option<(Kiid, bool)>) = (None, None);
    for item in &commit.design().screen(doc).items {
        let SchItem::Line(test) = item else { continue };
        if test.layer != LineLayer::Notes || test.uuid == line.uuid {
            continue;
        }
        if test.start == line.start {
            at_start = Some((test.uuid, true));
        } else if test.end == line.start {
            at_start = Some((test.uuid, false));
        } else if test.start == line.end {
            at_end = Some((test.uuid, true));
        } else if test.end == line.end {
            at_end = Some((test.uuid, false));
        }
    }
    let new = |old: V2, point: usize| if edited == Edited::Point(point) { to } else { old };
    [(at_start, new(line.start, 0)), (at_end, new(line.end, 1))]
        .into_iter()
        .filter_map(|(connected, position)| connected.map(|(id, start)| if start { (id, Some(position), None, None) } else { (id, None, Some(position), None) }))
        .collect()
}

fn pin_followers(commit: &Commit, doc: DocId, old: &[V2], sheet: &Sheet) -> Vec<Follower> {
    let mut followers = Vec::new();
    for item in &commit.design().screen(doc).items {
        match item {
            SchItem::Line(line) if matches!(line.layer, LineLayer::Wire | LineLayer::Bus) => {
                let moved = |at: V2| old.iter().position(|&pin| pin == at).map(|index| sheet.pins[index].text.pos).filter(|&new| new != at);
                let (start, end) = (moved(line.start), moved(line.end));
                if start.is_some() || end.is_some() {
                    followers.push((line.uuid, start, end, None));
                }
            }
            SchItem::NoConnect(no_connect) => {
                let moved = old.iter().position(|&pin| pin == no_connect.position).map(|index| sheet.pins[index].text.pos).filter(|&new| new != no_connect.position);
                if moved.is_some() {
                    followers.push((no_connect.uuid, None, None, moved));
                }
            }
            _ => {}
        }
    }
    followers
}

const ARGS: &[ArgDef] = &[
    ArgDef::new("id", ArgKind::Id, "The graphic polyline or the rule area.").required(),
    ArgDef::new("at", ArgKind::Point, "The corner in nanometres, a multiple of 100.").required(),
];

pub(super) const SHAPE_ADD_CORNER: CommandDef = CommandDef {
    name: "shape.add_corner",
    effects: &[],
    title: "Add corner",
    description: "Adds a corner to a graphic polyline or a rule area, as KiCad's point editor does: the corner divides \
                  the segment nearest to the point, the first one of equal distances. A rule area's outline is closed, \
                  so its last segment returns to the first corner; a polyline's is open.",
    args: ARGS,
    kicad_actions: &["eeschema.PointEditor.addCorner"],
    run: shape_add_corner,
};

pub(super) const SHAPE_REMOVE_CORNER: CommandDef = CommandDef {
    name: "shape.remove_corner",
    effects: &[],
    title: "Remove corner",
    description: "Removes the corner at the point from a graphic polyline with more than two corners or a rule area \
                  with more than three, as KiCad's point editor does. When the first corner also closes the outline \
                  as the last one, the new first corner closes it.",
    args: ARGS,
    kicad_actions: &["eeschema.PointEditor.removeCorner"],
    run: shape_remove_corner,
};

fn corners(commit: &Commit, id: Kiid) -> Result<(DocId, Vec<crate::geom::V2>, bool), CommandError> {
    let doc = commit.find(id)?;
    let found = commit.design().sch_item(doc, id);
    match found {
        Some(SchItem::Shape(shape)) if shape.kind == ShapeKind::Poly => Ok((doc, shape.points.clone(), false)),
        Some(SchItem::RuleArea(area)) => Ok((doc, area.polyline.points.clone(), true)),
        _ => Err(CommandError::argument("id", format!("{id} is not a graphic polyline or a rule area"))),
    }
}

fn store(commit: &mut Commit, doc: DocId, id: Kiid, points: Vec<crate::geom::V2>) -> Result<(), CommandError> {
    commit.modify(doc, id, |item| match item {
        Item::Sch(SchItem::Shape(shape)) => shape.points = points,
        Item::Sch(SchItem::RuleArea(area)) => area.polyline.points = points,
        _ => {}
    })
}

fn shape_add_corner(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = args.id("id");
    let (doc, mut points, closed) = corners(commit, id)?;
    if points.is_empty() {
        return Err(CommandError::Refused(format!("{id} has no corners")));
    }
    let at = sch_create::point_iu("at", args.point("at"))?;
    let segments = if closed { points.len() } else { points.len() - 1 };
    let mut nearest = (i32::MAX, 0);
    for index in 0..segments {
        let distance = Seg::new(points[index], points[(index + 1) % points.len()]).distance(at);
        if distance < nearest.0 {
            nearest = (distance, index);
        }
    }
    points.insert(nearest.1 + 1, at);
    store(commit, doc, id, points)
}

fn shape_remove_corner(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = args.id("id");
    let (doc, mut points, closed) = corners(commit, id)?;
    let minimum = if closed { 3 } else { 2 };
    if points.len() <= minimum {
        return Err(CommandError::Refused(format!("{id} has {} corners, the fewest it can have", points.len())));
    }
    let at = sch_create::point_iu("at", args.point("at"))?;
    let index = points.iter().position(|&point| point == at).ok_or_else(|| CommandError::argument("at", "no corner is at the point".to_string()))?;
    let last = points.len() - 1;
    if index == 0 && points[0] == points[last] {
        points.remove(0);
        points[last - 1] = points[0];
    } else {
        points.remove(index);
    }
    store(commit, doc, id, points)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::geom::V2;
    use crate::sch::screen::SchItem;

    use super::super::sheet_fixture_tests::open_sheet;
    use super::super::{Call, Engine};

    const G: i32 = 12_700;
    const POLY: &str = "dddddddd-0000-4000-8000-000000000001";
    const AREA: &str = "dddddddd-0000-4000-8000-000000000002";

    fn pts(points: &[(i32, i32)]) -> String {
        points.iter().map(|&(x, y)| format!("(xy {} {})", f64::from(x * G) / 10_000.0, f64::from(y * G) / 10_000.0)).collect::<Vec<_>>().join(" ")
    }

    fn engine(name: &str, poly: &[(i32, i32)], area: &[(i32, i32)]) -> Engine {
        let dir = crate::test_ref::scratch(&format!("sch-corner-{name}"));
            let shape = |points: &[(i32, i32)], id: &str| {
            format!("(polyline (pts {}) (stroke (width 0) (type default)) (fill (type none)) (uuid \"{id}\"))", pts(points))
        };
        open_sheet(
            &dir.join("t.kicad_sch"),
            "dddddddd-0000-4000-8000-0000000000ff",
            "",
            &format!("{} (rule_area (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no) {})", shape(poly, POLY), shape(area, AREA)),
        )
    }

    fn edit(engine: &mut Engine, command: &str, id: &str, at: (i32, i32)) -> bool {
        let args = json!({ "id": id, "at": [i64::from(at.0 * G) * 100, i64::from(at.1 * G) * 100] });
        engine.apply_batch(&[Call { command: command.to_string(), args }]).is_ok()
    }

    fn corners(engine: &Engine, id: &str) -> Vec<(i32, i32)> {
        let design = engine.design();
        let points = design.screen(design.documents()[0]).items.iter().find_map(|item| match item {
            SchItem::Shape(shape) if shape.uuid.to_string() == id => Some(shape.points.clone()),
            SchItem::RuleArea(area) if area.polyline.uuid.to_string() == id => Some(area.polyline.points.clone()),
            _ => None,
        });
        points.unwrap().iter().map(|&V2 { x, y }| (x / G, y / G)).collect()
    }

    #[test]
    fn shape_corners_cases() {
        let cases: [(&str, fn()); 3] = [("a_corner_divides_the_nearest_segment", || {
                    let mut engine = engine("nearest", &[(0, 0), (10, 0), (10, 10)], &[(0, 0), (10, 0), (10, 10), (0, 10)]);
                    assert!(edit(&mut engine, "shape.add_corner", POLY, (5, 1)));
                    assert_eq!(corners(&engine, POLY), [(0, 0), (5, 1), (10, 0), (10, 10)]);
                    assert!(edit(&mut engine, "shape.add_corner", AREA, (0, 5)));
                    assert_eq!(corners(&engine, AREA), [(0, 0), (10, 0), (10, 10), (0, 10), (0, 5)]);
                                        }),
            ("a_corner_goes_only_above_the_minimum", || {
                    let mut engine = engine("minimum", &[(0, 0), (10, 0)], &[(0, 0), (10, 0), (10, 10)]);
                    assert!(!edit(&mut engine, "shape.remove_corner", POLY, (0, 0)));
                    assert!(!edit(&mut engine, "shape.remove_corner", AREA, (0, 0)));
                    assert!(edit(&mut engine, "shape.add_corner", AREA, (5, 5)));
                    assert!(!edit(&mut engine, "shape.remove_corner", AREA, (3, 3)));
                    assert!(edit(&mut engine, "shape.remove_corner", AREA, (10, 0)));
                    assert_eq!(corners(&engine, AREA), [(0, 0), (10, 10), (5, 5)]);
                                        }),
            ("the_new_first_corner_closes_the_outline", || {
                    let mut engine = engine("closing", &[(0, 0), (10, 0), (10, 10), (0, 0)], &[(0, 0), (10, 0), (10, 10)]);
                    assert!(edit(&mut engine, "shape.remove_corner", POLY, (0, 0)));
                    assert_eq!(corners(&engine, POLY), [(10, 0), (10, 10), (10, 0)]);
                                        }),
        ];
        crate::test_ref::run_cases(&cases);
    }



    #[test]
    fn the_point_editor_moves_a_corner_and_a_side_of_a_rule_area_and_a_polyline_and_one_undo_gives_each_back() {
        let mut engine = engine("move", &[(0, 0), (10, 0), (10, 10)], &[(0, 0), (10, 0), (10, 10), (0, 10)]);
        let nm = |value: i32| i64::from(value * G) * 100;
        let handles = |engine: &Engine, id: &str| engine.query("sch_item.edit_points", &json!({ "id": id })).unwrap();
        let before = handles(&engine, AREA);
        assert_eq!(before["points"][2], json!([nm(10), nm(10)]));
        assert_eq!(before["lines"].as_array().unwrap().len(), 4);
        let apply = |engine: &mut Engine, id: &str, handle: (&str, usize), to: (i32, i32)| {
            let mut args = json!({ "id": id, "to": [nm(to.0), nm(to.1)] });
            args[handle.0] = json!(handle.1);
            engine.apply_batch(&[Call { command: "sch_item.move_point".to_string(), args }]).is_ok()
        };
        assert!(apply(&mut engine, AREA, ("point", 2), (12, 11)));
        assert_eq!(corners(&engine, AREA), [(0, 0), (10, 0), (12, 11), (0, 10)]);
        assert!(apply(&mut engine, AREA, ("line", 3), (3, 7)));
        assert_eq!(corners(&engine, AREA), [(3, 2), (10, 0), (12, 11), (3, 12)], "the side from the last corner to the first moves both");
        assert!(apply(&mut engine, POLY, ("point", 1), (14, 2)));
        assert_eq!(corners(&engine, POLY), [(0, 0), (14, 2), (10, 10)]);
        assert!(!apply(&mut engine, POLY, ("point", 7), (0, 0)));
        while engine.undo().is_some() {}
        assert_eq!(handles(&engine, AREA), before);
    }

    #[test]
    fn the_point_editor_resizes_a_text_box_but_never_below_its_text() {
        let mut engine = engine("text-box", &[(0, 0), (10, 0)], &[(0, 0), (10, 0), (10, 10)]);
        let nm = |value: i32| i64::from(value * G) * 100;
        engine
            .apply_batch(&[Call { command: "text_box.add".to_string(), args: json!({ "document": "t.kicad_sch", "text": "one
two
three", "start": [nm(20), nm(20)], "end": [nm(60), nm(40)], "size": 1_270_000 }) }])
            .unwrap();
        let id = engine.design().screen(engine.design().documents()[0]).items.iter().find_map(|item| match item {
            SchItem::TextBox(text_box) => Some(text_box.uuid.to_string()),
            _ => None,
        });
        let id = id.expect("the text box is on the sheet");
        let handles = engine.query("sch_item.edit_points", &json!({ "id": id })).unwrap();
        assert_eq!(handles["points"].as_array().unwrap().len(), 6);
        let moved = engine.apply_batch(&[Call { command: "sch_item.move_point".to_string(), args: json!({ "id": id, "point": 3, "to": [nm(80), nm(21)] }) }]);
        assert!(moved.is_ok());
        let after = engine.query("sch_item.edit_points", &json!({ "id": id })).unwrap();
        assert_eq!(after["points"][3][0], json!(nm(80)));
        assert!(after["points"][3][1].as_i64().unwrap() > nm(21), "the bottom stops where the three lines of text end: {after}");
    }

    #[test]
    fn the_point_editor_resizes_a_sheet_keeps_its_pins_on_the_edge_and_drags_the_wire_on_a_pin() {
        let mut engine = engine("sheet", &[(0, 0), (10, 0)], &[(0, 0), (10, 0), (10, 10)]);
        let mm = |value: i64| value * 1_000_000;
        let call = |command: &str, args: serde_json::Value| Call { command: command.to_string(), args };
        engine.apply_batch(&[call("sheet.add", json!({ "document": "t.kicad_sch", "name": "S", "file": "s.kicad_sch", "at": [mm(100), mm(100)], "size": [mm(30), mm(20)] }))]).unwrap();
        let sheet = engine.design().screen(engine.design().documents()[0]).items.iter().find_map(|item| match item {
            SchItem::Sheet(sheet) => Some(sheet.uuid.to_string()),
            _ => None,
        });
        let sheet = sheet.expect("the sheet is on the screen");
        engine.apply_batch(&[call("sheet_pin.add", json!({ "sheet": sheet, "name": "P", "side": "right" }))]).unwrap();
        let pin = |engine: &Engine| {
            engine.design().screen(engine.design().documents()[0]).items.iter().find_map(|item| match item {
                SchItem::Sheet(sheet) => Some((sheet.position, sheet.size, sheet.pins[0].text.pos)),
                _ => None,
            })
        };
        let (position, size, at) = pin(&engine).unwrap();
        assert_eq!(at.x, position.x + size.x, "the pin is on the right edge");
        let nm = |value: i32| i64::from(value) * 100;
        engine.apply_batch(&[call("wire.add", json!({ "document": "t.kicad_sch", "points": [[nm(at.x), nm(at.y)], [nm(at.x + 300_000), nm(at.y)]] }))]).unwrap();
        let moved = engine.apply_batch(&[call("sch_item.move_point", json!({ "id": sheet, "point": 3, "to": [nm(position.x + size.x + 100_000), nm(position.y + size.y + 50_000)] }))]);
        assert!(moved.is_ok(), "{moved:?}");
        let (new_position, new_size, new_at) = pin(&engine).unwrap();
        assert_eq!((new_position, new_size), (position, V2::new(size.x + 100_000, size.y + 50_000)));
        assert_eq!(new_at.x, position.x + new_size.x, "the pin follows the right edge");
        let wire_starts: Vec<V2> = engine.design().screen(engine.design().documents()[0]).items.iter().filter_map(|item| match item {
            SchItem::Line(line) => Some(line.start),
            _ => None,
        }).collect();
        assert!(wire_starts.contains(&new_at), "the wire stays on the pin: {wire_starts:?} against {new_at:?}");
        engine.apply_batch(&[call("sch_item.move_point", json!({ "id": sheet, "point": 3, "to": [nm(position.x), nm(position.y)] }))]).unwrap();
        let (_, small, _) = pin(&engine).unwrap();
        assert_eq!(small, V2::new(127_000, 38_100), "no smaller than 500 mil by 150 mil, with only a pin on the right");
        while engine.undo().is_some() {}
    }

    const L1: &str = "dddddddd-0000-4000-8000-000000000011";
    const L2: &str = "dddddddd-0000-4000-8000-000000000012";
    const IMAGE: &str = "dddddddd-0000-4000-8000-000000000013";
    const PNG_200_BY_100: &str = "iVBORw0KGgoAAAANSUhEUgAAAMgAAABkCAAAAADm7SDXAAAAKUlEQVR42u3BAQEAAACCIP+vbkhAAQAAAAAAAAAAAAAAAAAAAAAAAPBiToQAAUDCSS0AAAAASUVORK5CYII=";

    fn engine_with(name: &str, items: &str) -> Engine {
        let dir = crate::test_ref::scratch(&format!("sch-points-{name}"));
            open_sheet(&dir.join("t.kicad_sch"), "dddddddd-0000-4000-8000-0000000000ff", "", &items)
    }

    fn move_point(engine: &mut Engine, id: &str, point: usize, to: [i64; 2]) {
        engine.apply_batch(&[Call { command: "sch_item.move_point".to_string(), args: json!({ "id": id, "point": point, "to": to }) }]).unwrap();
    }

    fn notes_line(engine: &Engine, id: &str) -> (V2, V2) {
        let design = engine.design();
        design
            .screen(design.documents()[0])
            .items
            .iter()
            .find_map(|item| match item {
                SchItem::Line(line) if line.uuid.to_string() == id => Some((line.start, line.end)),
                _ => None,
            })
            .expect("the line is on the sheet")
    }

    fn image(engine: &Engine) -> crate::sch::items::Bitmap {
        let design = engine.design();
        design
            .screen(design.documents()[0])
            .items
            .iter()
            .find_map(|item| match item {
                SchItem::Bitmap(bitmap) => Some(bitmap.clone()),
                _ => None,
            })
            .expect("the image is on the sheet")
    }

    #[test]
    fn the_point_editor_drags_an_end_of_a_graphic_line_and_the_graphic_line_that_ends_there() {
        let line = |id: &str, a: (i32, i32), b: (i32, i32)| format!("(polyline (pts (xy {} {}) (xy {} {})) (stroke (width 0) (type default)) (uuid \"{id}\"))", a.0, a.1, b.0, b.1);
        let mut engine = engine_with("line", &format!("{} {}", line(L1, (10, 10), (20, 10)), line(L2, (20, 10), (30, 20))));
        let handles = engine.query("sch_item.edit_points", &json!({ "id": L1 })).unwrap();
        assert_eq!(handles["points"], json!([[10_000_000, 10_000_000], [20_000_000, 10_000_000]]));
        move_point(&mut engine, L1, 1, [25_000_000, 12_000_000]);
        assert_eq!(notes_line(&engine, L1), (V2::new(100_000, 100_000), V2::new(250_000, 120_000)));
        assert_eq!(notes_line(&engine, L2), (V2::new(250_000, 120_000), V2::new(300_000, 200_000)), "the line that ends at the point follows");
        move_point(&mut engine, L1, 0, [5_000_000, 5_000_000]);
        assert_eq!(notes_line(&engine, L1).0, V2::new(50_000, 50_000));
        assert_eq!(notes_line(&engine, L2).0, V2::new(250_000, 120_000), "a line at the other end stays");
        engine.undo().unwrap();
        engine.undo().unwrap();
        assert_eq!(notes_line(&engine, L1), (V2::new(100_000, 100_000), V2::new(200_000, 100_000)));
        assert_eq!(notes_line(&engine, L2).0, V2::new(200_000, 100_000));
    }

    #[test]
    fn the_point_editor_scales_an_image_from_its_origin_stops_at_the_origin_and_moves_the_origin() {
        let mut engine = engine_with("image", &format!("(image (at 100 100) (uuid \"{IMAGE}\") (data \"{PNG_200_BY_100}\"))"));
        let first = image(&engine);
        let size = crate::sch::bounding_box::bitmap_size(&first);
        assert_eq!((size.x, size.y), (169_333, 84_667));
        let handles = engine.query("sch_item.edit_points", &json!({ "id": IMAGE })).unwrap();
        assert_eq!(handles["points"].as_array().unwrap().len(), 5);
        assert_eq!(handles["points"][3], json!([(1_000_000 + 84_666) * 100, (1_000_000 + 42_333) * 100]));
        assert_eq!(handles["points"][4], json!([100_000_000, 100_000_000]), "the origin is the centre");

        move_point(&mut engine, IMAGE, 3, [(1_000_000 + 2 * 84_666) * 100, (1_000_000 + 2 * 42_333) * 100]);
        let doubled = image(&engine);
        assert!((doubled.scale - 2.0).abs() < 1e-9 && doubled.position == first.position, "{doubled:?}");

        move_point(&mut engine, IMAGE, 4, [(1_000_000 + 10_000) * 100, 1_000_000 * 100]);
        let offset = image(&engine);
        assert_eq!(offset.transform_origin_offset, V2::new(10_000, 0));
        assert_eq!(offset.position, first.position);

        move_point(&mut engine, IMAGE, 3, [0, 0]);
        let stopped = image(&engine);
        let stopped_size = crate::sch::bounding_box::bitmap_size(&stopped);
        assert!((stopped_size.x - 12_700).abs() <= 1, "a corner pulled across the origin scales the width down to 50 mil: {stopped_size:?}");
        while engine.undo().is_some() {}
        assert_eq!(image(&engine), first);
    }
}
