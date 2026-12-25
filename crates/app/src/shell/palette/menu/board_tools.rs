// Port of KiCad 10.0.8 pcbnew/tools/pcb_selection_tool.cpp (PCB_SELECTION_TOOL::Init), common/eda_draw_frame.cpp (AddStandardSubMenus), pcbnew/tools/board_editor_control.cpp (BOARD_EDITOR_CONTROL::Init), board_inspection_tool.cpp, align_distribute_tool.cpp, convert_tool.cpp, pad_tool.cpp, pcb_point_editor.cpp, generator_tool.cpp and drawing_tool.cpp (DRAWING_TOOL::Init): the entries that each tool adds to the context menu of the selection tool.

use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::item::{PCB_ARC_T, PCB_BARCODE_T, PCB_FIELD_T, PCB_GENERATOR_T, PCB_GROUP_T, PCB_PAD_T, PCB_SHAPE_T, PCB_TABLECELL_T, PCB_TEXT_T, PCB_TRACE_T, PCB_VIA_T, PCB_ZONE_T};
use kelvin_engine::pcb::shape::ShapeType;

use super::edit::{K, Locate, PAD_TYPES, S, board_of, count, has_types, in_footprint_editor, never, only_types, parts};
use super::picked;
use super::{Condition, Entry, Kind, always, has_other_end, have_highlight, more_than_one, not_empty, not_routing, tool_active};
use crate::shell::State;
use crate::shell::tools::{self, board};

fn push(entries: &mut Vec<Entry>, kind: Kind, condition: Condition, order: i32) {
    entries.push(Entry { kind, condition, order });
}

fn group_enter(s: &State) -> bool {
    count(s, 1) && has_types(s, &[K(PCB_GROUP_T)])
}

fn linked_group_selected(s: &State) -> bool {
    let Some(board) = board_of(s) else { return false };
    s.shown_selection().iter().any(|id| board.groups.iter().any(|group| group.uuid == *id && group.lib_id.is_some()))
}

fn in_group(s: &State) -> bool {
    s.entered_group().is_some()
}

fn table_cell_selection(s: &State) -> bool {
    only_types(s, &[K(PCB_TABLECELL_T)])
}

fn inactive_and_empty(s: &State) -> bool {
    !tool_active(s) && s.shown_selection().is_empty()
}

fn only_zones(s: &State) -> bool {
    only_types(s, &[K(PCB_ZONE_T)])
}

fn selected_locks(s: &State) -> (bool, bool) {
    let Some(board) = board_of(s) else { return (false, false) };
    let (mut locked, mut unlocked) = (false, false);
    for &id in picked::board_items(s).iter() {
        if board::locked(board, id) {
            locked = true;
        } else {
            unlocked = true;
        }
    }
    (locked, unlocked)
}

fn has_unlocked_items(s: &State) -> bool {
    selected_locks(s).1
}

fn has_locked_items(s: &State) -> bool {
    selected_locks(s).0
}

fn show_net_menu(s: &State) -> bool {
    let Some(board) = board_of(s) else { return false };
    let found = picked::board_items(s);
    !found.is_empty()
        && found.len() == s.shown_selection().len()
        && found.iter().all(|id| match id.kicad_type(board) {
            PCB_TRACE_T | PCB_ARC_T | PCB_VIA_T | PCB_PAD_T | PCB_ZONE_T => true,
            PCB_SHAPE_T => id.layer(board).is_copper(),
            _ => false,
        })
}

fn can_align(s: &State) -> bool {
    more_than_one(s)
}

fn can_distribute(s: &State) -> bool {
    s.shown_selection().len() > 2
}

fn single_pad(s: &State) -> bool {
    count(s, 1) && only_types(s, &PAD_TYPES)
}

pub(super) fn routable_pad(s: &State) -> Option<Kiid> {
    if single_pad(s) { s.shown_selection().into_iter().next() } else { None }
}

fn explode_pad(s: &State) -> bool {
    in_footprint_editor(s) && single_pad(s)
}

