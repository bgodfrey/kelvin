// Port of KiCad 10.0.8 pcbnew/widgets/pcb_properties_panel.cpp (valueChanged, without board variants) and
// pcbnew/footprint.cpp (SetPosition, SetLayerAndFlip): a property edit of board items as one commit.

use serde_json::{Value as Json, json};

use crate::geom::V2;
use crate::geom::shape::FlipDirection;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::footprint::Footprint;
use crate::pcb::item::Drawing;
use crate::pcb::layer::{B_CU, F_CU, PCB_LAYER_ID_COUNT, PcbLayerId};
use crate::pcb::track::BoardTrack;
use crate::pcb::trigo::EdaAngle;
use crate::properties::{self, Choices, Cx, ItemMut, ItemRef, Kind, LayerLimit, Listed, Value, ValueKind};

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{DocId, Item};
use super::footprint_edit;
use super::pcb_item::{self, BoardItem, BoardRef};
use super::pcb_transform::{self, FlipContext};
use super::CommandError;

pub(super) const LOCK: CommandDef = CommandDef {
    name: "board_item.lock",
    effects: &[],
    title: "Lock or unlock items",
    description: "Locks or unlocks board items and footprint children, as KiCad's Lock, Unlock and Toggle Lock do: \
                  toggle locks every item unless one of them is locked, and then unlocks every item. Pads are \
                  skipped. A tuning pattern that holds an item takes the same lock. Unlocking a footprint unlocks \
                  its children too.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, "The board items, or footprint children.").required(),
        ArgDef::new("mode", ArgKind::Text, "lock, unlock, or toggle.").values(&["lock", "unlock", "toggle"]).default("\"toggle\""),
    ],
    kicad_actions: &["pcbnew.EditorControl.lock", "pcbnew.EditorControl.unlock", "pcbnew.EditorControl.toggleLock"],
    run: item_lock,
};

const ACCEPTED: &[&str] = &["Net", "Diameter", "Layer Top", "Layer Bottom", "Locked", "Knockout"];

pub fn completed(kind: Kind, name: &str) -> bool {
    match name {
        "Position X" | "Position Y" => true,
        "Orientation" => kind == Kind::Footprint,
        "Layer" => matches!(
            kind,
            Kind::Footprint
                | Kind::PcbShape
                | Kind::PcbText
                | Kind::PcbField
                | Kind::PcbTextBox
                | Kind::PcbTrack
                | Kind::PcbArc
                | Kind::Point
                | Kind::Target
                | Kind::ReferenceImage
                | Kind::DimAligned
                | Kind::DimOrthogonal
                | Kind::DimRadial
                | Kind::DimLeader
                | Kind::DimCenter
                | Kind::TuningPattern
        ),
        _ => ACCEPTED.contains(&name),
    }
}

fn board_view(item: &mut BoardItem) -> ItemMut<'_> {
    match item {
        BoardItem::Footprint(footprint) => ItemMut::Footprint(footprint),
        BoardItem::Drawing(drawing) => properties::walk::drawing(drawing),
        BoardItem::Track(BoardTrack::Track(track)) => ItemMut::Track(track),
        BoardItem::Track(BoardTrack::Via(via)) => ItemMut::Via(via),
        BoardItem::Zone(zone) => ItemMut::Zone(zone),
        BoardItem::Point(point) => ItemMut::Point(point),
        BoardItem::Group(group) => ItemMut::PcbGroup(group),
        BoardItem::Generator(generator) => ItemMut::TuningPattern(generator),
    }
}

fn drawing_view(drawing: &mut Drawing, id: Kiid) -> Option<ItemMut<'_>> {
    if drawing.uuid() == id {
        return Some(properties::walk::drawing(drawing));
    }
    let Drawing::Table(table) = drawing else { return None };
    let at = table.cells.iter().position(|cell| cell.textbox.uuid == id)?;
    Some(ItemMut::PcbTableCell(&mut table.cells[at]))
}

#[derive(Clone, Copy)]
enum Child {
    Field(usize),
    Pad(usize),
    Zone(usize),
    Group(usize),
    Point(usize),
    Drawing(usize),
}

struct Children(std::collections::HashMap<Kiid, Child>);

