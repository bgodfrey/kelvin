// Port of KiCad 10.0.8 pcbnew/api/api_handler_pcb.cpp (createItemForType, handleCreateUpdateItemsInternal,
// deleteItemsInternal), with CreateItemForType of pcbnew/api/api_pcb_utils.cpp, TypeNameFromAny of
// common/api/api_utils.cpp, and the CHT_REMOVE rules of BOARD_COMMIT::Push in pcbnew/board_commit.cpp.

use std::collections::{BTreeMap, HashSet};

use kelvin_engine::backplane;
use kelvin_engine::core::pcb_item::{self, BoardItem, BoardRef};
use kelvin_engine::core::typed_items::{ADD_TYPED, REPLACE_TYPED};
use kelvin_engine::core::{Call, Engine};
use kelvin_engine::import::common::render_cache::{fill_drawing_render_cache, fill_footprint_render_caches};
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::expr::item::find_by_uuid;
use kelvin_engine::pcb::footprint::Footprint;
use kelvin_engine::pcb::group::Group;
use kelvin_engine::pcb::item::Drawing;
use kelvin_engine::pcb::layer::{Lset, PcbLayerId, UNDEFINED_LAYER};
use kelvin_engine::pcb::pad::Pad;
use kelvin_engine::pcb::point::Point;
use kelvin_engine::pcb::text::{Field, FieldId, Text};
use kelvin_engine::pcb::track::{BoardTrack, Via};
use kelvin_engine::pcb::zone::Zone;
use prost_types::Any;
use serde_json::json;

use super::item_settings::ItemSettings;
use super::items::ItemResolver;
use super::{board, resolve_item, ItemRef, PcbHandler};
use crate::board::*;
use crate::editor::PendingCommit;
use crate::enums::KicadT;
use crate::kiapi::board::types as bt;
use crate::kiapi::common::commands as cmd;
use crate::kiapi::common::types as ct;
use crate::kiapi::common::ApiResponseStatus;
use crate::server::bad_request;
use super::merge::update_in_place;
use crate::utils::{OutOfRange, UnpackError, unpack_any, unpack_distance};

const TYPE_URLS: &[(&str, KicadT)] = &[
    ("type.googleapis.com/kiapi.board.types.Track", KicadT::PcbTrace),
    ("type.googleapis.com/kiapi.board.types.Arc", KicadT::PcbArc),
    ("type.googleapis.com/kiapi.board.types.Via", KicadT::PcbVia),
    ("type.googleapis.com/kiapi.board.types.BoardText", KicadT::PcbText),
    ("type.googleapis.com/kiapi.board.types.BoardTextBox", KicadT::PcbTextbox),
    ("type.googleapis.com/kiapi.board.types.Table", KicadT::PcbTable),
    ("type.googleapis.com/kiapi.board.types.TableCell", KicadT::PcbTablecell),
    ("type.googleapis.com/kiapi.board.types.BoardGraphicShape", KicadT::PcbShape),
    ("type.googleapis.com/kiapi.board.types.Barcode", KicadT::PcbBarcode),
    ("type.googleapis.com/kiapi.board.types.Pad", KicadT::PcbPad),
    ("type.googleapis.com/kiapi.board.types.Zone", KicadT::PcbZone),
    ("type.googleapis.com/kiapi.board.types.Dimension", KicadT::PcbDimension),
    ("type.googleapis.com/kiapi.board.types.ReferenceImage", KicadT::PcbReferenceImage),
    ("type.googleapis.com/kiapi.board.types.ReferencePoint", KicadT::PcbPoint),
    ("type.googleapis.com/kiapi.board.types.Group", KicadT::PcbGroup),
    ("type.googleapis.com/kiapi.board.commands.KelvinTarget", KicadT::PcbTarget),
    ("type.googleapis.com/kiapi.board.types.Field", KicadT::PcbField),
    ("type.googleapis.com/kiapi.board.types.FootprintInstance", KicadT::PcbFootprint),
];

pub fn type_name_from_any(any: &Any) -> Option<KicadT> {
    TYPE_URLS.iter().find(|(url, _)| *url == any.type_url).map(|(_, kind)| *kind)
}

fn kicad_t_name(kind: KicadT) -> &'static str {
    match kind {
        KicadT::PcbTablecell => "PCB_TABLECELL_T",
        KicadT::PcbField => "PCB_FIELD_T",
        KicadT::PcbDimension => "PCB_DIMENSION_T",
        KicadT::PcbPad => "PCB_PAD_T",
        KicadT::PcbFootprint => "PCB_FOOTPRINT_T",
        _ => "TYPE_NOT_INIT",
    }
}

