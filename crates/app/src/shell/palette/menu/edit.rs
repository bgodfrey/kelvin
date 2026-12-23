// Port of KiCad 10.0.8 pcbnew/tools/edit_tool.cpp (EDIT_TOOL::Init: the entries that the edit tool adds to the context menu of the selection tool, and the Position, Shape Modification and Attributes submenus).

use std::collections::{HashMap, HashSet};

use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::expr::item;
use kelvin_engine::pcb::item::{PCB_ARC_T, PCB_DIM_ALIGNED_T, PCB_DIM_CENTER_T, PCB_DIM_LEADER_T, PCB_DIM_ORTHOGONAL_T, PCB_DIM_RADIAL_T, PCB_FIELD_T, PCB_FOOTPRINT_T, PCB_GENERATOR_T, PCB_GROUP_T, PCB_PAD_T, PCB_POINT_T, PCB_REFERENCE_IMAGE_T, PCB_SHAPE_T, PCB_TABLECELL_T, PCB_TABLE_T, PCB_TARGET_T, PCB_TEXTBOX_T, PCB_TEXT_T, PCB_TRACE_T, PCB_VIA_T, PCB_ZONE_T};
use kelvin_engine::pcb::shape::ShapeType;
use kelvin_engine::properties::ItemRef;

use super::{Condition, Entry, Kind, always, board_has_items, board_properties, more_than_one, not_empty, tool_active};
use crate::shell::{State, View};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Part {
    pub(super) kind: i32,
    pub(super) shape: Option<ShapeType>,
}

#[derive(Clone, Copy)]
pub(super) enum Locate {
    Kind(i32),
    Shape(ShapeType),
}

impl Locate {
    fn matches(self, part: Part) -> bool {
        match self {
            Locate::Kind(kind) => part.kind == kind,
            Locate::Shape(shape) => part.kind == PCB_SHAPE_T && part.shape == Some(shape),
        }
    }
}

pub(super) use Locate::{Kind as K, Shape as S};

pub(super) const PAD_TYPES: [Locate; 1] = [K(PCB_PAD_T)];
const FOOTPRINT_TYPES: [Locate; 1] = [K(PCB_FOOTPRINT_T)];
const TRACK_TYPES: [Locate; 3] = [K(PCB_TRACE_T), K(PCB_ARC_T), K(PCB_VIA_T)];
pub(super) const CONNECTED_TYPES: [Locate; 5] = [K(PCB_TRACE_T), K(PCB_ARC_T), K(PCB_VIA_T), K(PCB_PAD_T), K(PCB_ZONE_T)];
const ROUTABLE_TYPES: [Locate; 5] = [K(PCB_TRACE_T), K(PCB_ARC_T), K(PCB_VIA_T), K(PCB_PAD_T), K(PCB_FOOTPRINT_T)];
const DRAGGABLE_TYPES: [Locate; 4] = [K(PCB_TRACE_T), K(PCB_VIA_T), K(PCB_FOOTPRINT_T), K(PCB_ARC_T)];
const FILLET_CHAMFER_TYPES: [Locate; 3] = [S(ShapeType::Poly), S(ShapeType::Rectangle), S(ShapeType::Segment)];
const HEAL_SHAPES_TYPES: [Locate; 3] = [S(ShapeType::Segment), S(ShapeType::Arc), S(ShapeType::Bezier)];
const LINE_EXTEND_TYPES: [Locate; 1] = [S(ShapeType::Segment)];
const POLYGON_BOOLEAN_TYPES: [Locate; 3] = [S(ShapeType::Rectangle), S(ShapeType::Poly), S(ShapeType::Circle)];
const POLYGON_SIMPLIFY_TYPES: [Locate; 2] = [S(ShapeType::Poly), K(PCB_ZONE_T)];
const TEXT_TYPES: [Locate; 10] = [
    K(PCB_FIELD_T),
    K(PCB_TEXT_T),
    K(PCB_TEXTBOX_T),
    K(PCB_DIM_ALIGNED_T),
    K(PCB_DIM_LEADER_T),
    K(PCB_DIM_CENTER_T),
    K(PCB_DIM_RADIAL_T),
    K(PCB_DIM_ORTHOGONAL_T),
    K(PCB_TABLE_T),
    K(PCB_TABLECELL_T),
];
const MIRRORABLE_TYPES: [i32; 14] = [
    PCB_SHAPE_T,
    PCB_FIELD_T,
    PCB_TEXT_T,
    PCB_TEXTBOX_T,
    PCB_ZONE_T,
    PCB_PAD_T,
    PCB_TRACE_T,
    PCB_ARC_T,
    PCB_VIA_T,
    PCB_GROUP_T,
    PCB_GENERATOR_T,
    PCB_POINT_T,
    PCB_TABLE_T,
    PCB_REFERENCE_IMAGE_T,
];
const NOT_MIRRORABLE_TYPES: [i32; 3] = [PCB_FOOTPRINT_T, PCB_PAD_T, PCB_TARGET_T];

