use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use serde::Serialize;
use serde_json::{Value, json};

use crate::core::pcb_footprint_fields::plan_field_patches;
use crate::core::{Applied, ArgDef, ArgKind, Author, BatchError, BoardItems, Call, CommandError, Diff, DocId, Engine, ItemChange, Transaction, describe, find_command, find_query, Named, RunUndoError};
use crate::geom::box2::Box2I;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::expr::item::{ItemId, each_item};
use crate::sch::screen::SchItem;

use super::error::{AxError, Fault};
use super::find::hull;
use super::names::{Names, lone_box, design_uuid_name, id_of, item_name, sch_instance_name, uuid_name};
use super::reference::unknown_name;
use super::units::{Measure, SCH_NM, length, measure, raw_integer};
use super::{Hint, mm, nm_of};

const BOARD_FAMILIES: [&str; 8] = ["board", "board_item", "footprint", "footprint_item", "zone", "route", "pcb", "drc"];
const SCHEMATIC_FAMILIES: [&str; 14] = ["schematic", "sch", "sch_item", "symbol", "sheet", "sheet_pin", "wire", "bus", "label", "annotation", "pin", "erc", "text", "field"];
const TOUCHED_MARGIN_NM: i32 = 500_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Board,
    Schematic,
    Either,
}

fn side_of(command: &str) -> Side {
    let family = command.split('.').next().unwrap_or_default();
    if BOARD_FAMILIES.contains(&family) {
        Side::Board
    } else if SCHEMATIC_FAMILIES.contains(&family) {
        Side::Schematic
    } else {
        Side::Either
    }
}

pub fn resolve(engine: &Engine, names: &Names, calls: &[Call]) -> Result<Vec<Call>, AxError> {
    calls
        .iter()
        .enumerate()
        .map(|(index, call)| {
            let Some(def) = find_command(&call.command) else {
                return Err(at_call(
                    unknown_name(AxError::new(Fault::NotFound, Some(&call.command), "no engine command has this name", ""), &call.command, "command"),
                    index,
                    &call.command,
                ));
            };
            let side = side_of(&call.command);
            let args = whole_lengths(def.name, def.args, side, &spelled(def.args, &call.args))
                .and_then(|args| resolve_args(engine, names, def.name, def.args, side, side, &args))
                .and_then(|args| nested_lengths(&call.command, args))
                .and_then(|args| patched_footprints(engine, names, &call.command, args))
                .map_err(|error| at_call(error, index, &call.command))?;
            Ok(Call { command: call.command.clone(), args })
        })
        .collect()
}

pub fn resolve_query(engine: &Engine, names: &Names, name: &str, args: &Value) -> Result<Value, AxError> {
    let Some(def) = find_query(name) else {
        return Err(unknown_name(AxError::new(Fault::NotFound, Some(name), "no engine query has this name", ""), name, "query"));
    };
    let side = side_of(name);
    let args = whole_lengths(def.name, def.args, side, &spelled(def.args, args))?;
    let scope = args.get("document").and_then(Value::as_str).filter(|_| side == Side::Either).and_then(|name| engine.design().document(name).ok());
    let ids_side = match scope {
        Some(DocId::Screen(_)) => Side::Schematic,
        Some(DocId::Board) => Side::Board,
        _ => side,
    };
    resolve_args(engine, names, def.name, def.args, side, ids_side, &args)
}

const SAME_ARGUMENT: [(&str, &str); 4] = [("ids", "id"), ("ids", "selection"), ("selection", "ids"), ("id", "ids")];

fn spelled(defs: &[ArgDef], given: &Value) -> Value {
    let mut args = given.clone();
    let Value::Object(map) = &mut args else { return args };
    let takes = |name: &str| defs.iter().find(|def| def.name == name);
    for (wanted, written) in SAME_ARGUMENT {
        let Some(def) = takes(wanted) else { continue };
        if takes(written).is_some() || map.contains_key(wanted) {
            continue;
        }
        let value = match (def.kind, map.get(written)) {
            (ArgKind::Ids, Some(Value::String(one))) => Value::Array(vec![Value::String(one.clone())]),
            (ArgKind::Ids, Some(Value::Array(many))) => Value::Array(many.clone()),
            (ArgKind::Id, Some(Value::String(one))) => Value::String(one.clone()),
            (ArgKind::Id, Some(Value::Array(many))) if many.len() == 1 => many[0].clone(),
            _ => continue,
        };
        map.remove(written);
        map.insert(wanted.to_owned(), value);
    }
    args
}

