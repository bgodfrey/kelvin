// Port of KiCad 10.0.8 pcbnew/tools/pcb_selection_tool.cpp (PCB_SELECTION_TOOL::Init), edit_tool.cpp (EDIT_TOOL::Init and its
// submenus), pad_tool.cpp (PAD_TOOL::Init), align_distribute_tool.cpp, convert_tool.cpp and pcb_point_editor.cpp (the entries of
// the context menu of the selection tool, as the footprint editor registers its tools in FOOTPRINT_EDIT_FRAME::setupTools).

use kelvin_engine::pcb::item::Drawing;
use kelvin_engine::pcb::shape::ShapeType;

use super::super::super::State;
use super::{Condition, Entry, Kind, add, always, have_highlight, more_than_one, not_empty, one};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Type {
    Pad,
    Field,
    Text,
    TextBox,
    Dimension,
    Table,
    Target,
    Image,
    Barcode,
    Zone,
    Point,
    Group,
    Segment,
    Rectangle,
    Circle,
    Arc,
    Bezier,
    Polygon,
}

use Type::*;

const FILLET_CHAMFER: [Type; 3] = [Polygon, Rectangle, Segment];
const HEAL: [Type; 3] = [Segment, Arc, Bezier];
const SIMPLIFY: [Type; 2] = [Polygon, Zone];
const BOOLEAN: [Type; 3] = [Rectangle, Polygon, Circle];
const COPY_AS_TEXT: [Type; 5] = [Field, Text, TextBox, Dimension, Table];
const MIRRORABLE: [Type; 13] = [Segment, Rectangle, Circle, Arc, Bezier, Polygon, Field, Text, TextBox, Zone, Pad, Group, Point];
const OUTSET: [Type; 7] = [Pad, Segment, Rectangle, Circle, Arc, Bezier, Polygon];
const SHAPES: [Type; 8] = [Segment, Rectangle, Circle, Arc, Bezier, Field, Text, Barcode];
const POLYS: [Type; 3] = [Zone, Polygon, Rectangle];

fn shape_type(shape: &kelvin_engine::pcb::shape::Shape) -> Type {
    match shape.base.shape {
        ShapeType::Segment => Segment,
        ShapeType::Rectangle => Rectangle,
        ShapeType::Arc => Arc,
        ShapeType::Circle => Circle,
        ShapeType::Poly => Polygon,
        ShapeType::Bezier => Bezier,
        ShapeType::Ellipse => Circle,
        ShapeType::EllipseArc => Arc,
    }
}

pub(super) fn selected(s: &State) -> Vec<(Type, Option<i32>)> {
    let ids = s.shown_selection();
    let Some(footprint) = s.footprint_editor.board.as_ref().and_then(|board| board.footprints.first()) else { return Vec::new() };
    let mut found = Vec::new();
    found.extend(footprint.pads.iter().filter(|pad| ids.contains(&pad.uuid)).map(|_| (Pad, None)));
    for field in footprint.fields.iter().filter(|field| ids.contains(&field.text.uuid)) {
        found.push((Field, Some(i32::from(field.text.layer.0))));
    }
    for drawing in &footprint.drawings {
        if !ids.contains(&drawing.uuid()) {
            continue;
        }
        found.push(match drawing {
            Drawing::Shape(shape) => (shape_type(shape), Some(i32::from(shape.layer.0))),
            Drawing::Text(text) => (Text, Some(i32::from(text.layer.0))),
            Drawing::TextBox(_) => (TextBox, None),
            Drawing::Dimension(_) => (Dimension, None),
            Drawing::Target(_) => (Target, None),
            Drawing::ReferenceImage(_) => (Image, None),
            Drawing::Table(_) => (Table, None),
            Drawing::Barcode(_) => (Barcode, Some(0)),
        });
    }
    found.extend(footprint.zones.iter().filter(|zone| ids.contains(&zone.uuid)).map(|_| (Zone, None)));
    found.extend(footprint.points.iter().filter(|point| ids.contains(&point.uuid)).map(|_| (Point, None)));
    found.extend(footprint.groups.iter().filter(|group| ids.contains(&group.uuid)).map(|_| (Group, None)));
    found
}

fn types(s: &State) -> Vec<Type> {
    selected(s).into_iter().map(|(kind, _)| kind).collect()
}