#[derive(Clone, Copy)]
enum Container<'a> {
    Board,
    Footprint(&'a Footprint),
    Table,
}

impl Container<'_> {
    fn friendly_name(self) -> &'static str {
        match self {
            Container::Board => "UNDEFINED",
            Container::Footprint(_) => "Footprint",
            Container::Table => "Table",
        }
    }
}

fn apply_drawing_settings(drawing: &mut Drawing, settings: &ItemSettings) -> Result<(), OutOfRange> {
    match drawing {
        Drawing::TextBox(textbox) => {
            if let Some(box_settings) = &settings.text_box {
                textbox.border_enabled = box_settings.border_enabled;
                textbox.shape.stroke.width = unpack_distance(box_settings.border_width.as_ref(), "border_width")?;
                textbox.margin_left = unpack_distance(box_settings.margin_left.as_ref(), "margin_left")?;
                textbox.margin_top = unpack_distance(box_settings.margin_top.as_ref(), "margin_top")?;
                textbox.margin_right = unpack_distance(box_settings.margin_right.as_ref(), "margin_right")?;
                textbox.margin_bottom = unpack_distance(box_settings.margin_bottom.as_ref(), "margin_bottom")?;
            }
        }
        Drawing::Dimension(dimension) => {
            if let Some(units) = settings.dimension_units.filter(|_| dimension.auto_units) {
                dimension.units = units;
                dimension.update();
            }
        }
        _ => {}
    }
    Ok(())
}

enum NewItem {
    Track(BoardTrack),
    Drawing(Drawing),
    Zone(Zone),
    Point(Point),
    Group(Group),
    Footprint(Footprint),
    Pad(Pad),
    Field(Field),
}

impl NewItem {
    fn apply_settings(&mut self, settings: &ItemSettings) -> Result<(), OutOfRange> {
        if let NewItem::Drawing(drawing) = self {
            apply_drawing_settings(drawing, settings)?;
        }
        Ok(())
    }

    fn uuid(&self) -> Kiid {
        match self {
            NewItem::Track(track) => track.uuid(),
            NewItem::Drawing(drawing) => drawing.uuid(),
            NewItem::Zone(zone) => zone.uuid,
            NewItem::Point(point) => point.uuid,
            NewItem::Group(group) => group.uuid,
            NewItem::Footprint(footprint) => footprint.uuid,
            NewItem::Pad(pad) => pad.uuid,
            NewItem::Field(field) => field.text.uuid,
        }
    }

    fn layer_set(&self, board: &Board) -> Lset {
        match self {
            NewItem::Track(track) => track.layer_set(board.copper_layer_count, board.design.tent_vias_front, board.design.tent_vias_back),
            NewItem::Drawing(drawing) => drawing.layer_set(),
            NewItem::Zone(zone) => zone.layers,
            NewItem::Point(point) => single_layer(point.layer),
            NewItem::Group(group) => {
                group.members.iter().filter_map(|id| find_by_uuid(board, id)).fold(Lset::EMPTY, |set, item| set.or(item.layer_set(board)))
            }
            NewItem::Footprint(footprint) => single_layer(footprint.layer),
            NewItem::Pad(pad) => pad.padstack.layer_set,
            NewItem::Field(field) => single_layer(field.text.layer),
        }
    }

    fn item_ref<'a>(&'a self, footprint: Option<&'a Footprint>) -> ItemRef<'a> {
        match self {
            NewItem::Track(track) => ItemRef::Track(track),
            NewItem::Drawing(drawing) => ItemRef::Drawing(drawing, footprint),
            NewItem::Zone(zone) => ItemRef::Zone(zone, footprint),
            NewItem::Point(point) => ItemRef::Point(point, footprint),
            NewItem::Group(group) => ItemRef::Group(group, footprint),
            NewItem::Footprint(footprint) => ItemRef::Footprint(footprint),
            NewItem::Pad(pad) => ItemRef::Pad(pad, footprint.expect("a pad belongs to a footprint")),
            NewItem::Field(field) => ItemRef::Field(field, footprint.expect("a field belongs to a footprint")),
        }
    }
}

fn single_layer(layer: PcbLayerId) -> Lset {
    if layer == UNDEFINED_LAYER { Lset::EMPTY } else { Lset::of(&[layer]) }
}

