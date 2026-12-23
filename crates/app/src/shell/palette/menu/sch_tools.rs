// Port of KiCad 10.0.8 eeschema/tools/sch_selection_tool.cpp (SCH_SELECTION_TOOL::Init), sch_move_tool.cpp, sch_align_tool.cpp, sch_edit_tool.cpp (SCH_EDIT_TOOL::Init), sch_line_wire_bus_tool.cpp, sch_inspection_tool.cpp, sch_point_editor.cpp and include/tool/edit_table_tool_base.h (EDIT_TABLE_TOOL_BASE::addMenus): the entries that each tool adds to the context menu of the selection tool of the schematic editor.

use std::collections::HashSet;

use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::sch::items::LineLayer;
use kelvin_engine::sch::label::LabelKind;
use kelvin_engine::sch::lib_symbol::PowerKind;
use kelvin_engine::sch::screen::SchItem;
use kelvin_engine::sch::shape::ShapeKind;
use kelvin_engine::sch::symbol_editor::pin_table::{get_body_style_description, get_unit_display_name};

use super::{Condition, Entry, Kind, Pick, Row, always, below_root_sheet, more_than_one, not_empty, tool_active};
use crate::shell::confirm;
use crate::shell::tools::{self, SheetDrawKind};
use crate::shell::{State, View};

#[derive(Clone, Copy, PartialEq, Eq)]
enum St {
    Symbol,
    SymbolPin,
    SheetPin,
    Wire,
    Bus,
    GraphicLine,
    Junction,
    BusEntry,
    Label,
    GlobalLabel,
    HierLabel,
    Directive,
    Text,
    TextBox,
    Table,
    TableCell,
    Sheet,
    Group,
    Shape,
    Bitmap,
    NoConnect,
    RuleArea,
}

#[derive(Clone, Copy)]
struct Part {
    ty: St,
    power: bool,
    multi_unit: bool,
    multi_body: bool,
}

#[derive(Clone, Copy)]
enum Pat {
    Ty(St),
    AnyLine,
    PowerSymbol,
    AnyLabel,
}

impl Pat {
    fn matches(self, part: &Part) -> bool {
        match self {
            Pat::Ty(ty) => part.ty == ty,
            Pat::AnyLine => matches!(part.ty, St::Wire | St::Bus | St::GraphicLine),
            Pat::PowerSymbol => part.ty == St::Symbol && part.power,
            Pat::AnyLabel => matches!(part.ty, St::Label | St::GlobalLabel | St::HierLabel | St::Directive),
        }
    }
}

use Pat::{AnyLabel, AnyLine, PowerSymbol, Ty};

const WIRE_OR_BUS: [Pat; 2] = [Ty(St::Wire), Ty(St::Bus)];
const CONNECTED: [Pat; 10] = [
    PowerSymbol,
    Ty(St::Wire),
    Ty(St::Bus),
    Ty(St::BusEntry),
    Ty(St::Label),
    Ty(St::HierLabel),
    Ty(St::GlobalLabel),
    Ty(St::SheetPin),
    Ty(St::Directive),
    Ty(St::Junction),
];
const EXPANDABLE: [Pat; 12] = [
    Ty(St::NoConnect),
    Ty(St::Symbol),
    Ty(St::Wire),
    Ty(St::Bus),
    Ty(St::BusEntry),
    Ty(St::Label),
    Ty(St::HierLabel),
    Ty(St::GlobalLabel),
    Ty(St::SheetPin),
    Ty(St::Directive),
    Ty(St::Junction),
    Ty(St::GraphicLine),
];
const ATTRIBUTE_TYPES: [Pat; 3] = [Ty(St::Symbol), Ty(St::Sheet), Ty(St::RuleArea)];
const SWAPPABLE: [Pat; 11] = [
    Ty(St::Shape),
    Ty(St::RuleArea),
    Ty(St::Text),
    Ty(St::TextBox),
    AnyLabel,
    Ty(St::SheetPin),
    Ty(St::Symbol),
    Ty(St::Sheet),
    Ty(St::Bitmap),
    Ty(St::Junction),
    Ty(St::NoConnect),
];
const ALL_TEXT: [Pat; 6] = [Ty(St::Label), Ty(St::Directive), Ty(St::GlobalLabel), Ty(St::HierLabel), Ty(St::Text), Ty(St::TextBox)];
const CAN_COPY_TEXT: [Pat; 6] = [Ty(St::Text), Ty(St::TextBox), AnyLabel, Ty(St::SheetPin), Ty(St::Table), Ty(St::TableCell)];

