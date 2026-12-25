// Port of KiCad 10.0.8 pcbnew/api/api_handler_pcb.cpp (handleGetNets, handleGetItemsByNet, handleGetItemsByNetClass,
// parseRequestedItemTypes, handleGetBoardEnabledLayers, handleGetBoardOrigin, handleGetBoardLayerName,
// handleGetBoardLayerByName) and BOARD::GetLayerID of pcbnew/board.cpp.

use std::collections::BTreeSet;

use kelvin_engine::core::{Call, Engine};
use kelvin_engine::core::graphics_defaults;
use kelvin_engine::drawing_sheet::Clock;
use kelvin_engine::font::strings::{expand_text_vars, ExpandFlags};
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::board_connected_item::ItemRef as ConnectedRef;
use kelvin_engine::pcb::item::{Drawing, PCB_ARC_T, PCB_PAD_T, PCB_SHAPE_T, PCB_TRACE_T, PCB_VIA_T, PCB_ZONE_T};
use kelvin_engine::pcb::layer::{Lset, PcbLayerId, PCB_LAYER_ID_COUNT, RESCUE, UNDEFINED_LAYER};
use kelvin_engine::pcb::net_settings::NetSettings;
use kelvin_engine::pcb::text_vars::{board_resolve, set_project_from};
use kelvin_engine::sch::connectivity::graph::wx_cmp;
use prost_types::Any;

use super::{board, validate_document_internal, ItemRef, PcbHandler};
use crate::board::{pack_layer_set, BoardCtx};
use crate::common::expand_environment;
use crate::editor::apply_as;
use crate::enums::{kicad_t_from_proto, layer_from_proto, layer_to_proto, KicadT};
use crate::kiapi::board::commands as bc;
use crate::kiapi::board::{BoardLayerClass, BoardLayerGraphicsDefaults, GraphicsDefaults};
use crate::kiapi::board::types as bt;
use crate::kiapi::common::commands as cmd;
use crate::kiapi::common::types as ct;
use crate::kiapi::common::ApiResponseStatus;
use crate::server::{bad_request, unhandled};
use crate::utils::{pack_vector2, unpack_vector2};

pub(crate) fn validate_document(engine: &Engine, document: Option<&ct::DocumentSpecifier>) -> Result<(), ApiResponseStatus> {
    let document = document.cloned().unwrap_or_default();
    if validate_document_internal(engine, &document) {
        return Ok(());
    }
    if kelvin_engine::backplane::compatible() && document.r#type() == ct::DocumentType::DoctypeSchematic {
        return Err(unhandled());
    }
    let name = match &document.identifier {
        Some(ct::document_specifier::Identifier::BoardFilename(name)) => name.clone(),
        _ => String::new(),
    };
    Err(bad_request(format!("the requested document {name} is not open")))
}

pub(super) fn parse_requested_item_types(types: &[i32]) -> Vec<KicadT> {
    types.iter().filter_map(|&value| kicad_t_from_proto(value)).collect()
}

fn connectivity_type(kind: KicadT) -> Option<i32> {
    Some(match kind {
        KicadT::PcbPad => PCB_PAD_T,
        KicadT::PcbVia => PCB_VIA_T,
        KicadT::PcbTrace => PCB_TRACE_T,
        KicadT::PcbArc => PCB_ARC_T,
        KicadT::PcbShape => PCB_SHAPE_T,
        KicadT::PcbZone => PCB_ZONE_T,
        _ => return None,
    })
}

pub fn connected_item(board: &Board, item: ConnectedRef) -> ItemRef<'_> {
    match item {
        ConnectedRef::Pad { footprint, pad } => {
            let footprint = &board.footprints[footprint as usize];
            ItemRef::Pad(&footprint.pads[pad as usize], footprint)
        }
        ConnectedRef::Track(index) => ItemRef::Track(&board.tracks[index as usize]),
        ConnectedRef::Zone(index) => ItemRef::Zone(&board.zones[index as usize], None),
        ConnectedRef::Shape(index) => ItemRef::Drawing(&board.drawings[index as usize], None),
    }
}

