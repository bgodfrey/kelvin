use std::collections::{HashMap, HashSet};

use crate::core::Engine;
use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::item::Drawing;
use crate::pcb::layer::PcbLayerId;
use crate::sch::connectivity::connection::NO_NET;
use crate::sch::connectivity::items::transform_coordinate;
use crate::sch::items::LineLayer;
use crate::sch::field::FieldId;
use crate::sch::label::LabelKind;
use crate::sch::lib_symbol::{LibItem, PinType, PowerKind};
use crate::sch::netlist::{Netlist, with_loaded};
use crate::sch::pin_type_token;
use crate::sch::screen::SchItem;

use super::error::{AxError, Fault};
use super::find::{Candidate, Cell, DEFAULT_RADIUS_MM, Filter, Glob, Place, Query, Target, net_matches};
use super::geometry::segment_box_distance;
use super::names::Names;
use super::{mm, sch_mm};

pub(super) fn symbols(engine: &Engine, names: &Names, query: &Query, power: bool) -> Result<Vec<Candidate>, AxError> {
    let schematic = engine.design().schematic.as_ref().ok_or_else(AxError::no_schematic)?;
    let filter = sch_filter(engine, names, query)?;
    let mut found = Vec::new();
    for (sheet, path) in schematic.hierarchy.iter().enumerate() {
        let screen = &schematic.screens[path.screen].screen;
        for item in &screen.items {
            let SchItem::Symbol(symbol) = item else { continue };
            let field = |id| symbol.fields.iter().find(|field| field.id == id).map_or("", |field| field.text.text.as_str());
            let designator = designator_of(symbol, &path.path);
            let included = if power {
                screen.lib_symbols.get(&symbol.sch_symbol_library_name()).is_some_and(|lib| lib.power != PowerKind::Normal)
            } else {
                !designator.starts_with('#')
            };
            if !included || filter.reference.as_ref().is_some_and(|glob| !glob.matches(designator)) || filter.value.as_ref().is_some_and(|glob| !glob.matches(field(FieldId::Value))) {
                continue;
            }
            let bbox = Box2I::by_corners(symbol.position, symbol.position);
            let Some(distance) = filter.keep(&bbox, |target| target.distance_box(&bbox)) else { continue };
            let row = vec![
                ("ref", Cell::Text(designator.to_owned())),
                ("value", Cell::Text(field(FieldId::Value).to_owned())),
                ("sheet", Cell::Text(names.sheet(sheet).to_owned())),
                ("lib", Cell::Text(symbol.lib_id.format())),
                ("footprint", Cell::Text(field(FieldId::Footprint).to_owned())),
                ("x", Cell::Number(sch_mm(symbol.position.x.into()))),
                ("y", Cell::Number(sch_mm(symbol.position.y.into()))),
                ("unit", Cell::Count(symbol.unit.max(0) as usize)),
                ("dnp", Cell::Flag(symbol.dnp)),
                ("id", Cell::Text(symbol.uuid.to_string())),
            ];
            found.push(Candidate { distance: distance.map(|distance| distance * 100), uuid: symbol.uuid, part: None, net: None, row });
        }
    }
    Ok(found)
}

fn sch_iu(mm: f64) -> i32 {
    (mm * 10_000.0).round().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
}