fn parts(s: &State) -> Vec<Part> {
    if s.ui.view != View::Schematic {
        return Vec::new();
    }
    let (Some(sheets), Some(schematic)) = (s.sheets.as_ref(), s.engine.as_ref().and_then(|engine| engine.design().schematic.as_ref())) else { return Vec::new() };
    let screen = sheets.screen(schematic);
    let wanted: HashSet<Kiid> = s.shown_selection().into_iter().collect();
    let mut found = Vec::new();
    let plain = |ty| Part { ty, power: false, multi_unit: false, multi_body: false };
    for item in &screen.items {
        if let SchItem::Symbol(symbol) = item {
            found.extend(symbol.pins.iter().filter(|pin| wanted.contains(&pin.uuid)).map(|_| plain(St::SymbolPin)));
        }
        match item {
            SchItem::Sheet(sheet) => {
                if wanted.contains(&sheet.uuid) {
                    found.push(plain(St::Sheet));
                }
                found.extend(sheet.pins.iter().filter(|pin| wanted.contains(&pin.uuid)).map(|_| plain(St::SheetPin)));
            }
            SchItem::Table(table) => {
                if wanted.contains(&item.uuid()) {
                    found.push(plain(St::Table));
                }
                found.extend(table.cells.iter().filter(|cell| wanted.contains(&cell.uuid)).map(|_| plain(St::TableCell)));
            }
            _ if !wanted.contains(&item.uuid()) => {}
            SchItem::Symbol(symbol) => {
                let lib = screen.lib_symbols.get(&symbol.sch_symbol_library_name());
                found.push(Part {
                    ty: St::Symbol,
                    power: lib.is_some_and(|lib| lib.power != PowerKind::Normal),
                    multi_unit: lib.is_some_and(|lib| lib.unit_count >= 2),
                    multi_body: lib.is_some_and(|lib| lib.is_multi_body_style()),
                });
            }
            SchItem::Line(line) => found.push(plain(match line.layer {
                LineLayer::Wire => St::Wire,
                LineLayer::Bus => St::Bus,
                LineLayer::Notes => St::GraphicLine,
            })),
            SchItem::Label(label) => found.push(plain(match label.kind {
                LabelKind::Local => St::Label,
                LabelKind::Global => St::GlobalLabel,
                LabelKind::Hierarchical => St::HierLabel,
                LabelKind::Directive => St::Directive,
            })),
            SchItem::Junction(_) => found.push(plain(St::Junction)),
            SchItem::BusEntry(_) => found.push(plain(St::BusEntry)),
            SchItem::Text(_) => found.push(plain(St::Text)),
            SchItem::TextBox(_) => found.push(plain(St::TextBox)),
            SchItem::Group(_) => found.push(plain(St::Group)),
            SchItem::Shape(_) => found.push(plain(St::Shape)),
            SchItem::Bitmap(_) => found.push(plain(St::Bitmap)),
            SchItem::NoConnect(_) => found.push(plain(St::NoConnect)),
            SchItem::RuleArea(_) => found.push(plain(St::RuleArea)),
        }
    }
    found
}

fn only(s: &State, types: &[Pat]) -> bool {
    let found = parts(s);
    !found.is_empty() && found.len() == s.shown_selection().len() && found.iter().all(|part| types.iter().any(|pat| pat.matches(part)))
}

fn has(s: &State, types: &[Pat]) -> bool {
    parts(s).iter().any(|part| types.iter().any(|pat| pat.matches(part)))
}

fn count(s: &State, n: usize) -> bool {
    s.shown_selection().len() == n
}

fn idle(s: &State) -> bool {
    !tool_active(s)
}

fn never(_: &State) -> bool {
    false
}

fn empty_selection(s: &State) -> bool {
    s.shown_selection().is_empty()
}

fn idle_selection(s: &State) -> bool {
    not_empty(s) && idle(s)
}

fn group_enter(s: &State) -> bool {
    s.selected_group().is_some()
}

fn in_group(s: &State) -> bool {
    s.entered_group().is_some()
}

fn have_highlight_idle(s: &State) -> bool {
    s.sheets.as_ref().is_some_and(|sheets| !sheets.highlighted.is_empty()) && idle(s)
}

fn expandable_idle(s: &State) -> bool {
    not_empty(s) && has(s, &EXPANDABLE) && idle(s)
}

fn table_cell_selection(s: &State) -> bool {
    only(s, &[Ty(St::TableCell)])
}

fn selected_table_cells(s: &State) -> Vec<(i32, i32, i32, i32)> {
    let selected = s.shown_selection();
    let (Some(sheets), Some(schematic)) = (s.sheets.as_ref(), s.engine.as_ref().and_then(|engine| engine.design().schematic.as_ref())) else { return Vec::new() };
    let mut cells = Vec::new();
    for item in &sheets.screen(schematic).items {
        let SchItem::Table(table) = item else { continue };
        for (index, cell) in table.cells.iter().enumerate().filter(|(_, cell)| selected.contains(&cell.uuid)) {
            let (column_span, row_span) = cell.span.unwrap_or((1, 1));
            cells.push((index as i32 % table.column_count.max(1), index as i32 / table.column_count.max(1), column_span, row_span));
        }
    }
    cells
}

fn cell_block_selection(s: &State) -> bool {
    let cells = selected_table_cells(s);
    if cells.len() < 2 {
        return false;
    }
    let column_min = cells.iter().map(|cell| cell.0).min().unwrap_or(0);
    let column_max = cells.iter().map(|cell| cell.0 + cell.2).max().unwrap_or(0);
    let row_min = cells.iter().map(|cell| cell.1).min().unwrap_or(0);
    let row_max = cells.iter().map(|cell| cell.1 + cell.3).max().unwrap_or(0);
    cells.iter().map(|cell| cell.2 * cell.3).sum::<i32>() == (column_max - column_min) * (row_max - row_min)
}

fn table_cell_block(s: &State) -> bool {
    table_cell_selection(s) && cell_block_selection(s)
}

fn table_cell_merged(s: &State) -> bool {
    table_cell_selection(s) && selected_table_cells(s).iter().any(|cell| cell.2 > 1 || cell.3 > 1)
}

fn table_cell_idle(s: &State) -> bool {
    table_cell_selection(s) && idle(s)
}

fn editing_schematic(s: &State) -> bool {
    s.ui.view == View::Schematic
}

fn draw_wire(s: &State) -> bool {
    editing_schematic(s) && empty_selection(s)
}

