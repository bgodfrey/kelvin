// Port of KiCad 10.0.8 the creation of new items in eeschema/tools/sch_drawing_tools.cpp (PlaceSymbol, TwoClickPlace,
// DrawSheet, createNewLabel, createNewSheetPin) and eeschema/tools/sch_line_wire_bus_tool.cpp (startSegments with
// SCH_SCREEN::GetLine), the SCH_SYMBOL constructor from a library symbol with UpdateFields and SetRef
// (eeschema/sch_symbol.cpp), LIB_SYMBOL::Flatten (eeschema/lib_symbol.cpp), SCH_EDIT_FRAME::InitSheet
// (eeschema/sheet.cpp), SCH_SHEET::AutoplaceFields (eeschema/sch_sheet.cpp) and
// SCH_SHEET_PATH::AddNewSymbolInstances (eeschema/sch_sheet_path.cpp).

use crate::core::FileArg;
use crate::core::Effect;
use std::path::{Path, PathBuf};

use crate::font::text::pen_size_for_bold;
use crate::geom::V2;
use crate::geom::trigo::test_segment_hit;
use crate::kiid::Kiid;
use crate::sch::bounding_box::line_pen_width;
use crate::sch::common::{KiidPath, LibId, LineStyle, Stroke};
use crate::sch::connectivity::design::ref_des_prefix;
use crate::sch::connectivity::items::is_point_on_segment;
use crate::sch::field::{Field, FieldId, MANDATORY_FIELDS};
use crate::sch::items::{Line, LineLayer, NoConnect};
use crate::sch::label::{Label, LabelKind, LabelShape, SpinStyle, set_spin_style};
use crate::sch::lib_symbol::{LibItem, PinOrientation, PowerKind, SymbolLib};
use crate::sch::screen::{SchItem, Screen};
use crate::sch::sheet::{Sheet, SheetInstance, SheetSide};
use crate::sch::symbol::{SYM_MIRROR_X, SYM_MIRROR_Y, SYM_ORIENT_0, SYM_ORIENT_90, SYM_ORIENT_180, SYM_ORIENT_270, Symbol, SymbolInstance};
use crate::sch::wires::{self, symbol_pins};
use crate::sch::LibSymbol;

use super::args::{Anchor, ArgDef, ArgKind, Args, schematic_document_for_commit};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{Design, DocId, Item};
use super::{CommandError, sch_wire};

pub(super) const DOCUMENT: ArgDef = ArgDef::new("document", ArgKind::Text, "The schematic document, as summary names it; leave it out when the design has one.");
pub(super) const NEW_ID: ArgDef = ArgDef::new("id", ArgKind::Id, "The uuid of the new item; a new one is made when it is left out.");

pub(super) const SYMBOL_PLACE: CommandDef = CommandDef {
    name: "symbol.place",
    effects: &[Effect::ContactsLibraryServer],
    title: "Place symbol",
    description: "Places a symbol from a library of the project's symbol library tables, such as Device:R or power:GND, \
                  with the library's fields. The symbol gets an instance on every sheet path of the document, with \
                  the reference given or, as KiCad's automatic annotation does, the first free number after the \
                  existing references (power symbols always). Wires that the symbol shorts are trimmed and junctions \
                  are added where its pins land on wires.",
    args: &[
        DOCUMENT,
        ArgDef::new("lib_id", ArgKind::Text, "The library and the symbol, as LIBRARY:NAME.").required(),
        ArgDef::new("at", ArgKind::Point, "The symbol's anchor in nanometres, a multiple of 100.").required(),
        ArgDef::new("unit", ArgKind::Integer, "The unit of a multi-unit symbol, from 1.").default("1"),
        ArgDef::new("body_style", ArgKind::Integer, "The body style: 1, or 2 for the De Morgan alternate.").default("1"),
        ArgDef::new("angle", ArgKind::Angle, "The rotation counterclockwise, in degrees.").default("0"),
        ArgDef::new("mirror", ArgKind::Text, "Mirror about the X axis (top to bottom) or the Y axis (left to right).")
            .values(&["none", "x", "y"])
            .default("\"none\""),
        ArgDef::new("reference", ArgKind::Text, "The reference designator, such as R1. Left out, annotation numbers the symbol."),
        ArgDef::new("annotate", ArgKind::Bool, "Number a symbol placed without a reference; false leaves it as R?.").default("true"),
        ArgDef::new("value", ArgKind::Text, "Text of the symbol's Value property, e.g. \"10k\". Omitted: copied from the library symbol."),
        ArgDef::new("footprint", ArgKind::Text, "Footprint of the symbol as LIBRARY:FOOTPRINT, e.g. \"Resistor_SMD:R_0603_1608Metric\". Omitted: the footprint of the library symbol."),
        ArgDef::new("autoplace", ArgKind::Bool, "Autoplaces the fields of the new symbol (the setting `autoplace_fields.enable`).").default("true"),
        ArgDef::new("power_symbols", ArgKind::Integer, "The preference for new power symbols: 0 follows the library, 1 makes a power symbol global, 2 local.").default("0"),
        NEW_ID,
    ],
    kicad_actions: &["eeschema.InteractiveDrawing.placeSymbol", "eeschema.InteractiveDrawing.placePowerSymbol"],
    run: symbol_place,
};

const SOURCE_SEGMENT: ArgDef = ArgDef::new("source", ArgKind::Id, "The line that the tool started from (a click on its dangling end): the new segments take its width, style and colour, as `sourceSegment` of the tool does. Without it, the first line of the layer that passes the start point is the source.");

pub(super) const WIRE_ADD: CommandDef = CommandDef {
    name: "wire.add",
    effects: &[],
    title: "Add wire",
    description: "Draws a wire through the points, as the wire tool finishes one: collinear overlaps merge, wires that \
                  short a two-pin symbol are trimmed, and junctions are added where three or more ends meet.",
    args: &[
        DOCUMENT,
        ArgDef::new("points", ArgKind::Points, "The corners in nanometres, multiples of 100.").required(),
        SOURCE_SEGMENT,
    ],
    kicad_actions: &["eeschema.InteractiveDrawingLineWireBus.drawWires"],
    run: wire_add,
};

pub(super) const BUS_ADD: CommandDef = CommandDef {
    name: "bus.add",
    effects: &[],
    title: "Add bus",
    description: "Draws a bus through the points, with the same cleanup as wire.add.",
    args: &[
        DOCUMENT,
        ArgDef::new("points", ArgKind::Points, "The corners in nanometres, multiples of 100.").required(),
        SOURCE_SEGMENT,
    ],
    kicad_actions: &["eeschema.InteractiveDrawingLineWireBus.drawBuses"],
    run: bus_add,
};