fn nets_by_name(board: &Board) -> Vec<(i32, &str)> {
    let mut nets: Vec<(i32, &str)> = board.nets.iter().enumerate().map(|(code, name)| (code as i32, name.as_str())).collect();
    nets.sort_by(|a, b| wx_cmp(a.1, b.1));
    nets.dedup_by(|a, b| a.1 == b.1);
    nets
}

fn net_settings(engine: &Engine, board: &Board) -> NetSettings {
    NetSettings::load(engine.project.as_ref().map(|project| &project.file), &board.legacy)
}

fn in_net_classes(settings: &NetSettings, net: &str, classes: &BTreeSet<String>) -> bool {
    let nc = settings.effective_net_class(net);
    classes.iter().any(|class| nc.contains_netclass_with_name(class))
}

fn net_item_types(types: &[i32]) -> Result<Vec<i32>, ApiResponseStatus> {
    let mut parsed = parse_requested_item_types(types);
    if !types.is_empty() && parsed.is_empty() {
        return Err(bad_request("none of the requested types are valid for a Board object"));
    }
    if types.is_empty() {
        parsed = vec![KicadT::PcbPad, KicadT::PcbVia, KicadT::PcbTrace, KicadT::PcbArc, KicadT::PcbShape, KicadT::PcbZone];
    }
    Ok(parsed.into_iter().filter_map(connectivity_type).collect())
}

fn net_items(engine: &Engine, ctx: &BoardCtx, board: &Board, codes: impl Iterator<Item = i32>, types: &[i32]) -> Vec<Any> {
    let data = engine.design().connectivity().expect("a loaded board has connectivity data");
    let mut inserted: BTreeSet<Kiid> = BTreeSet::new();
    let mut items = Vec::new();
    for code in codes {
        for item in data.net_items(code, types) {
            let item = connected_item(board, item);
            if inserted.insert(item_uuid(item)) {
                items.push(item.pack(ctx));
            }
        }
    }
    items
}

pub(super) fn connected_ref_by_uuid(board: &Board, uuid: Kiid) -> Option<ConnectedRef> {
    for (footprint, item) in board.footprints.iter().enumerate() {
        if let Some(pad) = item.pads.iter().position(|pad| pad.uuid == uuid) {
            return Some(ConnectedRef::Pad { footprint: footprint as u32, pad: pad as u32 });
        }
    }
    if let Some(index) = board.tracks.iter().position(|track| track.uuid() == uuid) {
        return Some(ConnectedRef::Track(index as u32));
    }
    if let Some(index) = board.zones.iter().position(|zone| zone.uuid == uuid) {
        return Some(ConnectedRef::Zone(index as u32));
    }
    board
        .drawings
        .iter()
        .position(|drawing| matches!(drawing, Drawing::Shape(_)) && drawing.uuid() == uuid)
        .map(|index| ConnectedRef::Shape(index as u32))
}

fn get_layer_id(board: &Board, name: &str) -> PcbLayerId {
    if let Some(index) = board.layers.iter().position(|layer| layer.name == name || layer.user_name == name) {
        return PcbLayerId(index as i32);
    }
    (0..PCB_LAYER_ID_COUNT).map(PcbLayerId).find(|layer| layer.standard_name() == name).unwrap_or(UNDEFINED_LAYER)
}

impl PcbHandler {
    pub(super) fn handle_get_nets(&self, engine: &Engine, request: &bc::GetNets) -> Result<bc::NetsResponse, ApiResponseStatus> {
        validate_document(engine, request.board.as_ref())?;
        let (_, board) = board(engine)?;
        let filter: BTreeSet<String> = request.netclass_filter.iter().cloned().collect();
        let settings = (!filter.is_empty()).then(|| net_settings(engine, board));
        let nets = nets_by_name(board)
            .into_iter()
            .filter(|(_, name)| settings.as_ref().is_none_or(|settings| in_net_classes(settings, name, &filter)))
            .map(|(code, name)| bt::Net { code: Some(bt::NetCode { value: code }), name: name.to_owned() })
            .collect();
        Ok(bc::NetsResponse { nets })
    }