fn sheet_selection(s: &State) -> bool {
    count(s, 1) && only(s, &[Ty(St::Sheet)])
}

fn sheet_idle(s: &State) -> bool {
    sheet_selection(s) && idle(s)
}

fn sheet_has_undefined_pins(s: &State) -> bool {
    let (Some(design), Some(sheets)) = (s.engine.as_ref().map(|engine| engine.design()), s.sheets.as_ref()) else { return false };
    let selection = s.shown_selection();
    let (Some(schematic), [id]) = (design.schematic.as_ref(), selection.as_slice()) else { return false };
    crate::shell::sheets::sheet_has_undefined_pins(schematic, sheets, *id)
}

fn cross_probing_idle(s: &State) -> bool {
    not_empty(s) && has(s, &[Ty(St::Symbol), Ty(St::Sheet)]) && editing_schematic(s) && idle(s)
}

fn wire_or_bus_idle(s: &State) -> bool {
    count(s, 1) && only(s, &WIRE_OR_BUS) && idle(s)
}

fn lines_idle(s: &State) -> bool {
    not_empty(s) && only(s, &[AnyLine]) && idle(s)
}

fn connected_idle(s: &State) -> bool {
    not_empty(s) && only(s, &CONNECTED) && idle(s)
}

fn edit_page_number(s: &State) -> bool {
    editing_schematic(s) && count(s, 1) && only(s, &[Ty(St::Sheet)])
}

fn bus_selection_idle(s: &State) -> bool {
    not_empty(s) && only(s, &[Ty(St::Bus)]) && idle(s)
}

fn move_condition(s: &State) -> bool {
    not_empty(s)
}

fn can_align(s: &State) -> bool {
    more_than_one(s)
}

fn orient(s: &State) -> bool {
    not_empty(s)
}

fn attribute_types(s: &State) -> bool {
    has(s, &ATTRIBUTE_TYPES)
}

fn with_position_files(s: &State) -> bool {
    has(s, &[Ty(St::Symbol)])
}

fn swap_selection(s: &State) -> bool {
    only(s, &SWAPPABLE) && more_than_one(s)
}

fn properties(s: &State) -> bool {
    let found = parts(s);
    let Some(first) = found.first() else { return false };
    match first.ty {
        St::Symbol | St::Sheet | St::SheetPin | St::Text | St::TextBox | St::Table | St::TableCell | St::Label | St::GlobalLabel | St::HierLabel | St::Directive | St::RuleArea | St::Shape | St::Bitmap | St::Group => count(s, 1),
        St::Wire | St::Bus | St::GraphicLine | St::BusEntry | St::Junction => found.iter().all(|part| part.ty == St::GraphicLine) || found.iter().all(|part| part.ty == St::Junction) || found.iter().all(|part| matches!(part.ty, St::Wire | St::Bus | St::BusEntry | St::Junction)),
        St::NoConnect | St::SymbolPin => false,
    }
}

const PINS: [Pat; 1] = [Ty(St::SymbolPin)];
const PINS_OR_SHEET_PINS: [Pat; 2] = [Ty(St::SymbolPin), Ty(St::SheetPin)];

fn multiple_pins_idle(s: &State) -> bool {
    more_than_one(s) && only(s, &PINS) && editing_schematic(s) && idle(s)
}

fn swap_pins_allowed(s: &State) -> bool {
    multiple_pins_idle(s) && s.ui.eeschema.input_allow_unconstrained_pin_swaps
}

fn all_pins_or_sheet_pins(s: &State) -> bool {
    only(s, &PINS_OR_SHEET_PINS)
}

fn selected_symbol_pin(s: &State) -> Option<(&kelvin_engine::sch::symbol::Symbol, &kelvin_engine::sch::symbol::SymbolPin, &kelvin_engine::sch::lib_symbol::Pin)> {
    use kelvin_engine::sch::lib_symbol::LibItem;
    let [id] = s.shown_selection()[..] else { return None };
    let schematic = s.engine.as_ref()?.design().schematic.as_ref()?;
    let screen = s.sheets.as_ref()?.screen(schematic);
    screen.items.iter().find_map(|item| {
        let SchItem::Symbol(symbol) = item else { return None };
        let pin = symbol.pins.iter().find(|pin| pin.uuid == id)?;
        let lib = screen.lib_symbols.get(&symbol.sch_symbol_library_name())?;
        match lib.items.get(pin.lib_pin?)? {
            LibItem::Pin(lib_pin) => Some((symbol, pin, lib_pin)),
            _ => None,
        }
    })
}

fn single_multi_function_pin(s: &State) -> bool {
    selected_symbol_pin(s).is_some_and(|(_, _, lib_pin)| !lib_pin.alternates.is_empty())
}

fn pin_function_rows(s: &State) -> Vec<Row> {
    let Some((symbol, pin, lib_pin)) = selected_symbol_pin(s) else { return Vec::new() };
    let id = symbol.uuid;
    let on_default = pin.alt.is_empty() || pin.alt == lib_pin.name;
    let mut rows = vec![choice(lib_pin.name.clone(), Pick::PinAlt(id, pin.number.clone(), lib_pin.name.clone()), Some(on_default))];
    for name in lib_pin.alternates.keys().filter(|name| **name != lib_pin.name) {
        rows.push(choice(name.clone(), Pick::PinAlt(id, pin.number.clone(), name.clone()), Some(*name == pin.alt)));
    }
    rows
}