fn has_pad(s: &State) -> bool {
    has_types(s, &PAD_TYPES)
}

fn arc_is_edited(s: &State) -> bool {
    count(s, 1) && parts(s).first().is_some_and(|part| part.shape == Some(ShapeType::Arc))
}

fn tuning_pattern(s: &State) -> bool {
    has_types(s, &[K(PCB_GENERATOR_T)])
}

fn same_layer(s: &State) -> bool {
    let Some(board) = board_of(s) else { return false };
    let found = picked::board_items(s);
    let mut layers = found.iter().map(|id| id.layer(board));
    let Some(first) = layers.next() else { return false };
    layers.all(|layer| layer == first)
}

fn conversion_shapes(s: &State) -> bool {
    const SHAPE_TYPES: [Locate; 8] = [S(ShapeType::Segment), S(ShapeType::Rectangle), S(ShapeType::Circle), S(ShapeType::Arc), S(ShapeType::Bezier), K(PCB_FIELD_T), K(PCB_TEXT_T), K(PCB_BARCODE_T)];
    only_types(s, &SHAPE_TYPES) && same_layer(s)
}

fn graphic_to_track(s: &State) -> bool {
    only_types(s, &[S(ShapeType::Segment), S(ShapeType::Arc)])
}

fn any_tracks(s: &State) -> bool {
    not_empty(s) && only_types(s, &[K(PCB_TRACE_T), K(PCB_ARC_T), K(PCB_VIA_T)]) && same_layer(s)
}

fn any_polys(s: &State) -> bool {
    only_types(s, &[K(PCB_ZONE_T), S(ShapeType::Poly), S(ShapeType::Rectangle)])
}

fn can_create_arcs(s: &State) -> bool {
    count(s, 1) && only_types(s, &[K(PCB_ARC_T), K(PCB_TRACE_T), S(ShapeType::Segment)])
}

fn can_create_poly(s: &State) -> bool {
    conversion_shapes(s) || any_polys(s) || any_tracks(s) || (in_footprint_editor(s) && only_types(s, &PAD_TYPES))
}

fn can_create_outset(s: &State) -> bool {
    only_types(s, &[K(PCB_PAD_T), K(PCB_SHAPE_T)])
}

fn can_create_tracks(s: &State) -> bool {
    any_polys(s) || graphic_to_track(s)
}

fn can_create(s: &State) -> bool {
    can_create_poly(s) || any_polys(s) || can_create_tracks(s) || can_create_arcs(s) || not_empty(s) || can_create_outset(s)
}

fn convert_to_zone(s: &State) -> bool {
    !in_footprint_editor(s) && can_create_poly(s)
}

fn convert_to_tracks(s: &State) -> bool {
    !in_footprint_editor(s) && can_create_tracks(s)
}

pub(super) fn selection_tool_entries() -> Vec<Entry> {
    use Kind::*;
    let mut e = Vec::new();
    push(&mut e, Submenu("Select", super::select_entries), not_empty, -1);
    push(&mut e, Separator, always, 1000);
    push(&mut e, CancelTool, tool_active, 1);
    push(&mut e, Action("common.Interactive.groupEnter"), group_enter, 1);
    push(&mut e, Action("common.Interactive.groupLeave"), in_group, 1);
    push(&mut e, Action("pcbnew.InteractiveDrawing.applyDesignBlockLayout"), linked_group_selected, 1);
    push(&mut e, Action("pcbnew.InteractiveDrawing.placeLinkedDesignBlock"), group_enter, 1);
    push(&mut e, Action("pcbnew.InteractiveDrawing.saveToLinkedDesignBlock"), group_enter, 1);
    push(&mut e, Action("pcbnew.EditorControl.clearHighlight"), have_highlight, 1);
    push(&mut e, Separator, have_highlight, 1);
    push(&mut e, Action("common.InteractiveSelection.SelectColumns"), table_cell_selection, 2);
    push(&mut e, Action("common.InteractiveSelection.Rows"), table_cell_selection, 2);
    push(&mut e, Action("common.InteractiveSelection.SelectTable"), table_cell_selection, 2);
    push(&mut e, Separator, always, 1);
    push(&mut e, Separator, always, 1000);
    push(&mut e, Zoom, always, 1000);
    push(&mut e, Grid, always, 1000);
    e
}