impl Children {
    fn of(footprint: &Footprint) -> Children {
        let mut at = std::collections::HashMap::new();
        let mut first = |id: Kiid, child: Child| {
            at.entry(id).or_insert(child);
        };
        footprint.fields.iter().enumerate().for_each(|(index, field)| first(field.text.uuid, Child::Field(index)));
        footprint.pads.iter().enumerate().for_each(|(index, pad)| first(pad.uuid, Child::Pad(index)));
        footprint.zones.iter().enumerate().for_each(|(index, zone)| first(zone.uuid, Child::Zone(index)));
        footprint.groups.iter().enumerate().for_each(|(index, group)| first(group.uuid, Child::Group(index)));
        footprint.points.iter().enumerate().for_each(|(index, point)| first(point.uuid, Child::Point(index)));
        for (index, drawing) in footprint.drawings.iter().enumerate() {
            first(drawing.uuid(), Child::Drawing(index));
            if let Drawing::Table(table) = drawing {
                table.cells.iter().for_each(|cell| first(cell.textbox.uuid, Child::Drawing(index)));
            }
        }
        Children(at)
    }

    fn view<'a>(&self, footprint: &'a mut Footprint, id: Kiid) -> Option<ItemMut<'a>> {
        Some(match *self.0.get(&id)? {
            Child::Field(at) => ItemMut::PcbField(&mut footprint.fields[at]),
            Child::Pad(at) => ItemMut::Pad(&mut footprint.pads[at]),
            Child::Zone(at) => ItemMut::Zone(&mut footprint.zones[at]),
            Child::Group(at) => ItemMut::PcbGroup(&mut footprint.groups[at]),
            Child::Point(at) => ItemMut::Point(&mut footprint.points[at]),
            Child::Drawing(at) => return drawing_view(&mut footprint.drawings[at], id),
        })
    }
}

fn view(item: &mut BoardItem, id: Kiid) -> Option<(ItemMut<'_>, bool)> {
    view_with(item, id, None)
}

fn view_with<'a>(item: &'a mut BoardItem, id: Kiid, children: Option<&Children>) -> Option<(ItemMut<'a>, bool)> {
    if item.as_ref().uuid() == id {
        return Some((board_view(item), false));
    }
    match item {
        BoardItem::Footprint(footprint) => match children {
            Some(children) => children.view(footprint, id),
            None => Children::of(footprint).view(footprint, id),
        }
        .map(|view| (view, true)),
        BoardItem::Drawing(drawing) => drawing_view(drawing, id).map(|view| (view, false)),
        _ => None,
    }
}

fn names_a_pad(item: BoardRef, id: Kiid) -> bool {
    match item {
        BoardRef::Footprint(footprint) if footprint.uuid != id => !footprint.fields.iter().any(|field| field.text.uuid == id) && footprint.pads.iter().any(|pad| pad.uuid == id),
        _ => false,
    }
}

fn owner(design: &super::design::Design, id: Kiid) -> Result<Kiid, CommandError> {
    if let Some((doc, _)) = design.find(id).first() {
        return match doc {
            DocId::Board => Ok(id),
            _ => Err(CommandError::Refused(format!("{id} is not a board item"))),
        };
    }
    design
        .board_items()
        .find(|(_, item)| pcb_item::ids(*item).contains(&id))
        .map(|(_, item)| item.uuid())
        .ok_or(CommandError::UnknownItem(id))
}

fn top_item(design: &super::design::Design, id: Kiid) -> Result<BoardItem, CommandError> {
    let slot = design.locate(DocId::Board, id).ok_or(CommandError::UnknownItem(id))?;
    match design.get(DocId::Board, slot) {
        Item::Board(item) => Ok(item),
        Item::Sch(_) => unreachable!("a board slot holds a board item"),
    }
}

fn context(board: &Board, in_footprint: bool) -> Cx<'_> {
    Cx {
        nets: &board.nets,
        has_board: true,
        legacy_teardrops: board.legacy_teardrops,
        in_footprint,
        copper_layer_count: board.copper_layer_count,
        enabled_layers: board.enabled_layers,
        ..Cx::default()
    }
}

fn listed(cx: &Cx, item: &ItemRef, name: &str) -> Option<Listed> {
    properties::available(cx, item).into_iter().find(|listed| listed.prop.name.eq_ignore_ascii_case(name))
}

fn within_limit(board: &Board, limit: Option<LayerLimit>, layer: PcbLayerId) -> bool {
    match limit {
        None => true,
        Some(LayerLimit::Enabled) => board.is_layer_enabled(layer),
        Some(LayerLimit::EnabledCopper) => board.is_layer_enabled(layer) && layer.is_copper(),
    }
}