pub(super) const LINE_ADD: CommandDef = CommandDef {
    name: "line.add",
    effects: &[],
    title: "Add graphic lines",
    description: "Draws graphic lines, which no net reads, through the points, with the same cleanup as wire.add.",
    args: &[
        DOCUMENT,
        ArgDef::new("points", ArgKind::Points, "The corners in nanometres, multiples of 100.").required(),
        SOURCE_SEGMENT,
    ],
    kicad_actions: &["eeschema.InteractiveDrawingLineWireBus.drawLines"],
    run: line_add,
};

pub(super) const WIRE_CONNECT: CommandDef = CommandDef {
    name: "wire.connect",
    effects: &[],
    title: "Connect",
    description: "Connects two pins or points with a straight wire, or with an L-shaped wire whose corner and segments \
                  touch no other connection point. A pin is REF:PIN, such as \"U1:3\" or \"R1:1\"; REF may also be the \
                  symbol's uuid. Refused when neither L-shape is clear; wire.add takes explicit corners.",
    args: &[
        ArgDef::new("document", ArgKind::Text, "The schematic document; optional when a pin names it."),
        ArgDef::new("from", ArgKind::Anchor, "The start: [x, y] in nanometres or REF:PIN.").required(),
        ArgDef::new("to", ArgKind::Anchor, "The end: [x, y] in nanometres or REF:PIN.").required(),
    ],
    kicad_actions: &[],
    run: wire_connect,
};

pub(super) const LABEL_ADD: CommandDef = CommandDef {
    name: "label.add",
    effects: &[],
    title: "Add label",
    description: "Adds a net label, a global label, a hierarchical label, or a directive label (netclass flag) at a \
                  point or on a pin. On a pin, the label points away from the symbol unless an orientation is given.",
    args: &[
        ArgDef::new("document", ArgKind::Text, "The schematic document; optional when a pin names it."),
        ArgDef::new("kind", ArgKind::Text, "The label kind.")
            .values(&["label", "global_label", "hierarchical_label", "netclass_flag"])
            .default("\"label\""),
        ArgDef::new("text", ArgKind::Text, "The net name; for a netclass flag, the net class.").required(),
        ArgDef::new("at", ArgKind::Anchor, "[x, y] in nanometres, or REF:PIN.").required(),
        ArgDef::new("orientation", ArgKind::Text, "Side the text extends to from the anchor. Omitted: away from the symbol for a REF:PIN `at`, right for a point.").values(&["right", "up", "left", "down"]),
        ArgDef::new("shape", ArgKind::Text, "Shape of a global or hierarchical label (input, output, bidirectional, tri_state, passive) or of a netclass_flag (dot, round, diamond, rectangle); ignored for label. Omitted: input, or round for netclass_flag.")
            .values(&["input", "output", "bidirectional", "tri_state", "passive", "dot", "round", "diamond", "rectangle"]),
        ArgDef::new("bold", ArgKind::Bool, "Bold text; a netclass flag takes none.").default("false"),
        ArgDef::new("italic", ArgKind::Bool, "Italic text; a netclass flag takes none.").default("false"),
        ArgDef::new("component_class", ArgKind::Text, "Component class that a netclass_flag assigns, e.g. \"HV\"; ignored for other kinds. Omitted: the flag's Component Class property stays empty."),
        ArgDef::new("auto_rotate", ArgKind::Bool, "Turn a global or hierarchical label to face away from the wire, bus entry or pin at its place, overriding orientation. Omitted: false."),
        ArgDef::new("show_intersheet_refs", ArgKind::Bool, "Show the Intersheet References text of a global_label. Omitted: follows the schematic's intersheet reference setting."),
        NEW_ID,
    ],
    kicad_actions: &[
        "eeschema.InteractiveDrawing.placeLabel",
        "eeschema.InteractiveDrawing.placeGlobalLabel",
        "eeschema.InteractiveDrawing.placeHierarchicalLabel",
        "eeschema.InteractiveDrawing.placeClassLabel",
    ],
    run: label_add,
};

pub(super) const JUNCTION_ADD: CommandDef = CommandDef {
    name: "junction.add",
    effects: &[],
    title: "Add junction",
    description: "Adds a junction at a point and breaks the wires and buses that pass through it.",
    args: &[DOCUMENT, ArgDef::new("at", ArgKind::Point, "The point in nanometres.").required(), NEW_ID],
    kicad_actions: &["eeschema.InteractiveDrawing.placeJunction"],
    run: junction_add,
};

pub(super) const NO_CONNECT_ADD: CommandDef = CommandDef {
    name: "no_connect.add",
    effects: &[],
    title: "Add no-connect flag",
    description: "Adds a no-connect flag at a point or on a pin.",
    args: &[
        ArgDef::new("document", ArgKind::Text, "The schematic document; optional when a pin names it."),
        ArgDef::new("at", ArgKind::Anchor, "[x, y] in nanometres, or REF:PIN.").required(),
        NEW_ID,
    ],
    kicad_actions: &["eeschema.InteractiveDrawing.placeNoConnect"],
    run: no_connect_add,
};

pub(super) const SHEET_ADD: CommandDef = CommandDef {
    name: "sheet.add",
    effects: &[Effect::StagesFiles],
    title: "Add sheet",
    description: "Adds a hierarchical sheet. A new file name makes an empty schematic; a file that the schematic holds is shared; \
                  any other schematic file is loaded into the sheet (a file with sheets is refused). The page is the next free \
                  number unless `page` is set.",
    args: &[
        DOCUMENT,
        ArgDef::new("name", ArgKind::Text, "The sheet name.").required(),
        ArgDef::new("file", ArgKind::Text, "The sheet file, relative to the document's directory, ending in .kicad_sch.").file(FileArg::Path).required(),
        ArgDef::new("at", ArgKind::Point, "The top left corner in nanometres.").required(),
        ArgDef::new("size", ArgKind::Point, "The width and height in nanometres.").required(),
        ArgDef::new("page", ArgKind::Text, "The page number of the sheet, letters and digits only; left out, the next free number."),
        ArgDef::new("border_color", ArgKind::Text, "The border colour as #rrggbb, #rrggbbaa or default."),
        ArgDef::new("background_color", ArgKind::Text, "The background colour as #rrggbb, #rrggbbaa or default."),
        NEW_ID,
    ],
    kicad_actions: &["eeschema.InteractiveDrawing.drawSheet"],
    run: sheet_add,
};