fn create_item_for_type(kind: KicadT, container: Container) -> Result<(), String> {
    match (kind, container) {
        (KicadT::PcbPad, Container::Footprint(_)) | (KicadT::PcbField, Container::Footprint(_)) | (KicadT::PcbFootprint, Container::Board) => Ok(()),
        (KicadT::PcbPad, _) => Err(format!("Tried to create a pad in {}, which is not a footprint", container.friendly_name())),
        (KicadT::PcbFootprint, _) => Err(format!("Tried to create a footprint in {}, which is not a board", container.friendly_name())),
        (
            KicadT::PcbTrace
            | KicadT::PcbArc
            | KicadT::PcbVia
            | KicadT::PcbText
            | KicadT::PcbTextbox
            | KicadT::PcbTable
            | KicadT::PcbShape
            | KicadT::PcbPoint
            | KicadT::PcbTarget
            | KicadT::PcbBarcode
            | KicadT::PcbZone
            | KicadT::PcbGroup
            | KicadT::PcbReferenceImage
            | KicadT::PcbDimAligned
            | KicadT::PcbDimOrthogonal
            | KicadT::PcbDimRadial
            | KicadT::PcbDimLeader
            | KicadT::PcbDimCenter,
            _,
        ) => Ok(()),
        (KicadT::PcbTablecell, Container::Table) => Err("Kelvin does not create table cells through the API yet".to_owned()),
        _ => Err(format!("Tried to create an item of type {}, which is unhandled", kicad_t_name(kind))),
    }
}

fn class_name(kind: KicadT) -> &'static str {
    match kind {
        KicadT::PcbTrace => "PCB_TRACK",
        KicadT::PcbArc => "PCB_ARC",
        KicadT::PcbVia => "PCB_VIA",
        KicadT::PcbText => "PCB_TEXT",
        KicadT::PcbTextbox => "PCB_TEXTBOX",
        KicadT::PcbTable => "PCB_TABLE",
        KicadT::PcbShape => "PCB_SHAPE",
        KicadT::PcbPoint => "PCB_POINT",
        KicadT::PcbTarget => "PCB_TARGET",
        KicadT::PcbBarcode => "BARCODE",
        KicadT::PcbZone => "ZONE",
        KicadT::PcbGroup => "PCB_GROUP",
        KicadT::PcbReferenceImage => "PCB_REFERENCE_IMAGE",
        KicadT::PcbPad => "PAD",
        KicadT::PcbField => "PCB_FIELD",
        KicadT::PcbFootprint => "FOOTPRINT",
        KicadT::PcbDimAligned => "PCB_DIM_ALIGNED",
        KicadT::PcbDimOrthogonal => "PCB_DIM_ORTHOGONAL",
        KicadT::PcbDimRadial => "PCB_DIM_RADIAL",
        KicadT::PcbDimLeader => "PCB_DIM_LEADER",
        KicadT::PcbDimCenter => "PCB_DIM_CENTER",
        _ => unreachable!("create_item_for_type refuses the other types"),
    }
}

fn apply_item_settings(all: &mut BTreeMap<Kiid, ItemSettings>, item: &mut NewItem) -> Result<(), OutOfRange> {
    if let Some(settings) = all.remove(&item.uuid()) {
        item.apply_settings(&settings)?;
    }
    if let NewItem::Footprint(footprint) = item {
        for drawing in &mut footprint.drawings {
            if let Some(settings) = all.remove(&drawing.uuid()) {
                apply_drawing_settings(drawing, &settings)?;
            }
        }
    }
    Ok(())
}

enum Unpacked {
    Item(NewItem),
    Invalid(String),
    Undecodable,
}