pub fn layer_by_name(board: &Board, name: &str) -> Option<PcbLayerId> {
    (0..PCB_LAYER_ID_COUNT).map(PcbLayerId).find(|&layer| board.layer_name(layer) == name).or_else(|| PcbLayerId::name_to_layer(name))
}

fn kind_name(kind: ValueKind) -> &'static str {
    match kind {
        ValueKind::Int => "int",
        ValueKind::Long => "long",
        ValueKind::Uint => "uint",
        ValueKind::Double => "double",
        ValueKind::Angle => "angle",
        ValueKind::Bool => "bool",
        ValueKind::Str => "string",
        ValueKind::Color => "color",
        ValueKind::OptInt => "optional int",
        ValueKind::OptDouble => "optional double",
        ValueKind::Enum(Choices::Fixed(_)) => "choice",
        ValueKind::Enum(Choices::AllLayers) => "layer",
        ValueKind::Enum(Choices::FootprintLayers) => "footprint layer",
        ValueKind::Enum(Choices::Nets) => "net",
        ValueKind::Enum(Choices::Dynamic) => "dynamic choice",
    }
}

fn value_from_json(board: &Board, kind: ValueKind, limit: Option<LayerLimit>, json: &Json) -> Result<Value, String> {
    let wrong = || format!("{json} is not a value of type {}", kind_name(kind));
    let int = || json.as_i64().and_then(|value| i32::try_from(value).ok()).ok_or_else(wrong);
    let number = || json.as_f64().filter(|value| value.is_finite()).ok_or_else(wrong);
    Ok(match kind {
        ValueKind::Int => Value::Int(int()?),
        ValueKind::Long => Value::Long(json.as_i64().ok_or_else(wrong)?),
        ValueKind::Uint => Value::Uint(json.as_u64().and_then(|value| u32::try_from(value).ok()).ok_or_else(wrong)?),
        ValueKind::Double => Value::Double(number()?),
        ValueKind::Angle => Value::Angle(number()?),
        ValueKind::Bool => Value::Bool(json.as_bool().ok_or_else(wrong)?),
        ValueKind::Str => Value::Str(json.as_str().ok_or_else(wrong)?.to_string()),
        ValueKind::OptInt if json.is_null() => Value::OptInt(None),
        ValueKind::OptInt => Value::OptInt(Some(int()?)),
        ValueKind::OptDouble if json.is_null() => Value::OptDouble(None),
        ValueKind::OptDouble => Value::OptDouble(Some(number()?)),
        ValueKind::Enum(choices) => {
            let Some(text) = json.as_str() else { return Err(format!("{json} is not a name of a {}", kind_name(kind))) };
            let code = match choices {
                Choices::Fixed(list) => list.iter().find(|(_, label)| label.eq_ignore_ascii_case(text)).map(|(code, _)| *code),
                Choices::AllLayers => layer_by_name(board, text).filter(|&layer| within_limit(board, limit, layer)).map(|layer| layer.0),
                Choices::FootprintLayers => layer_by_name(board, text).filter(|&layer| layer == F_CU || layer == B_CU).map(|layer| layer.0),
                Choices::Nets => super::pcb_net_query::named_net(board, text),
                Choices::Dynamic => None,
            };
            Value::Enum(code.ok_or_else(|| format!("{text:?} is not a choice of this property"))?)
        }
        ValueKind::Color => return Err("colours are not set through this command".to_string()),
    })
}

fn value_to_json(board: &Board, kind: ValueKind, value: &Value) -> Json {
    match value {
        Value::Int(v) => json!(v),
        Value::Long(v) => json!(v),
        Value::Uint(v) => json!(v),
        Value::Double(v) | Value::Angle(v) => json!(v),
        Value::Bool(v) => json!(v),
        Value::Str(v) => json!(v),
        Value::OptInt(v) => json!(v),
        Value::OptDouble(v) => json!(v),
        Value::Color(c) => json!([c.r, c.g, c.b, c.a]),
        Value::Enum(code) => match kind {
            ValueKind::Enum(Choices::Fixed(list)) => list.iter().find(|(c, _)| c == code).map_or(json!(code), |(_, label)| json!(label)),
            ValueKind::Enum(Choices::AllLayers | Choices::FootprintLayers) => json!(board.layer_name(PcbLayerId(*code))),
            ValueKind::Enum(Choices::Nets) => json!(board.net_name(*code)),
            _ => json!(code),
        },
    }
}