fn whole_lengths(operation: &str, defs: &[ArgDef], side: Side, given: &Value) -> Result<Value, AxError> {
    let Value::Object(given) = given else { return Ok(given.clone()) };
    let mut args = given.clone();
    for arg in defs {
        let unit = measure(operation, arg);
        let is_length = unit == Measure::Mm || matches!(arg.kind, ArgKind::Integer | ArgKind::Length | ArgKind::Point | ArgKind::Points | ArgKind::Box | ArgKind::Anchor | ArgKind::Anchors);
        if unit == Measure::Raw {
            continue;
        }
        if let (true, Some(value)) = (is_length, args.get_mut(arg.name)) {
            *value = whole_length(value, arg.name, side != Side::Schematic)?;
        }
    }
    Ok(Value::Object(args))
}

fn whole_length(value: &Value, name: &str, guard: bool) -> Result<Value, AxError> {
    let in_mm = |number: &str| format!("write mm({number}) in a script, or \"{number}mm\"");
    let under_micrometre = |nm: i64| {
        AxError::argument(
            name,
            format!("{nm} nm is under a micrometre: a plain number here is nanometres"),
            format!("did you mean mm({nm})? that is {}nm; write mm({nm}) in a script, or \"{nm}mm\"", nm * 1_000_000),
        )
    };
    match value {
        Value::Number(number) => {
            let whole = number.as_i64().or_else(|| number.as_f64().filter(|float| float.fract() == 0.0 && float.abs() < 1e15).map(|float| float as i64));
            match whole {
                Some(nm) if guard && nm != 0 && nm.abs() < 1000 => Err(under_micrometre(nm)),
                Some(nm) => Ok(Value::String(format!("{nm}nm"))),
                None => Err(AxError::argument(name, format!("{number} is not a whole number of nanometres"), in_mm(&number.to_string()))),
            }
        }
        Value::String(text) if text.trim().parse::<f64>().is_ok() => Err(AxError::argument(name, format!("{text:?} has no unit"), in_mm(text.trim()))),
        Value::Array(items) => items.iter().map(|item| whole_length(item, name, guard)).collect::<Result<Vec<_>, _>>().map(Value::Array),
        _ => Ok(value.clone()),
    }
}

pub const NESTED_SCHEMATIC_LENGTHS: [(&str, &str, [&str; 2]); 1] = [("net_classes.merge", "classes", ["wire_width", "bus_width"])];

fn nested_lengths(command: &str, mut args: Value) -> Result<Value, AxError> {
    for (_, arg, fields) in NESTED_SCHEMATIC_LENGTHS.iter().filter(|(name, ..)| *name == command) {
        let Some(Value::Array(entries)) = args.get_mut(*arg) else { continue };
        for entry in entries.iter_mut().filter_map(Value::as_object_mut) {
            for field in fields {
                if let Some(value) = entry.get_mut(*field)
                    && let Some(units) = length(Measure::Sch, field, &whole_length(value, field, false)?)?
                {
                    *value = units;
                }
            }
        }
    }
    Ok(args)
}

fn patched_footprints(engine: &Engine, names: &Names, command: &str, mut args: Value) -> Result<Value, AxError> {
    if command != "board.patch_fields" {
        return Ok(args);
    }
    let Some(Value::Array(changes)) = args.get_mut("changes") else { return Ok(args) };
    let mut unnamed: Vec<(String, AxError)> = Vec::new();
    for (index, change) in changes.iter_mut().enumerate() {
        let Some(target) = change.get_mut("footprint") else { continue };
        let Some(name) = target.as_str() else { continue };
        match footprint_named(engine, names, name) {
            Ok(uuid) => *target = Value::String(uuid.to_string()),
            Err(error) => unnamed.push((format!("changes[{index}].footprint"), error)),
        }
    }
    if unnamed.is_empty() {
        return Ok(args);
    }
    let others = engine.design().board.as_ref().and_then(|_| plan_field_patches(engine.design(), &args["changes"]).err()).unwrap_or_default();
    let others: Vec<String> = others
        .into_iter()
        .filter(|problem| !unnamed.iter().any(|(named, _)| named == &problem.path))
        .map(|problem| format!("{}: {}", problem.path, problem.said))
        .collect();
    if others.is_empty() && unnamed.len() == 1 {
        let (path, mut error) = unnamed.remove(0);
        error.cause = format!("{path}: {} ({})", error.cause, error.target.as_deref().unwrap_or("unknown target"));
        return Err(error);
    }
    let listed: Vec<String> = unnamed.iter().map(|(path, error)| format!("{path}: {}; {}", error.cause, error.hint)).chain(others).collect();
    Err(AxError::argument("changes", listed.join("; "), "nothing changed; correct every entry and send the whole list again"))
}

fn footprint_named(engine: &Engine, names: &Names, name: &str) -> Result<Kiid, AxError> {
    if name.starts_with("sch:") {
        return Err(AxError::argument(name, "sch: names a schematic symbol, and this changes a field of a board footprint", "write pcb:REF"));
    }
    let name = name.strip_prefix("pcb:").unwrap_or(name);
    if let Some(uuid) = super::handles::lookup(engine, name)?.or_else(|| id_of(name)) {
        return Ok(uuid);
    }
    let (_, board) = engine.design().board.as_ref().ok_or_else(AxError::no_board)?;
    Ok(board.footprints[names.part(name)? as usize].uuid)
}