fn pin_helper_rows(_: &State) -> Vec<Row> {
    [("Wire", "wire"), ("No Connect", "no_connect"), ("Net Label", "label"), ("Hierarchical Label", "hierarchical_label"), ("Global Label", "global_label")]
        .into_iter()
        .map(|(label, kind)| choice(label.to_string(), Pick::PinHelper(kind), None))
        .collect()
}

fn single_symbol(s: &State) -> bool {
    count(s, 1) && parts(s).first().is_some_and(|part| part.ty == St::Symbol && !part.power)
}

fn single_symbol_or_power(s: &State) -> bool {
    count(s, 1) && has(s, &[Ty(St::Symbol)])
}

fn single_symbol_idle(s: &State) -> bool {
    single_symbol_or_power(s) && idle(s)
}

fn multiple_symbols(s: &State) -> bool {
    more_than_one(s) && only(s, &[Ty(St::Symbol)])
}

fn single_multi_unit(s: &State) -> bool {
    count(s, 1) && parts(s).first().is_some_and(|part| part.multi_unit)
}

fn single_multi_body(s: &State) -> bool {
    count(s, 1) && parts(s).first().is_some_and(|part| part.multi_body)
}

fn autoplace(s: &State) -> bool {
    has(s, &[Ty(St::Symbol), Ty(St::Sheet), AnyLabel])
}

fn text_change_one(types: &'static [Pat]) -> impl Fn(&State) -> bool {
    move |s| (count(s, 1) && only(s, types)) || (more_than_one(s) && only(s, &ALL_TEXT))
}

fn to_change(s: &State) -> bool {
    only(s, &ALL_TEXT)
}

fn to_label(s: &State) -> bool {
    text_change_one(&[Ty(St::Directive), Ty(St::GlobalLabel), Ty(St::HierLabel), Ty(St::Text), Ty(St::TextBox)])(s)
}

fn to_class_label(s: &State) -> bool {
    text_change_one(&[Ty(St::Label), Ty(St::HierLabel), Ty(St::GlobalLabel), Ty(St::Text), Ty(St::TextBox)])(s)
}

fn to_hier_label(s: &State) -> bool {
    text_change_one(&[Ty(St::Label), Ty(St::Directive), Ty(St::GlobalLabel), Ty(St::Text), Ty(St::TextBox)])(s)
}

fn to_global_label(s: &State) -> bool {
    text_change_one(&[Ty(St::Label), Ty(St::Directive), Ty(St::HierLabel), Ty(St::Text), Ty(St::TextBox)])(s)
}

fn to_text(s: &State) -> bool {
    text_change_one(&[Ty(St::Label), Ty(St::Directive), Ty(St::GlobalLabel), Ty(St::HierLabel), Ty(St::TextBox)])(s)
}

fn to_text_box(s: &State) -> bool {
    text_change_one(&[Ty(St::Label), Ty(St::Directive), Ty(St::GlobalLabel), Ty(St::HierLabel), Ty(St::Text)])(s)
}

fn can_copy_text(s: &State) -> bool {
    only(s, &CAN_COPY_TEXT) && idle(s) && not_empty(s)
}

fn paste_idle(s: &State) -> bool {
    idle(s)
}

fn push(entries: &mut Vec<Entry>, kind: Kind, condition: Condition, order: i32) {
    entries.push(Entry { kind, condition, order });
}

pub(super) fn selection_tool_entries() -> Vec<Entry> {
    use Kind::*;
    let mut e = Vec::new();
    push(&mut e, Action("common.Interactive.groupEnter"), group_enter, 1);
    push(&mut e, Action("common.Interactive.groupLeave"), in_group, 1);
    push(&mut e, Action("eeschema.InteractiveDrawing.placeLinkedDesignBlock"), group_enter, 1);
    push(&mut e, Action("eeschema.InteractiveDrawing.saveToLinkedDesignBlock"), group_enter, 1);
    push(&mut e, Action("eeschema.EditorControl.clearHighlight"), have_highlight_idle, 1);
    push(&mut e, Separator, have_highlight_idle, 1);
    push(&mut e, Action("eeschema.InteractiveSelection.SelectConnection"), expandable_idle, 2);
    push(&mut e, Action("common.InteractiveSelection.SelectColumns"), table_cell_idle, 2);
    push(&mut e, Action("common.InteractiveSelection.Rows"), table_cell_idle, 2);
    push(&mut e, Action("common.InteractiveSelection.SelectTable"), table_cell_idle, 2);
    push(&mut e, Separator, always, 100);
    push(&mut e, Action("eeschema.InteractiveDrawingLineWireBus.drawWires"), draw_wire, 100);
    push(&mut e, Action("eeschema.InteractiveDrawingLineWireBus.drawBuses"), draw_wire, 100);
    push(&mut e, Separator, always, 100);
    push(&mut e, Action("common.Interactive.finish"), never, 100);
    push(&mut e, Action("eeschema.NavigateTool.enterSheet"), sheet_idle, 150);
    push(&mut e, Action("eeschema.EditorControl.selectOnPCB"), cross_probing_idle, 150);
    push(&mut e, Action("eeschema.NavigateTool.leaveSheet"), below_root_sheet, 150);
    push(&mut e, Separator, always, 200);
    for (name, condition) in [
        ("eeschema.InteractiveDrawing.placeJunction", wire_or_bus_idle as Condition),
        ("eeschema.InteractiveDrawing.placeLabel", wire_or_bus_idle),
        ("eeschema.InteractiveDrawing.placeClassLabel", wire_or_bus_idle),
        ("eeschema.InteractiveDrawing.placeGlobalLabel", wire_or_bus_idle),
        ("eeschema.InteractiveDrawing.placeHierarchicalLabel", wire_or_bus_idle),
        ("eeschema.InteractiveEdit.breakWire", lines_idle),
        ("eeschema.InteractiveEdit.slice", lines_idle),
        ("eeschema.InteractiveDrawing.placeSheetPin", sheet_idle),
        ("eeschema.InteractiveDrawing.autoplaceAllSheetPins", sheet_idle),
        ("eeschema.InteractiveDrawing.syncSheetPins", sheet_idle),
        ("eeschema.InteractiveEdit.swapPinLabels", multiple_pins_idle),
        ("eeschema.InteractiveEdit.swapUnitLabels", multiple_units_idle),
        ("eeschema.InteractiveEdit.swapPins", swap_pins_allowed),
        ("eeschema.InteractiveEdit.assignNetclass", connected_idle),
        ("eeschema.InteractiveEdit.findNetInInspector", connected_idle),
        ("eeschema.EditorControl.editPageNumber", edit_page_number),
    ] {
        push(&mut e, Action(name), condition, 250);
    }
    push(&mut e, Separator, always, 400);
    push(&mut e, Action("eeschema.InteractiveEdit.symbolProperties"), never, 400);
    push(&mut e, Action("eeschema.InteractiveEdit.pinTable"), never, 400);
    push(&mut e, Separator, always, 1000);
    push(&mut e, Separator, always, 1000);
    push(&mut e, Zoom, always, 1000);
    push(&mut e, Grid, always, 1000);
    e
}

