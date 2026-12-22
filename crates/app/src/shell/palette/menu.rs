// Port of KiCad 10.0.8 common/tool/conditional_menu.cpp, with the entries of the board and schematic canvas menus
// from pcbnew/tools/pcb_selection_tool.cpp, pcbnew/tools/edit_tool.cpp, eeschema/tools/sch_selection_tool.cpp,
// eeschema/tools/sch_edit_tool.cpp, gerbview/tools/gerbview_selection_tool.cpp, 3d-viewer/3d_viewer/tools/eda_3d_controller.cpp,
// common/tool/grid_menu.cpp and EDA_DRAW_FRAME::AddStandardSubMenus.

use kelvin_engine::action::find_action;
use kelvin_engine::core::{COMMANDS, DocId};
use rune::{Color, Cursor, El, ScrollSpec, col, el, icon, row, spacer, text};

use super::super::chrome::{Cut, caps};
use super::super::keymap::{Action, Scope, command_scope};
use super::super::tools;
use super::super::{State, View, icons};
use super::{Target, disabled, open_form, reason_for_action};
use crate::theme::{motion, radius, space, text as ty};

const WIDTH: f32 = 280.0;
const WIDEST: f32 = 440.0;
const CHAR_W: f32 = 7.4;
const ROW_H: f32 = space::ROW_H;
const DENSE_ROW_H: f32 = 24.0; const RULE_H: f32 = 9.0; const REASON_H: f32 = 16.0;

pub(super) mod bar;
mod edit;
mod board_tools;
mod footprint;
mod view_menus;
mod view_rows;
mod sch_tools;
pub(in crate::shell) use bar::{bar_key, checked, toggle_bar};
pub(in crate::shell) use sch_tools::is_sheet_tool;
pub(crate) use view_rows::place_popup;
pub(in crate::shell) use view_menus::{toggle_grid, toggle_more, toggle_tools, toggle_view, toggle_viewer, toggle_zoom};
use view_rows::{gerber_rows, grid_rows, zoom_rows};

type Condition = fn(&State) -> bool;