pub fn answer(name: &str, args: &Value, mut value: Value) -> Value {
    let page = args.get("page").and_then(Value::as_str).filter(|_| name == "setup");
    let Some(set) = page.and_then(|page| find_command(&format!("{page}.set"))) else { return value };
    for arg in set.args.iter().filter(|arg| arg.kind == ArgKind::Integer && measure(set.name, arg) == Measure::Sch) {
        if let Some(field) = value.get_mut(arg.name)
            && let Some(units) = field.as_i64()
        {
            *field = Value::from(units * SCH_NM);
        }
    }
    value
}

fn at_call(mut error: AxError, index: usize, command: &str) -> AxError {
    error.cause = format!("Step {index} ({command}) failed: {}", error.cause);
    error
}

fn resolve_args(engine: &Engine, names: &Names, operation: &str, defs: &[ArgDef], side: Side, ids_side: Side, given: &Value) -> Result<Value, AxError> {
    let Value::Object(given) = given else { return Ok(given.clone()) };
    let mut args = given.clone();
    for arg in defs {
        let Some(value) = args.get_mut(arg.name) else { continue };
        let resolved = match arg.kind {
            ArgKind::Id => match value.as_str() {
                Some(name) => match ids_of(engine, names, name, ids_side)?.as_slice() {
                    [one] => Some(Value::String(one.to_string())),
                    many => {
                        let choices: Vec<String> = many.iter().take(LISTED_CHANGES).map(|id| format!("id:{id}")).collect();
                        return Err(AxError::new(
                            Fault::Ambiguous,
                            Some(name),
                            format!("the name stands for {} items and `{}` takes one", many.len(), arg.name),
                            format!("pass one of {}", choices.join(", ")),
                        )
                        .choices(choices));
                    }
                },
                None => None,
            },
            ArgKind::Ids => match value.as_array() {
                Some(list) => {
                    let mut ids = Vec::new();
                    for item in list {
                        match item.as_str() {
                            Some(text) => ids.extend(ids_of(engine, names, text, ids_side)?.into_iter().map(|id| Value::String(id.to_string()))),
                            None => ids.push(item.clone()),
                        }
                    }
                    Some(Value::Array(ids))
                }
                None => None,
            },
            ArgKind::Integer | ArgKind::Length | ArgKind::Point | ArgKind::Points | ArgKind::Box | ArgKind::Anchor | ArgKind::Anchors => match measure(operation, arg) {
                Measure::Raw if matches!(arg.kind, ArgKind::Integer | ArgKind::Length) => raw_integer(arg.name, value)?,
                Measure::Raw => None,
                unit => anchored_length(engine, names, side, unit, arg.name, value)?,
            },
            ArgKind::Text if arg.name == "net" => match value.as_str() {
                Some(text) => names.net(text).ok().and_then(|code| engine.design().board.as_ref().map(|(_, board)| Value::String(board.net_name(code).to_owned()))),
                None => None,
            },
            ArgKind::Json | ArgKind::Number if measure(operation, arg) == Measure::Mm => length(Measure::Mm, arg.name, value)?,
            _ => None,
        };
        if let Some(resolved) = resolved {
            *value = resolved;
        }
    }
    if defs.iter().any(|arg| arg.name == "page") && !args.contains_key("page") {
        let named = defs.iter().filter(|arg| arg.kind == ArgKind::Id).find_map(|arg| given.get(arg.name).and_then(Value::as_str));
        if let Some(page) = named.and_then(|name| instance_page(engine, names, name, side)) {
            args.insert("page".to_owned(), Value::String(page));
        }
    }
    Ok(Value::Object(args))
}

fn instance_page(engine: &Engine, names: &Names, name: &str, side: Side) -> Option<String> {
    let reference = name.strip_prefix("sch:").unwrap_or(name);
    if side != Side::Schematic && !name.starts_with("sch:") || !names.is_symbol(reference) {
        return None;
    }
    let schematic = engine.design().schematic.as_ref()?;
    let mut paths = names.symbols(reference).ok()?.iter().map(|at| schematic.hierarchy[at.sheet].path.as_string());
    let path = paths.next()?;
    paths.all(|other| other == path).then_some(path)
}

fn pad_anchor(text: &str) -> Option<String> {
    let (reference, pin) = text.rsplit_once('.')?;
    (nm_of(text).is_none() && reference.starts_with(|c: char| c.is_alphabetic()) && !pin.is_empty()).then(|| format!("{reference}:{pin}"))
}