pub(super) const SHEET_PIN_ADD: CommandDef = CommandDef {
    name: "sheet_pin.add",
    effects: &[],
    title: "Add sheet pin",
    description: "Adds a pin to a sheet on one side. `offset` is the distance along that side from the top or left \
                  corner; left out, the pin goes below or right of the last pin on that side.",
    args: &[
        ArgDef::new("sheet", ArgKind::Id, "The sheet.").required(),
        ArgDef::new("name", ArgKind::Text, "The pin name, which names the hierarchical label inside the sheet.").required(),
        ArgDef::new("side", ArgKind::Text, "The side of the sheet.").values(&["left", "right", "top", "bottom"]).default("\"left\""),
        ArgDef::new("shape", ArgKind::Text, "The electrical shape.")
            .values(&["input", "output", "bidirectional", "tri_state", "passive"])
            .default("\"input\""),
        ArgDef::new("offset", ArgKind::Integer, "Distance in nanometres (a multiple of 100) from the top of a left or right side, or from the left of a top or bottom side. Keep it within that side's length; a larger value can land on an adjacent side. Omitted: 10 mils past the last pin on the side, or 10 mils from the corner when the side has none."),
    ],
    kicad_actions: &["eeschema.InteractiveDrawing.placeSheetPin"],
    run: sheet_pin_add,
};

pub(super) const SHEET_PIN_SET: CommandDef = CommandDef {
    name: "sheet_pin.set",
    effects: &[],
    title: "Edit sheet pin",
    description: "Changes the name, the electrical shape, the text size, the font, the bold and italic style or the text color of a sheet pin, as KiCad's Sheet Pin Properties dialog does. Arguments that are left out stay as they are.",
    args: &[
        ArgDef::new("id", ArgKind::Id, "The sheet pin.").required(),
        ArgDef::new("name", ArgKind::Text, "New pin name; refused when empty or already used by another pin of the sheet. Omitted: unchanged."),
        ArgDef::new("shape", ArgKind::Text, "The electrical shape. Omitted: unchanged.").values(&["input", "output", "bidirectional", "tri_state", "passive"]),
        ArgDef::new("size", ArgKind::Integer, "Text height and width in nanometres, positive, a multiple of 100. Omitted: unchanged."),
        ArgDef::new("font", ArgKind::Text, "Font name; empty or \"Default Font\" selects the default font. Omitted: unchanged."),
        ArgDef::new("bold", ArgKind::Bool, "Bold text. Omitted: unchanged."),
        ArgDef::new("italic", ArgKind::Bool, "Italic text. Omitted: unchanged."),
        ArgDef::new("color", ArgKind::Text, "Text color as #rrggbb, #rrggbbaa or default. Omitted: unchanged."),
    ],
    kicad_actions: &[],
    run: sheet_pin_set,
};

pub(super) fn to_iu(name: &str, value: i64) -> Result<i32, CommandError> {
    if value % 100 != 0 {
        return Err(CommandError::argument(name, format!("{value} nm is not a multiple of 100 nm")));
    }
    i32::try_from(value / 100).map_err(|_| CommandError::argument(name, "the value is too large".to_string()))
}

pub(super) fn point_iu(name: &str, point: [i64; 2]) -> Result<V2, CommandError> {
    Ok(V2::new(to_iu(name, point[0])?, to_iu(name, point[1])?))
}

pub(super) fn screen_document(design: &Design, name: &str) -> Result<DocId, CommandError> {
    match design.document(name)? {
        DocId::Board => Err(CommandError::argument("document", "the command works on a schematic document".to_string())),
        doc => Ok(doc),
    }
}

pub(super) fn sheet_paths(design: &Design, doc: DocId) -> Vec<KiidPath> {
    let DocId::Screen(index) = doc else { return Vec::new() };
    design.schematic().hierarchy.iter().filter(|path| path.screen == index).map(|path| path.path.clone()).collect()
}

pub(super) fn shown_reference(design: &Design, doc: DocId, symbol: &Symbol) -> String {
    let instance = sheet_paths(design, doc).first().and_then(|path| symbol.instance(path).cloned());
    match instance {
        Some(instance) if !instance.reference.is_empty() => instance.reference,
        _ => symbol.fields.iter().find(|field| field.id == FieldId::Reference).map_or(String::new(), |field| field.text.text.clone()),
    }
}

pub(super) struct PinAt {
    pub doc: DocId,
    pub position: V2,
    pub outward: V2,
}

pub(super) fn find_pin(design: &Design, doc: Option<DocId>, symbol_name: &str, pin_name: &str) -> Result<PinAt, CommandError> {
    let by_id = Kiid::parse(symbol_name).filter(|_| symbol_name.len() == 36);
    let mut found: Vec<PinAt> = Vec::new();
    let mut symbols_seen = 0;
    for candidate in design.documents().into_iter().filter(|candidate| *candidate != DocId::Board && doc.is_none_or(|d| d == *candidate)) {
        let screen = design.screen(candidate);
        for item in &screen.items {
            let SchItem::Symbol(symbol) = item else { continue };
            let matches = match by_id {
                Some(id) => symbol.uuid == id,
                None => shown_reference(design, candidate, symbol) == symbol_name,
            };
            if !matches {
                continue;
            }
            symbols_seen += 1;
            let lib = screen.lib_symbols.get(&symbol.sch_symbol_library_name());
            let pins = symbol_pins(symbol, lib);
            let by_number: Vec<&wires::PlacedPin> = pins.iter().filter(|pin| pin.number == pin_name).collect();
            let chosen: Vec<&wires::PlacedPin> = if by_number.is_empty() {
                pins.iter().filter(|pin| lib_pin_name(symbol, lib, pin.uuid).is_some_and(|name| name == pin_name)).collect()
            } else {
                by_number
            };
            for pin in chosen {
                found.push(PinAt { doc: candidate, position: pin.position, outward: pin_outward(symbol, lib, pin.uuid) });
            }
        }
    }
    match found.len() {
        1 => Ok(found.remove(0)),
        0 if symbols_seen == 0 => Err(CommandError::Refused(format!("no symbol has the reference or uuid {symbol_name:?}"))),
        0 => Err(CommandError::Refused(format!("symbol {symbol_name} has no pin {pin_name:?} in its current unit"))),
        n => Err(CommandError::Refused(format!("{symbol_name}:{pin_name} names {n} pins; use the symbol's uuid"))),
    }
}

pub(super) fn lib_pin_of<'a>(symbol: &Symbol, lib: Option<&'a LibSymbol>, pin_uuid: Kiid) -> Option<&'a crate::sch::lib_symbol::Pin> {
    let pin = symbol.pins.iter().find(|pin| pin.uuid == pin_uuid)?;
    match lib?.items.get(pin.lib_pin?)? {
        LibItem::Pin(lib_pin) => Some(lib_pin),
        _ => None,
    }
}

fn lib_pin_name(symbol: &Symbol, lib: Option<&LibSymbol>, pin_uuid: Kiid) -> Option<String> {
    lib_pin_of(symbol, lib, pin_uuid).map(|pin| pin.name.clone())
}