fn in_route_selected(s: &State) -> bool {
    tools::route_looping(s)
}

fn routing_diff_pair(s: &State) -> bool {
    tools::routing_diff_pair(s)
}

fn not_routing_and_selection(s: &State) -> bool {
    not_routing(s) && not_empty(s)
}

pub(super) fn router_entries() -> Vec<Entry> {
    use Kind::*;
    let mut e = Vec::new();
    push(&mut e, CancelTool, always, 1);
    push(&mut e, Action("pcbnew.InteractiveRouter.CancelCurrentItem"), in_route_selected, 1);
    push(&mut e, Separator, always, 1);
    push(&mut e, Action("pcbnew.EditorControl.clearHighlight"), have_highlight, 2);
    push(&mut e, Separator, have_highlight, 2);
    for (name, condition) in [
        ("pcbnew.InteractiveRouter.SingleTrack", not_routing as Condition),
        ("pcbnew.InteractiveRouter.DiffPair", not_routing),
        ("common.Interactive.finish", always),
        ("pcbnew.InteractiveRouter.UndoLastSegment", always),
        ("pcbnew.InteractiveRouter.ContinueFromEnd", has_other_end),
        ("pcbnew.InteractiveRouter.AttemptFinish", has_other_end),
        ("pcbnew.InteractiveRouter.Autoroute", not_routing_and_selection),
        ("pcbnew.InteractiveRouter.BreakTrack", not_routing),
        ("pcbnew.InteractiveRouter.Drag45Degree", not_routing),
        ("pcbnew.InteractiveRouter.DragFreeAngle", not_routing),
        ("pcbnew.InteractiveRouter.PlaceVia", always),
        ("pcbnew.InteractiveRouter.PlaceBlindVia", always),
        ("pcbnew.InteractiveRouter.PlaceMicroVia", always),
        ("pcbnew.InteractiveRouter.SelLayerAndPlaceVia", always),
        ("pcbnew.InteractiveRouter.SelLayerAndPlaceBlindVia", always),
        ("pcbnew.InteractiveRouter.SelLayerAndPlaceMicroVia", always),
        ("pcbnew.InteractiveRouter.SwitchPosture", always),
    ] {
        push(&mut e, Action(name), condition, -1);
    }
    push(&mut e, CornerModes, always, -1);
    push(&mut e, Separator, always, -1);
    push(&mut e, SizeCard, always, -1);
    push(&mut e, DiffPairCard, routing_diff_pair, -1);
    push(&mut e, Action("pcbnew.InteractiveRouter.SettingsDialog"), always, -1);
    push(&mut e, Separator, always, -1);
    push(&mut e, Separator, always, 1000);
    push(&mut e, Zoom, always, 1000);
    push(&mut e, Grid, always, 1000);
    e
}

fn drawing_closes_outline(s: &State) -> bool {
    tools::draw_tool(s).is_some_and(|d| d.can_close_outline())
}

fn drawing_undoes_point(s: &State) -> bool {
    tools::draw_tool(s).is_some_and(|d| d.can_undo_point())
}

fn drawing_arc(s: &State) -> bool {
    tools::draw_tool(s).is_some_and(|d| d.is_arc())
}

fn drawing_dimension(s: &State) -> bool {
    tools::draw_tool(s).is_some_and(|d| d.is_dimension())
}

fn tuning(s: &State) -> bool {
    tools::tuning_tool(s)
}

fn via_tool(s: &State) -> bool {
    tools::via_tool(s)
}