fn unported(cx: &Cx, item: &ItemRef, listed: &Listed) -> Option<String> {
    let accessor = properties::core::accessor_of(listed)?;
    let name = listed.prop.name;
    if let Err(properties::PropError::SetterIncomplete(reason)) = (accessor.get)(cx, item) {
        return Some(format!("{name} is not ported for this item: {reason}"));
    }
    (!accessor.incomplete.is_empty() && !completed(item.kind(), name)).then(|| format!("{name} is not fully ported: {}", accessor.incomplete))
}

fn move_drawing(drawing: &mut Drawing, delta: impl Fn(V2) -> V2) -> bool {
    if !matches!(drawing, Drawing::Shape(_) | Drawing::TextBox(_) | Drawing::Table(_)) {
        return false;
    }
    let mut item = BoardItem::Drawing(drawing.clone());
    let Some(old) = pcb_item::position(item.as_ref()) else { return false };
    pcb_item::move_item(&mut item, delta(old));
    let BoardItem::Drawing(moved) = item else { unreachable!("a drawing moves as a drawing") };
    *drawing = moved;
    true
}

fn complete(owner: &mut BoardItem, id: Kiid, name: &str, value: &Value, context: &FlipContext, free_pads: bool) -> bool {
    let is_footprint = matches!(owner, BoardItem::Footprint(footprint) if footprint.uuid == id);
    match name {
        "Position X" | "Position Y" => {
            let Value::Int(coordinate) = *value else { unreachable!("a position is an integer") };
            let delta = |old: V2| if name == "Position X" { V2::new(coordinate - old.x, 0) } else { V2::new(0, coordinate - old.y) };
            match owner {
                BoardItem::Footprint(footprint) => {
                    let pad = footprint.pads.iter().find(|pad| pad.uuid == id).map(|pad| pad.pos);
                    if let Some(old) = pad.or(is_footprint.then_some(footprint.pos)) {
                        match pad {
                            Some(_) if free_pads => pcb_item::move_pad(footprint, id, delta(old)),
                            _ => pcb_item::move_item(owner, delta(old)),
                        }
                        return true;
                    }
                    footprint.drawings.iter_mut().find(|drawing| drawing.uuid() == id).is_some_and(|drawing| move_drawing(drawing, delta))
                }
                BoardItem::Drawing(drawing) if drawing.uuid() == id => move_drawing(drawing, delta),
                _ => false,
            }
        }
        "Orientation" if is_footprint => {
            let (BoardItem::Footprint(footprint), Value::Double(degrees) | Value::Angle(degrees)) = (&mut *owner, value) else {
                unreachable!("a footprint orientation is a number")
            };
            pcb_transform::set_footprint_orientation(footprint, EdaAngle(*degrees), context.max_error);
            true
        }
        "Layer" if is_footprint => {
            let (BoardItem::Footprint(footprint), Value::Enum(layer)) = (&*owner, value) else { unreachable!("a layer is an enumeration") };
            if footprint.layer.0 != *layer {
                let centre = footprint.pos;
                pcb_transform::flip_item(owner, centre, FlipDirection::LeftRight, context);
            }
            true
        }
        _ => false,
    }
}

pub(super) fn completes(design: &super::design::Design, id: Kiid, name: &str) -> bool {
    let Ok(mut owner) = owner(design, id).and_then(|owner_id| top_item(design, owner_id)) else { return false };
    let Some((item, in_footprint)) = view(&mut owner, id) else { return false };
    let cx = context(design.pcb(), in_footprint);
    let item = item.as_ref();
    listed(&cx, &item, name).is_some_and(|listed| {
        properties::core::accessor_of(&listed).is_some_and(|accessor| !accessor.incomplete.is_empty()) && completed(item.kind(), listed.prop.name)
    })
}