fn sch_filter<'a>(engine: &Engine, names: &Names, query: &'a Query) -> Result<Filter<'a>, AxError> {
    let area = query.area.map(|[x1, y1, x2, y2]| Box2I::by_corners(V2::new(sch_iu(x1.min(x2)), sch_iu(y1.min(y2))), V2::new(sch_iu(x1.max(x2)), sch_iu(y1.max(y2)))));
    let near = match &query.near {
        Some(place) => {
            let radius = query.radius.unwrap_or(DEFAULT_RADIUS_MM);
            if !(radius >= 0.0) {
                return Err(AxError::argument("radius", "the radius is a distance in mm, 0 or more", "pass radius: 5 for 5 mm"));
            }
            let radius_iu = (radius * 10_000.0).round() as i64;
            let boxes = match place {
                Place::Point([x, y]) => vec![Box2I::by_corners(V2::new(sch_iu(*x), sch_iu(*y)), V2::new(sch_iu(*x), sch_iu(*y)))],
                Place::Name(name) => {
                    let schematic = engine.design().schematic.as_ref().ok_or_else(AxError::no_schematic)?;
                    let reference = name.rsplit_once('.').map_or(name.as_str(), |(reference, _)| reference);
                    let mut boxes = Vec::new();
                    if names.is_symbol(reference) {
                        for at in names.symbols(reference)? {
                            if let SchItem::Symbol(symbol) = &schematic.screens[at.screen].screen.items[at.item] {
                                boxes.push(Box2I::by_corners(symbol.position, symbol.position));
                            }
                        }
                    }
                    if boxes.is_empty() {
                        for path in &schematic.hierarchy {
                            for item in &schematic.screens[path.screen].screen.items {
                                if let SchItem::Label(label) = item
                                    && label.text.text == *name
                                {
                                    boxes.push(Box2I::by_corners(label.text.pos, label.text.pos));
                                }
                            }
                        }
                    }
                    if boxes.is_empty() {
                        return Err(AxError::argument("near", format!("{name:?} is not a symbol or a label of the schematic"), "pass near: \"U1\", a label text, or near: [x, y] in mm"));
                    }
                    boxes
                }
            };
            Some((Target { boxes, own_part: None, own_net: None, own_items: HashSet::new() }, radius_iu))
        }
        None if query.radius.is_some() => return Err(AxError::argument("radius", "radius needs near", "pass near: \"U1\" or near: [x, y] with it")),
        None => None,
    };
    Ok(Filter { reference: query.reference.as_deref().map(Glob), value: query.value.as_deref().map(Glob), net: query.net.as_deref().map(Glob), layer: None, area, near })
}

fn netlisted<T>(engine: &Engine, read: impl FnOnce(&Netlist) -> T) -> Result<T, AxError> {
    let loaded = crate::core::checks::erc_input(engine).map_err(|error| AxError::new(Fault::Refused, None, error.to_string(), "open a .kicad_pro or .kicad_sch that has a schematic"))?;
    with_loaded(&loaded, |netlist| Ok(read(netlist))).map_err(|error| AxError::new(Fault::Refused, None, error, "the schematic nets could not be read; open it again"))
}

fn wire_nets(netlist: &Netlist) -> HashMap<(usize, Kiid), String> {
    let schematic = &netlist.loaded.schematic;
    let graph = &netlist.graph;
    let mut nets = HashMap::new();
    for (sheet, path) in schematic.hierarchy.iter().enumerate() {
        for (index, item) in schematic.screens[path.screen].screen.items.iter().enumerate() {
            let SchItem::Line(line) = item else { continue };
            let Some(connection) = graph.table.first[path.screen][index].and_then(|id| graph.connection(id, sheet)) else { continue };
            let name = graph.conns.name(connection, false);
            if !name.is_empty() && !name.ends_with(NO_NET) {
                nets.insert((sheet, line.uuid), name.to_string());
            }
        }
    }
    nets
}

pub(super) fn wires(engine: &Engine, names: &Names, query: &Query) -> Result<Vec<Candidate>, AxError> {
    let schematic = engine.design().schematic.as_ref().ok_or_else(AxError::no_schematic)?;
    let filter = sch_filter(engine, names, query)?;
    let with_net = query.net.is_some() || query.fields.iter().any(|field| field == "net" || field == "*");
    let nets = if with_net { netlisted(engine, wire_nets)? } else { HashMap::new() };
    let mut found = Vec::new();
    for (sheet, path) in schematic.hierarchy.iter().enumerate() {
        for item in &schematic.screens[path.screen].screen.items {
            let SchItem::Line(line) = item else { continue };
            if line.layer != LineLayer::Wire {
                continue;
            }
            let net = nets.get(&(sheet, line.uuid));
            if filter.net.as_ref().is_some_and(|glob| !net.is_some_and(|net| net_matches(glob, net))) || !filter.keeps_area(|area| segment_box_distance(line.start, line.end, area)) {
                continue;
            }
            let bbox = Box2I::by_corners(line.start, line.end);
            let Some(distance) = filter.keep(&bbox, |target| segment_box_distance(line.start, line.end, target)) else { continue };
            let length = f64::from(line.end.x - line.start.x).hypot(f64::from(line.end.y - line.start.y));
            let row = vec![
                ("id", Cell::Text(line.uuid.to_string())),
                ("sheet", Cell::Text(names.sheet(sheet).to_owned())),
                ("x1", Cell::Number(sch_mm(i64::from(line.start.x)))),
                ("y1", Cell::Number(sch_mm(i64::from(line.start.y)))),
                ("x2", Cell::Number(sch_mm(i64::from(line.end.x)))),
                ("y2", Cell::Number(sch_mm(i64::from(line.end.y)))),
                ("length", Cell::Number(sch_mm(length.round() as i64))),
                ("net", net.map_or(Cell::Empty, |net| Cell::Text(net.clone()))),
            ];
            found.push(Candidate { distance: distance.map(|distance| distance * 100), uuid: line.uuid, part: None, net: None, row });
        }
    }
    Ok(found)
}