fn deserialize(kind: KicadT, any: &Any, container: Container, board: &Board, board_uuid: Kiid, resolver: &ItemResolver<'_>, nets: &mut Nets) -> Unpacked {
    let frame = match container {
        Container::Footprint(footprint) => Some((footprint.pos, footprint.layer)),
        _ => None,
    };
    match kind {
        KicadT::PcbTrace => match unpack_any::<bt::Track>(any) {
            Some(msg) => match unpack_track(&msg, nets) {
                Ok(track) => Unpacked::Item(NewItem::Track(BoardTrack::Track(track))),
                Err(error) => Unpacked::Invalid(error.to_string()),
            },
            None => Unpacked::Undecodable,
        },
        KicadT::PcbArc => match unpack_any::<bt::Arc>(any) {
            Some(msg) => match unpack_arc(&msg, nets) {
                Ok(track) => Unpacked::Item(NewItem::Track(BoardTrack::Track(track))),
                Err(error) => Unpacked::Invalid(error.to_string()),
            },
            None => Unpacked::Undecodable,
        },
        KicadT::PcbVia => match unpack_any::<bt::Via>(any) {
            Some(msg) => match unpack_via(&msg, Via::new(), nets) {
                Ok(Some(via)) => Unpacked::Item(NewItem::Track(BoardTrack::Via(via))),
                Ok(None) => Unpacked::Undecodable,
                Err(error) => Unpacked::Invalid(error.to_string()),
            },
            None => Unpacked::Undecodable,
        },
        KicadT::PcbPoint => match unpack_any::<bt::ReferencePoint>(any) {
            Some(msg) => match unpack_point(&msg) {
                Ok(point) => Unpacked::Item(NewItem::Point(point)),
                Err(error) => Unpacked::Invalid(error.to_string()),
            },
            None => Unpacked::Undecodable,
        },
        KicadT::PcbZone => match unpack_any::<bt::Zone>(any) {
            Some(msg) => match unpack_zone(msg, frame.is_some(), nets) {
                Ok(Some(zone)) => Unpacked::Item(NewItem::Zone(zone)),
                Ok(None) => Unpacked::Undecodable,
                Err(error) => Unpacked::Invalid(error.to_string()),
            },
            None => Unpacked::Undecodable,
        },
        KicadT::PcbGroup => match unpack_any::<bt::Group>(any) {
            Some(msg) => {
                let fallback = matches!(resolver, ItemResolver::Scan(..))
                    .then(|| ItemResolver::new(board, board_uuid, msg.items.len()));
                let lookup = fallback.as_ref().unwrap_or(resolver);
                match unpack_group(msg, |id| lookup.resolve(id).is_some()) {
                    Ok(group) => Unpacked::Item(NewItem::Group(group)),
                    Err(error) => Unpacked::Invalid(error.to_string()),
                }
            }
            None => Unpacked::Undecodable,
        },
        KicadT::PcbFootprint => match unpack_any::<bt::FootprintInstance>(any) {
            Some(msg) => match unpack_footprint(msg, board.copper_layer_count, nets) {
                Ok(Some(footprint)) => Unpacked::Item(NewItem::Footprint(footprint)),
                Ok(None) => Unpacked::Undecodable,
                Err(error) => Unpacked::Invalid(error.to_string()),
            },
            None => Unpacked::Undecodable,
        },
        KicadT::PcbPad => {
            let Container::Footprint(footprint) = container else { unreachable!("a pad is made in a footprint") };
            match unpack_any::<bt::Pad>(any) {
                Some(msg) => match unpack_pad(msg, Pad::new(footprint.pos, board.copper_layer_count), nets) {
                    Ok(pad) => Unpacked::Item(NewItem::Pad(pad)),
                    Err(error) => Unpacked::Invalid(error.to_string()),
                },
                None => Unpacked::Undecodable,
            }
        }
        KicadT::PcbField => {
            let Container::Footprint(footprint) = container else { unreachable!("a field is made in a footprint") };
            let text = Text::new_in_footprint(footprint.pos, footprint.layer);
            let mut field = Field { text, id: FieldId::User, ordinal: footprint.next_field_ordinal(), name: String::new() };
            match unpack_any::<bt::Field>(any) {
                Some(msg) => match unpack_field(msg, &mut field) {
                    Ok(()) => Unpacked::Item(NewItem::Field(field)),
                    Err(error) => Unpacked::Invalid(error.to_string()),
                },
                None => Unpacked::Undecodable,
            }
        }
        _ => match unpack_drawing(any, frame, nets) {
            Ok(Some(drawing)) => Unpacked::Item(NewItem::Drawing(drawing)),
            Ok(None) => Unpacked::Undecodable,
            Err(error) => Unpacked::Invalid(error.to_string()),
        },
    }
}

