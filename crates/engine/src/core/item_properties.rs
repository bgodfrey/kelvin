use serde_json::{Value as Json, json};

use crate::pcb::layer::{
    B_ADHES, B_CRTYD, B_CU, B_FAB, B_MASK, B_PASTE, B_SILKS, CMTS_USER, DWGS_USER, ECO1_USER, ECO2_USER, EDGE_CUTS, F_ADHES, F_CRTYD, F_CU,
    F_FAB, F_MASK, F_PASTE, F_SILKS, MARGIN, PcbLayerId, USER_1, copper_stack,
};
use crate::pcb::component_class::{ComponentClassSettings, combined_component_classes};
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::expr::ExprBoard;
use crate::pcb::net_settings::NetSettings;
use crate::pcb::track::BoardTrack;
use crate::project::project_file::ProjectFile;
use crate::properties::effects::{Effect, Sink};
use crate::properties::single::Surroundings;
use crate::properties::symbol_view::Owner;
use crate::sch::common::Color;
use crate::kiid::Kiid;
use crate::properties::walk::{walk_drawing, walk_footprint, walk_sch_item};
use crate::properties::{self, Choices, Cx, Display, ItemMut, ItemRef, LayerLimit, PropError, Property, Value, ValueKind};
use crate::sch::screen::SchItem;

use super::pcb_item::BoardItem;
use super::pcb_property;
use super::{CommandError, Design, DocId, Item};

pub fn holder(design: &Design, id: Kiid) -> Result<(DocId, Kiid), CommandError> {
    match design.find_one(id) {
        Ok((doc, _)) => Ok((doc, id)),
        Err(CommandError::InsideItem { parent, .. }) => design.find_one(parent).map(|(doc, _)| (doc, parent)),
        Err(error) => Err(error),
    }
}

fn surroundings(design: &Design, doc: DocId, item: &Item) -> Surroundings {
    match (doc, item) {
        (DocId::Screen(index), Item::Sch(_)) => {
            let path = design.schematic().hierarchy.iter().find(|path| path.screen == index).map(|path| path.path.clone()).unwrap_or_default();
            let part = match item {
                Item::Sch(SchItem::Symbol(symbol)) => design.lib_symbol(doc, &symbol.sch_symbol_library_name()),
                _ => None,
            };
            Surroundings::of_screen(part, path)
        }
        (DocId::Footprint(_), item) => {
            let board = crate::pcb::footprint_editor::holder_board(design.footprint(doc), None, &design.footprint_editor.settings);
            Surroundings::of_board(&board, Vec::new(), item.uuid())
        }
        (_, item) => Surroundings::of_board(design.pcb(), design.net_class_names(), item.uuid()),
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Target<'a> {
    pub id: Kiid,
    pub field: Option<&'a str>,
}

impl Target<'_> {
    fn hits(&self, item: &ItemRef) -> bool {
        match (self.field, item) {
            (Some(name), ItemRef::SchField(field)) => field.display_name().eq_ignore_ascii_case(name),
            (Some(_), _) => false,
            (None, item) => item.uuid() == Some(self.id),
        }
    }
}

fn with_target<R>(item: &mut Item, target: Target, around: &Surroundings, sink: &Sink, run: impl FnOnce(&mut ItemMut, &Cx) -> R) -> Option<R> {
    let cx_of = || Cx { effects: Some(sink), ..around.cx(Owner::default()) };
    let mut run = Some(run);
    let mut result = None;
    let mut visit = |mut found: ItemMut, cx: &Cx| {
        if result.is_none() && target.hits(&found.as_ref()) {
            result = run.take().map(|run| run(&mut found, cx));
        }
    };
    match item {
        Item::Board(BoardItem::Footprint(footprint)) => {
            let cx = cx_of();
            walk_footprint(&cx, around.locked(), footprint, &mut visit);
        }
        Item::Board(BoardItem::Drawing(item)) => {
            let cx = cx_of();
            walk_drawing(item, &cx, &mut visit);
        }
        Item::Board(board_item) => {
            let cx = cx_of();
            let found = match board_item {
                BoardItem::Track(BoardTrack::Track(i)) => ItemMut::Track(i),
                BoardItem::Track(BoardTrack::Via(i)) => ItemMut::Via(i),
                BoardItem::Zone(i) => ItemMut::Zone(i),
                BoardItem::Point(i) => ItemMut::Point(i),
                BoardItem::Group(i) => ItemMut::PcbGroup(i),
                BoardItem::Generator(i) => ItemMut::TuningPattern(i),
                BoardItem::Footprint(_) | BoardItem::Drawing(_) => unreachable!("matched above"),
            };
            visit(found, &cx);
        }
        Item::Sch(sch_item) => {
            let cx = cx_of();
            walk_sch_item(sch_item, around.part(), &cx, &mut visit);
        }
    }
    result
}