pub(super) fn pin_outward(symbol: &Symbol, lib: Option<&LibSymbol>, pin_uuid: Kiid) -> V2 {
    let Some(pin) = lib_pin_of(symbol, lib, pin_uuid) else { return V2::ZERO };
    let toward_body = match pin.orientation {
        PinOrientation::Right => V2::new(1, 0),
        PinOrientation::Left => V2::new(-1, 0),
        PinOrientation::Up => V2::new(0, -1),
        PinOrientation::Down => V2::new(0, 1),
    };
    let t = &symbol.transform;
    V2::new(-(t.x1 * toward_body.x + t.y1 * toward_body.y), -(t.x2 * toward_body.x + t.y2 * toward_body.y))
}

pub(super) fn resolve_anchor(design: &Design, doc: Option<DocId>, name: &str, anchor: &Anchor) -> Result<(Option<DocId>, V2, Option<PinAt>), CommandError> {
    match anchor {
        Anchor::Point(point) => Ok((doc, point_iu(name, *point)?, None)),
        Anchor::Pin { symbol, pin } => {
            let found = find_pin(design, doc, symbol, pin)?;
            Ok((Some(found.doc), found.position, Some(found)))
        }
    }
}

fn optional_document(design: &Design, args: &Args) -> Result<Option<DocId>, CommandError> {
    args.opt_text("document").map(|name| screen_document(design, name)).transpose()
}

pub(super) fn new_id(args: &Args) -> Kiid {
    args.opt_id("id").unwrap_or_else(Kiid::random)
}

pub fn flatten(library: &SymbolLib, symbol: &LibSymbol) -> LibSymbol {
    if !symbol.is_derived {
        return symbol.clone();
    }
    let mut chain: Vec<&LibSymbol> = Vec::new();
    let mut visited = vec![symbol.name.as_str()];
    let mut parent = library.symbol(&symbol.parent_name);
    while let Some(current) = parent {
        if visited.contains(&current.name.as_str()) {
            break;
        }
        visited.push(&current.name);
        chain.push(current);
        parent = if current.is_derived { library.symbol(&current.parent_name) } else { None };
    }
    let Some(root) = chain.last() else {
        let mut copy = symbol.clone();
        copy.parent_name.clear();
        return copy;
    };
    let mut flat = (*root).clone();
    for derived in chain[..chain.len() - 1].iter().rev() {
        inherit(&mut flat, derived);
    }
    flat.name = symbol.name.clone();
    flat.lib_id = symbol.lib_id.clone();
    inherit(&mut flat, symbol);
    for (name, file) in &symbol.embedded_files.0 {
        flat.embedded_files.0.insert(name.clone(), file.clone());
    }
    let first = chain[0];
    flat.excluded_from_sim = first.excluded_from_sim;
    flat.excluded_from_bom = first.excluded_from_bom;
    flat.excluded_from_board = first.excluded_from_board;
    flat.excluded_from_pos_files = first.excluded_from_pos_files;
    flat.is_derived = false;
    flat.parent_name.clear();
    flat
}

fn inherit(flat: &mut LibSymbol, derived: &LibSymbol) {
    for id in MANDATORY_FIELDS {
        if let Some(field) = derived.field(id).filter(|field| !field.text.text.is_empty())
            && let Some(target) = flat.field_mut(id)
        {
            *target = field.clone();
        }
    }
    for field in derived.fields.iter().filter(|field| !field.id.is_mandatory()) {
        let name = field.display_name();
        flat.fields.retain(|existing| existing.id.is_mandatory() || existing.display_name() != name);
        flat.fields.push(field.clone());
    }
    if !derived.keywords.is_empty() {
        flat.keywords = derived.keywords.clone();
    }
    if !derived.fp_filters.is_empty() {
        flat.fp_filters = derived.fp_filters.clone();
    }
}

pub(super) fn cached_lib_symbol(commit: &mut Commit, lib_id: &LibId) -> Result<LibSymbol, CommandError> {
    library_symbol(commit.design(), lib_id)
}

pub(super) fn library_symbol(design: &Design, lib_id: &LibId) -> Result<LibSymbol, CommandError> {
    let library = design.symbol_library(&lib_id.lib_nickname)?;
    let symbol = library
        .lib
        .symbol(&lib_id.item_name)
        .ok_or_else(|| CommandError::Refused(format!("Library {} has no symbol '{}'.", lib_id.lib_nickname, lib_id.item_name)))?;
    let mut flat = flatten(&library.lib, symbol);
    flat.lib_id = lib_id.clone();
    read_back(&lib_id.format(), flat)
}

pub(super) fn read_back(name: &str, symbol: LibSymbol) -> Result<LibSymbol, CommandError> {
    let name = name.to_string();
    let mut screen = Screen::new();
    screen.lib_symbols.insert(name.clone(), symbol);
    let text = crate::sch::write_schematic(&screen);
    let reread = crate::sch::parse_schematic(&text).map_err(|error| CommandError::Text(error.to_string()))?;
    reread.lib_symbols.get(&name).cloned().ok_or_else(|| CommandError::Text(format!("library symbol {name} did not read back")))
}

pub(super) fn orientation(angle: i64, mirror: &str) -> i32 {
    let rotation = match angle {
        90 => SYM_ORIENT_90,
        180 => SYM_ORIENT_180,
        270 => SYM_ORIENT_270,
        _ => SYM_ORIENT_0,
    };
    rotation
        | match mirror {
            "x" => SYM_MIRROR_X,
            "y" => SYM_MIRROR_Y,
            _ => 0,
        }
}

pub(super) fn new_symbol(lib: &LibSymbol, lib_id: &LibId, position: V2, unit: i32, body_style: i32) -> Symbol {
    let mut symbol = Symbol::new();
    symbol.lib_id = lib_id.clone();
    symbol.position = position;
    symbol.unit = unit;
    symbol.body_style = body_style;
    for field in &mut symbol.fields {
        field.text.pos = position;
    }
    for lib_field in lib.ordered_fields() {
        let index = if lib_field.id.is_mandatory() {
            symbol.fields.iter().position(|field| field.id == lib_field.id)
        } else {
            symbol.field_by_name(&lib_field.display_name())
        };
        let index = match index {
            Some(index) => index,
            None => {
                let ordinal = symbol.next_field_ordinal();
                symbol.fields.push(Field::new(FieldId::User, &lib_field.display_name(), ordinal));
                symbol.fields.len() - 1
            }
        };
        let field = &mut symbol.fields[index];
        let text = field.text.text.clone();
        let (id, name, ordinal) = (field.id, field.name.clone(), field.ordinal);
        *field = lib_field.clone();
        field.id = id;
        field.name = name;
        field.ordinal = ordinal;
        field.text.text = text;
        field.text.pos = position + lib_field.text.pos;
        field.set_text(&lib_field.text.text);
    }
    symbol.prefix = ref_des_prefix(&lib.field(FieldId::Reference).map_or(String::new(), |field| field.text.text.clone())).to_string();
    if symbol.prefix.is_empty() {
        symbol.prefix = "U".to_string();
    }
    symbol.excluded_from_sim = lib.excluded_from_sim;
    symbol.excluded_from_bom = lib.excluded_from_bom;
    symbol.excluded_from_board = lib.excluded_from_board;
    symbol.excluded_from_pos_files = lib.excluded_from_pos_files;
    symbol
}