fn push(entries: &mut Vec<Entry>, kind: Kind, condition: Condition, order: i32) {
    entries.push(Entry { kind, condition, order });
}

pub(super) fn board_of(s: &State) -> Option<&Board> {
    if s.ui.view != View::Board {
        return None;
    }
    s.engine.as_ref().and_then(|engine| engine.design().board.as_ref()).map(|(_, board)| &**board)
}

pub(super) fn parts(s: &State) -> Vec<Part> {
    let Some(board) = board_of(s) else { return Vec::new() };
    let wanted: HashSet<Kiid> = s.shown_selection().into_iter().collect();
    item::all_items(board)
        .into_iter()
        .filter(|id| wanted.contains(&id.uuid(board)))
        .map(|id| Part { kind: id.kicad_type(board), shape: if let ItemRef::PcbShape(shape) = id.view(board) { Some(shape.base.shape) } else { None } })
        .collect()
}

pub(super) fn only_types(s: &State, types: &[Locate]) -> bool {
    let found = parts(s);
    !found.is_empty() && found.len() == s.shown_selection().len() && found.iter().all(|part| types.iter().any(|locate| locate.matches(*part)))
}

pub(super) fn has_types(s: &State, types: &[Locate]) -> bool {
    parts(s).iter().any(|part| types.iter().any(|locate| locate.matches(*part)))
}

pub(super) fn count(s: &State, n: usize) -> bool {
    s.shown_selection().len() == n
}

pub(super) fn not_moving(s: &State) -> bool {
    !tool_active(s)
}

pub(super) fn in_footprint_editor(s: &State) -> bool {
    s.ui.view == View::Footprint
}

fn not_empty_and_not_moving(s: &State) -> bool {
    not_empty(s) && not_moving(s)
}

fn is_routable(s: &State) -> bool {
    not_empty(s) && has_types(s, &ROUTABLE_TYPES) && not_moving(s) && !in_footprint_editor(s)
}

pub(super) fn never(_: &State) -> bool {
    false
}

fn one_track(s: &State) -> bool {
    count(s, 1) && only_types(s, &TRACK_TYPES)
}

fn one_draggable(s: &State) -> bool {
    count(s, 1) && only_types(s, &DRAGGABLE_TYPES)
}

fn one_draggable_not_footprint(s: &State) -> bool {
    one_draggable(s) && !only_types(s, &FOOTPRINT_TYPES)
}

fn group_mirrorable(board: &Board, kinds: &HashMap<Kiid, i32>, members: &[Kiid], depth: usize) -> bool {
    depth < 64
        && members.iter().all(|member| match board.groups.iter().find(|group| group.uuid == *member) {
            Some(group) => group_mirrorable(board, kinds, &group.members, depth + 1),
            None => kinds.get(member).is_none_or(|kind| !NOT_MIRRORABLE_TYPES.contains(kind)),
        })
}

fn selection_mirrorable(s: &State) -> bool {
    let Some(board) = board_of(s) else { return false };
    let wanted: HashSet<Kiid> = s.shown_selection().into_iter().collect();
    let kinds: HashMap<Kiid, i32> = item::all_items(board).into_iter().map(|id| (id.uuid(board), id.kicad_type(board))).collect();
    wanted.iter().any(|id| match kinds.get(id) {
        Some(&PCB_GROUP_T) => board.groups.iter().find(|group| group.uuid == *id).is_some_and(|group| group_mirrorable(board, &kinds, &group.members, 0)),
        Some(kind) => MIRRORABLE_TYPES.contains(kind),
        None => false,
    })
}

fn can_mirror(s: &State) -> bool {
    if !in_footprint_editor(s) && only_types(s, &PAD_TYPES) {
        return false;
    }
    selection_mirrorable(s)
}

fn skippable(_: &State) -> bool {
    false
}

fn assign_net_class(s: &State) -> bool {
    only_types(s, &CONNECTED_TYPES) && !in_footprint_editor(s)
}

fn pads_more_than_one(s: &State) -> bool {
    more_than_one(s) && only_types(s, &PAD_TYPES)
}

fn footprint_among_several(s: &State) -> bool {
    more_than_one(s) && has_types(s, &FOOTPRINT_TYPES)
}

fn single_footprint(s: &State) -> bool {
    only_types(s, &FOOTPRINT_TYPES) && count(s, 1)
}

fn multiple_footprints(s: &State) -> bool {
    parts(s).iter().filter(|part| part.kind == PCB_FOOTPRINT_T).count() > 1
}