fn wire_tool_kind(s: &State) -> Option<SheetDrawKind> {
    tools::sheet_drawing_kind(s).filter(|kind| matches!(kind, SheetDrawKind::Wire | SheetDrawKind::Bus | SheetDrawKind::Line))
}

fn wire_tool_idle(s: &State) -> bool {
    !tools::sheet_drawing(s)
}

fn wire_or_bus_tool_idle(s: &State) -> bool {
    matches!(wire_tool_kind(s), Some(SheetDrawKind::Wire | SheetDrawKind::Bus)) && wire_tool_idle(s)
}

fn line_tool_idle(s: &State) -> bool {
    wire_tool_kind(s) == Some(SheetDrawKind::Line) && wire_tool_idle(s)
}

fn wire_or_line_tool_idle(s: &State) -> bool {
    wire_tool_kind(s).is_some() && wire_tool_idle(s)
}

fn drawing_line_wire_or_bus(s: &State) -> bool {
    wire_tool_kind(s).is_some() && tools::sheet_drawing(s)
}

fn wire_tool_highlight(s: &State) -> bool {
    s.sheets.as_ref().is_some_and(|sheets| !sheets.highlighted.is_empty()) && wire_tool_idle(s)
}

pub(in crate::shell) fn is_wire_tool(s: &State) -> bool {
    wire_tool_kind(s).is_some()
}

pub(in crate::shell) fn is_sheet_tool(s: &State) -> bool {
    tools::sheet_drawing_kind(s).is_some()
}

pub(in crate::shell) fn is_other_tool(s: &State) -> bool {
    matches!(s.tools.active, Some(tools::Active::Move(_) | tools::Active::Delete | tools::Active::Probe | tools::Active::HighlightNets | tools::Active::InspectPick(_)))
}

fn finishing(s: &State) -> bool {
    tools::finishing_tool(s)
}

pub(super) fn tool_base_entries() -> Vec<Entry> {
    use Kind::*;
    let mut e = Vec::new();
    push(&mut e, CancelTool, always, 1);
    push(&mut e, Separator, always, 1);
    push(&mut e, Separator, always, 1000);
    push(&mut e, Zoom, always, 1000);
    push(&mut e, Grid, always, 1000);
    e
}

pub(super) fn symbol_tool_entries() -> Vec<Entry> {
    let mut e = Vec::new();
    push(&mut e, Kind::Action("common.Interactive.finish"), finishing, 2);
    e
}

fn rule_area_tool(s: &State) -> bool {
    tools::sheet_drawing_kind(s) == Some(SheetDrawKind::RuleArea)
}

pub(super) fn drawing_tool_entries() -> Vec<Entry> {
    use Kind::*;
    let mut e = Vec::new();
    push(&mut e, Action("eeschema.NavigateTool.leaveSheet"), below_root_sheet, 150);
    push(&mut e, Action("eeschema.InteractiveDrawing.closeOutline"), rule_area_tool, 200);
    push(&mut e, Action("eeschema.InteractiveDrawing.deleteLastPoint"), rule_area_tool, 200);
    e
}

