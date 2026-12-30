// Port of KiCad 10.0.8 pcbnew/api/api_handler_pcb.cpp (handleGetSelection, handleClearSelection, handleAddToSelection,
// handleRemoveFromSelection, handleSaveSelectionToString, handleGetVisibleLayers, handleSetVisibleLayers, handleGetActiveLayer, handleSetActiveLayer,
// handleGetBoardEditorAppearanceSettings, handleSetBoardEditorAppearanceSettings), PCB_SELECTION_TOOL::select of
// pcbnew/tools/pcb_selection_tool.cpp, and the enum conversions of pcbnew/api/api_pcb_enums.cpp.

use std::collections::{BTreeSet, HashSet};

use kelvin_engine::core::{Call, Engine};
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::layer::{
    parse_hex_bits, Lset, PcbLayerId, B_ADHES, B_CRTYD, B_CU, B_FAB, B_MASK, B_PASTE, B_SILKS, CMTS_USER, DWGS_USER, ECO1_USER, ECO2_USER, EDGE_CUTS,
    F_ADHES, F_CRTYD, F_CU, F_FAB, F_MASK, F_PASTE, F_SILKS, IN1_CU, IN30_CU, MARGIN, RESCUE, USER_1,
};

use super::info::parse_requested_item_types;
use super::info::validate_document;
use super::items::ItemResolver;
use super::{board, ItemRef, PcbHandler};
use crate::board::{pack_layer_set, unpack_layer_set, BoardCtx};
use crate::editor::apply_as;
use crate::enums::{layer_from_proto, layer_to_proto, KicadT};
use crate::kiapi::board::commands as bc;
use crate::kiapi::common::commands as cmd;
use crate::kiapi::common::ApiResponseStatus;
use crate::server::{bad_request, unhandled};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Appearance {
    pub contrast: i64,
    pub net_color: i64,
    pub flipped: bool,
    pub ratsnest: i64,
}

#[derive(Clone, Copy, PartialEq)]
pub struct EditorView {
    pub visible: Lset,
    pub active: PcbLayerId,
    pub appearance: Appearance,
}

#[derive(Default)]
pub struct Session {
    selection: Vec<Kiid>,
    visible: Option<Lset>,
    active: Option<PcbLayerId>,
    appearance: Option<Appearance>,
    pub(super) plan_view: (bool, bool),
}

fn local_board_settings(engine: &Engine) -> Option<kelvin_engine::project::local_settings::BoardLocalSettings> {
    engine.project.as_ref().and_then(|project| project.local_settings.as_ref()).map(kelvin_engine::project::local_settings::LocalSettings::board)
}

fn kicad_layer_name(layer: PcbLayerId) -> String {
    let fixed = [
        (F_CU, "F_Cu"),
        (B_CU, "B_Cu"),
        (B_ADHES, "B_Adhes"),
        (F_ADHES, "F_Adhes"),
        (B_PASTE, "B_Paste"),
        (F_PASTE, "F_Paste"),
        (B_SILKS, "B_SilkS"),
        (F_SILKS, "F_SilkS"),
        (B_MASK, "B_Mask"),
        (F_MASK, "F_Mask"),
        (DWGS_USER, "Dwgs_User"),
        (CMTS_USER, "Cmts_User"),
        (ECO1_USER, "Eco1_User"),
        (ECO2_USER, "Eco2_User"),
        (EDGE_CUTS, "Edge_Cuts"),
        (MARGIN, "Margin"),
        (B_CRTYD, "B_CrtYd"),
        (F_CRTYD, "F_CrtYd"),
        (B_FAB, "B_Fab"),
        (F_FAB, "F_Fab"),
        (RESCUE, "Rescue"),
    ];
    if let Some((_, name)) = fixed.iter().find(|(id, _)| *id == layer) {
        return (*name).to_owned();
    }
    if (IN1_CU.0..=IN30_CU.0).contains(&layer.0) && layer.0 % 2 == 0 {
        return format!("In{}_Cu", (layer.0 - IN1_CU.0) / 2 + 1);
    }
    if layer.0 >= USER_1.0 && (layer.0 - USER_1.0) % 2 == 0 {
        return format!("User_{}", (layer.0 - USER_1.0) / 2 + 1);
    }
    "UNDEFINED_LAYER".to_owned()
}