fn designator_of<'a>(symbol: &'a crate::sch::symbol::Symbol, path: &crate::sch::common::KiidPath) -> &'a str {
    symbol.instance(path).map_or_else(
        || symbol.fields.iter().find(|field| field.id == FieldId::Reference).map_or("", |field| field.text.text.as_str()),
        |instance| instance.reference.as_str(),
    )
}

pub(super) fn pins(engine: &Engine, names: &Names, query: &Query) -> Result<Vec<Candidate>, AxError> {
    let schematic = engine.design().schematic.as_ref().ok_or_else(AxError::no_schematic)?;
    let filter = sch_filter(engine, names, query)?;
    let nets = netlisted(engine, |netlist| netlist.design.pin_nets.get().cloned().unwrap_or_default())?;
    let reference = query.reference.as_deref().map(Glob);
    let name_glob = query.name.as_deref().map(Glob);
    let mut found = Vec::new();
    let mut seen_pins: std::collections::HashSet<(usize, String, String)> = std::collections::HashSet::new();
    for (sheet, path) in schematic.hierarchy.iter().enumerate() {
        let screen = &schematic.screens[path.screen].screen;
        for item in &screen.items {
            let SchItem::Symbol(symbol) = item else { continue };
            let designator = designator_of(symbol, &path.path);
            if designator.starts_with('#') && !query.reference.as_deref().is_some_and(|pattern| pattern.starts_with('#')) {
                continue;
            }
            let lib = screen.lib_symbols.get(&symbol.sch_symbol_library_name());
            for pin in &symbol.pins {
                let label = format!("{designator}.{}", pin.number);
                if reference.is_some_and(|glob| !glob.matches(designator) && !glob.matches(&label)) {
                    continue;
                }
                let lib_pin = pin.lib_pin.and_then(|index| lib.and_then(|lib| lib.items.get(index))).and_then(|item| match item {
                    LibItem::Pin(pin) => Some(pin),
                    _ => None,
                });
                if lib_pin.is_some_and(|lib_pin| lib_pin.unit != 0 && lib_pin.unit != symbol.unit) {
                    continue;
                }
                let shown_name = if !pin.alt.is_empty() {
                    pin.alt.clone()
                } else if let Some(lib_pin) = lib_pin {
                    if lib_pin.name == "~" { String::new() } else { lib_pin.name.clone() }
                } else {
                    pin.base_name.clone()
                };
                if name_glob.is_some_and(|glob| !glob.matches(&shown_name)) {
                    continue;
                }
                let net_name = nets.get(&(sheet, pin.uuid)).map_or("", |net| net.net.as_str());
                if !seen_pins.insert((sheet, label.clone(), net_name.to_owned())) {
                    continue;
                }
                if filter.net.as_ref().is_some_and(|glob| !net_matches(glob, net_name)) {
                    continue;
                }
                let local = lib_pin.map_or(V2::ZERO, |lib_pin| lib_pin.position);
                let pos = transform_coordinate(&symbol.transform, local) + symbol.position;
                let bbox = Box2I::by_corners(pos, pos);
                let Some(distance) = filter.keep(&bbox, |target| target.distance_box(&bbox)) else { continue };
                let electrical = match lib_pin {
                    Some(lib_pin) if !pin.alt.is_empty() => lib_pin.alternates.get(&pin.alt).map_or(PinType::Unspecified, |alt| alt.kind),
                    Some(lib_pin) => lib_pin.kind,
                    None => PinType::Unspecified,
                };
                let row = vec![
                    ("pin", Cell::Text(label)),
                    ("name", Cell::Text(shown_name)),
                    ("net", Cell::Text(net_name.to_owned())),
                    ("type", Cell::Text(pin_type_token(electrical).to_owned())),
                    ("ref", Cell::Text(designator.to_owned())),
                    ("number", Cell::Text(pin.number.clone())),
                    ("x", Cell::Number(sch_mm(i64::from(pos.x)))),
                    ("y", Cell::Number(sch_mm(i64::from(pos.y)))),
                    ("sheet", Cell::Text(names.sheet(sheet).to_owned())),
                    ("id", Cell::Text(pin.uuid.to_string())),
                    ("unit", Cell::Count(lib_pin.map_or(symbol.unit, |lib_pin| lib_pin.unit).max(0) as usize)),
                ];
                found.push(Candidate { distance: distance.map(|distance| distance * 100), uuid: pin.uuid, part: None, net: None, row });
            }
        }
    }
    Ok(found)
}