fn unit(doc: DocId) -> i64 {
    match doc {
        DocId::Screen(_) => 100,
        DocId::Board | DocId::Footprint(_) | DocId::SymbolLib(_) => 1,
        DocId::DrawingSheet => panic!("a drawing sheet has no integer units"),
    }
}

fn nanometres_per_unit(display: Display, doc: DocId) -> Option<i64> {
    match display {
        Display::Size | Display::Coord => Some(unit(doc)),
        Display::Area => Some(unit(doc) * unit(doc)),
        _ => None,
    }
}

fn unit_name(display: Display) -> &'static str {
    match display {
        Display::Size | Display::Coord => "nm",
        Display::Area => "nm2",
        Display::Degree => "deg",
        Display::Decidegree => "decideg",
        Display::Ratio => "ratio",
        Display::Time => "ps",
        Display::Default | Display::Net => "",
    }
}

fn type_name(kind: ValueKind) -> &'static str {
    match kind {
        ValueKind::Int | ValueKind::Long | ValueKind::Uint => "integer",
        ValueKind::Double => "number",
        ValueKind::Bool => "boolean",
        ValueKind::Str => "string",
        ValueKind::Enum(_) => "enum",
        ValueKind::Color => "color",
        ValueKind::Angle => "angle",
        ValueKind::OptInt => "integer or null",
        ValueKind::OptDouble => "number or null",
    }
}

const NON_COPPER_LAYERS: [PcbLayerId; 18] = [
    F_MASK, B_MASK, F_SILKS, B_SILKS, F_ADHES, B_ADHES, F_PASTE, B_PASTE, DWGS_USER, CMTS_USER, ECO1_USER, ECO2_USER, EDGE_CUTS, MARGIN,
    F_CRTYD, B_CRTYD, F_FAB, B_FAB,
];

fn choices(kind: ValueKind, limit: Option<LayerLimit>, cx: &Cx) -> Vec<(i32, String)> {
    let ValueKind::Enum(choices) = kind else { return Vec::new() };
    match choices {
        Choices::Fixed(list) => list.iter().map(|(value, name)| (*value, (*name).to_string())).collect(),
        Choices::AllLayers => copper_stack(cx.copper_layer_count)
            .into_iter()
            .chain(NON_COPPER_LAYERS)
            .chain((0..9).map(|index| PcbLayerId(USER_1.0 + 2 * index)))
            .filter(|&layer| match limit {
                None => true,
                Some(LayerLimit::Enabled) => cx.enabled_layers.contains(layer),
                Some(LayerLimit::EnabledCopper) => cx.enabled_layers.contains(layer) && layer.is_copper(),
            })
            .map(|layer| (layer.0, layer.name()))
            .collect(),
        Choices::FootprintLayers => [F_CU, B_CU].into_iter().map(|layer| (layer.0, layer.name())).collect(),
        Choices::Nets => (0..).zip(cx.nets.iter()).map(|(code, name)| (code, name.clone())).collect(),
        Choices::Dynamic => Vec::new(),
    }
}

fn length_to_json(value: i64, per_unit: Option<i64>) -> Json {
    json!(value * per_unit.unwrap_or(1))
}