fn selected_id(item: ItemRef, id: Kiid) -> Kiid {
    match item {
        ItemRef::Drawing(drawing, _) => drawing.uuid(),
        _ => id,
    }
}

fn footprint_of(item: ItemRef) -> Option<Kiid> {
    match item {
        ItemRef::Pad(_, footprint)
        | ItemRef::Field(_, footprint)
        | ItemRef::Drawing(_, Some(footprint))
        | ItemRef::Zone(_, Some(footprint))
        | ItemRef::Group(_, Some(footprint))
        | ItemRef::Point(_, Some(footprint)) => Some(footprint.uuid),
        _ => None,
    }
}

impl PcbHandler {
    pub fn set_selection(&mut self, ids: Vec<Kiid>) {
        self.session.selection = ids;
    }

    pub fn selection(&self) -> Vec<Kiid> {
        self.session.selection.clone()
    }

    pub fn set_view(&mut self, view: EditorView) {
        self.session.visible = Some(view.visible);
        self.session.active = Some(view.active);
        self.session.appearance = Some(view.appearance);
    }

    pub fn set_plan_view(&mut self, shown: bool, busy: bool) {
        self.session.plan_view = (shown, busy);
    }

    pub fn view(&self) -> Option<EditorView> {
        Some(EditorView { visible: self.session.visible?, active: self.session.active?, appearance: self.session.appearance? })
    }

    fn selected_items_with(&self, board: &Board, resolver: &ItemResolver<'_>, filter: &BTreeSet<KicadT>) -> Vec<prost_types::Any> {
        let ctx = BoardCtx::new(board, self.board_uuid);
        self.session
            .selection
            .iter()
            .filter_map(|id| resolver.resolve(*id))
            .filter(|item| !matches!(item, ItemRef::Board) && (filter.is_empty() || item.kicad_type().is_some_and(|kind| filter.contains(&kind))))
            .map(|item| item.pack(&ctx))
            .collect()
    }

    fn selected_items(&self, engine: &Engine, filter: &BTreeSet<KicadT>) -> Result<Vec<prost_types::Any>, ApiResponseStatus> {
        let (_, board) = board(engine)?;
        let resolver = ItemResolver::new(board, self.board_uuid, self.session.selection.len());
        Ok(self.selected_items_with(board, &resolver, filter))
    }

    fn selection_document(&self, engine: &Engine, header: Option<&crate::kiapi::common::types::ItemHeader>) -> Result<(), ApiResponseStatus> {
        if Self::validate_item_header_document(engine, header).is_err() {
            return Err(unhandled());
        }
        Ok(())
    }

    pub(super) fn handle_get_selection(&self, engine: &Engine, request: &cmd::GetSelection) -> Result<cmd::SelectionResponse, ApiResponseStatus> {
        self.selection_document(engine, request.header.as_ref())?;
        let filter: BTreeSet<KicadT> = parse_requested_item_types(&request.types).into_iter().collect();
        Ok(cmd::SelectionResponse { items: self.selected_items(engine, &filter)? })
    }

    pub(super) fn handle_save_selection_to_string(&self, engine: &Engine) -> Result<cmd::SavedSelectionResponse, ApiResponseStatus> {
        if self.session.selection.is_empty() {
            return Ok(cmd::SavedSelectionResponse::default());
        }
        let ids: Vec<String> = self.session.selection.iter().map(Kiid::to_string).collect();
        let copied = engine.query("clipboard.copy", &serde_json::json!({ "ids": ids })).map_err(|error| bad_request(error.to_string()))?;
        Ok(cmd::SavedSelectionResponse { ids: Vec::new(), contents: copied["text"].as_str().unwrap_or_default().to_owned() })
    }

    pub(super) fn handle_clear_selection(&mut self, engine: &Engine, request: &cmd::ClearSelection) -> Result<(), ApiResponseStatus> {
        self.selection_document(engine, request.header.as_ref())?;
        self.session.selection.clear();
        Ok(())
    }