pub(super) fn labels(engine: &Engine, names: &Names, query: &Query) -> Result<Vec<Candidate>, AxError> {
    let schematic = engine.design().schematic.as_ref().ok_or_else(AxError::no_schematic)?;
    let filter = sch_filter(engine, names, query)?;
    let mut found = Vec::new();
    for (sheet, path) in schematic.hierarchy.iter().enumerate() {
        for item in &schematic.screens[path.screen].screen.items {
            let SchItem::Label(label) = item else { continue };
            if filter.net.as_ref().is_some_and(|glob| !glob.matches(&label.text.text)) {
                continue;
            }
            let pos = label.text.pos;
            let bbox = Box2I::by_corners(pos, pos);
            let Some(distance) = filter.keep(&bbox, |target| target.distance_box(&bbox)) else { continue };
            let (scope, net_name) = match label.kind {
                LabelKind::Local => ("local", label.text.text.clone()),
                LabelKind::Global => ("global", label.text.text.clone()),
                LabelKind::Hierarchical => ("hier", label.text.text.clone()),
                LabelKind::Directive => ("directive", String::new()),
            };
            let row = vec![
                ("text", Cell::Text(label.text.text.clone())),
                ("scope", Cell::Text(scope.to_owned())),
                ("sheet", Cell::Text(names.sheet(sheet).to_owned())),
                ("x", Cell::Number(sch_mm(i64::from(pos.x)))),
                ("y", Cell::Number(sch_mm(i64::from(pos.y)))),
                ("net", Cell::Text(net_name)),
                ("id", Cell::Text(label.uuid.to_string())),
            ];
            found.push(Candidate { distance: distance.map(|distance| distance * 100), uuid: label.uuid, part: None, net: None, row });
        }
    }
    Ok(found)
}

pub(super) fn sheets(engine: &Engine, names: &Names, _query: &Query) -> Result<Vec<Candidate>, AxError> {
    let schematic = engine.design().schematic.as_ref().ok_or_else(AxError::no_schematic)?;
    let mut found = Vec::new();
    for (sheet, path) in schematic.hierarchy.iter().enumerate() {
        let screen = &schematic.screens[path.screen].screen;
        let mut parts = 0;
        let mut labels = 0;
        for item in &screen.items {
            match item {
                SchItem::Symbol(symbol) if !designator_of(symbol, &path.path).starts_with('#') => parts += 1,
                SchItem::Label(_) => labels += 1,
                _ => {}
            }
        }
        let file = schematic.screens[path.screen].file.file_name().map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        let row = vec![
            ("sheet", Cell::Text(names.sheet(sheet).to_owned())),
            ("page", Cell::Text(if path.page_number.is_empty() { path.virtual_page_number.to_string() } else { path.page_number.clone() })),
            ("file", Cell::Text(file)),
            ("parts", Cell::Count(parts)),
            ("labels", Cell::Count(labels)),
            ("id", Cell::Text(screen.uuid.to_string())),
        ];
        found.push(Candidate { distance: None, uuid: screen.uuid, part: None, net: None, row });
    }
    Ok(found)
}

struct FieldRow<'a> {
    uuid: Kiid,
    reference: &'a str,
    field: &'a str,
    text: &'a str,
    sheet: &'a str,
    at: [f64; 2],
    layer: Option<PcbLayerId>,
    shown: bool,
}