pub(super) fn wire_tool_entries() -> Vec<Entry> {
    use Kind::*;
    let mut e = Vec::new();
    push(&mut e, Action("eeschema.EditorControl.clearHighlight"), wire_tool_highlight, 1);
    push(&mut e, Separator, wire_tool_highlight, 1);
    push(&mut e, Separator, always, 10);
    push(&mut e, Action("eeschema.InteractiveDrawingLineWireBus.drawWires"), wire_or_bus_tool_idle, 10);
    push(&mut e, Action("eeschema.InteractiveDrawingLineWireBus.drawBuses"), wire_or_bus_tool_idle, 10);
    push(&mut e, Action("eeschema.InteractiveDrawingLineWireBus.drawLines"), line_tool_idle, 10);
    push(&mut e, Action("eeschema.InteractiveDrawingLineWireBus.undoLastSegment"), always, 10);
    push(&mut e, Action("eeschema.InteractiveDrawingLineWireBus.switchPosture"), always, 10);
    push(&mut e, Action("common.Interactive.finish"), drawing_line_wire_or_bus, 10);
    push(&mut e, Listed("Unfold from Bus", |_| Vec::new()), wire_tool_idle, 10);
    push(&mut e, Separator, always, 100);
    for name in [
        "eeschema.InteractiveDrawing.placeJunction",
        "eeschema.InteractiveDrawing.placeLabel",
        "eeschema.InteractiveDrawing.placeClassLabel",
        "eeschema.InteractiveDrawing.placeGlobalLabel",
        "eeschema.InteractiveDrawing.placeHierarchicalLabel",
        "eeschema.InteractiveEdit.breakWire",
    ] {
        push(&mut e, Action(name), wire_or_bus_tool_idle, 100);
    }
    push(&mut e, Action("eeschema.InteractiveEdit.slice"), wire_or_line_tool_idle, 100);
    push(&mut e, Action("eeschema.NavigateTool.leaveSheet"), below_root_sheet, 150);
    push(&mut e, Separator, always, 200);
    push(&mut e, Action("eeschema.InteractiveSelection.SelectNode"), wire_or_bus_tool_idle, 200);
    push(&mut e, Action("eeschema.InteractiveSelection.SelectConnection"), wire_or_bus_tool_idle, 200);
    e
}

pub(super) fn bus_unfold_entries() -> Vec<Entry> {
    vec![Entry { kind: Kind::Submenu("Unfold from Bus", Vec::new), condition: bus_selection_idle, order: 100 }]
}

pub(super) fn move_entries() -> Vec<Entry> {
    use Kind::*;
    let mut e = Vec::new();
    for name in ["eeschema.InteractiveMove.move", "eeschema.InteractiveMove.drag", "eeschema.AlignToGrid"] {
        push(&mut e, Action(name), move_condition, 150);
    }
    e
}

fn align_menu_entries() -> Vec<Entry> {
    use Kind::*;
    let mut e = Vec::new();
    for name in ["eeschema.Align.alignLeft", "eeschema.Align.alignCenterX", "eeschema.Align.alignRight"] {
        push(&mut e, Action(name), can_align, -1);
    }
    push(&mut e, Separator, can_align, -1);
    for name in ["eeschema.Align.alignTop", "eeschema.Align.alignCenterY", "eeschema.Align.alignBottom"] {
        push(&mut e, Action(name), can_align, -1);
    }
    e
}

pub(super) fn align_entries() -> Vec<Entry> {
    vec![Entry { kind: Kind::Submenu("Align", align_menu_entries), condition: more_than_one, order: 100 }]
}

fn transform_entries() -> Vec<Entry> {
    let mut e = Vec::new();
    for name in ["eeschema.InteractiveEdit.rotateCCW", "eeschema.InteractiveEdit.rotateCW", "eeschema.InteractiveEdit.mirrorV", "eeschema.InteractiveEdit.mirrorH"] {
        push(&mut e, Kind::Action(name), orient, -1);
    }
    e
}

fn attribute_entries() -> Vec<Entry> {
    use Kind::*;
    let mut e = Vec::new();
    push(&mut e, Action("eeschema.EditorControl.setExcludeFromSimulation"), always, -1);
    push(&mut e, Action("eeschema.EditorControl.setExcludeFromBOM"), always, -1);
    push(&mut e, Action("eeschema.EditorControl.setExcludeFromBoard"), always, -1);
    push(&mut e, Action("eeschema.EditorControl.setExcludeFromPosFiles"), with_position_files, -1);
    push(&mut e, Action("eeschema.EditorControl.setDNP"), always, -1);
    e
}

fn main_field_entries() -> Vec<Entry> {
    let mut e = Vec::new();
    for name in ["eeschema.InteractiveEdit.editReference", "eeschema.InteractiveEdit.editValue", "eeschema.InteractiveEdit.editFootprint"] {
        push(&mut e, Kind::Action(name), single_symbol, 200);
    }
    e
}

fn change_to_entries() -> Vec<Entry> {
    let mut e = Vec::new();
    for (name, condition) in [
        ("eeschema.InteractiveEdit.toLabel", to_label as Condition),
        ("eeschema.InteractiveEdit.toCLabel", to_class_label),
        ("eeschema.InteractiveEdit.toHLabel", to_hier_label),
        ("eeschema.InteractiveEdit.toGLabel", to_global_label),
        ("eeschema.InteractiveEdit.toText", to_text),
        ("eeschema.InteractiveEdit.toTextBox", to_text_box),
    ] {
        push(&mut e, Kind::Action(name), condition, -1);
    }
    e
}

pub(in crate::shell) fn same_symbol_multi_unit_selection(s: &State) -> Vec<Kiid> {
    let selected = s.shown_selection();
    let (Some(sheets), Some(schematic)) = (s.sheets.as_ref(), s.engine.as_ref().and_then(|engine| engine.design().schematic.as_ref())) else { return Vec::new() };
    if s.ui.view != View::Schematic || selected.len() < 2 {
        return Vec::new();
    }
    let screen = sheets.screen(schematic);
    let path = &schematic.hierarchy[sheets.current].path;
    let mut units: Vec<(i32, Kiid)> = Vec::new();
    let mut first: Option<(String, &kelvin_engine::sch::common::LibId, usize)> = None;
    for id in &selected {
        let Some(SchItem::Symbol(symbol)) = screen.items.iter().find(|item| item.uuid() == *id) else { return Vec::new() };
        if screen.lib_symbols.get(&symbol.sch_symbol_library_name()).is_none_or(|lib| lib.unit_count < 2) {
            return Vec::new();
        }
        let identity = (kelvin_engine::sch::annotate::symbol_ref(symbol, path), &symbol.lib_id, symbol.pins.len());
        if first.as_ref().is_some_and(|first| *first != identity) {
            return Vec::new();
        }
        first = Some(identity);
        units.push((symbol.unit, *id));
    }
    units.sort();
    units.into_iter().map(|(_, id)| id).collect()
}