    pub(super) fn handle_add_to_selection(&mut self, engine: &Engine, request: &cmd::AddToSelection) -> Result<cmd::SelectionResponse, ApiResponseStatus> {
        self.selection_document(engine, request.header.as_ref())?;
        let (_, board) = board(engine)?;
        let resolver = ItemResolver::new(board, self.board_uuid, request.items.len().saturating_add(self.session.selection.len()));
        let mut present: HashSet<Kiid> = self.session.selection.iter().copied().collect();
        for id in &request.items {
            let Some(uuid) = Kiid::parse(&id.value) else { continue };
            let Some(item) = resolver.resolve(uuid) else { continue };
            let uuid = selected_id(item, uuid);
            if matches!(item, ItemRef::Board) || present.contains(&uuid) {
                continue;
            }
            if footprint_of(item).is_some_and(|footprint| present.contains(&footprint)) {
                continue;
            }
            present.insert(uuid);
            self.session.selection.push(uuid);
        }
        Ok(cmd::SelectionResponse { items: self.selected_items_with(board, &resolver, &BTreeSet::new()) })
    }

    pub(super) fn handle_remove_from_selection(&mut self, engine: &Engine, request: &cmd::RemoveFromSelection) -> Result<cmd::SelectionResponse, ApiResponseStatus> {
        self.selection_document(engine, request.header.as_ref())?;
        let (_, board) = board(engine)?;
        let resolver = ItemResolver::new(board, self.board_uuid, request.items.len().saturating_add(self.session.selection.len()));
        let removed: BTreeSet<Kiid> =
            request.items.iter().filter_map(|id| Kiid::parse(&id.value)).map(|id| resolver.resolve(id).map_or(id, |item| selected_id(item, id))).collect();
        self.session.selection.retain(|id| !removed.contains(id));
        Ok(cmd::SelectionResponse { items: self.selected_items_with(board, &resolver, &BTreeSet::new()) })
    }

    fn visible_layers(&self, engine: &Engine) -> Result<Lset, ApiResponseStatus> {
        if let Some(visible) = self.session.visible {
            return Ok(visible);
        }
        let (_, board) = board(engine)?;
        let mut enabled = board.enabled_layers.seq();
        if enabled.any(|layer| !board.layers[layer.0 as usize].visible) {
            return Ok(Lset::of(&board.enabled_layers.seq().filter(|layer| board.layers[layer.0 as usize].visible).collect::<Vec<_>>()));
        }
        let bits = local_board_settings(engine).and_then(|local| parse_hex_bits(&local.visible_layers, 128));
        Ok(Lset(bits.unwrap_or(u128::MAX)))
    }

    pub(super) fn handle_get_visible_layers(&self, engine: &Engine, request: &bc::GetVisibleLayers) -> Result<bc::BoardLayers, ApiResponseStatus> {
        validate_document(engine, request.board.as_ref())?;
        Ok(bc::BoardLayers { layers: pack_layer_set(self.visible_layers(engine)?) })
    }

    pub(super) fn handle_set_visible_layers(&mut self, engine: &Engine, request: &bc::SetVisibleLayers) -> Result<(), ApiResponseStatus> {
        validate_document(engine, request.board.as_ref())?;
        let (_, board) = board(engine)?;
        let mut visible = Lset::EMPTY;
        for &value in &request.layers {
            let layer = layer_from_proto(value);
            if board.enabled_layers.contains(layer) {
                visible.set(layer);
            }
        }
        self.session.visible = Some(visible);
        Ok(())
    }