fn reset_child_uuids(footprint: &mut Footprint, mut replace: impl FnMut(Kiid) -> bool) {
    let mut reset = |uuid: &mut Kiid| {
        if replace(*uuid) {
            *uuid = Kiid::random();
        }
    };
    footprint.fields.iter_mut().for_each(|field| reset(&mut field.text.uuid));
    footprint.pads.iter_mut().for_each(|pad| reset(&mut pad.uuid));
    footprint.zones.iter_mut().for_each(|zone| reset(&mut zone.uuid));
    footprint.points.iter_mut().for_each(|point| reset(&mut point.uuid));
    footprint.groups.iter_mut().for_each(|group| reset(&mut group.uuid));
    for drawing in &mut footprint.drawings {
        match drawing {
            Drawing::Shape(shape) => reset(&mut shape.uuid),
            Drawing::Text(text) => reset(&mut text.uuid),
            Drawing::Dimension(dimension) => reset(&mut dimension.text.uuid),
            Drawing::Target(target) => reset(&mut target.uuid),
            Drawing::TextBox(textbox) => reset(&mut textbox.uuid),
            Drawing::ReferenceImage(image) => reset(&mut image.uuid),
            Drawing::Table(table) => {
                reset(&mut table.uuid);
                for cell in &mut table.cells {
                    reset(&mut cell.textbox.uuid);
                }
            }
            Drawing::Barcode(barcode) => reset(&mut barcode.uuid),
        }
    }
}

fn taken_uuids(engine: &Engine, pending: &PendingCommit) -> HashSet<Kiid> {
    let board = engine.design().board_items().map(|(_, item)| item);
    let staged = pending.footprints.values().map(BoardRef::Footprint);
    let mut taken = HashSet::new();
    for item in board.chain(pending.typed.iter().map(BoardItem::as_ref)).chain(staged) {
        take_ids(&mut taken, item);
    }
    taken
}

fn take_ids(taken: &mut HashSet<Kiid>, item: BoardRef) {
    taken.insert(item.uuid());
    pcb_item::each_child_id(item, |id| { taken.insert(id); });
}

fn unlock_zones(item: &mut NewItem) {
    match item {
        NewItem::Zone(zone) => zone.locked = false,
        NewItem::Footprint(footprint) => footprint.zones.iter_mut().for_each(|zone| zone.locked = false),
        _ => {}
    }
}

fn edit_child(footprint: &mut Footprint, id: Kiid, item: Option<NewItem>) {
    match item {
        None => {
            if let Some(field) = footprint.fields.iter_mut().find(|field| field.text.uuid == id) {
                field.text.base.visible = false;
            }
            footprint.pads.retain(|pad| pad.uuid != id);
            footprint.drawings.retain(|drawing| drawing.uuid() != id);
            footprint.zones.retain(|zone| zone.uuid != id);
            footprint.points.retain(|point| point.uuid != id);
            footprint.groups.retain(|group| group.uuid != id);
        }
        Some(NewItem::Pad(pad)) => replace_where(&mut footprint.pads, pad, |pad| pad.uuid == id),
        Some(NewItem::Field(field)) => replace_where(&mut footprint.fields, field, |field| field.text.uuid == id),
        Some(NewItem::Drawing(drawing)) => replace_where(&mut footprint.drawings, drawing, |drawing| drawing.uuid() == id),
        Some(NewItem::Zone(zone)) => replace_where(&mut footprint.zones, zone, |zone| zone.uuid == id),
        Some(NewItem::Point(point)) => replace_where(&mut footprint.points, point, |point| point.uuid == id),
        Some(NewItem::Group(group)) => replace_where(&mut footprint.groups, group, |group| group.uuid == id),
        Some(NewItem::Track(_) | NewItem::Footprint(_)) => {}
    }
}

fn replace_where<T>(items: &mut [T], item: T, matches: impl Fn(&T) -> bool) {
    if let Some(slot) = items.iter_mut().find(|slot| matches(slot)) {
        *slot = item;
    }
}

fn add_child(footprint: &mut Footprint, item: NewItem) {
    match item {
        NewItem::Pad(pad) => footprint.pads.push(pad),
        NewItem::Field(field) => footprint.fields.push(field),
        NewItem::Drawing(drawing) => footprint.drawings.push(drawing),
        NewItem::Zone(zone) => footprint.zones.push(zone),
        NewItem::Point(point) => footprint.points.push(point),
        NewItem::Group(group) => footprint.groups.push(group),
        NewItem::Track(_) | NewItem::Footprint(_) => {}
    }
}

pub(super) fn staged_footprint<'a>(pending: &'a mut PendingCommit, footprint: &Footprint) -> &'a mut Footprint {
    pending.footprints.entry(footprint.uuid).or_insert_with(|| footprint.clone())
}

pub(super) fn item_status(code: cmd::ItemStatusCode, message: impl Into<String>) -> cmd::ItemStatus {
    cmd::ItemStatus { code: code as i32, error_message: message.into() }
}