fn footprint_attributes(s: &State) -> bool {
    single_footprint(s) || multiple_footprints(s)
}

fn two_selected(s: &State) -> bool {
    count(s, 2)
}

pub(super) fn only_fillet_chamfer(s: &State) -> bool {
    only_types(s, &FILLET_CHAMFER_TYPES)
}

fn heal_shapes(s: &State) -> bool {
    has_types(s, &HEAL_SHAPES_TYPES)
}

fn simplify_polygons(s: &State) -> bool {
    has_types(s, &POLYGON_SIMPLIFY_TYPES)
}

fn extend_lines(s: &State) -> bool {
    only_types(s, &LINE_EXTEND_TYPES) && count(s, 2)
}

fn one_selected(s: &State) -> bool {
    count(s, 1)
}

fn can_add_corner(s: &State) -> bool {
    count(s, 1) && parts(s).first().is_some_and(|part| part.kind == PCB_ZONE_T || matches!(part.shape, Some(ShapeType::Segment | ShapeType::Poly | ShapeType::Arc)))
}

pub(super) fn corner_under_pointer(s: &State) -> bool {
    crate::shell::tools::handle_under_pointer(s, false).is_some()
}

pub(super) fn midpoint_under_pointer(s: &State) -> bool {
    crate::shell::tools::handle_under_pointer(s, true).is_some()
}

fn can_chamfer_corner(s: &State) -> bool {
    count(s, 1) && parts(s).first().is_some_and(|part| part.kind == PCB_ZONE_T || part.shape == Some(ShapeType::Poly))
}

fn has_editable_corners(s: &State) -> bool {
    count(s, 1) && parts(s).first().is_some_and(|part| part.kind == PCB_ZONE_T || part.shape == Some(ShapeType::Poly))
}

fn polygon_boolean(s: &State) -> bool {
    only_types(s, &POLYGON_BOOLEAN_TYPES) && more_than_one(s)
}

fn can_copy_as_text(s: &State) -> bool {
    only_types(s, &TEXT_TYPES)
}

fn no_active_tool(s: &State) -> bool {
    !tool_active(s)
}

fn paste_special(s: &State) -> bool {
    no_active_tool(s) && !in_footprint_editor(s)
}

fn positioning_entries() -> Vec<Entry> {
    let mut e = Vec::new();
    for name in ["pcbnew.InteractiveEdit.moveExact", "pcbnew.PositionRelative.positionRelative", "pcbnew.PositionRelative.interactiveOffsetTool"] {
        push(&mut e, Kind::Action(name), not_empty_and_not_moving, -1);
    }
    e
}

fn shape_modification_entries() -> Vec<Entry> {
    let mut e = Vec::new();
    push(&mut e, Kind::Action("pcbnew.InteractiveEdit.healShapes"), heal_shapes, -1);
    push(&mut e, Kind::Action("pcbnew.InteractiveEdit.simplifyPolygons"), simplify_polygons, -1);
    push(&mut e, Kind::Separator, only_fillet_chamfer, -1);
    push(&mut e, Kind::Action("pcbnew.InteractiveEdit.filletLines"), only_fillet_chamfer, -1);
    push(&mut e, Kind::Action("pcbnew.InteractiveEdit.chamferLines"), only_fillet_chamfer, -1);
    push(&mut e, Kind::Action("pcbnew.InteractiveEdit.dogboneCorners"), only_fillet_chamfer, -1);
    push(&mut e, Kind::Action("pcbnew.InteractiveEdit.extendLines"), extend_lines, -1);
    push(&mut e, Kind::Separator, one_selected, -1);
    push(&mut e, Kind::Action("pcbnew.InteractiveEdit.moveCorner"), corner_under_pointer, -1);
    push(&mut e, Kind::Action("pcbnew.InteractiveEdit.moveMidpoint"), midpoint_under_pointer, -1);
    push(&mut e, Kind::Action("pcbnew.PointEditor.addCorner"), can_add_corner, -1);
    push(&mut e, Kind::Action("pcbnew.PointEditor.removeCorner"), never, -1);
    push(&mut e, Kind::Action("pcbnew.PointEditor.chamferCorner"), can_chamfer_corner, -1);
    push(&mut e, Kind::Action("pcbnew.InteractiveEdit.editVertices"), has_editable_corners, -1);
    push(&mut e, Kind::Separator, polygon_boolean, -1);
    push(&mut e, Kind::Action("pcbnew.InteractiveEdit.mergePolygons"), polygon_boolean, -1);
    push(&mut e, Kind::Action("pcbnew.InteractiveEdit.subtractPolygons"), polygon_boolean, -1);
    push(&mut e, Kind::Action("pcbnew.InteractiveEdit.intersectPolygons"), polygon_boolean, -1);
    e
}