    pub(super) fn handle_get_items_by_net(&self, engine: &Engine, request: &bc::GetItemsByNet) -> Result<cmd::GetItemsResponse, ApiResponseStatus> {
        if Self::validate_item_header_document(engine, request.header.as_ref()).is_err() {
            return Err(unhandled());
        }
        let types = net_item_types(&request.types)?;
        let (_, board) = board(engine)?;
        let ctx = BoardCtx::new(board, self.board_uuid);
        let codes = request.nets.iter().filter_map(|net| board.nets.iter().position(|name| *name == net.name).map(|code| code as i32));
        let items = net_items(engine, &ctx, board, codes, &types);
        Ok(cmd::GetItemsResponse { header: None, status: ct::ItemRequestStatus::IrsOk as i32, items })
    }

    pub(super) fn handle_get_connected_items(&self, engine: &Engine, request: &bc::GetConnectedItems) -> Result<cmd::GetItemsResponse, ApiResponseStatus> {
        if Self::validate_item_header_document(engine, request.header.as_ref()).is_err() {
            return Err(unhandled());
        }
        let parsed = parse_requested_item_types(&request.types);
        let filter_by_type = !request.types.is_empty();
        if filter_by_type && parsed.is_empty() {
            return Err(bad_request("none of the requested types are valid for a Board object"));
        }
        let filter: BTreeSet<i32> = parsed.into_iter().filter_map(connectivity_type).collect();
        let (_, board) = board(engine)?;
        let sources: Vec<ConnectedRef> =
            request.items.iter().filter_map(|id| Kiid::parse(&id.value)).filter_map(|uuid| connected_ref_by_uuid(board, uuid)).collect();
        if sources.is_empty() {
            return Err(bad_request("none of the requested IDs were found or valid connected items"));
        }
        let data = engine.design().connectivity().ok_or_else(|| bad_request("the board has no connectivity data"))?;
        let ctx = BoardCtx::new(board, self.board_uuid);
        let mut inserted: BTreeSet<Kiid> = BTreeSet::new();
        let mut items = Vec::new();
        for source in sources {
            for connected in data.connected_items_clean(board, source, false, false) {
                if filter_by_type && !filter.contains(&board.item_type(connected)) {
                    continue;
                }
                let item = connected_item(board, connected);
                if inserted.insert(item_uuid(item)) {
                    items.push(item.pack(&ctx));
                }
            }
        }
        Ok(cmd::GetItemsResponse { header: None, status: ct::ItemRequestStatus::IrsOk as i32, items })
    }

    pub(super) fn handle_get_items_by_net_class(
        &self,
        engine: &Engine,
        request: &bc::GetItemsByNetClass,
    ) -> Result<cmd::GetItemsResponse, ApiResponseStatus> {
        if Self::validate_item_header_document(engine, request.header.as_ref()).is_err() {
            return Err(unhandled());
        }
        let types = net_item_types(&request.types)?;
        let (_, board) = board(engine)?;
        let classes: BTreeSet<String> = request.net_classes.iter().cloned().collect();
        let settings = net_settings(engine, board);
        let ctx = BoardCtx::new(board, self.board_uuid);
        let codes = nets_by_name(board)
            .into_iter()
            .filter(|(_, name)| classes.is_empty() || in_net_classes(&settings, name, &classes))
            .map(|(code, _)| code);
        let items = net_items(engine, &ctx, board, codes, &types);
        Ok(cmd::GetItemsResponse { header: None, status: ct::ItemRequestStatus::IrsOk as i32, items })
    }

    pub(super) fn handle_get_board_enabled_layers(
        &self,
        engine: &Engine,
        request: &bc::GetBoardEnabledLayers,
    ) -> Result<bc::BoardEnabledLayersResponse, ApiResponseStatus> {
        validate_document(engine, request.board.as_ref())?;
        let (_, board) = board(engine)?;
        let mut enabled = board.enabled_layers;
        enabled.reset(RESCUE);
        let enabled = enabled.or(Lset::all_cu_mask(board.copper_layer_count));
        Ok(bc::BoardEnabledLayersResponse { copper_layer_count: board.copper_layer_count as u32, layers: pack_layer_set(enabled) })
    }