pub(super) fn call(command: &str, args: serde_json::Value) -> Call {
    Call { command: command.to_owned(), args }
}

fn board_item(board: &Board, item: NewItem) -> Option<BoardItem> {
    Some(match item {
        NewItem::Track(track) => BoardItem::Track(track),
        NewItem::Drawing(mut drawing) => {
            fill_drawing_render_cache(board, &mut drawing);
            BoardItem::Drawing(drawing)
        }
        NewItem::Zone(zone) => BoardItem::Zone(zone),
        NewItem::Point(point) => BoardItem::Point(point),
        NewItem::Group(group) => BoardItem::Group(group),
        NewItem::Footprint(mut footprint) => {
            fill_footprint_render_caches(board, &mut footprint);
            BoardItem::Footprint(footprint)
        }
        NewItem::Pad(_) | NewItem::Field(_) => return None,
    })
}

pub(super) fn replaced(board: &Board, board_uuid: Kiid, live: &BoardItem, any: &Any, nets: &mut Vec<String>) -> Result<BoardItem, ApiResponseStatus> {
    let mut nets = Nets(nets);
    if let (BoardItem::Footprint(live), Some(msg)) = (live, unpack_any::<bt::FootprintInstance>(any)) {
        let footprint = update_in_place(live, &msg, board, &mut nets).map_err(|error| bad_request(error.to_string()))?;
        let mut footprint = footprint.ok_or_else(|| bad_request("the merged footprint has embedded files that cannot be read"))?;
        adopt_stored_arc_centers(&mut footprint, live);
        adopt_stored_unpacked_details(&mut footprint, live);
        return Ok(BoardItem::Footprint(footprint));
    }
    let kind = type_name_from_any(any).ok_or_else(|| bad_request(format!("Could not decode a valid type from {}", any.type_url)))?;
    let resolver = ItemResolver::new(board, board_uuid, 1);
    match deserialize(kind, any, Container::Board, board, board_uuid, &resolver, &mut nets) {
        Unpacked::Item(mut item) => {
            unlock_zones(&mut item);
            board_item(board, item).ok_or_else(|| bad_request("the merged item is not an item of the board"))
        }
        Unpacked::Invalid(message) => Err(bad_request(message)),
        Unpacked::Undecodable => Err(bad_request(format!("could not unpack {} from request", class_name(kind)))),
    }
}