fn number(value: f64, per_unit: Option<i64>) -> Json {
    json!(value * per_unit.unwrap_or(1) as f64)
}

fn value_to_json(prop: &Property, value: &Value, doc: DocId, cx: &Cx) -> Json {
    let per_unit = nanometres_per_unit(prop.display, doc);
    match value {
        Value::Int(v) => length_to_json(i64::from(*v), per_unit),
        Value::Long(v) => length_to_json(*v, per_unit),
        Value::Uint(v) => length_to_json(i64::from(*v), per_unit),
        Value::Double(v) => number(*v, per_unit),
        Value::Angle(v) => json!(v),
        Value::Bool(v) => json!(v),
        Value::Str(v) => json!(v),
        Value::Enum(v) => match choices(prop.kind, None, cx).into_iter().find(|(choice, _)| choice == v) {
            Some((_, name)) => json!({ "value": v, "name": name }),
            None => json!({ "value": v }),
        },
        Value::Color(c) => json!({ "r": c.r, "g": c.g, "b": c.b, "a": c.a }),
        Value::OptInt(v) => v.map_or(Json::Null, |v| length_to_json(i64::from(v), per_unit)),
        Value::OptDouble(v) => v.map_or(Json::Null, |v| number(v, per_unit)),
    }
}

fn integer_from(json: &Json, per_unit: Option<i64>) -> Result<i64, String> {
    let value = json.as_i64().ok_or_else(|| format!("expected an integer, found {json}"))?;
    let per_unit = per_unit.unwrap_or(1);
    if value % per_unit != 0 {
        return Err(format!("{value} is not a multiple of {per_unit} nm, the unit of the document"));
    }
    Ok(value / per_unit)
}

fn real_from(json: &Json, per_unit: Option<i64>) -> Result<f64, String> {
    let value = json.as_f64().ok_or_else(|| format!("expected a number, found {json}"))?;
    Ok(value / per_unit.unwrap_or(1) as f64)
}

fn channel(json: &Json, name: &str) -> Result<f64, String> {
    json.get(name).and_then(Json::as_f64).ok_or_else(|| format!("a colour has the number {name:?} between 0 and 1"))
}

fn json_to_value(prop: &Property, limit: Option<LayerLimit>, json: &Json, doc: DocId, cx: &Cx) -> Result<Value, String> {
    let per_unit = nanometres_per_unit(prop.display, doc);
    let narrow = |value: i64| i32::try_from(value).map_err(|_| format!("{value} does not fit the property"));
    match prop.kind {
        ValueKind::Int => narrow(integer_from(json, per_unit)?).map(Value::Int),
        ValueKind::Long => integer_from(json, per_unit).map(Value::Long),
        ValueKind::Uint => {
            let value = integer_from(json, per_unit)?;
            u32::try_from(value).map(Value::Uint).map_err(|_| format!("{value} is not an unsigned 32-bit integer"))
        }
        ValueKind::Double => real_from(json, per_unit).map(Value::Double),
        ValueKind::Angle => real_from(json, None).map(Value::Angle),
        ValueKind::Bool => json.as_bool().map(Value::Bool).ok_or_else(|| format!("expected true or false, found {json}")),
        ValueKind::Str => json.as_str().map(|text| Value::Str(text.to_string())).ok_or_else(|| format!("expected a string, found {json}")),
        ValueKind::Enum(_) => {
            let offered = choices(prop.kind, limit, cx);
            let named = json.get("name").unwrap_or(json);
            let number = json.get("value").unwrap_or(json);
            if let Some(name) = named.as_str() {
                return offered
                    .iter()
                    .find(|(_, choice)| choice.eq_ignore_ascii_case(name))
                    .map(|(value, _)| Value::Enum(*value))
                    .ok_or_else(|| format!("{name:?} is not one of {}", offered.iter().map(|(_, n)| n.as_str()).collect::<Vec<_>>().join(", ")));
            }
            let number = narrow(number.as_i64().ok_or_else(|| format!("expected a choice name or number, found {json}"))?)?;
            if limit.is_some() && !offered.iter().any(|(value, _)| *value == number) {
                return Err(format!("{number} is not one of {}", offered.iter().map(|(_, n)| n.as_str()).collect::<Vec<_>>().join(", ")));
            }
            Ok(Value::Enum(number))
        }
        ValueKind::Color => {
            Ok(Value::Color(Color { r: channel(json, "r")?, g: channel(json, "g")?, b: channel(json, "b")?, a: channel(json, "a")? }))
        }
        ValueKind::OptInt => match json {
            Json::Null => Ok(Value::OptInt(None)),
            _ => narrow(integer_from(json, per_unit)?).map(|value| Value::OptInt(Some(value))),
        },
        ValueKind::OptDouble => match json {
            Json::Null => Ok(Value::OptDouble(None)),
            _ => real_from(json, per_unit).map(|value| Value::OptDouble(Some(value))),
        },
    }
}