pub(super) fn set_reference_on_paths(symbol: &mut Symbol, paths: &[KiidPath], reference: &str, project_name: &str) {
    for path in paths {
        match symbol.instances.iter_mut().find(|instance| &instance.path == path) {
            Some(instance) => instance.reference = reference.to_string(),
            None => {
                let mut instance = SymbolInstance::new(path.clone());
                instance.reference = reference.to_string();
                instance.unit = symbol.unit;
                instance.project_name = project_name.to_string();
                symbol.add_hierarchical_reference(instance);
            }
        }
    }
    symbol.field_mut(FieldId::Reference).set_text(reference);
    let prefix = ref_des_prefix(reference);
    symbol.prefix = if prefix.is_empty() { "U".to_string() } else { prefix.to_string() };
}

const POWER_SYMBOLS_GLOBAL: i64 = 1;
const POWER_SYMBOLS_LOCAL: i64 = 2;

fn follow_power_symbols_setting(lib: &mut LibSymbol, setting: i64) {
    if lib.power == PowerKind::Global && setting == POWER_SYMBOLS_LOCAL {
        lib.power = PowerKind::Local;
        lib.keywords = lib.keywords.replace("global power", "local power");
        if let Some(description) = lib.fields.iter_mut().find(|field| field.id == FieldId::Description) {
            description.text.text = description.text.text.replace("global label", "local label");
        }
    } else if lib.power == PowerKind::Local && setting == POWER_SYMBOLS_GLOBAL {
        lib.power = PowerKind::Global;
    }
}

fn symbol_place(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let doc = schematic_document_for_commit(commit, args)?;
    let lib_id = LibId::parse(args.text("lib_id"))
        .ok()
        .filter(|lib_id| !lib_id.lib_nickname.is_empty() && lib_id.is_valid())
        .ok_or_else(|| CommandError::argument("lib_id", format!("'{}' is not a library:symbol name, such as 'Device:R'.", args.text("lib_id"))))?;
    let mut lib = cached_lib_symbol(commit, &lib_id)?;
    follow_power_symbols_setting(&mut lib, args.int("power_symbols"));
    let unit = i32::try_from(args.int("unit")).ok().filter(|unit| (1..=lib.unit_count.max(1)).contains(unit));
    let unit = unit.ok_or_else(|| CommandError::argument("unit", format!("the symbol has units 1 to {}", lib.unit_count.max(1))))?;
    let body_style = i32::try_from(args.int("body_style")).ok().filter(|style| (1..=lib.body_style_count().max(1)).contains(style));
    let body_style = body_style.ok_or_else(|| CommandError::argument("body_style", "the symbol has no such body style".to_string()))?;
    let position = point_iu("at", args.point("at"))?;
    let mut symbol = new_symbol(&lib, &lib_id, position, unit, body_style);
    let lib = super::sch_change_symbols::append_lib_symbol(commit, doc, &mut symbol, lib)?;
    symbol.uuid = new_id(args);
    symbol.transform.set_orientation(orientation(args.int("angle"), args.text("mirror")));
    let paths = sheet_paths(commit.design(), doc);
    let reference = args.opt_text("reference").map_or_else(|| format!("{}?", symbol.prefix), str::to_string);
    let project_name = commit.design().schematic().project_name.clone();
    set_reference_on_paths(&mut symbol, &paths, &reference, &project_name);
    if let Some(value) = args.opt_text("value") {
        symbol.field_mut(FieldId::Value).set_text(value);
    }
    if let Some(footprint) = args.opt_text("footprint") {
        symbol.field_mut(FieldId::Footprint).set_text(footprint);
    }
    let always = lib.power != PowerKind::Normal || reference.starts_with('#');
    if args.opt_text("reference").is_none() && (args.bool("annotate") || always) {
        let tracker = super::sch_annotate::annotate_placed(commit.design(), doc, &mut symbol, &lib);
        commit.set_refdes_tracker(tracker);
    }
    if args.bool("autoplace") {
        super::sch_edit::autoplace_placed_symbol(commit.design(), doc, &mut symbol);
    }
    let id = symbol.uuid;
    commit.add(doc, Item::Sch(SchItem::Symbol(symbol)))?;
    let screen = commit.design().screen(doc);
    let points = screen.items.iter().filter(|item| item.uuid() == id).map(|item| wires::connection_points(item, &screen.lib_symbols)).collect::<Vec<_>>();
    trim_overlapping_wires(commit, doc, &points)?;
    add_junctions_if_needed(commit, doc, &[id])
}

pub(super) fn trim_overlapping_wires(commit: &mut Commit, doc: DocId, items_points: &[Vec<V2>]) -> Result<(), CommandError> {
    let screen = commit.design().screen(doc);
    let lines: Vec<Line> = screen
        .items
        .iter()
        .filter_map(|item| match item {
            SchItem::Line(line) => Some(line.clone()),
            _ => None,
        })
        .collect();
    for points in items_points {
        for line in &lines {
            let on_line: Vec<V2> = points.iter().copied().filter(|&point| is_point_on_segment(line.start, line.end, point)).take(3).collect();
            if on_line.len() == 2 {
                sch_wire::trim_wire(commit, doc, on_line[0], on_line[1])?;
            }
        }
    }
    Ok(())
}

pub(super) fn add_junctions_if_needed(commit: &mut Commit, doc: DocId, ids: &[Kiid]) -> Result<(), CommandError> {
    let screen = commit.design().screen(doc);
    let changed: Vec<&SchItem> = screen.items.iter().filter(|item| ids.contains(&item.uuid())).collect();
    let points = wires::needed_junctions(&screen.items, &screen.lib_symbols, &changed);
    for point in points {
        sch_wire::add_junction(commit, doc, point)?;
    }
    Ok(())
}

