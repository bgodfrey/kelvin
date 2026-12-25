// Port of KiCad 10.0.8 eeschema/sch_screen.cpp SCH_SCREEN::IsTerminalPoint: the point where the wire, bus and line
// tools end a segment chain when the user clicks it.

use crate::core::ReadScope;
use serde_json::{Value, json};

use crate::sch::bounding_box::junction_radius;
use crate::sch::items::LineLayer;
use crate::sch::screen::SchItem;
use crate::sch::wires::{self, bus_entry_end, line_hit_test};
use crate::geom::trigo::test_segment_hit;

use super::args::{ArgDef, ArgKind, Args, schematic_document_arg};
use super::queries::QueryDef;
use super::sch_create::point_iu;
use super::{CommandError, Engine};

pub(super) const TERMINAL_POINT: QueryDef = QueryDef {
    name: "terminal.point",
    effects: &[],
    scope: ReadScope::Schematic,
    title: "Test a terminal point",
    description: "Whether a point of a schematic document ends a wire, bus or graphic line that the tool draws to it: \
                  a wire ends at a bus entry, junction, pin, wire, label or sheet pin, a bus at a bus, sheet pin or \
                  label, a graphic line at a graphic line (`SCH_SCREEN::IsTerminalPoint`).",
    args: &[
        ArgDef::new("document", ArgKind::Text, "The schematic document, as summary names it; leave it out when the design has one."),
        ArgDef::new("at", ArgKind::Point, "The point in nanometres, a multiple of 100.").required(),
        ArgDef::new("layer", ArgKind::Text, "The layer of the line that is drawn.").values(&["wire", "bus", "notes"]).required(),
    ],
    run: terminal_point,
};

fn terminal_point(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let design = engine.design();
    let (doc, inferred) = schematic_document_arg(design, args)?;
    let at = point_iu("at", args.point("at"))?;
    let screen = design.screen(doc);
    let layer = match args.text("layer") {
        "bus" => LineLayer::Bus,
        "notes" => LineLayer::Notes,
        _ => LineLayer::Wire,
    };
    let items = &screen.items;
    let lib = &screen.lib_symbols;
    let any = |test: &dyn Fn(&SchItem) -> bool| items.iter().any(test);
    let sheet_pin = || any(&|item| matches!(item, SchItem::Sheet(sheet) if sheet.pins.iter().any(|pin| pin.text.pos == at)));
    let label = || any(&|item| matches!(item, SchItem::Label(_)) && wires::is_connected(item, lib, at));
    let line_on = |wanted: LineLayer| any(&|item| matches!(item, SchItem::Line(line) if line.layer == wanted && line_hit_test(line, at, 0)));
    let terminal = match layer {
        LineLayer::Bus => line_on(LineLayer::Bus) || sheet_pin() || label(),
        LineLayer::Notes => line_on(LineLayer::Notes),
        LineLayer::Wire => {
            any(&|item| match item {
                SchItem::BusEntry(entry) => test_segment_hit(at, entry.position, bus_entry_end(entry), 1),
                SchItem::Junction(junction) => {
                    let radius = i64::from(junction_radius(junction, &design.drawing)) + 1;
                    let delta = at - junction.position;
                    i64::from(delta.x) * i64::from(delta.x) + i64::from(delta.y) * i64::from(delta.y) <= radius * radius
                }
                SchItem::Symbol(symbol) => wires::symbol_pins(symbol, lib.get(&symbol.sch_symbol_library_name())).iter().any(|pin| pin.position == at),
                _ => false,
            }) || line_on(LineLayer::Wire)
                || label()
                || sheet_pin()
        }
    };
    let mut value = json!({ "terminal": terminal });
    if let Some(name) = inferred {
        value["document"] = json!(name);
    }
    Ok(value)
}