pub(super) fn drawing_entries() -> Vec<Entry> {
    use Kind::*;
    let mut e = Vec::new();
    push(&mut e, CancelTool, always, 1);
    push(&mut e, Separator, always, 1);
    push(&mut e, Action("pcbnew.EditorControl.clearHighlight"), have_highlight, 2);
    push(&mut e, Separator, have_highlight, 2);
    push(&mut e, Action("pcbnew.InteractiveDrawing.closeOutline"), drawing_closes_outline, 200);
    push(&mut e, Action("pcbnew.InteractiveDrawing.deleteLastPoint"), drawing_undoes_point, 200);
    push(&mut e, Action("pcbnew.InteractiveDrawing.arcPosture"), drawing_arc, 200);
    for name in ["pcbnew.lengthTuner.SpacingIncrease", "pcbnew.lengthTuner.SpacingDecrease", "pcbnew.lengthTuner.AmplIncrease", "pcbnew.lengthTuner.AmplDecrease", "pcbnew.LengthTuner.Settings"] {
        push(&mut e, Action(name), tuning, 200);
    }
    push(&mut e, Action("pcbnew.InteractiveDrawing.changeDimensionArrows"), drawing_dimension, 200);
    push(&mut e, Separator, always, 500);
    push(&mut e, ViaSizeCard, via_tool, 500);
    push(&mut e, Separator, always, 500);
    push(&mut e, Separator, always, 1000);
    push(&mut e, Zoom, always, 1000);
    push(&mut e, Grid, always, 1000);
    e
}

pub(super) fn pad_tool_entries() -> Vec<Entry> {
    use Kind::*;
    let mut e = Vec::new();
    push(&mut e, Separator, always, 400);
    push(&mut e, Action("pcbnew.ModuleEditor.padTable"), in_footprint_editor, 400);
    push(&mut e, Action("pcbnew.PadTool.enumeratePads"), in_footprint_editor, 400);
    push(&mut e, Action("pcbnew.PadTool.recombinePad"), never, 400);
    push(&mut e, Action("pcbnew.PadTool.explodePad"), explode_pad, 400);
    push(&mut e, Action("pcbnew.PadTool.CopyPadSettings"), single_pad, 400);
    push(&mut e, Action("pcbnew.PadTool.ApplyPadSettings"), has_pad, 400);
    push(&mut e, Action("pcbnew.PadTool.PushPadSettings"), single_pad, 400);
    e
}

pub(super) fn point_editor_entries() -> Vec<Entry> {
    vec![Entry { kind: Kind::Action("common.Interactive.cycleArcEditMode"), condition: arc_is_edited, order: -1 }]
}

fn lock_entries() -> Vec<Entry> {
    use Kind::*;
    let mut e = Vec::new();
    push(&mut e, Action("pcbnew.EditorControl.lock"), has_unlocked_items, -1);
    push(&mut e, Action("pcbnew.EditorControl.unlock"), has_locked_items, -1);
    push(&mut e, Action("pcbnew.EditorControl.toggleLock"), always, -1);
    e
}

fn priority_entries() -> Vec<Entry> {
    let mut e = Vec::new();
    for name in ["pcbnew.EditorControl.zonePriorityMoveToTop", "pcbnew.EditorControl.zonePriorityRaise", "pcbnew.EditorControl.zonePriorityLower", "pcbnew.EditorControl.zonePriorityMoveToBottom"] {
        push(&mut e, Kind::Action(name), always, -1);
    }
    e
}

fn zone_entries() -> Vec<Entry> {
    use Kind::*;
    let mut e = Vec::new();
    for name in ["pcbnew.ZoneFiller.zoneFill", "pcbnew.ZoneFiller.zoneFillAll", "pcbnew.ZoneFiller.zoneUnfill", "pcbnew.ZoneFiller.zoneUnfillAll"] {
        push(&mut e, Action(name), always, -1);
    }
    push(&mut e, Separator, always, -1);
    for name in ["pcbnew.EditorControl.zoneMerge", "pcbnew.EditorControl.zoneDuplicate", "pcbnew.InteractiveDrawing.zoneCutout", "pcbnew.InteractiveDrawing.similarZone"] {
        push(&mut e, Action(name), always, -1);
    }
    push(&mut e, Separator, always, -1);
    push(&mut e, Submenu("Zone Priority", priority_entries), always, -1);
    push(&mut e, Separator, always, -1);
    push(&mut e, Action("pcbnew.Control.zonesManager"), always, -1);
    e
}