fn multiple_units_idle(s: &State) -> bool {
    !same_symbol_multi_unit_selection(s).is_empty() && editing_schematic(s) && idle(s)
}

fn selected_placed_symbol(s: &State) -> Option<(Kiid, &kelvin_engine::sch::symbol::Symbol, &kelvin_engine::sch::lib_symbol::LibSymbol)> {
    let (id, _) = crate::shell::tools::selected_symbol(s)?;
    let design = s.engine.as_ref()?.design();
    let schematic = design.schematic.as_ref()?;
    let screen = s.sheets.as_ref()?.screen(schematic);
    screen.items.iter().find_map(|item| match item {
        SchItem::Symbol(symbol) if symbol.uuid == id => Some((id, symbol, screen.lib_symbols.get(&symbol.sch_symbol_library_name())?)),
        _ => None,
    })
}

fn choice(label: String, pick: Pick, checked: Option<bool>) -> Row {
    Row::Item { label, keys: Vec::new(), pick, disabled: None, checked }
}

fn unit_name(lib: &kelvin_engine::sch::LibSymbol, unit: i32) -> String {
    let name = get_unit_display_name(lib, unit, false);
    if name.starts_with("Unit ") {
        format!("{name} ({unit})")
    } else {
        format!("Unit {name} ({unit})")
    }
}

fn unit_rows(s: &State) -> Vec<Row> {
    let Some((id, symbol, lib)) = selected_placed_symbol(s) else { return Vec::new() };
    let missing = s.engine.as_ref().and_then(|engine| kelvin_engine::core::sch_symbol::unplaced_units_of_symbol(engine.design(), id)).unwrap_or_default();
    let mut rows: Vec<Row> = (1..=lib.unit_count)
        .map(|unit| {
            let mut label = unit_name(lib, unit);
            if !missing.contains(&unit) {
                label.push_str(" (placed)");
            }
            choice(label, Pick::SymbolUnit(id, unit), Some(symbol.unit == unit))
        })
        .collect();
    if !missing.is_empty() {
        rows.push(Row::Separator);
        rows.extend(missing.iter().map(|&unit| choice(format!("Place {}", unit_name(lib, unit)), Pick::PlaceUnit(id, unit), None)));
    }
    rows
}

pub(super) fn select_unit(s: &mut State, id: Kiid, unit: i32) {
    let set_unit = move |s: &mut State, swap: bool| {
        s.engine_call(kelvin_engine::core::Call { command: "symbol.set_unit".into(), args: serde_json::json!({ "id": id.to_string(), "unit": unit, "swap": swap }) })
    };
    let other_sheet = s.engine.as_ref().and_then(|engine| kelvin_engine::core::sch_symbol::sheet_of_other_unit(engine.design(), id, unit));
    let (Some(other_sheet), Some((_, symbol, lib))) = (other_sheet, selected_placed_symbol(s)) else { return set_unit(s, false) };
    let target = get_unit_display_name(lib, unit, false);
    let current = get_unit_display_name(lib, symbol.unit, false);
    let message = format!("Symbol unit '{target}' is already placed (on sheet '{other_sheet}')");
    let dialog = confirm::Dialog::of_kind(confirm::Icon::Warning, &message, "Unit Already Placed", move |s, answer| match answer.reply {
        confirm::Reply::Yes => set_unit(s, true),
        confirm::Reply::No => set_unit(s, false),
        _ => {}
    })
    .buttons(&[(confirm::Reply::Yes, &format!("Swap '{target}' and '{current}'")), (confirm::Reply::No, &format!("Duplicate '{target}'")), (confirm::Reply::Cancel, "Cancel")], None);
    confirm::show(s, dialog);
}

fn body_style_rows(s: &State) -> Vec<Row> {
    let Some((id, symbol, lib)) = selected_placed_symbol(s) else { return Vec::new() };
    let styles: Vec<(i32, bool)> = if lib.demorgan {
        vec![(1, symbol.body_style == 1), (2, symbol.body_style != 1)]
    } else if lib.is_multi_body_style() {
        (1..=lib.body_style_count()).map(|style| (style, symbol.body_style == style)).collect()
    } else {
        Vec::new()
    };
    styles.into_iter().map(|(style, on)| choice(get_body_style_description(lib, style), Pick::SymbolBodyStyle(id, style), Some(on))).collect()
}