fn board_pad(engine: &Engine, names: &Names, text: &str) -> Result<Option<String>, AxError> {
    let Some((_, board)) = engine.design().board.as_ref() else { return Ok(None) };
    let named = match text.strip_prefix("id:") {
        Some(rest) => rest.find(['.', ':']).map(|at| (&text[..3 + at], &rest[at + 1..])),
        None => text.rsplit_once(':').or_else(|| pad_anchor(text).and(text.rsplit_once('.'))),
    };
    let Some((part, pin)) = named.filter(|(_, pin)| !pin.is_empty()) else { return Ok(None) };
    let index = names.part(part).map_err(|error| match error.choices.first() {
        Some(first) => AxError { hint: format!("name the pad on one of them as id:UUID.{pin}, such as \"{first}.{pin}\""), ..error },
        None => error,
    })?;
    Ok(Some(format!("{}:{pin}", board.footprints[index as usize].uuid)))
}

fn anchored_length(engine: &Engine, names: &Names, side: Side, unit: Measure, name: &str, value: &Value) -> Result<Option<Value>, AxError> {
    if let (Value::String(text), Side::Board) = (value, side)
        && let Some(pad) = board_pad(engine, names, text)?
    {
        return Ok(Some(Value::String(pad)));
    }
    match value {
        Value::String(text) if text.contains(':') => Ok(None),
        Value::String(text) if pad_anchor(text).is_some() => Ok(pad_anchor(text).map(Value::String)),
        Value::Array(items) if items.iter().any(Value::is_string) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(anchored_length(engine, names, side, unit, name, item)?.unwrap_or_else(|| item.clone()));
            }
            Ok(Some(Value::Array(out)))
        }
        value => length(unit, name, value),
    }
}

fn ids_of(engine: &Engine, names: &Names, name: &str, side: Side) -> Result<Vec<Kiid>, AxError> {
    let ids = named_ids(engine, names, name, side)?;
    let Some((_, board)) = &engine.design().board else { return Ok(ids) };
    let items = engine.board_items();
    match ids.iter().find(|id| !items.sharing(id).is_empty()) {
        None => Ok(ids),
        Some(id) => {
            let holders: Vec<String> = items.sharing(id).iter().map(|&item| super::names::item_name(board, item)).collect();
            Err(AxError::new(
                Fault::Ambiguous,
                Some(name),
                format!("{} items of the board share the id {id} ({}), and a command reaches an item by its id", holders.len(), holders.join(", ")),
                "give each item its own id with board.repair_board, then edit by name again",
            )
            .then(Hint::new("edit", "give the items that share an id their own ids").arg("calls", json!([{ "command": "board.repair_board", "args": {} }]))))
        }
    }
}