pub(super) fn board_editor_control_entries() -> Vec<Entry> {
    use Kind::*;
    let mut e = Vec::new();
    push(&mut e, Action("pcbnew.InteractiveEdit.FindMove"), inactive_and_empty, -1);
    push(&mut e, Separator, always, -1);
    push(&mut e, Submenu("Locking", lock_entries), not_empty, 100);
    push(&mut e, Submenu("Zones", zone_entries), only_zones, 100);
    e
}

fn net_entries() -> Vec<Entry> {
    use Kind::*;
    let mut e = Vec::new();
    push(&mut e, Action("pcbnew.EditorControl.showNet"), always, -1);
    push(&mut e, Action("pcbnew.EditorControl.hideNet"), always, -1);
    push(&mut e, Separator, always, -1);
    push(&mut e, Action("pcbnew.EditorControl.highlightNetSelection"), always, -1);
    push(&mut e, Action("pcbnew.EditorControl.clearHighlight"), always, -1);
    e
}

pub(super) fn inspection_entries() -> Vec<Entry> {
    vec![Entry { kind: Kind::Submenu("Net Inspection Tools", net_entries), condition: show_net_menu, order: 100 }]
}

fn placement_entries() -> Vec<Entry> {
    use Kind::*;
    let mut e = Vec::new();
    for name in ["pcbnew.AlignAndDistribute.alignLeft", "pcbnew.AlignAndDistribute.alignCenterX", "pcbnew.AlignAndDistribute.alignRight"] {
        push(&mut e, Action(name), can_align, -1);
    }
    push(&mut e, Separator, can_align, -1);
    for name in ["pcbnew.AlignAndDistribute.alignTop", "pcbnew.AlignAndDistribute.alignCenterY", "pcbnew.AlignAndDistribute.alignBottom"] {
        push(&mut e, Action(name), can_align, -1);
    }
    push(&mut e, Separator, can_distribute, -1);
    for name in [
        "pcbnew.AlignAndDistribute.distributeHorizontallyCenters",
        "pcbnew.AlignAndDistribute.distributeHorizontallyGaps",
        "pcbnew.AlignAndDistribute.distributeVerticallyCenters",
        "pcbnew.AlignAndDistribute.distributeVerticallyGaps",
    ] {
        push(&mut e, Action(name), can_distribute, -1);
    }
    e
}

pub(super) fn align_entries() -> Vec<Entry> {
    vec![Entry { kind: Kind::Submenu("Align/Distribute", placement_entries), condition: more_than_one, order: 100 }]
}

fn conversion_entries() -> Vec<Entry> {
    use Kind::*;
    let mut e = Vec::new();
    push(&mut e, Action("pcbnew.Convert.convertToPoly"), can_create_poly, -1);
    push(&mut e, Action("pcbnew.Convert.convertToZone"), convert_to_zone, -1);
    push(&mut e, Action("pcbnew.Convert.convertToKeepout"), can_create_poly, -1);
    push(&mut e, Action("pcbnew.Convert.convertToLines"), any_polys, -1);
    push(&mut e, Action("pcbnew.Convert.outsetItems"), can_create_outset, -1);
    push(&mut e, Separator, always, -1);
    push(&mut e, Action("pcbnew.Convert.convertToTracks"), convert_to_tracks, -1);
    push(&mut e, Action("pcbnew.Convert.convertToArc"), can_create_arcs, -1);
    push(&mut e, Separator, always, -1);
    push(&mut e, Action("pcbnew.Array.createArray"), not_empty, -1);
    e
}

pub(super) fn convert_entries() -> Vec<Entry> {
    vec![Entry { kind: Kind::Submenu("Create from Selection", conversion_entries), condition: can_create, order: 100 }]
}

pub(super) fn generator_entries() -> Vec<Entry> {
    vec![Entry { kind: Kind::Action("pcbnew.Generator.regenerateAllTuning"), condition: tuning_pattern, order: 100 }]
}