impl PcbHandler {
    pub(super) fn handle_create_update_items_internal(
        &mut self,
        create: bool,
        connection: u64,
        client: &str,
        engine: &mut Engine,
        header: Option<&ct::ItemHeader>,
        items: &[Any],
    ) -> Result<Vec<(cmd::ItemStatus, Any)>, ApiResponseStatus> {
        let container_id = Self::validate_item_header_document(engine, header)?;
        let (_, board) = board(engine)?;
        let container = match container_id {
            None => Container::Board,
            Some(id) => match resolve_item(board, self.board_uuid, id) {
                Some(ItemRef::Board) => Container::Board,
                Some(ItemRef::Footprint(footprint)) => Container::Footprint(footprint),
                Some(ItemRef::Drawing(Drawing::Table(_), _)) => Container::Table,
                Some(_) => return Err(bad_request(format!("The requested container {id} is not a valid board item container"))),
                None => return Err(bad_request(format!("The requested container {id} does not exist in this document"))),
            },
        };
        let pcbnew_python_session = engine.design().keep_nets_on_commit;
        let pending = self.commits.current(connection, client);
        let mut nets = pending.nets.take().unwrap_or_else(|| board.nets.clone());
        let ctx = BoardCtx::new(board, self.board_uuid);
        let mut taken = HashSet::new();
        let footprints: Vec<bt::FootprintInstance> = if create && pcbnew_python_session { items.iter().filter_map(unpack_any).collect() } else { Vec::new() };
        if !footprints.is_empty() {
            taken = taken_uuids(engine, pending);
            taken.insert(self.board_uuid);
            taken.extend(footprints.iter().filter_map(|footprint| Kiid::parse(&footprint.id.as_ref()?.value)));
        }
        let resolver = ItemResolver::new(board, self.board_uuid, items.len());
        let mut results = Vec::new();
        for any in items {
            let Some(mut kind) = type_name_from_any(any) else {
                let message = format!("Could not decode a valid type from {}", any.type_url);
                results.push((item_status(cmd::ItemStatusCode::IscInvalidType, message), any.clone()));
                continue;
            };
            if kind == KicadT::PcbDimension
                && let Some(dimension) = unpack_any::<bt::Dimension>(any)
            {
                kind = match dimension.dimension_style {
                    Some(bt::dimension::DimensionStyle::Aligned(_)) => KicadT::PcbDimAligned,
                    Some(bt::dimension::DimensionStyle::Orthogonal(_)) => KicadT::PcbDimOrthogonal,
                    Some(bt::dimension::DimensionStyle::Radial(_)) => KicadT::PcbDimRadial,
                    Some(bt::dimension::DimensionStyle::Leader(_)) => KicadT::PcbDimLeader,
                    Some(bt::dimension::DimensionStyle::Center(_)) => KicadT::PcbDimCenter,
                    None => KicadT::PcbDimension,
                };
            }
            if let Err(message) = create_item_for_type(kind, container) {
                results.push((item_status(cmd::ItemStatusCode::IscInvalidType, message), any.clone()));
                continue;
            }
            let partial = if !create && backplane::compatible() && kind == KicadT::PcbFootprint {
                unpack_any::<bt::FootprintInstance>(any).and_then(|msg| {
                    let id = Kiid::parse(&msg.id.as_ref()?.value)?;
                    let stored = pending.footprints.get(&id).or_else(|| board.footprints.iter().find(|footprint| footprint.uuid == id).map(|footprint| &**footprint))?;
                    if changes_side(stored, &msg) {
                        return Some(Err(UnpackError::Refused(USE_FLIP.to_string())));
                    }
                    Some(update_footprint(stored, &msg, board, &mut Nets(&mut nets)))
                })
            } else {
                None
            };
            let unpacked = match partial {
                Some(Ok(Some(footprint))) => Unpacked::Item(NewItem::Footprint(footprint)),
                Some(Ok(None)) => Unpacked::Undecodable,
                Some(Err(error)) => Unpacked::Invalid(error.to_string()),
                None => deserialize(kind, any, container, board, self.board_uuid, &resolver, &mut Nets(&mut nets)),
            };
            let mut item = match unpacked {
                Unpacked::Item(item) => item,
                Unpacked::Invalid(message) => {
                    results.push((item_status(cmd::ItemStatusCode::IscInvalidData, message), any.clone()));
                    continue;
                }
                Unpacked::Undecodable => {
                    pending.nets = Some(nets);
                    return Err(bad_request(format!("could not unpack {} from request", class_name(kind))));
                }
            };
            if !pcbnew_python_session {
                unlock_zones(&mut item);
            }
            if let Err(error) = apply_item_settings(&mut self.item_settings, &mut item) {
                results.push((item_status(cmd::ItemStatusCode::IscInvalidData, error.to_string()), any.clone()));
                continue;
            }
            let existing = resolver.resolve(item.uuid()).filter(|found| create || !pending.deletes(found, item.uuid()));
            if create && existing.is_some() {
                let message = format!("an item with UUID {} already exists", item.uuid());
                results.push((item_status(cmd::ItemStatusCode::IscExisting, message), any.clone()));
                continue;
            }
            if !create && existing.is_none() {
                let message = format!("an item with UUID {} does not exist", item.uuid());
                results.push((item_status(cmd::ItemStatusCode::IscNonexistent, message), any.clone()));
                continue;
            }
            if create && !pcbnew_python_session && !board.enabled_layers.and(item.layer_set(board)).any() {
                let message = "attempted to add item with no overlapping layers with the board";
                results.push((item_status(cmd::ItemStatusCode::IscInvalidData, message), any.clone()));
                continue;
            }
            let ok = item_status(cmd::ItemStatusCode::IscOk, "");
            if create {
                if let NewItem::Footprint(footprint) = &mut item {
                    if pcbnew_python_session {
                        taken.insert(footprint.uuid);
                        reset_child_uuids(footprint, |uuid| !taken.insert(uuid));
                    } else {
                        reset_child_uuids(footprint, |_| true);
                    }
                }
                match container {
                    Container::Footprint(footprint) => {
                        let staged = staged_footprint(pending, footprint);
                        let packed = item.item_ref(Some(staged)).pack(&ctx);
                        taken.insert(item.uuid());
                        add_child(staged, item);
                        results.push((ok, packed));
                    }
                    Container::Board | Container::Table => {
                        let packed = item.item_ref(None).pack(&ctx);
                        if let Some(typed) = board_item(board, item) {
                            take_ids(&mut taken, typed.as_ref());
                            pending.calls.push(call(ADD_TYPED, json!({ "index": pending.typed.len() })));
                            pending.typed.push(typed);
                        }
                        results.push((ok, packed));
                    }
                }
                continue;
            }
            let id = item.uuid();
            let packed = match existing.expect("an update names an item") {
                ItemRef::Footprint(stored) => {
                    let NewItem::Footprint(mut footprint) = item else {
                        results.push((ok, Any::default()));
                        continue;
                    };
                    adopt_stored_arc_centers(&mut footprint, stored);
                    if pcbnew_python_session || kelvin_engine::backplane::compatible() {
                        adopt_stored_unpacked_details(&mut footprint, stored);
                    }
                    let packed = ItemRef::Footprint(&footprint).pack(&ctx);
                    pending.footprints.insert(id, footprint);
                    packed
                }
                ItemRef::Pad(_, footprint)
                | ItemRef::Field(_, footprint)
                | ItemRef::Drawing(_, Some(footprint))
                | ItemRef::Zone(_, Some(footprint))
                | ItemRef::Group(_, Some(footprint))
                | ItemRef::Point(_, Some(footprint)) => {
                    let staged = staged_footprint(pending, footprint);
                    let packed = item.item_ref(Some(staged)).pack(&ctx);
                    edit_child(staged, id, Some(item));
                    packed
                }
                ItemRef::Board | ItemRef::Generator(_) => item.item_ref(None).pack(&ctx),
                ItemRef::Track(_) | ItemRef::Drawing(_, None) | ItemRef::Zone(_, None) | ItemRef::Group(_, None) | ItemRef::Point(_, None) => {
                    let packed = item.item_ref(None).pack(&ctx);
                    if let Some(typed) = board_item(board, item) {
                        pending.calls.push(call(REPLACE_TYPED, json!({ "index": pending.typed.len() })));
                        pending.typed.push(typed);
                    }
                    packed
                }
            };
            results.push((ok, packed));
        }
        pending.nets = Some(nets);
        if !self.commits.is_active(connection, client) {
            let message = if create { "Created items via API" } else { "Modified items via API" };
            self.commits.push(engine, connection, client, message)?;
        }
        Ok(results)
    }