pub(super) fn polyline(design: &Design, doc: DocId, layer: LineLayer, points: &[V2], source: Option<Kiid>) -> Vec<Line> {
    let start = points[0];
    let stroke = design
        .screen(doc)
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Line(line)
                if source.map_or(line.layer == layer, |id| line.uuid == id)
                    && (source.is_some()
                        || start == line.start
                        || start == line.end
                        || test_segment_hit(start, line.start, line.end, 1 + line_pen_width(line, &design.drawing) / 2)) =>
            {
                Some(line.stroke)
            }
            _ => None,
        })
        .unwrap_or_else(|| Stroke::new(0, LineStyle::Default));
    points.windows(2).map(|pair| Line { layer, start: pair[0], end: pair[1], stroke, uuid: Kiid::random() }).collect()
}

fn draw_lines(commit: &mut Commit, args: &Args, layer: LineLayer) -> Result<(), CommandError> {
    let doc = schematic_document_for_commit(commit, args)?;
    let points: Vec<V2> = args.points("points").iter().map(|&point| point_iu("points", point)).collect::<Result<_, _>>()?;
    let lines = sch_wire::simplify_wire_list(polyline(commit.design(), doc, layer, &points, args.opt_id("source")));
    if lines.is_empty() {
        return Err(CommandError::argument("points", "the points make no segment of non-zero length".to_string()));
    }
    sch_wire::finish_segments(commit, doc, lines)?;
    Ok(())
}

fn wire_add(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    draw_lines(commit, args, LineLayer::Wire)
}

fn bus_add(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    draw_lines(commit, args, LineLayer::Bus)
}

fn line_add(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    draw_lines(commit, args, LineLayer::Notes)
}

fn run_is_blocked(connections: &[V2], a: V2, b: V2) -> bool {
    connections.iter().any(|&point| point != a && point != b && is_point_on_segment(a, b, point))
}

fn wire_connect(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let design = commit.design();
    let doc = optional_document(design, args)?;
    let (doc, start, from_pin) = resolve_anchor(design, doc, "from", args.anchor("from"))?;
    let (doc, end, _) = resolve_anchor(design, doc, "to", args.anchor("to"))?;
    let doc = doc.ok_or_else(|| CommandError::argument("document", "two points need a document".to_string()))?;
    if start == end {
        return Err(CommandError::argument("to", "the two ends are at the same place".to_string()));
    }
    let screen = design.screen(doc);
    let connections = wires::connections(&screen.items, &screen.lib_symbols);
    let horizontal_first = from_pin.as_ref().is_none_or(|pin| pin.outward.y == 0);
    let corners = if start.x == end.x || start.y == end.y {
        vec![None]
    } else if horizontal_first {
        vec![Some(V2::new(end.x, start.y)), Some(V2::new(start.x, end.y))]
    } else {
        vec![Some(V2::new(start.x, end.y)), Some(V2::new(end.x, start.y))]
    };
    let route = corners.into_iter().find_map(|corner| {
        let points = match corner {
            None => vec![start, end],
            Some(corner) => vec![start, corner, end],
        };
        let blocked = points.windows(2).any(|pair| run_is_blocked(&connections, pair[0], pair[1]))
            || corner.is_some_and(|corner| !wires::buses_and_wires(&screen.items, corner, false).is_empty());
        (!blocked).then_some(points)
    });
    let Some(points) = route else {
        return Err(CommandError::Refused(
            "every straight or L-shaped route from `from` to `to` touches another connection point; give the corners to wire.add".to_string(),
        ));
    };
    let lines = polyline(design, doc, LineLayer::Wire, &points, None);
    sch_wire::finish_segments(commit, doc, lines)?;
    Ok(())
}

pub(super) fn parse_shape(name: &str) -> LabelShape {
    match name {
        "output" => LabelShape::Output,
        "bidirectional" => LabelShape::Bidi,
        "tri_state" => LabelShape::TriState,
        "passive" => LabelShape::Unspecified,
        "dot" => LabelShape::Dot,
        "round" => LabelShape::Round,
        "diamond" => LabelShape::Diamond,
        "rectangle" => LabelShape::Rectangle,
        _ => LabelShape::Input,
    }
}

fn parse_spin(name: &str) -> SpinStyle {
    match name {
        "up" => SpinStyle::Up,
        "left" => SpinStyle::Left,
        "down" => SpinStyle::Bottom,
        _ => SpinStyle::Right,
    }
}

pub(super) fn spin_for(outward: V2) -> SpinStyle {
    match (outward.x.signum(), outward.y.signum()) {
        (-1, _) => SpinStyle::Left,
        (_, -1) => SpinStyle::Up,
        (_, 1) => SpinStyle::Bottom,
        _ => SpinStyle::Right,
    }
}

fn label_add(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let design = commit.design();
    let doc = optional_document(design, args)?;
    let (doc, position, pin) = resolve_anchor(design, doc, "at", args.anchor("at"))?;
    let doc = doc.ok_or_else(|| CommandError::argument("document", "a label at a point needs a document".to_string()))?;
    let kind = match args.text("kind") {
        "global_label" => LabelKind::Global,
        "hierarchical_label" => LabelKind::Hierarchical,
        "netclass_flag" => LabelKind::Directive,
        _ => LabelKind::Local,
    };
    let mut label = Label::new(kind);
    label.uuid = new_id(args);
    label.text.pos = position;
    let size = design.drawing.default_text_size;
    label.text.size = V2::new(size, size);
    match kind {
        LabelKind::Global => {
            label.shape = args.opt_text("shape").map_or(LabelShape::Input, parse_shape);
            for field in label.fields.iter_mut().filter(|field| field.id == FieldId::IntersheetRefs) {
                field.text.visible = args.opt_bool("show_intersheet_refs").unwrap_or(design.drawing.intersheets_ref_show);
            }
        }
        LabelKind::Hierarchical => label.shape = args.opt_text("shape").map_or(LabelShape::Input, parse_shape),
        LabelKind::Directive => {
            label.shape = args.opt_text("shape").map_or(LabelShape::Round, parse_shape);
            let mut netclass = Field::new(FieldId::User, "Netclass", label.next_field_ordinal());
            netclass.set_text(args.text("text"));
            netclass.text.pos = position;
            label.fields.push(netclass);
            let mut component_class = Field::new(FieldId::User, "Component Class", label.next_field_ordinal());
            if let Some(class) = args.opt_text("component_class") {
                component_class.set_text(class);
            }
            component_class.text.italic = true;
            component_class.text.pos = position;
            label.fields.push(component_class);
        }
        LabelKind::Local => {}
    }
    if kind != LabelKind::Directive {
        label.text.text = args.text("text").to_string();
        if args.bool("bold") {
            label.text.thickness = pen_size_for_bold(size);
            label.text.bold = true;
        }
        label.text.italic = args.bool("italic");
    }
    let spin = match (args.opt_text("orientation"), &pin) {
        (Some(name), _) => parse_spin(name),
        (None, Some(pin)) => spin_for(pin.outward),
        (None, None) => SpinStyle::Right,
    };
    let spin = if matches!(kind, LabelKind::Global | LabelKind::Hierarchical) && args.opt_bool("auto_rotate").unwrap_or(false) {
        super::sch_label_orientation::label_orientation_for_point(commit.design().screen(doc), position, spin)
    } else {
        spin
    };
    let centers = label.centers_vertically();
    set_spin_style(&mut label.text, spin, centers);
    super::sch_edit::autoplace_placed_label(commit.design(), doc, &mut label);
    commit.add(doc, Item::Sch(SchItem::Label(label)))
}