pub(super) fn set_property(commit: &mut Commit, flip_context: &FlipContext, id: Kiid, name: &str, json: &Json) -> Result<(), CommandError> {
    let refuse = |reason: String| CommandError::argument("name", reason);
    let design = commit.design();
    let board = design.pcb();
    let owner_id = owner(design, id)?;
    let mut owner = top_item(design, owner_id)?;
    let mut changed = owner.clone();
    let (mut item, in_footprint) = view(&mut changed, id).ok_or(CommandError::UnknownItem(id))?;
    let cx = context(board, in_footprint);
    let listed = listed(&cx, &item.as_ref(), name).ok_or_else(|| refuse(format!("{id} has no property {name:?}")))?;
    if let Some(reason) = unported(&cx, &item.as_ref(), &listed) {
        return Err(refuse(reason));
    }
    let limit = properties::layer_limit(listed.owner.name, listed.prop.name);
    let value = value_from_json(board, listed.prop.kind, limit, json).map_err(|reason| CommandError::argument("value", reason))?;
    if let ("Locked", Value::Bool(lock)) = (listed.prop.name, &value) {
        return lock_item(commit, id, *lock);
    }
    properties::set(&cx, &mut item, listed.prop.name, value.clone()).map_err(|error| CommandError::argument("value", error.to_string()))?;
    let new = if complete(&mut owner, id, listed.prop.name, &value, flip_context, commit.free_pads()) { owner } else { changed };
    let members = match (&new, listed.prop.name, &value) {
        (BoardItem::Generator(generator), "Layer", Value::Enum(layer)) => Some((generator.members.clone(), PcbLayerId(*layer))),
        _ => None,
    };
    commit.replace(DocId::Board, owner_id, Item::Board(new))?;
    if let Some((members, layer)) = members {
        set_members_layer(commit, &members, layer)?;
    }
    Ok(())
}

fn set_members_layer(commit: &mut Commit, members: &[Kiid], layer: PcbLayerId) -> Result<(), CommandError> {
    let on_board: Vec<Kiid> = members.iter().copied().filter(|&member| commit.design().locate(DocId::Board, member).is_some()).collect();
    for member in on_board {
        commit.modify(DocId::Board, member, |slot| match slot {
            Item::Board(BoardItem::Track(BoardTrack::Track(track))) => track.layer = layer,
            Item::Board(BoardItem::Track(BoardTrack::Via(via))) => via.padstack.drill.start = layer,
            _ => {}
        })?;
    }
    Ok(())
}

fn child_kind(owner: &BoardItem, id: Kiid) -> &'static str {
    let BoardItem::Footprint(footprint) = owner else { return "table_cell" };
    match Children::of(footprint).0.get(&id) {
        Some(Child::Field(_)) => "property",
        Some(Child::Pad(_)) => "pad",
        Some(Child::Zone(_)) => "zone",
        Some(Child::Group(_)) => "group",
        Some(Child::Point(_)) => "point",
        Some(&Child::Drawing(at)) if footprint.drawings[at].uuid() == id => footprint_edit::child_kind(footprint_edit::Child::Drawing(&footprint.drawings[at])),
        Some(Child::Drawing(_)) | None => "table_cell",
    }
}

pub(super) fn child_kind_of(design: &super::design::Design, id: Kiid) -> Result<&'static str, CommandError> {
    Ok(child_kind(&top_item(design, owner(design, id)?)?, id))
}

pub(super) fn get_property(design: &super::design::Design, id: Kiid, name: &str) -> Result<Json, CommandError> {
    let mut owner = top_item(design, owner(design, id)?)?;
    let (item, in_footprint) = view(&mut owner, id).ok_or(CommandError::UnknownItem(id))?;
    let cx = context(design.pcb(), in_footprint);
    let item = item.as_ref();
    let listed = listed(&cx, &item, name).ok_or_else(|| CommandError::argument("name", format!("{id} has no property {name:?}")))?;
    let value = properties::get(&cx, &item, listed.prop.name).map_err(|error| CommandError::Refused(format!("{id}: {error}")))?;
    Ok(value_to_json(design.pcb(), listed.prop.kind, &value))
}

pub(super) fn is_locked(design: &super::design::Design, id: Kiid) -> Result<bool, CommandError> {
    let footprint = design.pcb().footprints.iter().any(|footprint| footprint.uuid == id);
    if !footprint
        && let Some(group) = design.parent_group(DocId::Board, id)
        && is_locked(design, group)?
    {
        return Ok(true);
    }
    let owner_id = owner(design, id)?;
    if let Some(slot) = design.locate(DocId::Board, owner_id)
        && let BoardRef::Footprint(footprint) = design.board_ref(slot)
        && footprint.uuid == id
    {
        let cx = context(design.pcb(), false);
        return Ok(matches!(properties::get(&cx, &ItemRef::Footprint(footprint), "Locked"), Ok(Value::Bool(true))));
    }
    let mut owner = top_item(design, owner_id)?;
    let (item, in_footprint) = view(&mut owner, id).ok_or(CommandError::UnknownItem(id))?;
    let cx = context(design.pcb(), in_footprint);
    Ok(matches!(properties::get(&cx, &item.as_ref(), "Locked"), Ok(Value::Bool(true))))
}