fn only(s: &State, wanted: &[Type]) -> bool {
    let found = types(s);
    !found.is_empty() && found.iter().all(|kind| wanted.contains(kind))
}

fn has(s: &State, wanted: &[Type]) -> bool {
    types(s).iter().any(|kind| wanted.contains(kind))
}

fn not_moving(s: &State) -> bool {
    !super::super::super::tools::moving(s)
}

fn selection_not_moving(s: &State) -> bool {
    not_empty(s) && not_moving(s)
}

fn many_not_moving(s: &State) -> bool {
    more_than_one(s) && not_moving(s)
}

fn tool_active(s: &State) -> bool {
    s.tools.active.is_some()
}

fn no_tool_active(s: &State) -> bool {
    !tool_active(s)
}

fn can_mirror(s: &State) -> bool {
    has(s, &MIRRORABLE)
}

fn swap_pad_nets(s: &State) -> bool {
    more_than_one(s) && only(s, &[Pad])
}

fn two(s: &State) -> bool {
    s.shown_selection().len() == 2
}

fn can_copy_as_text(s: &State) -> bool {
    only(s, &COPY_AS_TEXT)
}

fn board_has_items(s: &State) -> bool {
    s.footprint_editor.board.as_ref().is_some_and(|board| !board.footprints.is_empty())
}

fn group_selected(s: &State) -> bool {
    one(s) && only(s, &[Group]) && s.selected_group().is_some()
}

fn in_group(s: &State) -> bool {
    s.entered_group().is_some()
}

fn has_pad(s: &State) -> bool {
    has(s, &[Pad])
}

fn single_pad(s: &State) -> bool {
    one(s) && only(s, &[Pad])
}

fn explode_pad(s: &State) -> bool {
    single_pad(s) && s.tools.active.is_none()
}

fn arc_edited(s: &State) -> bool {
    one(s) && only(s, &[Arc])
}

fn heal_shapes(s: &State) -> bool {
    has(s, &HEAL)
}

fn simplify_polygons(s: &State) -> bool {
    has(s, &SIMPLIFY)
}

fn fillet_chamfer(s: &State) -> bool {
    only(s, &FILLET_CHAMFER)
}

fn extend_lines(s: &State) -> bool {
    only(s, &[Segment]) && two(s)
}

fn one_item(s: &State) -> bool {
    one(s)
}

fn can_add_corner(s: &State) -> bool {
    one(s) && only(s, &[Zone, Segment, Polygon, Arc])
}

fn can_chamfer_corner(s: &State) -> bool {
    one(s) && only(s, &[Zone, Polygon])
}

fn editable_corners(s: &State) -> bool {
    one(s) && only(s, &[Zone, Polygon])
}

fn boolean(s: &State) -> bool {
    only(s, &BOOLEAN) && more_than_one(s)
}

fn align(s: &State) -> bool {
    more_than_one(s)
}

fn distribute(s: &State) -> bool {
    s.shown_selection().len() > 2
}

fn same_layer(s: &State) -> bool {
    let found = selected(s);
    found.array_windows().all(|&[a, b]| a.1 == b.1)
}

fn only_shapes(s: &State) -> bool {
    only(s, &SHAPES) && same_layer(s)
}

fn any_polys(s: &State) -> bool {
    only(s, &POLYS)
}

fn any_pads(s: &State) -> bool {
    only(s, &[Pad])
}

fn can_create_poly(s: &State) -> bool {
    only_shapes(s) || any_polys(s) || any_pads(s)
}

fn can_create_lines(s: &State) -> bool {
    any_polys(s)
}

fn can_create_outset(s: &State) -> bool {
    only(s, &OUTSET)
}

fn can_create_arcs(s: &State) -> bool {
    one(s) && only(s, &[Segment])
}

fn can_create_tracks(s: &State) -> bool {
    only(s, &[Segment, Arc])
}

fn can_create_array(s: &State) -> bool {
    not_empty(s)
}

fn can_create(s: &State) -> bool {
    can_create_poly(s) || can_create_lines(s) || can_create_tracks(s) || can_create_arcs(s) || can_create_array(s) || can_create_outset(s)
}