fn refused(name: &str, error: PropError) -> CommandError {
    match error {
        PropError::NoSuchProperty(_) => CommandError::UnknownProperty(name.to_string()),
        PropError::NotAvailable => CommandError::PropertyNotAvailable(name.to_string()),
        PropError::ReadOnly => CommandError::ReadOnlyProperty(name.to_string()),
        PropError::WrongType { .. } => CommandError::argument("value", error.to_string()),
        PropError::NotAChoice(_) | PropError::TooLarge { .. } | PropError::TooSmall { .. } | PropError::Invalid(_) => {
            CommandError::PropertyOutOfRange { name: name.to_string(), reason: error.to_string() }
        }
        PropError::SetterIncomplete(_) => CommandError::Refused(format!("property {name:?}: {error}")),
    }
}

pub fn set_property(design: &Design, doc: DocId, item: &mut Item, target: Target, name: &str, json: &Json) -> Result<Vec<Effect>, CommandError> {
    let around = surroundings(design, doc, item);
    let sink = Sink::default();
    with_target(item, target, &around, &sink, |item, cx| {
        let view = item.as_ref();
        let listed = properties::find_for(cx, &view, name).ok_or_else(|| CommandError::UnknownProperty(name.to_string()))?;
        let class = properties::class_of(view.kind()).expect("a listed property has a class");
        let prop = listed.prop;
        if !properties::core::is_available(class, &listed, cx, &view) {
            return Err(CommandError::PropertyNotAvailable(prop.name.to_string()));
        }
        let accessor = properties::core::accessor_of(&listed);
        if prop.read_only || !properties::core::is_writable(class, &listed, cx, &view) || accessor.is_some_and(|a| a.set.is_none()) {
            return Err(CommandError::ReadOnlyProperty(prop.name.to_string()));
        }
        if let Some(accessor) = accessor.filter(|a| !a.incomplete.is_empty()) {
            return Err(CommandError::Refused(format!("The property '{}' is not set completely: {}.", prop.name, accessor.incomplete)));
        }
        let value = json_to_value(prop, properties::layer_limit(listed.owner.name, prop.name), json, doc, cx).map_err(|reason| CommandError::argument("value", reason))?;
        properties::set(cx, item, prop.name, value).map_err(|error| refused(prop.name, error))
    })
    .unwrap_or(Err(CommandError::UnknownItem(target.id)))?;
    Ok(sink.take())
}

fn component_class(design: &Design, project: Option<&ProjectFile>, doc: DocId, item: &Item) -> Option<String> {
    let (DocId::Board, Item::Board(BoardItem::Footprint(footprint))) = (doc, item) else { return None };
    let board = design.pcb();
    let settings = ComponentClassSettings::load(project);
    if settings.all_assignments(&board.footprints).is_empty() {
        return None;
    }
    let index = board.footprints.iter().position(|candidate| candidate.uuid == footprint.uuid)?;
    let net_settings = NetSettings::load(project, &board.legacy);
    let board_settings = BoardDesignSettings::load(project, board);
    let expr_board = ExprBoard::new(board, &board_settings, &net_settings, design.connectivity()?);
    Some(combined_component_classes(&expr_board, &settings).swap_remove(index).name())
}