#[derive(Clone, Copy)]
enum Kind {
    Action(&'static str),
    Grid,
    Separator,
    CancelTool,
    CornerModes,
    SizeCard,
    DiffPairCard,
    ViaSizeCard,
    Zoom,
    Submenu(&'static str, fn() -> Vec<Entry>),
    Listed(&'static str, fn(&State) -> Vec<Row>),
}

#[derive(Clone, Copy)]
struct Entry {
    kind: Kind,
    condition: Condition,
    order: i32,
}

fn add_entry(entries: &mut Vec<Entry>, mut entry: Entry) {
    if entry.order < 0 {
        entry.order = entries.len() as i32;
    }
    let at = entries.iter().position(|e| e.order > entry.order).unwrap_or(entries.len());
    entries.insert(at, entry);
}

fn always(_: &State) -> bool {
    true
}

fn not_empty(s: &State) -> bool {
    !s.shown_selection().is_empty()
}

fn more_than_one(s: &State) -> bool {
    s.shown_selection().len() > 1
}

fn have_highlight(s: &State) -> bool {
    s.net.is_some()
}

fn board_has_items(s: &State) -> bool {
    s.engine.as_ref().and_then(|e| e.design().board.as_ref()).is_some_and(|(_, b)| {
        !(b.footprints.is_empty() && b.drawings.is_empty() && b.tracks.is_empty() && b.zones.is_empty() && b.points.is_empty())
    })
}

fn board_properties(s: &State) -> bool {
    let shown = s.shown_selection();
    let Some(design) = s.engine.as_ref().map(|e| e.design()) else { return false };
    shown.len() == 1
        || (!shown.is_empty()
            && shown.iter().all(|&id| design.locate(DocId::Board, id).is_some_and(|slot| matches!(design.get(DocId::Board, slot).kind(), "segment" | "arc" | "via"))))
}

fn one(s: &State) -> bool {
    s.shown_selection().len() == 1
}

fn add(entries: &mut Vec<Entry>, kind: Kind, condition: Condition, order: i32) {
    add_entry(entries, Entry { kind, condition, order });
}

fn has_other_end(s: &State) -> bool {
    tools::route_has_other_end(s)
}

fn not_routing(s: &State) -> bool {
    !tools::routing_now(s)
}

fn draw_menu() -> Vec<Entry> {
    let mut e = Vec::new();
    for entry in board_tools::drawing_entries() {
        add_entry(&mut e, entry);
    }
    e
}

fn router_menu() -> Vec<Entry> {
    let mut e = Vec::new();
    for entry in board_tools::router_entries() {
        add_entry(&mut e, entry);
    }
    e
}

fn select_entries() -> Vec<Entry> {
    SELECT_MENU.iter().map(|name| Entry { kind: if name.is_empty() { Kind::Separator } else { Kind::Action(name) }, condition: always, order: -1 }).collect()
}

const SELECT_MENU: [&str; 8] = [
    "pcbnew.InteractiveSelection.FilterSelection",
    "",
    "pcbnew.InteractiveSelection.SelectConnection",
    "pcbnew.InteractiveSelection.SelectNet",
    "pcbnew.InteractiveSelection.SelectSameSheet",
    "pcbnew.InteractiveSelection.SelectOnSchematic",
    "pcbnew.InteractiveSelection.SelectUnconnected",
    "pcbnew.InteractiveSelection.GrabUnconnected",
];

fn tool_active(s: &State) -> bool {
    tools::any_active(s)
}

fn board_menu() -> Vec<Entry> {
    let mut e = Vec::new();
    for entries in [
        board_tools::selection_tool_entries(),
        edit::tool_entries(),
        board_tools::pad_tool_entries(),
        board_tools::point_editor_entries(),
        board_tools::board_editor_control_entries(),
        board_tools::inspection_entries(),
        board_tools::align_entries(),
        board_tools::convert_entries(),
        board_tools::generator_entries(),
    ] {
        for entry in entries {
            add_entry(&mut e, entry);
        }
    }
    e
}

fn tool_base_menu(own: Vec<Entry>) -> Vec<Entry> {
    let mut e = Vec::new();
    for entry in sch_tools::tool_base_entries().into_iter().chain(own) {
        add_entry(&mut e, entry);
    }
    e
}

fn wire_tool_menu() -> Vec<Entry> {
    tool_base_menu(sch_tools::wire_tool_entries())
}

fn drawing_tool_menu() -> Vec<Entry> {
    tool_base_menu(sch_tools::drawing_tool_entries())
}

fn other_tool_menu() -> Vec<Entry> {
    tool_base_menu(Vec::new())
}

fn symbol_tool_menu() -> Vec<Entry> {
    tool_base_menu(sch_tools::symbol_tool_entries())
}

fn schematic_menu() -> Vec<Entry> {
    let mut e = Vec::new();
    for entries in [
        sch_tools::selection_tool_entries(),
        sch_tools::bus_unfold_entries(),
        sch_tools::move_entries(),
        sch_tools::align_entries(),
        sch_tools::edit_entries(),
        sch_tools::table_entries(),
        sch_tools::inspection_entries(),
        sch_tools::point_editor_entries(),
    ] {
        for entry in entries {
            add_entry(&mut e, entry);
        }
    }
    e
}

fn symbol_selected(s: &State) -> Vec<&crate::shell::symbol_editor::Part> {
    let ids = s.shown_selection();
    s.symbol_editor.parts.iter().filter(|p| ids.contains(&p.id)).collect()
}

pub(in crate::shell) fn symbol_kind(part: &crate::shell::symbol_editor::Part) -> &'static str {
    if part.field.is_some() {
        "field"
    } else if part.label.starts_with("Pin ") {
        "pin"
    } else if part.label.starts_with("Text box") {
        "text_box"
    } else if part.label.starts_with("Text ") {
        "text"
    } else {
        "shape"
    }
}

fn symbol_only(s: &State, kinds: &[&str]) -> bool {
    symbol_selected(s).iter().all(|p| kinds.contains(&symbol_kind(p)))
}

fn have_symbol(s: &State) -> bool {
    s.symbol_editor.open.is_some()
}

fn symbol_can_edit(s: &State) -> bool {
    have_symbol(s) && (s.symbol_editor.parent.is_empty() || symbol_only(s, &["field"]))
}

fn symbol_has_expandable(s: &State) -> bool {
    symbol_selected(s).iter().any(|p| matches!(symbol_kind(p), "pin" | "shape"))
}

fn symbol_only_pins(s: &State) -> bool {
    not_empty(s) && symbol_only(s, &["pin"])
}

fn symbol_nothing_selected(s: &State) -> bool {
    have_symbol(s) && s.shown_selection().is_empty()
}

fn symbol_edit_selection(s: &State) -> bool {
    symbol_can_edit(s) && not_empty(s)
}

fn symbol_edit_one(s: &State) -> bool {
    symbol_can_edit(s) && one(s)
}

fn symbol_edit_swap(s: &State) -> bool {
    symbol_can_edit(s) && more_than_one(s)
}

fn symbol_one_pin_edit(s: &State) -> bool {
    symbol_can_edit(s) && one(s) && symbol_only(s, &["pin"])
}

fn symbol_copy_text(s: &State) -> bool {
    not_empty(s) && symbol_only(s, &["text", "text_box", "field", "pin"])
}

fn symbol_arc_edited(s: &State) -> bool {
    one(s) && symbol_selected(s).first().is_some_and(|p| p.label == "Arc")
}

fn symbol_polyline_edited(s: &State) -> bool {
    one(s) && symbol_selected(s).first().is_some_and(|p| p.label.starts_with("Polyline"))
}

fn symbol_polyline_corner(s: &State) -> bool {
    symbol_polyline_edited(s) && symbol_selected(s).first().is_some_and(|p| p.anchors.len() > 2) && tools::corner_under_pointer(s).is_some()
}

fn symbol_stacked_pins(s: &State) -> bool {
    let pins = symbol_selected(s);
    let position = |p: &crate::shell::symbol_editor::Part| p.anchors.first().map(|a| a.pos);
    if pins.len() >= 2 {
        return pins.iter().all(|p| symbol_kind(p) == "pin") && pins.iter().all(|p| position(p) == position(pins[0]));
    }
    let [only] = pins[..] else { return false };
    symbol_kind(only) == "pin" && s.symbol_editor.parts.iter().filter(|p| symbol_kind(p) == "pin" && position(p) == position(only)).count() >= 2
}

fn symbol_explodable_pin(s: &State) -> bool {
    let [only] = symbol_selected(s)[..] else { return false };
    s.symbol_editor.pin_rows.iter().find(|r| r.id == only.id).is_some_and(|r| kelvin_engine::sch::connectivity::items::expand_stacked_pin_notation(&r.number).0.len() > 1)
}

fn symbol_menu() -> Vec<Entry> {
    use Kind::*;
    let mut e = Vec::new();
    add(&mut e, Action("eeschema.InteractiveSelection.SelectConnection"), symbol_has_expandable, 2);
    add(&mut e, Separator, always, 100);
    add(&mut e, Separator, always, 100);
    add(&mut e, Separator, always, 200);
    add(&mut e, Action("eeschema.InteractiveEdit.assignNetclass"), symbol_only_pins, 250);
    add(&mut e, Action("eeschema.InteractiveEdit.findNetInInspector"), symbol_only_pins, 250);
    add(&mut e, Separator, always, 400);
    add(&mut e, Action("eeschema.InteractiveEdit.symbolProperties"), symbol_nothing_selected, 400);
    add(&mut e, Action("eeschema.InteractiveEdit.pinTable"), symbol_nothing_selected, 400);
    add(&mut e, Separator, always, 1000);
    add(&mut e, Separator, always, 1000);
    add(&mut e, Zoom, always, 1000);
    add(&mut e, Grid, always, 1000);
    add(&mut e, Separator, always, 250);
    for name in ["eeschema.PinEditing.pushPinLength", "eeschema.PinEditing.pushPinNameSize", "eeschema.PinEditing.pushPinNumSize"] {
        add(&mut e, Action(name), symbol_one_pin_edit, 250);
    }
    add(&mut e, Action("eeschema.PointEditor.addCorner"), symbol_polyline_edited, 52);
    add(&mut e, Action("eeschema.PointEditor.removeCorner"), symbol_polyline_corner, 52);
    add(&mut e, Action("common.Interactive.cycleArcEditMode"), symbol_arc_edited, 52);
    add(&mut e, Action("eeschema.InteractiveMove.move"), symbol_edit_selection, 150);
    add(&mut e, Action("eeschema.AlignToGrid"), symbol_edit_selection, 150);
    for name in ["eeschema.InteractiveEdit.rotateCCW", "eeschema.InteractiveEdit.rotateCW", "eeschema.InteractiveEdit.mirrorV", "eeschema.InteractiveEdit.mirrorH"] {
        add(&mut e, Action(name), symbol_edit_selection, 200);
    }
    add(&mut e, Action("eeschema.InteractiveEdit.swap"), symbol_edit_swap, 200);
    add(&mut e, Action("eeschema.InteractiveEdit.properties"), symbol_edit_one, 200);
    add(&mut e, Separator, always, 250);
    add(&mut e, Action("eeschema.InteractiveEdit.convertStackedPins"), |s| symbol_can_edit(s) && symbol_stacked_pins(s), 250);
    add(&mut e, Action("eeschema.InteractiveEdit.explodeStackedPin"), |s| symbol_can_edit(s) && symbol_explodable_pin(s), 250);
    add(&mut e, Separator, always, 300);
    add(&mut e, Action("common.Interactive.cut"), not_empty, 300);
    add(&mut e, Action("common.Interactive.copy"), not_empty, 300);
    add(&mut e, Action("common.Interactive.copyAsText"), symbol_copy_text, 300);
    add(&mut e, Action("common.Interactive.paste"), symbol_can_edit, 300);
    add(&mut e, Action("common.Interactive.duplicate"), symbol_edit_selection, 300);
    add(&mut e, Action("common.Interactive.delete"), symbol_edit_selection, 300);
    add(&mut e, Separator, always, 400);
    add(&mut e, Action("common.Interactive.selectAll"), have_symbol, 400);
    add(&mut e, Action("common.Interactive.unselectAll"), have_symbol, 400);
    e
}

pub(crate) fn is_connected_item(s: &State, id: kelvin_engine::kiid::Kiid) -> bool {
    use kelvin_engine::sch::items::LineLayer;
    use kelvin_engine::sch::screen::SchItem;
    let Some(design) = s.engine.as_ref().map(|engine| engine.design()) else { return false };
    design.documents().into_iter().filter(|doc| matches!(doc, kelvin_engine::core::DocId::Screen(_))).any(|doc| {
        design.screen(doc).items.iter().any(|item| match item {
            SchItem::Symbol(symbol) => symbol.pins.iter().any(|pin| pin.uuid == id),
            SchItem::Sheet(sheet) => sheet.pins.iter().any(|pin| pin.uuid == id),
            SchItem::Line(line) => item.uuid() == id && matches!(line.layer, LineLayer::Wire | LineLayer::Bus),
            SchItem::BusEntry(_) | SchItem::Label(_) | SchItem::Junction(_) => item.uuid() == id,
            _ => false,
        })
    })
}

fn below_root_sheet(s: &State) -> bool {
    s.sheets.as_ref().and_then(|x| x.parent()).is_some()
}

#[derive(Clone, Debug, PartialEq)]
pub enum Pick {
    Run(Target),
    Grid(usize),
    Tree(crate::project_manager::files::TreePick),
    Simulator(crate::simulator::menu::SimPick),
    Check(crate::shell::checks::CheckPick),
    CancelTool,
    RoutePad(kelvin_engine::kiid::Kiid),
    View(Action),
    Layer(crate::shell::layers_panel::layer_menu::LayerPick),
    Net(crate::shell::layers_panel::nets::NetPick),
    ZoomPreset(usize),
    ZonePriority(&'static str),
    SelectSheetOnBoard(String),
    LibraryFile(crate::shell::library_open::Open, std::path::PathBuf),
    PinLibrary(kelvin_engine::library::LibraryKind, String, bool),
    SymbolUnit(kelvin_engine::kiid::Kiid, i32),
    PlaceUnit(kelvin_engine::kiid::Kiid, i32),
    SymbolBodyStyle(kelvin_engine::kiid::Kiid, i32),
    PinAlt(kelvin_engine::kiid::Kiid, String, String),
    PinHelper(&'static str),
    OpenRecent(std::path::PathBuf),
    Branch,
    EditHistory,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    Item { label: String, keys: Vec<String>, pick: Pick, disabled: Option<&'static str>, checked: Option<bool> },
    Separator,
    Submenu { title: &'static str, rows: Vec<Row> },
    Project(super::super::project_menu::Project),
}

pub struct Menu {
    pub at: [f32; 2],
    pub rows: Vec<Row>,
    pub open: Option<usize>,
    pub open_sub: Option<usize>,
    pub clear: Option<[f32; 4]>,
    pub anchor: Option<&'static str>,
}

pub(crate) fn target_of(s: &State, name: &str) -> Option<Target> {
    if s.ui.view == View::Symbol && matches!(name, "eeschema.InteractiveEdit.assignNetclass" | "eeschema.InteractiveEdit.findNetInInspector") {
        return Some(Target::Net(-1));
    }
    let name = if name == "eeschema.InteractiveMove.move" { "pcbnew.InteractiveMove.move" } else { name };
    let in_view = |scope: Scope| scope.applies(s.area());
    let mut binds = s.keymap.binds.iter().filter(|b| b.id == name);
    if let Some(b) = binds.clone().find(|b| in_view(b.scope)) {
        return Some(Target::Command(b.action));
    }
    let footprint_view = s.ui.view == View::Footprint;
    let mut found = COMMANDS.iter().filter(|def| def.kicad_actions.contains(&name) && in_view(command_scope(def)));
    let preferred = found.clone().find(|def| def.name.starts_with("footprint") == footprint_view);
    preferred.or_else(|| found.next()).map(|def| Target::Engine(def.name)).or_else(|| binds.next().map(|b| Target::Command(b.action)))
}

fn zone_priority_item(s: &State, name: &str, direction: &'static str) -> Option<Row> {
    let label = s.tr(find_action(name)?.get_menu_label()).to_owned();
    let room = tools::selected_zone(s).zip(s.engine.as_ref().and_then(|engine| engine.design().board.as_ref())).map(|(id, (_, board))| kelvin_engine::core::zone_priority_room(board, id));
    let (can_raise, can_lower) = room.unwrap_or_default();
    let (allowed, reason) = if matches!(direction, "top" | "raise") { (can_raise, "No overlapping zone has a higher priority.") } else { (can_lower, "No overlapping zone has a lower priority.") };
    Some(Row::Item { label, keys: Vec::new(), pick: Pick::ZonePriority(direction), disabled: (!allowed).then_some(reason), checked: None })
}

fn action_item(s: &State, name: &str, checked: Option<bool>) -> Option<Row> {
    let direction = match name {
        "pcbnew.EditorControl.zonePriorityMoveToTop" => Some("top"),
        "pcbnew.EditorControl.zonePriorityRaise" => Some("raise"),
        "pcbnew.EditorControl.zonePriorityLower" => Some("lower"),
        "pcbnew.EditorControl.zonePriorityMoveToBottom" => Some("bottom"),
        _ => None,
    };
    if let Some(direction) = direction {
        return zone_priority_item(s, name, direction);
    }
    command_item(s, name, checked)
}

fn command_item(s: &State, name: &str, checked: Option<bool>) -> Option<Row> {
    let (target, action) = (target_of(s, name)?, find_action(name)?);
    let keys = match target {
        Target::Command(a) => s.keymap.caps(a),
        _ => Vec::new(),
    };
    Some(Row::Item { label: s.tr(action.get_menu_label()).to_owned(), keys, disabled: disabled(s, &target), pick: Pick::Run(target), checked })
}

fn symbol_toggle(s: &State, name: &str) -> Option<bool> {
    if s.ui.view != View::Symbol {
        return None;
    }
    let settings = &s.ui.symbol_editor;
    match name {
        "eeschema.SymbolLibraryControl.showElectricalTypes" => Some(!s.symbol_editor.hide_electrical_types),
        "eeschema.SymbolLibraryControl.showHiddenPins" => Some(settings.show_hidden_lib_pins),
        "eeschema.SymbolLibraryControl.showHiddenFields" => Some(settings.show_hidden_lib_fields),
        "eeschema.SymbolLibraryControl.toggleSyncedPinsMode" => Some(s.synced_pins_on()),
        _ => None,
    }
}

fn symbol_toolbar_menu() -> Vec<Entry> {
    use Kind::*;
    let mut e = Vec::new();
    let groups: [&[&'static str]; 12] = [
        &["eeschema.SymbolLibraryControl.newSymbol", "common.Control.saveAll", "common.Control.save"],
        &["common.Interactive.undo", "common.Interactive.redo"],
        &["common.Interactive.find", "common.Interactive.findAndReplace"],
        &["common.Control.zoomRedraw", "common.Control.zoomInCenter", "common.Control.zoomOutCenter", "common.Control.zoomFitScreen", "common.Control.zoomTool"],
        &["eeschema.InteractiveEdit.rotateCCW", "eeschema.InteractiveEdit.rotateCW", "eeschema.InteractiveEdit.mirrorV", "eeschema.InteractiveEdit.mirrorH"],
        &["eeschema.InteractiveEdit.symbolProperties", "eeschema.InteractiveEdit.pinTable"],
        &["common.Control.showDatasheet", "eeschema.InspectionTool.checkSymbol"],
        &["eeschema.SymbolLibraryControl.toggleSyncedPinsMode"],
        &["eeschema.SymbolLibraryControl.addSymbolToSchematic"],
        &["common.Control.toggleGrid", "common.Control.toggleGridOverrides", "common.Control.metricUnits", "common.Control.imperialUnits", "common.Control.mils", "common.Control.cursorSmallCrosshairs", "common.Control.cursorFullCrosshairs", "common.Control.cursor45Crosshairs"],
        &["eeschema.SymbolLibraryControl.showElectricalTypes", "eeschema.SymbolLibraryControl.showHiddenPins", "eeschema.SymbolLibraryControl.showHiddenFields"],
        &["common.Control.showLibraryTree", "common.Control.showProperties"],
    ];
    for group in groups {
        for &name in group {
            add(&mut e, Action(name), always, -1);
        }
        add(&mut e, Separator, always, -1);
    }
    e
}

pub fn toolbar_rows(s: &State) -> Vec<Row> {
    evaluate(s, &symbol_toolbar_menu())
}

pub fn toolbar_panel(s: &State) -> El {
    let rows = toolbar_rows(s);
    let half = height(&rows, ROW_H) / 2.0;
    let split = (1..rows.len()).find(|&i| rows[i] == Row::Separator && height(&rows[..i], ROW_H) >= half).unwrap_or(rows.len());
    let (left, right) = rows.split_at(split);
    let right = right.strip_prefix(&[Row::Separator]).unwrap_or(right);
    row().gap(crate::theme::step::S1H).items_start().child(sheet(s, "sym-actions-left".into(), left, None, 0, None)).child(sheet(s, "sym-actions-right".into(), right, None, 0, None))
}

fn evaluate(s: &State, entries: &[Entry]) -> Vec<Row> {
    evaluate_with(s, entries, false)
}

const NOT_NOW: &str = "Not available for the current selection or tool";

fn evaluate_with(s: &State, entries: &[Entry], listing: bool) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut count = 0;
    for entry in entries {
        let on = (entry.condition)(s);
        if !on && !listing {
            continue;
        }
        if listing && !matches!(entry.kind, Kind::Action(_) | Kind::Submenu(..) | Kind::Separator) {
            continue;
        }
        match entry.kind {
            Kind::Action(name) => {
                let found = action_item(s, name, symbol_toggle(s, name)).or_else(|| if listing { command_item(s, name, None) } else { None });
                let Some(mut item) = found else { continue };
                if let Row::Item { disabled, .. } = &mut item
                    && !on
                {
                    *disabled = Some(NOT_NOW);
                }
                rows.push(item);
                count += 1;
            }
            Kind::CancelTool => {
                rows.push(Row::Item { label: "Cancel".to_owned(), keys: s.keymap.caps(Action::ClearSelection), pick: Pick::CancelTool, disabled: None, checked: None });
                count += 1;
            }
            Kind::CornerModes => {
                let current = tools::route_corner_mode(s);
                let mut sub: Vec<Row> = Vec::new();
                sub.extend(action_item(s, "pcbnew.InteractiveRouter.SwitchRoundingToNext", None));
                sub.push(Row::Separator);
                for (name, mode) in [
                    ("pcbnew.InteractiveRouter.SwitchRounding45", "mitered_45"),
                    ("pcbnew.InteractiveRouter.SwitchRoundingArc45", "rounded_45"),
                    ("pcbnew.InteractiveRouter.SwitchRounding90", "mitered_90"),
                    ("pcbnew.InteractiveRouter.SwitchRoundingArc90", "rounded_90"),
                ] {
                    sub.extend(action_item(s, name, Some(current.as_deref() == Some(mode))));
                }
                rows.push(Row::Submenu { title: "Track Corner Mode", rows: sub });
                count += 1;
            }
            Kind::DiffPairCard => {
                let keys = s.keymap.caps(Action::RoutePairDimensions);
                rows.push(Row::Item { label: "Differential Pair Dimensions...".to_owned(), keys, pick: Pick::Run(Target::Command(Action::RoutePairDimensions)), disabled: reason_for_action(s, Action::RoutePairDimensions), checked: None });
                count += 1;
            }
            Kind::ViaSizeCard => {
                let keys = s.keymap.caps(Action::RouteCustomSize);
                rows.push(Row::Item { label: "Select Via Size...".to_owned(), keys, pick: Pick::Run(Target::Command(Action::RouteCustomSize)), disabled: reason_for_action(s, Action::RouteCustomSize), checked: None });
                count += 1;
            }
            Kind::SizeCard => {
                let keys = s.keymap.caps(Action::RouteCustomSize);
                rows.push(Row::Item { label: "Track and Via Sizes...".to_owned(), keys, pick: Pick::Run(Target::Command(Action::RouteCustomSize)), disabled: reason_for_action(s, Action::RouteCustomSize), checked: None });
                count += 1;
            }
            Kind::Submenu(title, build) => {
                let mut resolved = Vec::new();
                for entry in build() {
                    add_entry(&mut resolved, entry);
                }
                let mut sub = evaluate_with(s, &resolved, listing);
                if listing && !on {
                    for row in &mut sub {
                        if let Row::Item { disabled, .. } = row {
                            *disabled = Some(NOT_NOW);
                        }
                    }
                }
                if !sub.is_empty() {
                    rows.push(Row::Submenu { title, rows: sub });
                    count += 1;
                }
            }
            Kind::Listed(title, build) => {
                let sub = build(s);
                if !sub.is_empty() {
                    rows.push(Row::Submenu { title, rows: sub });
                    count += 1;
                }
            }
            Kind::Zoom => {
                let sub = zoom_rows(s);
                if !sub.is_empty() {
                    rows.push(Row::Submenu { title: "Zoom", rows: sub });
                    count += 1;
                }
            }
            Kind::Grid => {
                rows.push(Row::Submenu { title: "Grid", rows: grid_rows(s) });
                count += 1;
            }
            Kind::Separator => {
                if count > 0 {
                    rows.push(Row::Separator);
                }
                count = 0;
            }
        }
    }
    while rows.last() == Some(&Row::Separator) {
        rows.pop();
    }
    rows
}

#[cfg(test)]
fn declared(s: &State, entries: &[Entry]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut count = 0;
    for entry in entries.iter().filter(|entry| (entry.condition)(s)) {
        match entry.kind {
            Kind::Action(name) => {
                out.push(name.rsplit('.').next().unwrap().to_owned());
                count += 1;
            }
            Kind::Submenu(title, builder) => {
                let mut resolved = Vec::new();
                for entry in builder() {
                    add_entry(&mut resolved, entry);
                }
                let inner = declared(s, &resolved);
                if !inner.is_empty() {
                    out.push(format!("{title}[{}]", inner.join(" ")));
                    count += 1;
                }
            }
            Kind::CancelTool => {
                out.push("cancel".to_owned());
                count += 1;
            }
            Kind::Zoom => {
                out.push("Zoom".to_owned());
                count += 1;
            }
            Kind::Grid => {
                out.push("Grid".to_owned());
                count += 1;
            }
            Kind::Separator => {
                if count > 0 {
                    out.push("-".to_owned());
                }
                count = 0;
            }
            _ => {}
        }
    }
    while out.last().is_some_and(|last| last == "-") {
        out.pop();
    }
    out
}

#[cfg(test)]
pub(crate) fn context_menu_actions(s: &State, schematic: bool) -> Vec<&'static str> {
    let sets = if schematic { vec![schematic_menu()] } else { vec![board_menu(), router_menu(), draw_menu()] };
    sets.iter().flat_map(|entries| all_names(entries)).filter(|name| target_of(s, name).is_some()).collect()
}

enum Node {
    Item(&'static str),
    Separator,
    Submenu(&'static str, &'static [Node]),
}

const ROTATE_BOARD: &[Node] = &[
    Node::Item("3DViewer.Control.rotateXclockwise"),
    Node::Item("3DViewer.Control.rotateXcounterclockwise"),
    Node::Separator,
    Node::Item("3DViewer.Control.rotateYclockwise"),
    Node::Item("3DViewer.Control.rotateYcounterclockwise"),
    Node::Separator,
    Node::Item("3DViewer.Control.rotateZclockwise"),
    Node::Item("3DViewer.Control.rotateZcounterclockwise"),
];

const MOVE_BOARD: &[Node] = &[
    Node::Item("3DViewer.Control.moveLeft"),
    Node::Item("3DViewer.Control.moveRight"),
    Node::Item("3DViewer.Control.moveUp"),
    Node::Item("3DViewer.Control.moveDown"),
];

const VIEWER3D_MENU: &[Node] = &[
    Node::Item("common.Control.zoomInCenter"),
    Node::Item("common.Control.zoomOutCenter"),
    Node::Separator,
    Node::Item("3DViewer.Control.viewTop"),
    Node::Item("3DViewer.Control.viewBottom"),
    Node::Item("3DViewer.Control.viewRight"),
    Node::Item("3DViewer.Control.viewLeft"),
    Node::Item("3DViewer.Control.viewFront"),
    Node::Item("3DViewer.Control.viewBack"),
    Node::Separator,
    Node::Submenu("Rotate Board", ROTATE_BOARD),
    Node::Item("3DViewer.Control.flipView"),
    Node::Submenu("Move Board", MOVE_BOARD),
];

fn node_rows(s: &State, nodes: &[Node]) -> Vec<Row> {
    nodes
        .iter()
        .filter_map(|node| match node {
            Node::Item(name) => action_item(s, name, None),
            Node::Separator => Some(Row::Separator),
            Node::Submenu(title, nodes) => Some(Row::Submenu { title: *title, rows: node_rows(s, nodes) }),
        })
        .collect()
}

pub(crate) fn open_tree_menu(s: &mut State, at: [f32; 2], file: Option<std::path::PathBuf>, library: Option<(kelvin_engine::library::LibraryKind, String)>) {
    use crate::shell::library_open::Open;
    let item = |label: &str, pick: Pick| Row::Item { label: s.tr(label).to_owned(), keys: Vec::new(), pick, disabled: None, checked: None };
    let mut rows = Vec::new();
    if let Some(file) = file {
        if s.ui.advanced.enable_lib_with_text {
            rows.push(item("Edit in a Text Editor...", Pick::LibraryFile(Open::TextEditor, file.clone())));
        }
        if s.ui.advanced.enable_lib_dir {
            rows.push(item("Open in file explorer...", Pick::LibraryFile(Open::Directory, file)));
        }
        if !rows.is_empty() {
            rows.push(Row::Separator);
        }
    }
    if let Some((kind, nickname)) = library {
        let pinned = s.library_pinned(kind, &nickname);
        rows.push(item(if pinned { "Unpin Library" } else { "Pin Library" }, Pick::PinLibrary(kind, nickname, !pinned)));
        rows.push(Row::Separator);
    }
    rows.push(item("Expand All", Pick::Run(Target::Command(Action::ExpandAll))));
    rows.push(item("Collapse All", Pick::Run(Target::Command(Action::CollapseAll))));
    s.palette.menu = Some(Menu { at, rows, open: None, open_sub: None, clear: None, anchor: None });
}

pub(crate) fn open_grid_menu(s: &mut State, at: [f32; 2]) {
    let row = Row::Item { label: s.tr("Edit Grids...").to_owned(), keys: Vec::new(), pick: Pick::Run(Target::Command(Action::EditGrids)), disabled: None, checked: None };
    s.palette.menu = Some(Menu { at, rows: vec![row], open: None, open_sub: None, clear: None, anchor: Some("status-grid") });
}

pub fn rows(s: &State) -> Vec<Row> {
    match s.ui.view {
        View::Gerber => return gerber_rows(s),
        View::Board3d => return node_rows(s, VIEWER3D_MENU),
        _ => {}
    }
    let entries = match s.ui.view {
        View::Schematic if sch_tools::is_wire_tool(s) => wire_tool_menu(),
        View::Schematic if sch_tools::is_sheet_tool(s) => drawing_tool_menu(),
        View::Schematic if sch_tools::is_other_tool(s) => other_tool_menu(),
        View::Schematic => schematic_menu(),
        View::Symbol if tools::any_active(s) => symbol_tool_menu(),
        View::Symbol => symbol_menu(),
        View::Board if tools::routing_tool(s) => router_menu(),
        View::Board | View::Footprint if tools::drawing_tool(s) => draw_menu(),
        View::Board if tools::tuning_tool(s) => draw_menu(),
        View::Footprint => footprint::menu(),
        _ => board_menu(),
    };
    crate::embed::with_comment(s, view_menus::with_pad_route(s, evaluate(s, &entries)))
}

pub const SELECTION_MENU: &str = "Selection";

fn split_before(mut entries: Vec<Entry>, name: &str) -> (Vec<Entry>, Vec<Entry>) {
    let at = entries.iter().position(|entry| matches!(entry.kind, Kind::Action(action) if action == name)).unwrap_or(entries.len());
    let tail = entries.split_off(at);
    (entries, tail)
}

fn board_groups() -> Vec<(&'static str, Vec<Entry>)> {
    let (moving, rest) = split_before(edit::tool_entries(), "pcbnew.InteractiveEdit.rotateCcw");
    let (editing, clipboard) = split_before(rest, "pcbnew.EditorControl.EditFpInFpEditor");
    [
        ("Items and Groups", board_tools::selection_tool_entries()),
        ("Move and Route", moving),
        ("Edit Items", editing),
        ("Footprints and Clipboard", clipboard),
        ("Pads", board_tools::pad_tool_entries()),
        ("Corners and Points", board_tools::point_editor_entries()),
        ("Board", board_tools::board_editor_control_entries()),
        ("Inspect", board_tools::inspection_entries()),
        ("Arrange Items", board_tools::align_entries()),
        ("Convert", board_tools::convert_entries()),
        ("Generators", board_tools::generator_entries()),
    ]
    .into_iter()
    .map(|(title, entries)| (title, ordered(entries)))
    .collect()
}

fn schematic_groups() -> Vec<(&'static str, Vec<Entry>)> {
    [
        ("Items and Groups", sch_tools::selection_tool_entries()),
        ("Bus Unfold", sch_tools::bus_unfold_entries()),
        ("Move", sch_tools::move_entries()),
        ("Arrange", sch_tools::align_entries()),
        ("Modify Items", sch_tools::edit_entries()),
        ("Tables", sch_tools::table_entries()),
        ("Inspect", sch_tools::inspection_entries()),
        ("Corners and Points", sch_tools::point_editor_entries()),
    ]
    .into_iter()
    .map(|(title, entries)| (title, ordered(entries)))
    .collect()
}

fn ordered(entries: Vec<Entry>) -> Vec<Entry> {
    let mut e = Vec::new();
    for entry in entries {
        add_entry(&mut e, entry);
    }
    e
}

fn without(rows: Vec<Row>, elsewhere: &[Pick]) -> Vec<Row> {
    let mut kept: Vec<Row> = Vec::new();
    for row in rows {
        match row {
            Row::Item { ref pick, .. } if elsewhere.contains(pick) => {}
            Row::Submenu { title, rows } => {
                let rows = without(rows, elsewhere);
                if !rows.is_empty() {
                    kept.push(Row::Submenu { title, rows });
                }
            }
            Row::Separator => {
                if !matches!(kept.last(), None | Some(Row::Separator)) {
                    kept.push(Row::Separator);
                }
            }
            item => kept.push(item),
        }
    }
    if kept.last() == Some(&Row::Separator) {
        kept.pop();
    }
    kept
}

pub fn selection_rows(s: &State, elsewhere: &[Pick]) -> Vec<Row> {
    let (groups, tools): (Vec<(&'static str, Vec<Entry>)>, Vec<(&'static str, Vec<Entry>)>) = match s.ui.view {
        View::Board => (board_groups(), vec![("While Routing", router_menu()), ("While Drawing", draw_menu())]),
        View::Schematic => (
            schematic_groups(),
            vec![("While Drawing Wires", wire_tool_menu()), ("While Drawing Shapes", drawing_tool_menu()), ("While Placing", other_tool_menu())],
        ),
        View::Symbol => (vec![("Symbol", symbol_menu())], vec![("While a Tool Runs", symbol_tool_menu())]),
        View::Footprint => {
            let (moving, rest) = split_before(footprint::menu(), "pcbnew.InteractiveEdit.rotateCcw");
            let (editing, clipboard) = split_before(rest, "common.Interactive.cut");
            (vec![("Move and Rotate", moving), ("Edit Items", editing), ("Clipboard and Pads", clipboard)], vec![("While a Tool Runs", draw_menu())])
        }
        _ => return Vec::new(),
    };
    let mut rows: Vec<Row> = Vec::new();
    let mut listed: Vec<&str> = Vec::new();
    for (title, entries) in &groups {
        listed.extend(all_names(entries));
        let own = without(evaluate_with(s, entries, true), elsewhere);
        if !own.is_empty() {
            rows.push(Row::Submenu { title: *title, rows: own });
        }
    }
    let running = tools::any_active(s);
    let mut while_running: Vec<Row> = Vec::new();
    for (title, entries) in &tools {
        let mut extra = Vec::new();
        for name in all_names(entries) {
            if listed.contains(&name) {
                continue;
            }
            listed.push(name);
            if let Some(mut item) = action_item(s, name, None).or_else(|| command_item(s, name, None)) {
                if let Row::Item { disabled, .. } = &mut item
                    && !running
                {
                    *disabled = Some(NOT_NOW);
                }
                extra.push(item);
            }
        }
        let extra = without(extra, elsewhere);
        if !extra.is_empty() {
            while_running.push(Row::Submenu { title: *title, rows: extra });
        }
    }
    if !while_running.is_empty() {
        rows.push(Row::Separator);
        rows.extend(while_running);
    }
    rows
}

fn all_names(entries: &[Entry]) -> Vec<&'static str> {
    entries
        .iter()
        .flat_map(|entry| match entry.kind {
            Kind::Action(name) => vec![name],
            Kind::Submenu(_, entries) => all_names(&entries()),
            _ => Vec::new(),
        })
        .collect()
}

pub fn open(s: &mut State, at: [f32; 2]) {
    let rows = rows(s);
    s.palette.menu = (!rows.is_empty()).then_some(Menu { at, rows, open: None, open_sub: None, clear: None, anchor: None });
}

pub(crate) fn flyout_rows(s: &State, groups: &[(&'static str, &[&'static str])]) -> Vec<Row> {
    let mut out: Vec<Row> = Vec::new();
    for (title, names) in groups {
        let rows: Vec<Row> = names.iter().filter(|name| **name != "common.Control.toggleBoundingBoxes" || s.ui.advanced.draw_bounding_boxes)
            .filter(|name| !super::menubar::EXTRA_ZONE_DISPLAY_MODES.contains(name) || s.ui.advanced.extra_zone_display_modes).filter_map(|name| action_item(s, name, match target_of(s, name) {
            Some(Target::Command(action)) => super::menubar::checked(s, action),
            _ => None,
        })).collect();
        if !rows.is_empty() {
            if !out.is_empty() {
                out.push(Row::Separator);
            }
            out.push(Row::Submenu { title, rows });
        }
    }
    out
}

pub fn toggle_flyout(s: &mut State, anchor: &'static str, groups: &[(&'static str, &[&'static str])]) {
    view_menus::open(s, anchor, flyout_rows(s, groups));
}

pub fn toggle_flyout_after(s: &mut State, anchor: &'static str, first: &[Action], groups: &[(&'static str, &[&'static str])]) {
    view_menus::toggle_more(s, anchor, first, None, groups, &[]);
}

pub(crate) fn pick(s: &mut State, choice: &Pick, tx: &mut rune::Tx) {
    s.palette.menu = None;
    if s.tour.is_some() && !super::super::tour::search::allows_pick(choice) && s.tour_closed() { return; }
    s.symbol_editor.actions_open = false;
    match choice {
        Pick::Run(Target::Command(a)) => super::super::dock::run_by_key(s, tx.by_keys(), *a),
        Pick::Run(Target::Engine("lib_item.duplicate")) => s.symbol_duplicate(),
        Pick::Run(Target::Engine("symbol.swap_unit_labels")) if s.ui.view == View::Schematic => {
            let ids: Vec<String> = sch_tools::same_symbol_multi_unit_selection(s).iter().map(ToString::to_string).collect();
            s.engine_call(kelvin_engine::core::Call { command: "symbol.swap_unit_labels".into(), args: serde_json::json!({ "ids": ids }) });
        }
        Pick::Run(Target::Engine("symbol_library.add")) => s.choose_library_file(false, tx),
        Pick::Run(Target::Engine("symbol_library.create")) => s.choose_library_file(true, tx),
        Pick::Run(Target::Engine("footprint_library.add")) => s.choose_footprint_library(false, tx),
        Pick::Run(Target::Engine("footprint_library.create")) => s.choose_footprint_library(true, tx),
        Pick::Run(Target::Engine("design_block.place_linked")) if s.ui.view == View::Schematic => super::super::design_blocks::place_linked(s),
        Pick::Run(Target::Engine(name)) => {
            s.ui.palette_open = true;
            open_form(s, name);
            if let Some(key) = s.palette.form.as_ref().and_then(super::form::Form::first_focus) {
                tx.focus_when_shown(key, false);
            }
        }
        Pick::Run(Target::Language(index)) => s.select_language(*index),
        Pick::Run(Target::Plugin(index)) => s.run_plugin(*index),
        Pick::Run(_) => {}
        Pick::Grid(i) => s.grid_preset(*i as i64),
        Pick::Tree(choice) => crate::project_manager::files::pick(s, choice),
        Pick::Simulator(choice) => s.simulator_pick(choice, tx),
        Pick::Check(choice) => crate::shell::checks::pick(s, choice, tx),
        Pick::CancelTool => tools::cancel(s),
        Pick::RoutePad(pad) => tools::route_from_pad(s, *pad),
        Pick::View(action) => view_menus::choose(s, tx, *action),
        Pick::Layer(choice) => crate::shell::layers_panel::layer_menu::pick(s, *choice),
        Pick::Net(choice) => crate::shell::layers_panel::nets::pick(s, *choice),
        Pick::ZoomPreset(index) => s.zoom_preset(*index),
        Pick::ZonePriority(direction) => {
            if let Some(zone) = tools::selected_zone(s) {
                s.engine_call(kelvin_engine::core::Call { command: "zone.move_priority".into(), args: serde_json::json!({ "zone": zone.to_string(), "direction": direction }) });
            }
        }
        Pick::SelectSheetOnBoard(path) => tools::select_sheet_on_board(s, path),
        Pick::LibraryFile(open, file) => crate::shell::library_open::run(s, *open, file),
        Pick::PinLibrary(kind, nickname, pinned) => s.set_library_pinned(*kind, nickname, *pinned),
        Pick::SymbolUnit(id, unit) => sch_tools::select_unit(s, *id, *unit),
        Pick::SymbolBodyStyle(id, body_style) => s.engine_call(kelvin_engine::core::Call { command: "symbol.set_body_style".into(), args: serde_json::json!({ "id": id.to_string(), "body_style": body_style }) }),
        Pick::PlaceUnit(id, unit) => tools::start_unit_of(s, *id, *unit),
        Pick::PinAlt(id, number, alt) => s.engine_call(kelvin_engine::core::Call { command: "symbol.pin_alt".into(), args: serde_json::json!({ "id": id.to_string(), "number": number, "alt": alt }) }),
        Pick::OpenRecent(file) => {
            s.manager.shown = false;
            crate::project_manager::open(s, file, false);
        }
        Pick::EditHistory => s.ui.feedback.history_open = true,
        Pick::Branch => {
            s.manager.shown = false;
            if !s.vcs.open {
                s.vcs_toggle(crate::vcs::Section::Changes);
            }
        }
        Pick::PinHelper(kind) => {
            let pins: Vec<String> = s.shown_selection().iter().map(ToString::to_string).collect();
            let grid = tools::grid::grid_size(s, kelvin_engine::action::grid_helper::GridHelperGrids::Wires);
            let call = kelvin_engine::core::Call { command: "pin.helper".into(), args: serde_json::json!({ "kind": kind, "pins": pins, "grid": grid }) };
            s.engine_call(call.clone());
            let made: Vec<kelvin_engine::kiid::Kiid> = s.last_output["added"].as_array().into_iter().flatten().filter_map(|id| kelvin_engine::kiid::Kiid::parse(id.as_str()?)).collect();
            let first_end = made.first().and_then(|id| tools::wire_end(s, *id));
            s.set_selection(if *kind == "no_connect" { std::collections::HashSet::new() } else { made.into_iter().collect() });
            if let (true, Some(end)) = (*kind == "wire", first_end) {
                tools::carry_pin_wires(s, call, end);
            }
        }
    }
}

const OPEN_DELAY: std::time::Duration = std::time::Duration::from_millis(120);
const CLOSE_DELAY: std::time::Duration = std::time::Duration::from_millis(300);

fn open_by_hover(s: &mut State, level: u8, i: usize) {
    let Some(menu) = s.palette.menu.as_mut() else { return };
    if level == 0 {
        if menu.open != Some(i) {
            menu.open = Some(i);
            menu.open_sub = None;
        }
    } else if menu.open_sub != Some(i) {
        menu.open_sub = Some(i);
    }
}

fn close_below(s: &mut State, level: u8) {
    let Some(menu) = s.palette.menu.as_mut() else { return };
    if level == 0 {
        menu.open = None;
        menu.open_sub = None;
    } else if level == 1 {
        menu.open_sub = None;
    }
}
const SHEETS: [&str; 3] = ["context-menu", "context-submenu", "context-subsubmenu"];

fn first_item(rows: &[Row]) -> usize {
    rows.iter().position(|row| matches!(row, Row::Submenu { .. } | Row::Project(_) | Row::Item { disabled: None, .. })).unwrap_or(0)
}

fn open_level(s: &mut State, level: u8, i: usize, tx: &mut rune::Tx) {
    let Some(menu) = s.palette.menu.as_mut() else { return };
    let rows = if level == 0 {
        menu.open = Some(i);
        menu.open_sub = None;
        &menu.rows
    } else {
        menu.open_sub = Some(i);
        match menu.open.and_then(|open| menu.rows.get(open)) {
            Some(Row::Submenu { rows, .. }) => rows,
            _ => return,
        }
    };
    if let Some(Row::Submenu { rows: inner, .. }) = rows.get(i) {
        tx.focus_when_shown(format!("{}-{}", SHEETS[level as usize + 1], first_item(inner)), true);
    }
}

fn close_level(s: &mut State, level: u8, tx: &mut rune::Tx) -> bool {
    let Some(menu) = s.palette.menu.as_mut() else { return false };
    let parent = if level == 1 { menu.open.take() } else { menu.open_sub.take() };
    if level == 1 {
        menu.open_sub = None;
    }
    if let Some(parent) = parent {
        tx.focus_when_shown(format!("{}-{parent}", SHEETS[level as usize - 1]), true);
    }
    parent.is_some()
}

fn width(rows: &[Row]) -> f32 {
    let wanted = rows.iter().map(|r| match r {
        Row::Item { label, keys, disabled, .. } => label.chars().count().max(disabled.map_or(0, |reason| reason.chars().count())) as f32 * CHAR_W + 52.0 + keys.iter().map(|k| k.chars().count() as f32 * CHAR_W + 14.0).sum::<f32>(),
        Row::Project(project) => (project.title.chars().count() + project.note.as_ref().map_or(0, |note| note.chars().count())) as f32 * CHAR_W + 96.0,
        _ => 0.0,
    });
    wanted.fold(WIDTH, f32::max).min(WIDEST)
}

fn item_h(row: &Row, row_h: f32) -> f32 {
    match row {
        Row::Separator => RULE_H,
        Row::Item { disabled: Some(_), .. } => row_h + REASON_H,
        _ => row_h,
    }
}

fn height(rows: &[Row], row_h: f32) -> f32 {
    rows.iter().map(|r| item_h(r, row_h)).sum::<f32>() + 2.0 * radius::SHEET_INSET
}

fn row_h(rows: &[Row], room: f32) -> f32 {
    if height(rows, ROW_H) > room { DENSE_ROW_H } else { ROW_H }
}

fn sheet(s: &State, key: String, rows: &[Row], path: Option<usize>, level: u8, room: Option<f32>) -> El {
    let c = &s.theme.c;
    let sheet_width = if s.tour_routes_from_pad(rows) { super::super::tour::MENU_WIDTH } else { width(rows) };
    let row_h = room.map_or(ROW_H, |room| row_h(rows, room));
    let items = rows.iter().enumerate().map(|(i, r)| match r {
        Row::Separator => el().h(RULE_H).py(4.0).px(crate::theme::step::S1H).child(el().h(0.5).w_full().fill(c.rule)),
        Row::Project(project) => super::super::project_menu::entry(s, project, format!("{key}-{i}"), row_h),
        Row::Item { label, keys, pick: choice, disabled, checked } => {
            let off = disabled.is_some();
            let choice = choice.clone();
            let mark = el().w(16.0).children(checked.filter(|on| *on).map(|_| icon(&rune_kit::glyphs::CHECK, 14.0).color(c.ink)));
            let caption = Cut::Tail.text(crate::shell::chrome::ellipsis(label)).font(ty::BODY).color(if off { c.disabled_ink } else { c.ink }).max_lines(1);
            let cell = match disabled {
                Some(reason) => col().grow(1.0).min_w(0.0).child(caption).child(Cut::Tail.text(*reason).font(ty::LABEL).color(c.ink_muted).max_lines(1)),
                None => caption.grow(1.0).min_w(0.0),
            };
            let mut item = row().key(format!("{key}-{i}"))
                .h(item_h(r, row_h))
                .px(8.0)
                .gap(8.0)
                .items_center()
                .radius(radius::ROW)
                .hover_delays(CLOSE_DELAY, std::time::Duration::ZERO)
                .on_hover_change(move |s: &mut State, inside, _tx: &mut rune::Tx| {
                    if inside {
                        close_below(s, level);
                    }
                })
                .role("menuitem")
                .label(crate::shell::chrome::ellipsis(label))
                .disabled(off)
                .focusable(!off)
                .focus_fill(c.hover)
                .no_focus_ring()
                .child(mark)
                .child(cell)
                .child(caps(c, keys));
            if let Some(reason) = disabled {
                item = item.help(*reason);
            } else {
                item = item.hover(c.hover).press(c.pressed).cursor(Cursor::Pointer).on_press_tx(move |s: &mut State, tx| pick(s, &choice, tx));
            }
            item
        }
        Row::Submenu { title, .. } => {
            let open = path == Some(i);
            row().key(format!("{key}-{i}"))
                .h(row_h)
                .px(8.0)
                .gap(8.0)
                .items_center()
                .radius(radius::ROW)
                .role("menuitem")
                .label(*title)
                .fill(if open { c.selected_wash } else { Color::TRANSPARENT })
                .hover(c.hover).press(c.pressed)
                .hover_delays(OPEN_DELAY, std::time::Duration::ZERO)
                .on_hover_change(move |s: &mut State, inside, _tx: &mut rune::Tx| {
                    if inside && level < 2 {
                        open_by_hover(s, level, i);
                    }
                })
                .focusable(true)
                .focus_fill(c.hover)
                .no_focus_ring()
                .on_key(move |s: &mut State, ev: &rune::KeyEvent, tx: &mut rune::Tx| {
                    let opens = matches!(&ev.key, rune::Key::Right | rune::Key::Enter) || ev.key == rune::Key::Text(" ".into());
                    if opens && level < 2 {
                        open_level(s, level, i, tx);
                    }
                    opens
                })
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut State| {
                    if let Some(menu) = s.palette.menu.as_mut() {
                        if level == 0 {
                            if menu.open != Some(i) {
                                menu.open = Some(i);
                                menu.open_sub = None;
                            }
                        } else {
                            menu.open_sub = Some(i);
                        }
                    }
                })
                .child(el().w(16.0))
                .child(text(*title).font(ty::BODY).color(c.ink))
                .child(spacer())
                .child(icon(&icons::FORWARD, 14.0).color(c.ink_muted))
        }
    }).collect::<Vec<_>>();
    let sheet = col().key(key)
        .w(sheet_width)
        .fill(c.raised)
        .radius(radius::SHEET)
        .border(0.5, c.edge)
        .shadow(12.0, 32.0, c.shadow)
        .role("menu")
        .focus_group()
        .on_key(move |s: &mut State, ev: &rune::KeyEvent, tx: &mut rune::Tx| level > 0 && matches!(ev.key, rune::Key::Left | rune::Key::Escape) && close_level(s, level, tx))
        .transition(motion::at_once());
    let items = col().padding(radius::SHEET_INSET).children(items);
    match room {
        Some(room) if height(rows, row_h) > room => sheet.max_h(half_row_cut(rows, room, row_h)).clip_rounded(radius::SHEET).scroll(ScrollSpec { stick_bottom: false }).scroll_edge_fade(row_h).child(items),
        _ => sheet.padding(radius::SHEET_INSET).child(items.padding(0.0)),
    }
}

fn half_row_cut(rows: &[Row], room: f32, row_h: f32) -> f32 {
    let mut shown = radius::SHEET_INSET;
    for row in rows {
        let h = item_h(row, row_h);
        if shown + h + row_h / 2.0 > room {
            break;
        }
        shown += h;
    }
    shown + row_h / 2.0
}

fn selection_rect(s: &State) -> Option<[f32; 4]> {
    let (lo, hi) = s.selection_bounds()?;
    let canvas = &s.canvases[s.ui.view.canvas()];
    let origin = super::super::frame::canvas_origin(s, s.ui.view.canvas());
    let viewport_w = canvas.viewport()[0] as f32;
    let mirrored = canvas.scene.mirror;
    let place = |p: [f32; 2]| [origin[0] + if mirrored { viewport_w - p[0] } else { p[0] }, origin[1] + p[1]];
    let a = place(tools::screen(s, lo));
    let b = place(tools::screen(s, hi));
    Some([a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]), a[1].max(b[1])])
}

pub fn view(s: &State, window: [f32; 2], anchor: Option<[f32; 4]>) -> Option<El> {
    let menu = s.palette.menu.as_ref()?;
    let room = window[1] - 2.0 * space::EDGE;
    let main_h = row_h(&menu.rows, room);
    let h = height(&menu.rows, main_h);
    let menu_width = if s.tour_routes_from_pad(&menu.rows) { super::super::tour::MENU_WIDTH } else { width(&menu.rows) };
    let at = match anchor.filter(|_| menu.anchor.is_some()) {
        _ if s.tour_routes_from_pad(&menu.rows) && let Some(at) = s.tour_menu_at([menu_width, h]) => at,
        Some([left, top, w, h_anchor]) => place_popup([left, top, left + w, top + h_anchor], [menu_width, h], None, window),
        None => {
            let rect = menu.clear.unwrap_or([menu.at[0], menu.at[1], menu.at[0], menu.at[1]]);
            let avoid = menu.clear.or_else(|| selection_rect(s));
            place_popup(rect, [menu_width, h], avoid, window)
        }
    };
    let [x, y] = at;
    let main = sheet(s, SHEETS[0].into(), &menu.rows, menu.open, 0, Some(room)).pin(Some(x), Some(y), None, None);
    let mut sub = Vec::new();
    if let Some((i, Row::Submenu { rows, .. })) = menu.open.map(|i| (i, &menu.rows[i])) {
        let top = y + radius::SHEET_INSET + height(&menu.rows[..i], main_h) - 2.0 * radius::SHEET_INSET;
        let sub_row_h = row_h(rows, room);
        let sub_h = height(rows, sub_row_h);
        let sub_width = width(rows);
        let right = x + menu_width - 4.0;
        let left = if right + sub_width > window[0] - space::EDGE { x - sub_width + 4.0 } else { right };
        let top = top.min(window[1] - sub_h - space::EDGE).max(space::EDGE);
        sub.push(sheet(s, SHEETS[1].into(), rows, menu.open_sub, 1, Some(room)).pin(Some(left), Some(top), None, None));
        if let Some((j, Row::Submenu { rows: nested, .. })) = menu.open_sub.and_then(|j| rows.get(j).map(|row| (j, row))) {
            let nested_top = top + radius::SHEET_INSET + height(&rows[..j], sub_row_h) - 2.0 * radius::SHEET_INSET;
            let nested_h = height(nested, row_h(nested, room));
            let nested_width = width(nested);
            let nested_right = left + sub_width - 4.0;
            let nested_left = if nested_right + nested_width > window[0] - space::EDGE { left - nested_width + 4.0 } else { nested_right };
            sub.push(sheet(s, SHEETS[2].into(), nested, None, 2, Some(room)).pin(Some(nested_left), Some(nested_top.min(window[1] - nested_h - space::EDGE).max(space::EDGE)), None, None));
        }
    }
    Some(
        el().key("context-scrim")
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .fill(Color::TRANSPARENT)
            .modal(true, |s: &mut State| s.palette.menu = None)
            .on_press(|s: &mut State| s.palette.menu = None)
            .on_secondary_press(|s: &mut State, _, _| s.palette.menu = None)
            .child(main)
            .children(sub),
    )
}

#[cfg(test)]
mod tests;