    pub(super) fn delete_items_internal(
        &mut self,
        engine: &mut Engine,
        connection: u64,
        client: &str,
        items_to_delete: &mut BTreeMap<Kiid, cmd::ItemDeletionStatus>,
    ) -> Result<(), ApiResponseStatus> {
        let (_, board) = board(engine)?;
        let resolver = ItemResolver::new(board, self.board_uuid, items_to_delete.len());
        let pending = self.commits.current(connection, client);
        for (id, status) in items_to_delete.iter_mut() {
            let Some(item) = resolver.resolve(*id).filter(|found| !pending.deletes(found, *id)) else { continue };
            *status = cmd::ItemDeletionStatus::IdsOk;
            match item {
                ItemRef::Footprint(footprint) => {
                    pending.footprints.remove(&footprint.uuid);
                    pending.calls.push(call("item.delete", json!({ "ids": [footprint.uuid.to_string()] })));
                }
                ItemRef::Pad(_, footprint)
                | ItemRef::Field(_, footprint)
                | ItemRef::Drawing(_, Some(footprint))
                | ItemRef::Zone(_, Some(footprint))
                | ItemRef::Group(_, Some(footprint))
                | ItemRef::Point(_, Some(footprint)) => edit_child(staged_footprint(pending, footprint), *id, None),
                ItemRef::Group(group, None) => pending.calls.push(call("board_item.ungroup", json!({ "ids": [group.uuid.to_string()] }))),
                ItemRef::Generator(generator) => pending.calls.push(call("board_item.ungroup", json!({ "ids": [generator.uuid.to_string()] }))),
                ItemRef::Track(track) => pending.calls.push(call("item.delete", json!({ "ids": [track.uuid().to_string()] }))),
                ItemRef::Drawing(drawing, None) => pending.calls.push(call("item.delete", json!({ "ids": [drawing.uuid().to_string()] }))),
                ItemRef::Zone(zone, None) => pending.calls.push(call("item.delete", json!({ "ids": [zone.uuid.to_string()] }))),
                ItemRef::Point(point, None) => pending.calls.push(call("item.delete", json!({ "ids": [point.uuid.to_string()] }))),
                ItemRef::Board => {}
            }
        }
        if !self.commits.is_active(connection, client) {
            self.commits.push(engine, connection, client, "Deleted items via API")?;
        }
        Ok(())
    }
}
