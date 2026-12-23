// Port of KiCad 10.0.8 eeschema/tools/sch_selection_tool.cpp (SCH_SELECTION_TOOL::autostartEvent) with IsPointClickableAnchor of eeschema/sch_line.h, sch_label.h, sch_sheet_pin.h, sch_pin.h and sch_symbol.cpp: a click on a dangling end starts the wire, bus or line tool.

use kelvin_engine::geom::trigo::is_point_on_segment;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::sch::connectivity::connection::is_bus_label;
use kelvin_engine::sch::items::LineLayer;
use kelvin_engine::sch::label::LabelKind;
use kelvin_engine::sch::screen::SchItem;
use kelvin_render::sch::{symbol_pins, transform_coordinate};
use rune::{Cursor, CursorImage, Mods};

use super::sheet_draw::{self, Kind};
use super::super::{State, View};

pub fn kind_at(s: &State, point: [f32; 2], id: Kiid) -> Option<(Kind, kelvin_engine::geom::V2)> {
    if s.ui.view != View::Schematic || !s.ui.eeschema.drawing_auto_start_wires {
        return None;
    }
    let engine = s.engine.as_ref()?;
    let schematic = engine.design().schematic.as_ref()?;
    let sheets = s.sheets.as_ref()?;
    let (pos, _) = sheet_draw::snap(s, Kind::Wire, point, Mods::default());
    let dangling = sheets.dangling_at(engine.revision(), schematic);
    let screen = sheets.screen(schematic);
    let labelled = |text: &str| if is_bus_label(text) { Kind::Bus } else { Kind::Wire };
    let kind = screen.items.iter().find_map(|item| match item {
        SchItem::Line(line) if line.uuid == id => {
            let (start, end) = dangling.line_ends(id);
            ((line.start == pos && start) || (line.end == pos && end)).then_some(match line.layer {
                LineLayer::Bus => Kind::Bus,
                LineLayer::Wire => Kind::Wire,
                LineLayer::Notes => Kind::Line,
            })
        }
        SchItem::BusEntry(entry) if entry.uuid == id => {
            let ends = [entry.position, entry.position + entry.size];
            let lines = screen.items.iter().filter_map(|other| if let SchItem::Line(line) = other { Some(line) } else { None });
            let wire = ends.map(|end| lines.clone().any(|line| line.layer == LineLayer::Wire && (line.start == end || line.end == end)));
            let bus = ends.map(|end| lines.clone().any(|line| line.layer == LineLayer::Bus && is_point_on_segment(line.start, line.end, end)));
            let dangling = if (wire[0] && bus[1]) || (wire[1] && bus[0]) {
                [false, false]
            } else if wire[0] || bus[0] {
                [false, true]
            } else if wire[1] || bus[1] {
                [true, false]
            } else {
                [true, true]
            };
            let clickable = (ends[0] == pos && dangling[0]) || (ends[1] == pos && dangling[1]);
            clickable.then_some(if bus[0] || bus[1] { Kind::Wire } else { Kind::Bus })
        }
        SchItem::Label(label) if label.uuid == id && matches!(label.kind, LabelKind::Local | LabelKind::Global | LabelKind::Hierarchical) => {
            (dangling.is_label_dangling(id) && label.text.pos == pos).then(|| labelled(&label.text.text))
        }
        SchItem::Sheet(sheet) => sheet.pins.iter().find(|pin| pin.uuid == id).and_then(|pin| (dangling.is_label_dangling(id) && pin.text.pos == pos).then(|| labelled(&pin.text.text))),
        SchItem::Symbol(symbol) if symbol.uuid == id => {
            let lib = screen.lib_symbols.get(&symbol.sch_symbol_library_name())?;
            symbol_pins(symbol, lib)
                .find(|(index, pin)| {
                    let at = transform_coordinate(&symbol.transform, pin.position) + symbol.position;
                    at == pos && dangling.is_pin_dangling(id, *index) && (pin.visible || s.ui.eeschema.appearance_show_hidden_pins)
                })
                .map(|_| Kind::Wire)
        }
        _ => None,
    })?;
    Some((kind, pos))
}

pub fn hover(s: &State, point: [f32; 2]) -> Option<Kind> {
    if s.ui.view != View::Schematic || !s.ui.eeschema.drawing_auto_start_wires || s.tools.select.lasso.is_some() {
        return None;
    }
    let at = super::world(s, point);
    let picked = super::editor(s).point(s, at, super::select::ACCURACY_PIXELS * super::per_point(s), super::select::Modifiers::default());
    match picked.kept.as_slice() {
        [only] => kind_at(s, point, only.id).map(|(kind, _)| kind),
        _ => None,
    }
}

const WIRE_CURSOR: CursorImage = CursorImage::png(include_bytes!("../../../assets/cursors/wire.png"), [16.0, 16.0]);
const BUS_CURSOR: CursorImage = CursorImage::png(include_bytes!("../../../assets/cursors/bus.png"), [16.0, 16.0]);
const LINE_CURSOR: CursorImage = CursorImage::png(include_bytes!("../../../assets/cursors/line.png"), [16.0, 16.0]);

pub fn cursor(s: &State) -> Cursor {
    if super::edit::warns(s) {
        return Cursor::NotAllowed;
    }
    if s.tools.select.busy(s.ui.now) {
        return Cursor::Progress;
    }
    match s.tools.select.autostart {
        Some(Kind::Wire) => Cursor::Image(WIRE_CURSOR),
        Some(Kind::Bus) => Cursor::Image(BUS_CURSOR),
        Some(Kind::Line) => Cursor::Image(LINE_CURSOR),
        _ => Cursor::Default,
    }
}

pub fn start(s: &mut State, point: [f32; 2], id: Kiid) -> bool {
    let Some((kind, at)) = kind_at(s, point, id) else { return false };
    let on_line = s.sheets.as_ref().zip(s.engine.as_ref().and_then(|engine| engine.design().schematic.as_ref())).is_some_and(|(sheets, schematic)| sheets.screen(schematic).items.iter().any(|item| matches!(item, SchItem::Line(line) if line.uuid == id)));
    if on_line {
        sheet_draw::start_at_line(s, kind, at, id);
    } else {
        sheet_draw::start_at(s, kind, at, true);
    }
    true
}