pub(super) fn field_rows(engine: &Engine, names: &Names, query: &Query) -> Result<Vec<Candidate>, AxError> {
    let design = engine.design();
    let text_board = if query.kind == Some(super::find::Kind::Text) {
        Some(design.board.as_ref().ok_or_else(AxError::no_board)?.1.as_ref())
    } else {
        None
    };
    let layer = text_board.zip(query.layer.as_deref()).map(|(board, name)| super::names::layer(board, name)).transpose()?;
    if design.board.is_none() && design.schematic.is_none() {
        return Err(AxError::no_schematic());
    }
    let reference = query.reference.as_deref().map(Glob);
    let text_glob = query.text.as_deref().map(Glob);
    let field_glob = query.field.as_deref().map(Glob);
    let mut found = Vec::new();
    let mut push = |held: FieldRow| {
        if layer.is_some() && layer != held.layer {
            return;
        }
        if reference.is_some_and(|glob| !glob.matches(held.reference)) || text_glob.is_some_and(|glob| !glob.matches(held.text)) || field_glob.is_some_and(|glob| !glob.matches(held.field)) {
            return;
        }
        let row = vec![
            ("on", Cell::Text(if held.layer.is_some() { "board" } else { "schematic" }.to_owned())),
            ("ref", Cell::Text(held.reference.to_owned())),
            ("field", Cell::Text(held.field.to_owned())),
            ("text", Cell::Text(held.text.to_owned())),
            ("sheet", Cell::Text(held.sheet.to_owned())),
            ("shown", Cell::Flag(held.shown)),
            ("x", Cell::Number(held.at[0])),
            ("y", Cell::Number(held.at[1])),
            ("id", Cell::Text(held.uuid.to_string())),
            ("layer", held.layer.map_or(Cell::Empty, |layer| Cell::Text(layer.standard_name()))),
        ];
        found.push(Candidate { distance: None, uuid: held.uuid, part: None, net: None, row });
    };
    if let Some(board) = text_board {
        for drawing in &board.drawings {
            board_text(drawing, "", "", &mut push);
        }
        return Ok(found);
    }
    if let Some(schematic) = &design.schematic {
        let at = |pos: V2| [sch_mm(i64::from(pos.x)), sch_mm(i64::from(pos.y))];
        for (sheet, path) in schematic.hierarchy.iter().enumerate() {
            let sheet = names.sheet(sheet);
            for item in &schematic.screens[path.screen].screen.items {
                match item {
                    SchItem::Symbol(symbol) => {
                        let designator = designator_of(symbol, &path.path);
                        for field in &symbol.fields {
                            push(FieldRow { uuid: symbol.uuid, reference: designator, field: &field.display_name(), text: &field.text.text, sheet, at: at(field.text.pos), layer: None, shown: field.text.visible });
                        }
                    }
                    SchItem::Text(note) => push(FieldRow { uuid: note.uuid, reference: "", field: "note", text: &note.text.text, sheet, at: at(note.text.pos), layer: None, shown: note.text.visible }),
                    SchItem::TextBox(note) => push(FieldRow { uuid: note.uuid, reference: "", field: "note", text: &note.text.text, sheet, at: at(note.text.pos), layer: None, shown: note.text.visible }),
                    _ => {}
                }
            }
        }
    }
    if let Some((_, board)) = &design.board {
        board_fields(board, &mut push);
    }
    Ok(found)
}

fn board_fields(board: &Board, push: &mut impl FnMut(FieldRow)) {
    for footprint in &board.footprints {
        let (reference, sheet) = (footprint.reference(), footprint.sheetname.as_str());
        for field in &footprint.fields {
            let text = &field.text;
            push(FieldRow { uuid: footprint.uuid, reference, field: &field.name(), text: &text.base.text, sheet, at: board_at(text.base.pos), layer: Some(text.layer), shown: text.base.visible });
        }
        for drawing in &footprint.drawings {
            board_text(drawing, reference, sheet, push);
        }
    }
    for drawing in &board.drawings {
        board_text(drawing, "", "", push);
    }
}

fn board_at(pos: V2) -> [f64; 2] {
    [mm(pos.x.into()), mm(pos.y.into())]
}

fn board_text(drawing: &Drawing, reference: &str, sheet: &str, push: &mut impl FnMut(FieldRow)) {
    let (uuid, text, pos, layer, shown) = match drawing {
        Drawing::Text(held) => (held.uuid, &held.base.text, held.base.pos, held.layer, held.base.visible),
        Drawing::TextBox(held) => (held.uuid, &held.text.text, held.shape.start, held.layer, held.text.visible),
        _ => return,
    };
    push(FieldRow { uuid, reference, field: "text", text, sheet, at: board_at(pos), layer: Some(layer), shown });
}