fn attribute_entries() -> Vec<Entry> {
    let mut e = Vec::new();
    push(&mut e, Kind::Action("pcbnew.InteractiveEdit.toggleExcludeFromBOM"), always, -1);
    push(&mut e, Kind::Action("pcbnew.InteractiveEdit.toggleExcludeFromPosFiles"), always, -1);
    e
}

pub(super) fn tool_entries() -> Vec<Entry> {
    use Kind::*;
    let mut e = Vec::new();
    for (name, condition) in [
        ("pcbnew.InteractiveMove.move", not_empty_and_not_moving as Condition),
        ("pcbnew.InteractiveMove.moveWithReference", not_empty_and_not_moving),
        ("pcbnew.InteractiveMove.moveIndividually", more_than_one_not_moving),
        ("pcbnew.InteractiveRouter.RouteSelected", is_routable),
        ("pcbnew.InteractiveRouter.RouteSelectedFromEnd", is_routable),
        ("pcbnew.InteractiveSelection.unrouteSelected", is_routable),
        ("pcbnew.InteractiveSelection.unrouteSegment", is_routable),
        ("pcbnew.InteractiveRouter.Autoroute", is_routable),
        ("pcbnew.InteractiveEdit.skip", skippable),
        ("pcbnew.InteractiveRouter.BreakTrack", one_track),
        ("pcbnew.InteractiveRouter.Drag45Degree", one_draggable),
        ("pcbnew.InteractiveRouter.DragFreeAngle", one_draggable_not_footprint),
        ("pcbnew.InteractiveEdit.filletTracks", only_tracks),
        ("pcbnew.InteractiveEdit.rotateCcw", not_empty),
        ("pcbnew.InteractiveEdit.rotateCw", not_empty),
        ("pcbnew.InteractiveEdit.flip", not_empty),
        ("pcbnew.InteractiveEdit.mirrorHoriontally", can_mirror),
        ("pcbnew.InteractiveEdit.mirrorVertically", can_mirror),
        ("pcbnew.InteractiveEdit.swap", more_than_one),
        ("pcbnew.InteractiveEdit.swapPadNets", pads_more_than_one),
        ("pcbnew.InteractiveEdit.swapGateNets", never),
    ] {
        push(&mut e, Action(name), condition, -1);
    }
    push(&mut e, Submenu("Swap Gate Nets...", Vec::new), never, -1);
    for (name, condition) in [
        ("pcbnew.InteractiveEdit.packAndMoveFootprints", footprint_among_several as Condition),
        ("pcbnew.InteractiveEdit.properties", board_properties),
        ("pcbnew.EditorControl.assignNetclass", assign_net_class),
        ("pcbnew.InspectionTool.InspectClearance", two_selected),
    ] {
        push(&mut e, Action(name), condition, -1);
    }
    push(&mut e, Separator, always, -1);
    for (name, condition) in [
        ("pcbnew.EditorControl.EditFpInFpEditor", single_footprint as Condition),
        ("pcbnew.GlobalEdit.updateFootprint", single_footprint),
        ("pcbnew.GlobalEdit.updateFootprints", multiple_footprints),
        ("pcbnew.GlobalEdit.changeFootprint", single_footprint),
        ("pcbnew.GlobalEdit.changeFootprints", multiple_footprints),
    ] {
        push(&mut e, Action(name), condition, -1);
    }
    push(&mut e, Submenu("Attributes", attribute_entries), footprint_attributes, -1);
    push(&mut e, Separator, always, 100);
    push(&mut e, Submenu("Shape Modification", shape_modification_entries), always, 100);
    push(&mut e, Submenu("Position", positioning_entries), always, 100);
    push(&mut e, Separator, always, 150);
    for (name, condition) in [
        ("common.Interactive.cut", not_empty as Condition),
        ("common.Interactive.copy", not_empty),
        ("pcbnew.InteractiveMove.copyWithReference", not_empty_and_not_moving),
        ("common.Interactive.copyAsText", can_copy_as_text),
        ("common.Interactive.paste", no_active_tool),
        ("common.Interactive.pasteSpecial", paste_special),
        ("common.Interactive.duplicate", not_empty),
        ("common.Interactive.delete", not_empty),
    ] {
        push(&mut e, Action(name), condition, 150);
    }
    push(&mut e, Separator, always, 150);
    push(&mut e, Action("common.Interactive.selectAll"), board_has_items, 150);
    push(&mut e, Action("common.Interactive.unselectAll"), board_has_items, 150);
    e
}

fn more_than_one_not_moving(s: &State) -> bool {
    more_than_one(s) && not_moving(s)
}

fn only_tracks(s: &State) -> bool {
    only_types(s, &TRACK_TYPES)
}