fn set_locked(board: &Board, owner: &mut BoardItem, id: Kiid, lock: bool) -> Result<(), CommandError> {
    set_locked_with(board, owner, id, lock, None, &mut LockedNamed::default())
}

#[derive(Default)]
struct LockedNamed(std::collections::HashMap<properties::item::Kind, Vec<properties::core::Listed>>);

impl LockedNamed {
    fn of(&mut self, kind: properties::item::Kind) -> &[properties::core::Listed] {
        self.0.entry(kind).or_insert_with(|| properties::named(kind, "Locked"))
    }
}

fn set_locked_with(board: &Board, owner: &mut BoardItem, id: Kiid, lock: bool, children: Option<&Children>, named: &mut LockedNamed) -> Result<(), CommandError> {
    let (mut item, in_footprint) = view_with(owner, id, children).ok_or(CommandError::UnknownItem(id))?;
    let cx = context(board, in_footprint);
    let listed = named.of(item.kind());
    if properties::get_named(&cx, &item.as_ref(), "Locked", listed).is_err() {
        return Ok(());
    }
    properties::set_named(&cx, &mut item, "Locked", listed, Value::Bool(lock)).map_err(|error| CommandError::Refused(format!("{id}: {error}")))?;
    let BoardItem::Footprint(footprint) = owner else { return Ok(()) };
    let Some(group) = footprint.groups.iter().find(|group| group.uuid == id) else { return Ok(()) };
    for member in group.members.clone() {
        set_locked_with(board, owner, member, lock, children, named)?;
    }
    Ok(())
}

pub(super) fn lock_item(commit: &mut Commit, id: Kiid, lock: bool) -> Result<(), CommandError> {
    lock_item_with(commit, id, lock, false)
}

fn lock_item_with(commit: &mut Commit, id: Kiid, lock: bool, unlock_children: bool) -> Result<(), CommandError> {
    let design = commit.design();
    let board = design.pcb();
    let owner_id = owner(design, id)?;
    let mut changed = top_item(design, owner_id)?;
    set_locked(board, &mut changed, id, lock)?;
    if unlock_children && let BoardItem::Footprint(footprint) = &changed {
        let children = Children::of(footprint);
        let mut named = LockedNamed::default();
        for child in pcb_item::ids(changed.as_ref()).into_iter().skip(1) {
            set_locked_with(board, &mut changed, child, false, Some(&children), &mut named)?;
        }
    }
    let groups = board.groups.iter().map(|group| (group.uuid, &group.members));
    let members = groups.chain(board.generators.iter().map(|generator| (generator.uuid, &generator.members)));
    let members = members.filter(|(uuid, _)| *uuid == id).flat_map(|(_, members)| members.clone()).collect::<Vec<_>>();
    commit.replace(DocId::Board, owner_id, Item::Board(changed))?;
    for member in members {
        lock_item(commit, member, lock)?;
    }
    Ok(())
}

fn item_lock(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let ids = args.ids("ids");
    let lock = match args.text("mode") {
        "lock" => true,
        "unlock" => false,
        _ => {
            let mut any_locked = false;
            for &id in ids {
                any_locked |= is_locked(commit.design(), id)?;
            }
            !any_locked
        }
    };
    let mut generators = Vec::new();
    for &id in ids {
        let design = commit.design();
        let owner_id = owner(design, id)?;
        let slot = design.locate(DocId::Board, owner_id).ok_or(CommandError::UnknownItem(owner_id))?;
        if names_a_pad(design.board_ref(slot), id) {
            continue;
        }
        if let Some(generator) = design.pcb().generators.iter().find(|generator| generator.members.contains(&id))
            && !generators.contains(&generator.uuid)
        {
            let generator = generator.uuid;
            generators.push(generator);
            lock_item(commit, generator, lock)?;
        }
        let design = commit.design();
        let slot = design.locate(DocId::Board, owner_id).ok_or(CommandError::UnknownItem(owner_id))?;
        let unlock_children = !lock && owner_id == id && matches!(design.board_ref(slot), BoardRef::Footprint(_));
        lock_item_with(commit, id, lock, unlock_children)?;
    }
    Ok(())
}