fn positioning_menu() -> Vec<Entry> {
    use Kind::*;
    let mut e = Vec::new();
    for name in ["pcbnew.InteractiveEdit.moveExact", "pcbnew.PositionRelative.positionRelative", "pcbnew.PositionRelative.interactiveOffsetTool"] {
        add(&mut e, Action(name), selection_not_moving, -1);
    }
    e
}

fn shape_modification_menu() -> Vec<Entry> {
    use Kind::*;
    let mut e = Vec::new();
    add(&mut e, Action("pcbnew.InteractiveEdit.healShapes"), heal_shapes, -1);
    add(&mut e, Action("pcbnew.InteractiveEdit.simplifyPolygons"), simplify_polygons, -1);
    add(&mut e, Separator, fillet_chamfer, -1);
    for name in ["pcbnew.InteractiveEdit.filletLines", "pcbnew.InteractiveEdit.chamferLines", "pcbnew.InteractiveEdit.dogboneCorners"] {
        add(&mut e, Action(name), fillet_chamfer, -1);
    }
    add(&mut e, Action("pcbnew.InteractiveEdit.extendLines"), extend_lines, -1);
    add(&mut e, Separator, one_item, -1);
    add(&mut e, Action("pcbnew.InteractiveEdit.moveCorner"), super::edit::corner_under_pointer, -1);
    add(&mut e, Action("pcbnew.InteractiveEdit.moveMidpoint"), super::edit::midpoint_under_pointer, -1);
    add(&mut e, Action("pcbnew.PointEditor.addCorner"), can_add_corner, -1);
    add(&mut e, Action("pcbnew.PointEditor.removeCorner"), |_| false, -1);
    add(&mut e, Action("pcbnew.PointEditor.chamferCorner"), can_chamfer_corner, -1);
    add(&mut e, Action("pcbnew.InteractiveEdit.editVertices"), editable_corners, -1);
    add(&mut e, Separator, boolean, -1);
    for name in ["pcbnew.InteractiveEdit.mergePolygons", "pcbnew.InteractiveEdit.subtractPolygons", "pcbnew.InteractiveEdit.intersectPolygons"] {
        add(&mut e, Action(name), boolean, -1);
    }
    e
}

fn align_menu() -> Vec<Entry> {
    use Kind::*;
    let mut e = Vec::new();
    for name in ["pcbnew.AlignAndDistribute.alignLeft", "pcbnew.AlignAndDistribute.alignCenterX", "pcbnew.AlignAndDistribute.alignRight"] {
        add(&mut e, Action(name), align, -1);
    }
    add(&mut e, Separator, align, -1);
    for name in ["pcbnew.AlignAndDistribute.alignTop", "pcbnew.AlignAndDistribute.alignCenterY", "pcbnew.AlignAndDistribute.alignBottom"] {
        add(&mut e, Action(name), align, -1);
    }
    add(&mut e, Separator, distribute, -1);
    for name in [
        "pcbnew.AlignAndDistribute.distributeHorizontallyCenters",
        "pcbnew.AlignAndDistribute.distributeHorizontallyGaps",
        "pcbnew.AlignAndDistribute.distributeVerticallyCenters",
        "pcbnew.AlignAndDistribute.distributeVerticallyGaps",
    ] {
        add(&mut e, Action(name), distribute, -1);
    }
    e
}

fn convert_menu() -> Vec<Entry> {
    use Kind::*;
    let mut e = Vec::new();
    add(&mut e, Action("pcbnew.Convert.convertToPoly"), can_create_poly, -1);
    add(&mut e, Action("pcbnew.Convert.convertToKeepout"), can_create_poly, -1);
    add(&mut e, Action("pcbnew.Convert.convertToLines"), can_create_lines, -1);
    add(&mut e, Action("pcbnew.Convert.outsetItems"), can_create_outset, -1);
    add(&mut e, Separator, always, -1);
    add(&mut e, Action("pcbnew.Convert.convertToArc"), can_create_arcs, -1);
    add(&mut e, Separator, always, -1);
    add(&mut e, Action("pcbnew.Array.createArray"), can_create_array, -1);
    e
}

fn submenu(title: &'static str, build: fn() -> Vec<Entry>, condition: Condition, order: i32, e: &mut Vec<Entry>) {
    add(e, Kind::Submenu(title, build), condition, order);
}