    pub(super) fn handle_get_board_origin(&self, engine: &Engine, request: &bc::GetBoardOrigin) -> Result<ct::Vector2, ApiResponseStatus> {
        validate_document(engine, request.board.as_ref())?;
        let (_, board) = board(engine)?;
        let origin = match request.r#type() {
            bc::BoardOriginType::BotGrid => board.design.grid_origin,
            bc::BoardOriginType::BotDrill => board.design.aux_origin,
            bc::BoardOriginType::BotUnknown => return Err(bad_request("Unexpected origin type")),
        };
        Ok(pack_vector2(origin).unwrap_or_default())
    }

    pub(super) fn handle_get_board_layer_name(&self, engine: &Engine, request: &bc::GetBoardLayerName) -> Result<bc::BoardLayerNameResponse, ApiResponseStatus> {
        validate_document(engine, request.board.as_ref())?;
        let (_, board) = board(engine)?;
        Ok(bc::BoardLayerNameResponse { name: board.layer_name(layer_from_proto(request.layer)) })
    }

    pub(super) fn handle_get_board_layer_by_name(&self, engine: &Engine, request: &bc::GetBoardLayerByName) -> Result<bc::BoardLayerResponse, ApiResponseStatus> {
        validate_document(engine, request.board.as_ref())?;
        let (_, board) = board(engine)?;
        Ok(bc::BoardLayerResponse { layer: layer_to_proto(get_layer_id(board, &request.name)) })
    }
}

impl PcbHandler {
    pub(super) fn handle_get_title_block_info(&self, engine: &Engine, request: &cmd::GetTitleBlockInfo) -> Result<ct::TitleBlockInfo, ApiResponseStatus> {
        validate_document(engine, request.document.as_ref())?;
        let (_, board) = board(engine)?;
        let block = &board.title_block;
        let [comment1, comment2, comment3, comment4, comment5, comment6, comment7, comment8, comment9] = block.comments.clone();
        Ok(ct::TitleBlockInfo {
            title: block.title.clone(),
            date: block.date.clone(),
            revision: block.revision.clone(),
            company: block.company.clone(),
            comment1,
            comment2,
            comment3,
            comment4,
            comment5,
            comment6,
            comment7,
            comment8,
            comment9,
        })
    }

    pub(super) fn handle_get_variants(&self, engine: &Engine, request: &cmd::GetVariants) -> Result<cmd::VariantsResponse, ApiResponseStatus> {
        validate_document(engine, request.document.as_ref())?;
        let (_, board) = board(engine)?;
        let variants =
            board.variants.iter().map(|variant| ct::DesignVariant { name: variant.name.clone(), description: variant.description.clone() }).collect();
        Ok(cmd::VariantsResponse { document: request.document.clone(), variants })
    }

    pub(super) fn handle_get_graphics_defaults(&self, engine: &Engine, request: &bc::GetGraphicsDefaults) -> Result<bc::GraphicsDefaultsResponse, ApiResponseStatus> {
        validate_document(engine, request.board.as_ref())?;
        let classes = [
            BoardLayerClass::BlcSilkscreen,
            BoardLayerClass::BlcCopper,
            BoardLayerClass::BlcEdges,
            BoardLayerClass::BlcCourtyard,
            BoardLayerClass::BlcFabrication,
            BoardLayerClass::BlcOther,
        ];
        let layers = classes
            .into_iter()
            .zip(graphics_defaults(engine.project.as_ref()))
            .map(|(class, defaults)| BoardLayerGraphicsDefaults {
                layer: class as i32,
                line_thickness: Some(ct::Distance { value_nm: i64::from(defaults.line_thickness) }),
                text: Some(ct::TextAttributes {
                    size: Some(ct::Vector2 { x_nm: i64::from(defaults.text_size.x), y_nm: i64::from(defaults.text_size.y) }),
                    stroke_width: Some(ct::Distance { value_nm: i64::from(defaults.text_thickness) }),
                    italic: defaults.text_italic,
                    keep_upright: defaults.text_upright,
                    ..Default::default()
                }),
            })
            .collect();
        Ok(bc::GraphicsDefaultsResponse { defaults: Some(GraphicsDefaults { layers }) })
    }