    pub(super) fn handle_set_board_enabled_layers(
        &mut self,
        engine: &mut Engine, client: &str,
        request: &bc::SetBoardEnabledLayers,
    ) -> Result<bc::BoardEnabledLayersResponse, ApiResponseStatus> {
        validate_document(engine, request.board.as_ref())?;
        if request.copper_layer_count % 2 != 0 {
            return Err(bad_request("copper_layer_count must be an even number"));
        }
        if request.copper_layer_count > 32 {
            return Err(bad_request("copper_layer_count must be below %d"));
        }
        let visible = self.visible_layers(engine)?;
        let previous = board(engine)?.1.enabled_layers;
        let names: Vec<String> = unpack_layer_set(&request.layers).seq().map(PcbLayerId::name).collect();
        let call = Call { command: "board.set_enabled_layers".to_string(), args: serde_json::json!({ "layers": names, "copper_layers": request.copper_layer_count }) };
        let applied = apply_as(engine, client, &[call]).map_err(|error| bad_request(error.to_string()))?;
        let removed = applied.output.iter().any(|output| output["removed_layers"].as_array().is_some_and(|layers| !layers.is_empty()));
        let enabled = board(engine)?.1.enabled_layers;
        let changed = enabled.without(previous).or(previous.without(enabled));
        self.session.visible = Some(visible.or(changed));
        if removed {
            self.session.selection.clear();
        }
        Ok(bc::BoardEnabledLayersResponse { copper_layer_count: request.copper_layer_count, layers: pack_layer_set(enabled) })
    }

    fn active_layer(&self, engine: &Engine) -> PcbLayerId {
        self.session.active.unwrap_or_else(|| PcbLayerId(local_board_settings(engine).map_or(0, |local| local.active_layer as i32)))
    }

    pub(super) fn handle_get_active_layer(&self, engine: &Engine, request: &bc::GetActiveLayer) -> Result<bc::BoardLayerResponse, ApiResponseStatus> {
        validate_document(engine, request.board.as_ref())?;
        Ok(bc::BoardLayerResponse { layer: layer_to_proto(self.active_layer(engine)) })
    }

    pub(super) fn handle_set_active_layer(&mut self, engine: &Engine, request: &bc::SetActiveLayer) -> Result<(), ApiResponseStatus> {
        validate_document(engine, request.board.as_ref())?;
        let layer = layer_from_proto(request.layer);
        let (_, board) = board(engine)?;
        if !board.enabled_layers.contains(layer) {
            return Err(bad_request(format!("Layer {} is not a valid layer for the given board", kicad_layer_name(layer))));
        }
        self.session.active = Some(layer);
        Ok(())
    }

    fn appearance(&self, engine: &Engine) -> Appearance {
        self.session.appearance.unwrap_or_else(|| {
            let local = local_board_settings(engine);
            Appearance {
                contrast: local.as_ref().map_or(0, |local| local.high_contrast_mode),
                net_color: local.as_ref().map_or(1, |local| local.net_color_mode),
                flipped: false,
                ratsnest: 0,
            }
        })
    }

    pub(super) fn handle_get_appearance(&self, engine: &Engine) -> bc::BoardEditorAppearanceSettings {
        let appearance = self.appearance(engine);
        bc::BoardEditorAppearanceSettings {
            inactive_layer_display: (appearance.contrast + 1) as i32,
            net_color_display: (appearance.net_color + 1) as i32,
            board_flip: if appearance.flipped { bc::BoardFlipMode::BfmFlippedX } else { bc::BoardFlipMode::BfmNormal } as i32,
            ratsnest_display: (appearance.ratsnest + 1) as i32,
        }
    }

    pub(super) fn handle_set_appearance(&mut self, request: &bc::SetBoardEditorAppearanceSettings) {
        let settings = request.settings.unwrap_or_default();
        self.session.appearance = Some(Appearance {
            contrast: match settings.inactive_layer_display() {
                bc::InactiveLayerDisplayMode::IldmDimmed => 1,
                bc::InactiveLayerDisplayMode::IldmHidden => 2,
                _ => 0,
            },
            net_color: match settings.net_color_display() {
                bc::NetColorDisplayMode::NcdmAll => 0,
                bc::NetColorDisplayMode::NcdmOff => 2,
                _ => 1,
            },
            flipped: settings.board_flip() == bc::BoardFlipMode::BfmFlippedX,
            ratsnest: match settings.ratsnest_display() {
                bc::RatsnestDisplayMode::RdmVisibleLayers => 1,
                _ => 0,
            },
        });
    }
}