fn named_ids(engine: &Engine, names: &Names, name: &str, side: Side) -> Result<Vec<Kiid>, AxError> {
    let name = &*names.dotted(name);
    let design = engine.design();
    let (explicit, side, name) = match name.split_once(':') {
        Some(("pcb", rest)) => (true, Side::Board, rest),
        Some(("sch", rest)) => (true, Side::Schematic, rest),
        _ => (false, side, name),
    };
    let by_id = super::handles::lookup(engine, name)?.or_else(|| id_of(name));
    if let Some(uuid) = by_id {
        let on_board = || design.board.is_some() && engine.board_item(&uuid).is_some();
        if explicit && on_board() != (side == Side::Board) {
            let (wanted, other) = if side == Side::Board { ("board", "sch:") } else { ("schematic", "pcb:") };
            return Err(AxError::new(Fault::NotFound, Some(name), format!("no item of the {wanted} has this id"), format!("drop the prefix, or write {other} for the other editor")));
        }
        return Ok(vec![uuid]);
    }
    let (reference, pad) = match name.rsplit_once('.') {
        Some((reference, pad)) if !names.is_part(name) && !names.is_symbol(name) && !pad.is_empty() => (reference, Some(pad)),
        _ => (name, None),
    };
    let on_board = design.board.is_some() && names.is_part(reference);
    let on_sheet = names.is_symbol(reference);
    let side = match side {
        Side::Either if on_board => Side::Board,
        Side::Either if on_sheet => Side::Schematic,
        Side::Either => Side::Board,
        side => side,
    };
    match (side, pad) {
        (Side::Schematic, pad) => {
            let schematic = design.schematic.as_ref().ok_or_else(AxError::no_schematic)?;
            let mut ids = Vec::new();
            for at in names.symbols(reference)? {
                let SchItem::Symbol(symbol) = &schematic.screens[at.screen].screen.items[at.item] else { unreachable!("the index names a symbol") };
                match pad {
                    Some(number) => ids.extend(symbol.pins.iter().filter(|pin| pin.number == number).map(|pin| pin.uuid)),
                    None => ids.push(symbol.uuid),
                }
            }
            ids.sort();
            ids.dedup();
            if ids.is_empty() {
                return Err(AxError::new(Fault::NotFound, Some(name), format!("{reference} has no pin {}", pad.unwrap_or_default()), "its summary lists its pins").then(Hint::new("summary", "its pins").arg("of", reference)));
            }
            Ok(ids)
        }
        (_, None) => {
            let board = design.board.as_ref().map(|(_, board)| board).ok_or_else(AxError::no_board)?;
            if !names.is_part(reference) && names.is_net(reference) {
                return Err(AxError::argument(reference, "a net is not an item that a command takes", "pass the ids of its tracks, which find lists").then(Hint::new("find", "the tracks of the net").arg("kind", "track").arg("net", reference).arg("fields", json!(["id"]))));
            }
            Ok(vec![board.footprints[names.part(reference)? as usize].uuid])
        }
        (_, Some(_)) => {
            let board = design.board.as_ref().map(|(_, board)| board).ok_or_else(AxError::no_board)?;
            let (footprint, pads) = names.pads(board, name)?;
            Ok(pads.into_iter().map(|pad| board.footprints[footprint as usize].pads[pad as usize].uuid).collect())
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Edited {
    pub revision: u64,
    pub applied: bool,
    pub description: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    pub added: usize,
    pub changed: usize,
    pub removed: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unrouted: Option<Unrouted>,
    pub items: Vec<Changed>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub output: Vec<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub steps: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stopped_at: Option<String>,
    #[serde(skip)]
    pub next: Vec<Hint>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Unrouted {
    pub before: usize,
    pub after: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct Changed {
    pub change: &'static str,
    pub item: String,
    pub kind: &'static str,
}

pub const LISTED_CHANGES: usize = 20;

struct Before {
    board: Option<Arc<Board>>,
    items: Option<Arc<BoardItems>>,
    names: Arc<Names>,
    unrouted: Option<usize>,
}

impl Before {
    fn of(engine: &Engine) -> Before {
        let board = engine.design().board.as_ref().map(|(_, board)| board.clone());
        let items = board.as_ref().map(|_| engine.board_items());
        let unrouted = engine.design().connectivity().map(|connectivity| connectivity.unconnected_count(false));
        Before { board, items, names: engine.ax().names, unrouted }
    }
}

fn item_box(board: &Board, names: &Names, items: &BoardItems, id: &str) -> Option<Box2I> {
    names.item_box(board, *items.get(&Kiid::parse(id)?)?)
}

fn touched(before: &Before, engine: &Engine, diff: &Diff) -> Option<Box2I> {
    let mut boxes = Vec::new();
    if let (Some(board), Some(items)) = (&before.board, &before.items) {
        boxes.extend(diff.modified.iter().chain(&diff.removed).filter_map(|change| item_box(board, &before.names, items, &change.id)));
    }
    if let Some((_, board)) = &engine.design().board {
        let items = engine.board_items();
        let names = engine.ax().names;
        boxes.extend(diff.modified.iter().chain(&diff.added).filter_map(|change| item_box(board, &names, &items, &change.id)));
    }
    Some(hull(boxes.into_iter())?.inflated_by(TOUCHED_MARGIN_NM))
}

pub fn touched_box(old: &Board, engine: &Engine, diff: &Diff) -> Option<Box2I> {
    let (_, board) = engine.design().board.as_ref()?;
    let items = named_items(board, diff.modified.iter().chain(&diff.added));
    let names = engine.ax().names;
    let gone: HashSet<Kiid> = diff.modified.iter().chain(&diff.removed).filter_map(|change| Kiid::parse(&change.id)).collect();
    let mut boxes = Vec::new();
    if !gone.is_empty() {
        each_item(old, &mut |item| {
            if gone.contains(&item.uuid(old)) {
                boxes.extend(lone_box(old, item));
            }
        });
    }
    boxes.extend(diff.modified.iter().chain(&diff.added).filter_map(|change| names.item_box(board, *items.get(&Kiid::parse(&change.id)?)?)));
    Some(hull(boxes.into_iter())?.inflated_by(TOUCHED_MARGIN_NM))
}

fn box_json(area: Box2I) -> Value {
    json!([mm(area.left().into()), mm(area.top().into()), mm(area.right().into()), mm(area.bottom().into())])
}

fn instance_pages(calls: &[Call]) -> HashMap<Kiid, String> {
    let mut pages = HashMap::new();
    for call in calls {
        let Some(page) = call.args.get("page").and_then(Value::as_str).filter(|page| page.starts_with('/')) else { continue };
        let ids = call.args.get("id").into_iter().chain(call.args.get("ids").and_then(Value::as_array).into_iter().flatten());
        pages.extend(ids.filter_map(Value::as_str).filter_map(Kiid::parse).map(|uuid| (uuid, page.to_owned())));
    }
    pages
}

fn instance_name(engine: &Engine, pages: &HashMap<Kiid, String>, uuid: Kiid) -> Option<String> {
    sch_instance_name(engine.design().schematic.as_ref()?, uuid, pages.get(&uuid)?)
}

pub fn edit(engine: &mut Engine, names: &Names, calls: &[Call], preview: bool, author: Author) -> Result<Edited, AxError> {
    let resolved = resolve(engine, names, calls)?;
    let label = describe(&resolved);
    let before = Before::of(engine);
    if preview {
        let named = Expected::of(Named::of(&resolved));
        let (diff, (seen, unrouted, warnings)) = engine
            .preview_batch_with(&resolved, |design, diff| {
                let listed = diff.added.iter().chain(&diff.modified).take(LISTED_CHANGES);
                let seen = listed.filter_map(|item| Kiid::parse(&item.id).map(|uuid| (item.id.clone(), design_uuid_name(design, uuid)))).collect::<HashMap<String, String>>();
                let warnings = match (&before.board, &before.items, &design.board) {
                    (Some(old), Some(old_items), Some((_, board))) => {
                        let now = modified_items(board, diff);
                        renet_lines(old, |uuid| old_items.get(uuid).copied(), board, |uuid| now.get(uuid).copied(), diff, &named)
                    }
                    _ => Vec::new(),
                };
                (seen, design.connectivity().map(|connectivity| connectivity.unconnected_count(false)), warnings)
            })
            .map_err(batch_error)?;
        let pages = instance_pages(&resolved);
        let name = |id: &str| {
            let uuid = Kiid::parse(id);
            uuid.and_then(|uuid| instance_name(engine, &pages, uuid)).or_else(|| seen.get(id).cloned()).or_else(|| uuid.map(|uuid| uuid_name(engine, uuid))).unwrap_or_else(|| id.to_owned())
        };
        let mut edited = edited(engine.revision(), false, label, &diff, Vec::new(), name);
        edited.warnings = warnings;
        edited.unrouted = before.unrouted.zip(unrouted).map(|(before, after)| Unrouted { before, after });
        if !diff.is_empty() {
            edited.next.push(Hint::new("edit", "apply the same calls").arg("calls", serde_json::to_value(calls).expect("calls serialize")));
        }
        return Ok(edited);
    }
    applied(engine, before, resolved, label, author).map(|(edited, _)| edited)
}

pub fn apply_resolved(engine: &mut Engine, resolved: Vec<Call>, author: Author) -> Result<(Edited, Applied), AxError> {
    let label = describe(&resolved);
    let before = Before::of(engine);
    applied(engine, before, resolved, label, author)
}

fn applied(engine: &mut Engine, before: Before, resolved: Vec<Call>, label: String, author: Author) -> Result<(Edited, Applied), AxError> {
    let named = Expected::of(Named::of(&resolved));
    let pages = instance_pages(&resolved);
    let named_before: HashMap<Kiid, String> = named.ids.iter().map(|&uuid| (uuid, instance_name(engine, &pages, uuid).unwrap_or_else(|| uuid_name(engine, uuid)))).collect();
    let applied = engine.apply(Transaction { label, author, calls: resolved }).map_err(batch_error)?;
    let name = |id: &str| match Kiid::parse(id) {
        Some(uuid) => named_before.get(&uuid).cloned().unwrap_or_else(|| uuid_name(engine, uuid)),
        None => id.to_owned(),
    };
    let mut edited = edited(applied.revision, true, applied.description.clone(), &applied.diff, applied.output.clone(), name);
    edited.warnings = renetted(&before, engine, &applied.diff, &named);
    after_change(&mut edited, &before, engine, &applied.diff);
    engine.ax().prepare_check();
    Ok((edited, applied))
}

pub fn net_warnings(old: &Board, engine: &Engine, diff: &Diff, calls: &[Call]) -> Vec<String> {
    let Some((_, board)) = &engine.design().board else { return Vec::new() };
    let (was, now) = (modified_items(old, diff), modified_items(board, diff));
    renet_lines(old, |uuid| was.get(uuid).copied(), board, |uuid| now.get(uuid).copied(), diff, &Expected::of(Named::of(calls)))
}

struct Expected {
    ids: HashSet<Kiid>,
    renets_connected: bool,
}

impl Expected {
    fn of(named: Named) -> Expected {
        Expected { ids: named.ids.into_iter().collect(), renets_connected: named.renets_connected }
    }

    fn covers(&self, uuid: &Kiid, item: ItemId) -> bool {
        self.ids.contains(uuid) || (self.renets_connected && matches!(item, ItemId::Track(_) | ItemId::Pad { .. }))
    }
}

fn renetted(before: &Before, engine: &Engine, diff: &Diff, named: &Expected) -> Vec<String> {
    let (Some(old), Some(old_items), Some((_, board))) = (&before.board, &before.items, &engine.design().board) else {
        return Vec::new();
    };
    let items = engine.board_items();
    renet_lines(old, |uuid| old_items.get(uuid).copied(), board, |uuid| items.get(uuid).copied(), diff, named)
}

fn modified_items(board: &Board, diff: &Diff) -> HashMap<Kiid, ItemId> {
    named_items(board, diff.modified.iter())
}

fn named_items<'a>(board: &Board, changes: impl Iterator<Item = &'a ItemChange>) -> HashMap<Kiid, ItemId> {
    let wanted: HashSet<Kiid> = changes.filter_map(|change| Kiid::parse(&change.id)).collect();
    let mut items = HashMap::new();
    if !wanted.is_empty() {
        each_item(board, &mut |item| {
            let uuid = item.uuid(board);
            if wanted.contains(&uuid) {
                items.entry(uuid).or_insert(item);
            }
        });
    }
    items
}

fn renet_lines(old: &Board, was_of: impl Fn(&Kiid) -> Option<ItemId>, board: &Board, now_of: impl Fn(&Kiid) -> Option<ItemId>, diff: &Diff, named: &Expected) -> Vec<String> {
    let changes: Vec<String> = diff
        .modified
        .iter()
        .filter_map(|change| {
            let uuid = Kiid::parse(&change.id)?;
            let (was, now) = (was_of(&uuid)?, now_of(&uuid)?);
            if named.covers(&uuid, was) {
                return None;
            }
            was.net(old)?;
            now.net(board)?;
            let (from, to) = (was.net_name(old), now.net_name(board));
            (from != to).then(|| format!("{} (id:{uuid}) changed net from {} to {}, though no call named it", item_name(old, was), net_or_none(&from), net_or_none(&to)))
        })
        .collect();
    let listed = changes.len().min(LISTED_CHANGES);
    let more = changes.len() - listed;
    let mut warnings: Vec<String> = changes.into_iter().take(listed).collect();
    if more > 0 {
        warnings.push(format!("and {more} more items changed net"));
    }
    warnings
}

fn net_or_none(name: &str) -> String {
    if name.is_empty() { "no net".to_owned() } else { super::names::shown_net(name).into_owned() }
}

fn after_change(edited: &mut Edited, before: &Before, engine: &Engine, diff: &Diff) {
    let unrouted = engine.design().connectivity().map(|connectivity| connectivity.unconnected_count(false));
    edited.unrouted = before.unrouted.zip(unrouted).map(|(before, after)| Unrouted { before, after });
    let board_changed = diff.added.iter().chain(&diff.modified).chain(&diff.removed).any(|change| Kiid::parse(&change.id).is_some_and(|uuid| engine.board_item(&uuid).is_some() || before.items.as_ref().is_some_and(|items| items.contains_key(&uuid))));
    let check = match touched(before, engine, diff) {
        Some(area) => Some(Hint::new("check", "DRC where the change was and is").arg("box", box_json(area))),
        None if board_changed => Some(Hint::new("check", "DRC on the whole board after the change")),
        None => None,
    };
    edited.next.retain(|hint| hint.tool != "check");
    if let Some(check) = check {
        edited.next.insert(0, check);
    }
    if edited.unrouted.is_some_and(|unrouted| unrouted.after > unrouted.before) {
        edited.next.insert(1.min(edited.next.len()), Hint::new("find", "the nets that lost a connection").arg("kind", "net").arg("fields", json!(["net", "unrouted"])));
    }
}

pub fn named(engine: &Engine, applied: &Applied) -> Edited {
    let name = |id: &str| Kiid::parse(id).map_or_else(|| id.to_owned(), |uuid| uuid_name(engine, uuid));
    edited(applied.revision, true, applied.description.clone(), &applied.diff, applied.output.clone(), name)
}

pub fn undo(engine: &mut Engine, redo: bool, only: Option<&Author>, legacy: bool) -> Result<(Edited, Applied), AxError> {
    if engine.view_only() {
        return Err(AxError::new(Fault::Refused, None, crate::core::VIEW_ONLY, "ask the user to turn View only off"));
    }
    let Some((label, author)) = engine.history_top(redo) else {
        return Err(match (redo, legacy) {
            (true, true) => AxError::new(Fault::Refused, None, "there is nothing to make again", "the undo tool takes a change back; undo with redo: true then makes it again"),
            (true, false) => AxError::new(Fault::Refused, None, "there is nothing to make again", "do {undo: \"redo\"} makes a change again; do {undo: \"undo\"} takes a change back"),
            (false, true) => AxError::new(Fault::Refused, None, "there is nothing to take back", "edit makes a change that the undo tool can take back"),
            (false, false) => AxError::new(Fault::Refused, None, "there is nothing to take back", "make a change first; do {undo: \"undo\"} then takes it back"),
        });
    };
    if let Some(only) = only
        && author != only
    {
        let who = match author {
            Author::Human => "the user".to_owned(),
            Author::Agent { name } => name.clone(),
        };
        return Err(AxError::new(Fault::Refused, None, format!("the last change, {label:?}, is by {who}, not by this agent"), "an attached agent takes back only its own changes; ask the user to take back theirs"));
    }
    let before = Before::of(engine);
    let named = Expected::of(engine.history_named(redo));
    let applied = if redo { engine.redo() } else { engine.undo() }.expect("the history has an entry on top");
    if let Some(only) = only {
        engine.credit_newest_edit(only.clone());
    }
    let mut edited = undone(engine, &applied, redo);
    edited.warnings = renetted(&before, engine, &applied.diff, &named);
    after_change(&mut edited, &before, engine, &applied.diff);
    engine.ax().prepare_check();
    Ok((edited, applied))
}

pub fn undo_run(engine: &mut Engine, to: Option<&str>) -> Result<(Edited, Applied), AxError> {
    let before = Before::of(engine);
    let taken = engine.undo_run(to).map_err(|error| {
        let refused = |cause: String, hint: &str| AxError::new(Fault::Refused, to, cause, hint);
        match error {
            RunUndoError::ViewOnly => refused(crate::core::VIEW_ONLY.to_owned(), "ask the user to turn View only off"),
            RunUndoError::Busy => refused("a plugin run is in progress".to_owned(), "wait for it or cancel it"),
            RunUndoError::Nothing => refused("there is nothing of this session's work to take back".to_owned(), "make a change first; kelvin.changes() lists what differs from the saved files"),
            RunUndoError::NotThisRuns { who, label } => refused(format!("the last change, {label:?}, is by {who}, and this session takes back only its own"), "ask the user to take back theirs first"),
            RunUndoError::NoCheckpoint(name) => refused(format!("the checkpoint {name:?} is not in the history; it was never made, or the changes after it were already taken back"), "do {undo: \"all\"} takes back the whole session"),
        }
    })?;
    let mut edited = undone(engine, &taken.applied, false);
    after_change(&mut edited, &before, engine, &taken.applied.diff);
    let files: Vec<String> = taken.past_save.iter().filter_map(|file| Some(file.file_name()?.to_string_lossy().into_owned())).collect();
    if !files.is_empty() {
        edited.warnings.push(format!("Undo went back past a save. Saving again would overwrite {}. Use do {{undo: \"redo\"}} to restore the changes.", files.join(", ")));
    }
    edited.steps = Some(taken.steps);
    edited.stopped_at = taken.stopped_at;
    engine.ax().prepare_check();
    Ok((edited, taken.applied))
}

pub fn undone(engine: &Engine, applied: &Applied, redo: bool) -> Edited {
    let mut edited = named(engine, applied);
    edited.next.retain(|hint| hint.tool != "undo");
    edited.next.push(if redo { Hint::new("undo", "take it back again") } else { Hint::new("undo", "make the change again").arg("redo", true) });
    edited
}

fn edited(revision: u64, applied: bool, description: String, diff: &Diff, output: Vec<Value>, name: impl Fn(&str) -> String) -> Edited {
    let named = |change: &'static str, item: &ItemChange| Changed { change, item: name(&item.id), kind: item.kind };
    let items: Vec<Changed> = diff
        .added
        .iter()
        .map(|item| named("added", item))
        .chain(diff.modified.iter().map(|item| named("changed", item)))
        .chain(diff.removed.iter().map(|item| named("removed", item)))
        .take(LISTED_CHANGES)
        .collect();
    let mut next = Vec::new();
    if applied && !diff.is_empty() {
        next.push(Hint::new("undo", "take the change back"));
    }
    Edited { revision, applied, description, warnings: Vec::new(), added: diff.added.len(), changed: diff.modified.len(), removed: diff.removed.len(), unrouted: None, items, output, steps: None, stopped_at: None, next }
}

pub fn batch_error(error: BatchError) -> AxError {
    let target = format!("calls[{}] {}", error.index, error.command);
    let refused = |hint: String| AxError::new(Fault::Refused, Some(&target), error.error.to_string(), format!("nothing changed; {hint}"));
    let mut reply = match &error.error {
        CommandError::UnknownCommand(name) if !crate::core::instead_of(name).is_empty() => refused("send what the cause names instead".to_owned()),
        CommandError::UnknownCommand(_) => unknown_name(refused(String::new()), &error.command, "command"),
        CommandError::Argument { name, .. } => refused(format!("`{name}` is wrong; search shows the arguments")).then(Hint::new("search", "the arguments of the command").arg("query", error.command.as_str()).arg("prose", true)),
        CommandError::Arguments(_) => refused("search shows the arguments".to_owned()).then(Hint::new("search", "the arguments of the command").arg("query", error.command.as_str()).arg("prose", true)),
        CommandError::UnknownItem(_) => refused("the id is not in the design; find lists items with their ids".to_owned()),
        CommandError::UnknownProperty(_) => refused("the item has no property of this name; the query item.properties lists the properties of an item".to_owned()),
        _ => refused("fix the call and send the batch again".to_owned()),
    };
    reply.detail = Some(Box::new(super::Detail::command(&error.error, &error.command)));
    reply
}