fn junction_add(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let doc = schematic_document_for_commit(commit, args)?;
    let point = point_iu("at", args.point("at"))?;
    let id = sch_wire::add_junction(commit, doc, point)?;
    if let Some(wanted) = args.opt_id("id") {
        let slot = commit.design().locate(doc, id).ok_or(CommandError::UnknownItem(id))?;
        let Item::Sch(SchItem::Junction(mut junction)) = commit.design().get(doc, slot) else { unreachable!("add_junction adds a junction") };
        commit.remove(doc, id)?;
        junction.uuid = wanted;
        commit.add(doc, Item::Sch(SchItem::Junction(junction)))?;
    }
    Ok(())
}

fn no_connect_add(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let design = commit.design();
    let doc = optional_document(design, args)?;
    let (doc, position, _) = resolve_anchor(design, doc, "at", args.anchor("at"))?;
    let doc = doc.ok_or_else(|| CommandError::argument("document", "a flag at a point needs a document".to_string()))?;
    commit.add(doc, Item::Sch(SchItem::NoConnect(NoConnect { position, uuid: new_id(args) })))
}

pub(super) fn next_page_number(design: &Design) -> String {
    let used: std::collections::BTreeSet<i64> = design
        .schematic()
        .hierarchy
        .iter()
        .filter_map(|path| path.page_number.trim().parse::<i64>().ok())
        .filter(|&page| page > 0)
        .collect();
    let mut next = 1;
    while used.contains(&next) {
        next += 1;
    }
    next.to_string()
}

fn sheet_add(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let doc = schematic_document_for_commit(commit, args)?;
    let file_name = args.text("file").replace('\\', "/");
    if !file_name.ends_with(".kicad_sch") || file_name.trim().len() <= ".kicad_sch".len() {
        return Err(CommandError::argument("file", format!("{file_name:?} does not end in .kicad_sch")));
    }
    let position = point_iu("at", args.point("at"))?;
    let size = point_iu("size", args.point("size"))?;
    if size.x <= 0 || size.y <= 0 {
        return Err(CommandError::argument("size", "the width and the height are positive".to_string()));
    }
    let page = args.opt_text("page").map(str::trim).filter(|page| !page.is_empty());
    if let Some(bad) = page.and_then(|page| page.chars().find(|c| !c.is_alphanumeric())) {
        return Err(CommandError::argument("page", format!("{bad:?} is not a letter or a digit")));
    }
    let design = commit.design();
    let DocId::Screen(parent) = doc else { unreachable!("screen_document returns a screen") };
    let parent_dir = design.schematic().screens[parent].file.parent().map(Path::to_path_buf).unwrap_or_default();
    let absolute: PathBuf = crate::sch::hierarchy::normalize(&parent_dir.join(&file_name));
    let held = commit.design().schematic().screens.iter().any(|screen| screen.file == absolute);
    if !held && absolute.is_file() {
        super::sch_import::load_existing_sheet(commit, doc, &absolute)?;
    } else {
        sheet_file_screen(commit, absolute)?;
    }
    let mut sheet = new_sheet(commit.design(), doc, args.text("name"), &file_name, position, size, &[]);
    if let Some(color) = super::sch_global_edit::parse_color(args, "border_color")? {
        sheet.border_color = color;
    }
    if let Some(color) = super::sch_global_edit::parse_color(args, "background_color")? {
        sheet.background_color = color;
    }
    if let Some(page) = page {
        for instance in &mut sheet.instances {
            instance.page_number = page.to_string();
        }
    }
    sheet.uuid = new_id(args);
    let id = sheet.uuid;
    commit.add(doc, Item::Sch(SchItem::Sheet(sheet)))?;
    add_new_symbol_instances(commit, id)?;
    super::sch_import::add_new_sheet_instances(commit, id)
}

pub(super) fn new_sheet(design: &Design, doc: DocId, name: &str, file_name: &str, position: V2, size: V2, user_fields: &[(String, String)]) -> Sheet {
    let mut sheet = Sheet::new();
    sheet.position = position;
    sheet.size = size;
    sheet.border_width = crate::sch::common::default_line_width();
    let mut fields = sheet.fields.clone();
    for field in &mut fields {
        match field.id {
            FieldId::SheetName => field.set_text(name),
            FieldId::SheetFilename => field.set_text(file_name),
            _ => {}
        }
    }
    for (field_name, value) in user_fields {
        let mut field = Field::new(FieldId::User, field_name, crate::sch::field::next_field_ordinal(&fields));
        field.text.size = V2::new(design.drawing.default_text_size, design.drawing.default_text_size);
        field.set_text(value);
        field.text.visible = false;
        fields.push(field);
    }
    sheet.set_fields(fields);
    crate::sch::transform::sheet_autoplace_fields(&mut sheet, &design.drawing);
    let page = next_page_number(design);
    let project_name = design.schematic().project_name.clone();
    for path in sheet_paths(design, doc) {
        sheet.instances.push(SheetInstance { path, page_number: page.clone(), project_name: project_name.clone(), variants: Default::default() });
    }
    sheet
}

pub(super) fn sheet_file_screen(commit: &mut Commit, absolute: PathBuf) -> Result<usize, CommandError> {
    if let Some(found) = commit.design().schematic().screens.iter().position(|screen| screen.file == absolute) {
        return Ok(found);
    }
    if absolute.exists() {
        return Err(CommandError::Refused(format!(
            "{} exists but is not part of this schematic; loading an existing file as a new sheet is not supported",
            absolute.display()
        )));
    }
    let mut screen = Screen::new();
    screen.version = crate::backplane::schematic_file_version();
    screen.generator_version = crate::backplane::generator_version().to_string();
    let DocId::Screen(index) = commit.new_screen(absolute, screen) else { unreachable!("new_screen returns a screen") };
    Ok(index)
}