pub fn describe(design: &Design, project: Option<&ProjectFile>, doc: DocId, item: &Item, target: Target) -> Option<(&'static str, Vec<Json>)> {
    let (around, net_settings) = match doc {
        DocId::Board => (Surroundings::of_board(design.pcb(), Vec::new(), item.uuid()), design.net_settings.as_ref()),
        _ => (surroundings(design, doc, item), None),
    };
    let around = around.with_component_class(component_class(design, project, doc, item));
    let mut item = item.clone();
    with_target(&mut item, target, &around, &Sink::default(), |item, cx| {
        let name = net_settings.and_then(|settings| properties::acc_board::item_net_class(&item.as_ref(), cx, settings));
        let cx = Cx { item_net_class: name.as_deref(), ..*cx };
        (item.as_ref().variant_name(), describe_view(doc, item, &cx))
    })
}

pub struct Positions<'a> {
    design: &'a Design,
    board: Option<Surroundings>,
}

impl<'a> Positions<'a> {
    pub fn new(design: &'a Design) -> Positions<'a> {
        Positions { design, board: None }
    }

    pub fn of(&mut self, id: Kiid) -> Option<(i64, i64)> {
        let design = self.design;
        let (doc, holder) = holder(design, id).ok()?;
        let item = design.get(doc, design.locate(doc, holder)?);
        let around = match (doc, &item) {
            (DocId::Screen(_), Item::Sch(_)) | (DocId::Footprint(_), _) => surroundings(design, doc, &item),
            _ => self.board.get_or_insert_with(|| Surroundings::of_whole_board(design.pcb(), Vec::new())).for_item(design.pcb(), item.uuid()),
        };
        let mut item = item.clone();
        with_target(&mut item, Target { id, field: None }, &around, &Sink::default(), |item, cx| {
            let view = item.as_ref();
            let available = properties::available(cx, &view);
            let read = |name: &str| {
                let prop = available.iter().find(|listed| listed.prop.name == name)?.prop;
                value_to_json(prop, &properties::get(cx, &view, name).ok()?, doc, cx).as_i64()
            };
            read("Position X").zip(read("Position Y"))
        })?
    }
}

fn describe_view(doc: DocId, item: &ItemMut, cx: &Cx) -> Vec<Json> {
    let view = item.as_ref();
    let class = properties::class_of(view.kind());
    properties::available(cx, &view)
        .into_iter()
        .map(|listed| {
            let prop = listed.prop;
            let accessor = properties::core::accessor_of(&listed);
            let completed = doc == DocId::Board && pcb_property::completed(view.kind(), prop.name);
            let incomplete = accessor.map(|a| a.incomplete).filter(|reason| !reason.is_empty() && !completed);
            let writable = !prop.read_only
                && class.is_some_and(|class| properties::core::is_writable(class, &listed, cx, &view))
                && accessor.is_some_and(|a| a.set.is_some())
                && incomplete.is_none();
            let mut entry = json!({
                "name": prop.name,
                "group": prop.group,
                "type": type_name(prop.kind),
                "writable": writable,
            });
            if !unit_name(prop.display).is_empty() {
                entry["unit"] = json!(unit_name(prop.display));
            }
            if matches!(prop.kind, ValueKind::Enum(_)) {
                let offered: Vec<Json> = choices(prop.kind, properties::layer_limit(listed.owner.name, prop.name), cx).into_iter().map(|(value, name)| json!({ "value": value, "name": name })).collect();
                entry["choices"] = json!(offered);
            }
            if prop.name == "Font" {
                entry["choices"] = json!(crate::font::font_choices(matches!(doc, DocId::Screen(_))));
            }
            match properties::get(cx, &view, prop.name) {
                Ok(value) => entry["value"] = value_to_json(prop, &value, doc, cx),
                Err(error) => entry["error"] = json!(error.to_string()),
            }
            if let Some(reason) = incomplete {
                entry["incomplete"] = json!(reason);
            }
            entry
        })
        .collect()
}