pub(super) fn menu() -> Vec<Entry> {
    use Kind::*;
    let mut e = Vec::new();
    add(&mut e, CancelTool, tool_active, 1);
    add(&mut e, Action("common.Interactive.groupEnter"), group_selected, 1);
    add(&mut e, Action("common.Interactive.groupLeave"), in_group, 1);
    add(&mut e, Action("pcbnew.EditorControl.clearHighlight"), have_highlight, 1);
    add(&mut e, Separator, have_highlight, 1);
    add(&mut e, Separator, always, 1);
    add(&mut e, Separator, always, 1000);
    add(&mut e, Zoom, always, 1000);
    add(&mut e, Grid, always, 1000);

    add(&mut e, Action("pcbnew.InteractiveMove.move"), selection_not_moving, -1);
    add(&mut e, Action("pcbnew.InteractiveMove.moveWithReference"), selection_not_moving, -1);
    add(&mut e, Action("pcbnew.InteractiveMove.moveIndividually"), many_not_moving, -1);
    add(&mut e, Action("pcbnew.InteractiveEdit.skip"), super::super::super::tools::skippable, -1);
    add(&mut e, Action("pcbnew.InteractiveEdit.rotateCcw"), not_empty, -1);
    add(&mut e, Action("pcbnew.InteractiveEdit.rotateCw"), not_empty, -1);
    add(&mut e, Action("pcbnew.InteractiveEdit.flip"), not_empty, -1);
    add(&mut e, Action("pcbnew.InteractiveEdit.mirrorHoriontally"), can_mirror, -1);
    add(&mut e, Action("pcbnew.InteractiveEdit.mirrorVertically"), can_mirror, -1);
    add(&mut e, Action("pcbnew.InteractiveEdit.swap"), more_than_one, -1);
    add(&mut e, Action("pcbnew.InteractiveEdit.swapPadNets"), swap_pad_nets, -1);
    add(&mut e, Action("pcbnew.InteractiveEdit.properties"), one, -1);
    add(&mut e, Action("pcbnew.InspectionTool.InspectClearance"), two, -1);

    add(&mut e, Separator, always, 100);
    submenu("Shape Modification", shape_modification_menu, always, 100, &mut e);
    submenu("Position", positioning_menu, always, 100, &mut e);
    submenu("Align/Distribute", align_menu, align, 100, &mut e);
    submenu("Create from Selection", convert_menu, can_create, 100, &mut e);

    add(&mut e, Separator, always, 150);
    add(&mut e, Action("common.Interactive.cut"), not_empty, 150);
    add(&mut e, Action("common.Interactive.copy"), not_empty, 150);
    add(&mut e, Action("pcbnew.InteractiveMove.copyWithReference"), selection_not_moving, 150);
    add(&mut e, Action("common.Interactive.copyAsText"), can_copy_as_text, 150);
    add(&mut e, Action("common.Interactive.paste"), no_tool_active, 150);
    add(&mut e, Action("common.Interactive.duplicate"), not_empty, 150);
    add(&mut e, Action("common.Interactive.delete"), not_empty, 150);
    add(&mut e, Separator, always, 150);
    add(&mut e, Action("common.Interactive.selectAll"), board_has_items, 150);
    add(&mut e, Action("common.Interactive.unselectAll"), board_has_items, 150);

    add(&mut e, Separator, always, 400);
    add(&mut e, Action("pcbnew.ModuleEditor.padTable"), always, 400);
    add(&mut e, Action("pcbnew.PadTool.enumeratePads"), always, 400);
    add(&mut e, Action("pcbnew.PadTool.recombinePad"), |s| super::super::super::tools::entered_pad(s).is_some(), 400);
    add(&mut e, Action("pcbnew.PadTool.explodePad"), explode_pad, 400);
    add(&mut e, Action("pcbnew.PadTool.CopyPadSettings"), single_pad, 400);
    add(&mut e, Action("pcbnew.PadTool.ApplyPadSettings"), has_pad, 400);
    add(&mut e, Action("pcbnew.PadTool.PushPadSettings"), single_pad, 400);

    add(&mut e, Action("common.Interactive.cycleArcEditMode"), arc_edited, 90);
    e
}