    pub(super) fn handle_expand_text_variables(&self, engine: &Engine, request: &cmd::ExpandTextVariables) -> Result<cmd::ExpandTextVariablesResponse, ApiResponseStatus> {
        validate_document(engine, request.document.as_ref())?;
        let (path, board) = board(engine)?;
        let mut board = board.clone();
        set_project_from(&mut board, path, engine.project.as_ref().map(|project| &project.file));
        let vars = board.project.as_ref().map(|project| project.vars.clone()).unwrap_or_default();
        let clock = Clock::now();
        let text = request
            .text
            .iter()
            .map(|source| {
                let expanded = expand_text_vars(source, Some(&|token| board_resolve(&board, token, 0)), ExpandFlags::default(), 0);
                if request.expand_env_vars { expand_environment(&expanded, &vars, &clock) } else { expanded }
            })
            .collect();
        Ok(cmd::ExpandTextVariablesResponse { text })
    }

    pub(super) fn handle_set_title_block_info(&self, engine: &mut Engine, client: &str, request: &cmd::SetTitleBlockInfo) -> Result<(), ApiResponseStatus> {
        validate_document(engine, request.document.as_ref())?;
        let args = title_block_arguments(request)?;
        apply_as(engine, client, &[Call { command: "board.set_title_block".to_owned(), args }]).map(|_| ()).map_err(|error| bad_request(error.to_string()))
    }

    pub(super) fn handle_kelvin_command(&self, engine: &mut Engine, client: &str, request: &bc::KelvinCommand) -> Result<(), ApiResponseStatus> {
        Self::validate_item_header_document(engine, request.header.as_ref()).map_err(|_| unhandled())?;
        let args = serde_json::from_str(&request.arguments).map_err(|error| bad_request(error.to_string()))?;
        apply_as(engine, client, &[Call { command: request.name.clone(), args }]).map(|_| ()).map_err(|error| bad_request(error.to_string()))
    }

    pub(super) fn handle_set_board_origin(&self, engine: &mut Engine, client: &str, request: &bc::SetBoardOrigin) -> Result<(), ApiResponseStatus> {
        validate_document(engine, request.board.as_ref())?;
        let kind = match request.r#type() {
            bc::BoardOriginType::BotGrid => "grid",
            bc::BoardOriginType::BotDrill => "drill",
            bc::BoardOriginType::BotUnknown => return Err(bad_request("Unexpected origin type")),
        };
        let origin = unpack_vector2(request.origin.as_ref(), "origin")?;
        let args = serde_json::json!({ "type": kind, "point": [origin.x, origin.y] });
        apply_as(engine, client, &[Call { command: "board.set_origin".to_owned(), args }]).map(|_| ()).map_err(|error| bad_request(error.to_string()))
    }

    pub(super) fn handle_save_document(&self, engine: &mut Engine, request: &cmd::SaveDocument) -> Result<(), ApiResponseStatus> {
        validate_document(engine, request.document.as_ref())?;
        save_board(engine)
    }
}

pub(super) fn save_board(engine: &mut Engine) -> Result<(), ApiResponseStatus> {
    let saved = if kelvin_engine::backplane::compatible() { engine.save_all_but_schematic() } else { engine.save() };
    saved.map(|_| ()).map_err(|error| bad_request(error.to_string()))
}

pub(super) fn item_uuid(item: ItemRef) -> Kiid {
    match item {
        ItemRef::Pad(pad, _) => pad.uuid,
        ItemRef::Track(track) => track.uuid(),
        ItemRef::Zone(zone, _) => zone.uuid,
        ItemRef::Drawing(drawing, _) => drawing.uuid(),
        _ => unreachable!("a connected item is a pad, track, zone or shape"),
    }
}

pub(crate) fn title_block_arguments(request: &cmd::SetTitleBlockInfo) -> Result<serde_json::Value, ApiResponseStatus> {
    let Some(block) = &request.title_block else { return Err(bad_request("SetTitleBlockInfo requires title_block")) };
    Ok(serde_json::json!({
        "title": block.title,
        "date": block.date,
        "revision": block.revision,
        "company": block.company,
        "comment1": block.comment1,
        "comment2": block.comment2,
        "comment3": block.comment3,
        "comment4": block.comment4,
        "comment5": block.comment5,
        "comment6": block.comment6,
        "comment7": block.comment7,
        "comment8": block.comment8,
        "comment9": block.comment9,
    }))
}