pub(super) fn add_new_symbol_instances(commit: &mut Commit, sheet: Kiid) -> Result<(), CommandError> {
    let schematic = commit.design().schematic();
    let project_name = schematic.project_name.clone();
    let paths: Vec<(KiidPath, usize, usize)> = schematic
        .hierarchy
        .iter()
        .filter_map(|path| path.path.0.iter().position(|&id| id == sheet).map(|at| (path.path.clone(), at, path.screen)))
        .collect();
    for (path, at, screen) in paths {
        let relative = &path.0[at..];
        let instances: Vec<(Kiid, SymbolInstance)> = commit.design().schematic().screens[screen]
            .screen
            .items
            .iter()
            .filter_map(|item| match item {
                SchItem::Symbol(symbol) => Some((symbol.uuid, new_symbol_instance(symbol, &path, relative, &project_name))),
                _ => None,
            })
            .collect();
        for (id, instance) in instances {
            commit.modify(DocId::Screen(screen), id, |item| {
                if let Item::Sch(SchItem::Symbol(symbol)) = item {
                    symbol.add_hierarchical_reference(instance);
                }
            })?;
        }
    }
    Ok(())
}

fn new_symbol_instance(symbol: &Symbol, path: &KiidPath, relative: &[Kiid], project_name: &str) -> SymbolInstance {
    let mut instance = match symbol.instances.iter().find(|instance| instance.path.0.ends_with(relative)) {
        Some(found) => SymbolInstance { project_name: project_name.to_string(), ..found.clone() },
        None => match symbol.instances.first() {
            Some(first) => first.clone(),
            None => {
                let mut instance = SymbolInstance::new(path.clone());
                instance.reference = symbol.fields.iter().find(|field| field.id == FieldId::Reference).map_or(String::new(), |field| field.text.text.clone());
                instance.unit = symbol.unit;
                instance.project_name = project_name.to_string();
                instance
            }
        },
    };
    instance.path = path.clone();
    instance
}

fn sheet_side(name: &str) -> SheetSide {
    match name {
        "right" => SheetSide::Right,
        "top" => SheetSide::Top,
        "bottom" => SheetSide::Bottom,
        _ => SheetSide::Left,
    }
}

fn sheet_pin_set(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = args.id("id");
    let sheet = match commit.design().find_one(id) {
        Err(CommandError::InsideItem { parent, .. }) => parent,
        Ok(_) => return Err(CommandError::argument("id", format!("item {id} is not a sheet pin"))),
        Err(error) => return Err(error),
    };
    let doc = commit.find(sheet)?;
    let slot = commit.design().locate(doc, sheet).ok_or(CommandError::UnknownItem(sheet))?;
    let Item::Sch(SchItem::Sheet(item)) = commit.design().get(doc, slot) else {
        return Err(CommandError::argument("id", format!("item {id} is not a sheet pin")));
    };
    if !item.pins.iter().any(|pin| pin.uuid == id) {
        return Err(CommandError::argument("id", format!("item {id} is not a sheet pin")));
    }
    let name = args.opt_text("name");
    if let Some(name) = name
        && (name.is_empty() || item.pins.iter().any(|pin| pin.uuid != id && pin.text.text == name))
    {
        return Err(CommandError::argument("name", format!("the sheet already has another pin {name:?}, or the name is empty")));
    }
    let size = match args.opt_int("size") {
        Some(size) if size <= 0 => return Err(CommandError::argument("size", "the text size must be positive".to_string())),
        Some(size) => Some(to_iu("size", size)?),
        None => None,
    };
    let shape = args.opt_text("shape").map(parse_shape);
    let name = name.map(str::to_owned);
    let font = args.opt_text("font").map(str::to_owned);
    let (bold, italic) = (args.opt_bool("bold"), args.opt_bool("italic"));
    let color = super::sch_global_edit::parse_color(args, "color")?;
    commit.modify(doc, sheet, |item| {
        if let Item::Sch(SchItem::Sheet(sheet)) = item
            && let Some(pin) = sheet.pins.iter_mut().find(|pin| pin.uuid == id)
        {
            if let Some(name) = name {
                pin.text.text = name;
            }
            if let Some(font) = font {
                pin.text.font.clear();
                if !font.is_empty() && font != super::sch_field_text::DEFAULT_FONT_NAME {
                    pin.text.resolve_font(&font);
                }
            }
            if let Some(size) = size {
                pin.text.size = V2::new(size, size);
            }
            if let Some(bold) = bold {
                pin.text.bold = bold;
            }
            if let Some(italic) = italic {
                pin.text.italic = italic;
            }
            if let Some(color) = color {
                pin.text.color = color;
            }
            if let Some(shape) = shape {
                pin.shape = shape;
            }
        }
    })?;
    Ok(())
}

const SHEET_PIN_STEP: i32 = 1270 * 2;

fn sheet_pin_add(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = args.id("sheet");
    let doc = commit.find(id)?;
    let slot = commit.design().locate(doc, id).ok_or(CommandError::UnknownItem(id))?;
    let Item::Sch(SchItem::Sheet(sheet)) = commit.design().get(doc, slot) else {
        return Err(CommandError::argument("sheet", format!("item {id} is not a sheet")));
    };
    let name = args.text("name");
    if name.is_empty() || sheet.pins.iter().any(|pin| pin.text.text == name) {
        return Err(CommandError::argument("name", format!("the sheet already has a pin {name:?}, or the name is empty")));
    }
    let side = sheet_side(args.text("side"));
    let mut pin = sheet.new_pin(name);
    pin.shape = parse_shape(args.text("shape"));
    sheet.set_side(&mut pin, side);
    let along = match args.opt_int("offset") {
        Some(offset) => to_iu("offset", offset)?,
        None => {
            let on_side = sheet.pins.iter().filter(|other| other.side == side);
            let last = on_side
                .map(|other| match side {
                    SheetSide::Left | SheetSide::Right => other.text.pos.y - sheet.position.y,
                    SheetSide::Top | SheetSide::Bottom => other.text.pos.x - sheet.position.x,
                })
                .max();
            last.map_or(SHEET_PIN_STEP, |last| last + SHEET_PIN_STEP)
        }
    };
    let target = match side {
        SheetSide::Left => V2::new(sheet.position.x, sheet.position.y + along),
        SheetSide::Right => V2::new(sheet.position.x + sheet.size.x, sheet.position.y + along),
        SheetSide::Top => V2::new(sheet.position.x + along, sheet.position.y),
        SheetSide::Bottom => V2::new(sheet.position.x + along, sheet.position.y + sheet.size.y),
    };
    sheet.constrain_on_edge(&mut pin, target);
    let used = commit.design().reader_ids(doc);
    while used.contains(&pin.uuid) {
        pin.uuid = Kiid::random();
    }
    commit.modify(doc, id, |item| {
        if let Item::Sch(SchItem::Sheet(sheet)) = item {
            sheet.pins.push(pin);
        }
    })?;
    Ok(())
}