pub(super) fn edit_entries() -> Vec<Entry> {
    use Kind::*;
    let mut e = Vec::new();
    push(&mut e, Listed("Symbol Unit", unit_rows), single_multi_unit, 1);
    push(&mut e, Listed("Body Style", body_style_rows), single_multi_body, 1);
    push(&mut e, Listed("Pin Function", pin_function_rows), single_multi_function_pin, 1);
    push(&mut e, Listed("Pin Helpers", pin_helper_rows), all_pins_or_sheet_pins, 1);
    push(&mut e, Submenu("Transform Selection", transform_entries), orient, 200);
    push(&mut e, Submenu("Attributes", attribute_entries), attribute_types, 200);
    push(&mut e, Action("eeschema.InteractiveEdit.swap"), swap_selection, 200);
    push(&mut e, Action("eeschema.InteractiveEdit.properties"), properties, 200);
    push(&mut e, Submenu("Edit Main Fields", main_field_entries), single_symbol, 200);
    push(&mut e, Action("eeschema.InteractiveEdit.autoplaceFields"), autoplace, 200);
    push(&mut e, Action("eeschema.EditorControl.editWithSymbolEditor"), single_symbol_idle, 200);
    push(&mut e, Action("eeschema.InteractiveEdit.changeSymbol"), single_symbol_or_power, 200);
    push(&mut e, Action("eeschema.InteractiveEdit.updateSymbol"), single_symbol_or_power, 200);
    push(&mut e, Action("eeschema.InteractiveEdit.changeSymbols"), multiple_symbols, 200);
    push(&mut e, Action("eeschema.InteractiveEdit.updateSymbols"), multiple_symbols, 200);
    push(&mut e, Submenu("Change To", change_to_entries), to_change, 200);
    push(&mut e, Action("eeschema.InteractiveEdit.cleanupSheetPins"), sheet_has_undefined_pins, 250);
    push(&mut e, Separator, always, 300);
    push(&mut e, Action("common.Interactive.cut"), idle_selection, 300);
    push(&mut e, Action("common.Interactive.copy"), idle_selection, 300);
    push(&mut e, Action("common.Interactive.copyAsText"), can_copy_text, 300);
    push(&mut e, Action("common.Interactive.paste"), paste_idle, 300);
    push(&mut e, Action("common.Interactive.pasteSpecial"), paste_idle, 300);
    push(&mut e, Action("common.Interactive.delete"), not_empty, 300);
    push(&mut e, Action("common.Interactive.duplicate"), always, 300);
    push(&mut e, Separator, always, 400);
    push(&mut e, Action("common.Interactive.selectAll"), always, 400);
    push(&mut e, Action("common.Interactive.unselectAll"), always, 400);
    e
}

pub(super) fn inspection_entries() -> Vec<Entry> {
    vec![
        Entry { kind: Kind::Action("common.Checker.excludeMarker"), condition: never, order: 100 },
        Entry { kind: Kind::Action("common.Control.showDatasheet"), condition: single_symbol_idle_not_power, order: 220 },
    ]
}

fn single_symbol_idle_not_power(s: &State) -> bool {
    single_symbol(s) && idle(s)
}

pub(super) fn point_editor_entries() -> Vec<Entry> {
    vec![
        Entry { kind: Kind::Action("eeschema.PointEditor.addCorner"), condition: add_corner, order: -1 },
        Entry { kind: Kind::Action("eeschema.PointEditor.removeCorner"), condition: remove_corner, order: -1 },
        Entry { kind: Kind::Action("common.Interactive.cycleArcEditMode"), condition: arc_is_edited, order: -1 },
    ]
}

fn add_corner(s: &State) -> bool {
    count(s, 1) && s.shown_selection().first().is_some_and(|id| shape_of(s, *id).is_some_and(|kind| matches!(kind, ShapeKind::Poly)))
}

fn remove_corner(s: &State) -> bool {
    count(s, 1) && s.shown_selection().first().is_some_and(|id| polyline_corners(s, *id).is_some_and(|corners| corners > 2)) && tools::corner_under_pointer(s).is_some()
}

fn polyline_corners(s: &State, id: Kiid) -> Option<usize> {
    let schematic = s.engine.as_ref()?.design().schematic.as_ref()?;
    s.sheets.as_ref()?.screen(schematic).items.iter().find_map(|item| match item {
        SchItem::Shape(shape) if shape.uuid == id && shape.kind == ShapeKind::Poly => Some(shape.points.len()),
        _ => None,
    })
}

fn arc_is_edited(s: &State) -> bool {
    count(s, 1) && s.shown_selection().first().is_some_and(|id| shape_of(s, *id).is_some_and(|kind| matches!(kind, ShapeKind::Arc)))
}

fn shape_of(s: &State, id: Kiid) -> Option<ShapeKind> {
    let schematic = s.engine.as_ref()?.design().schematic.as_ref()?;
    let screen = s.sheets.as_ref()?.screen(schematic);
    screen.items.iter().find_map(|item| match item {
        SchItem::Shape(shape) if shape.uuid == id => Some(shape.kind),
        _ => None,
    })
}

pub(super) fn table_entries() -> Vec<Entry> {
    use Kind::*;
    let mut e = Vec::new();
    push(&mut e, Separator, always, 100);
    for name in ["common.TableEditor.addRowAbove", "common.TableEditor.addRowBelow", "common.TableEditor.addColBefore", "common.TableEditor.addColAfter"] {
        push(&mut e, Action(name), table_cell_idle, 100);
    }
    push(&mut e, Separator, always, 100);
    for name in ["common.TableEditor.deleteRows", "common.TableEditor.deleteColumns"] {
        push(&mut e, Action(name), table_cell_idle, 100);
    }
    push(&mut e, Separator, always, 100);
    push(&mut e, Action("common.TableEditor.mergeCells"), table_cell_block, 100);
    push(&mut e, Action("common.TableEditor.unmergeCell"), table_cell_merged, 100);
    push(&mut e, Separator, always, 100);
    push(&mut e, Action("pcbnew.TableEditor.editTable"), table_cell_idle, 100);
    push(&mut e, Separator, always, 100);
    push(&mut e, Action("common.TableEditor.exportTableCSV"), table_cell_idle, 100);
    push(&mut e, Separator, always, 100);
    e
}

