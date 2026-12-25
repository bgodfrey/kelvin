// Port of KiCad 10.0.8 pcbnew/api/api_handler_pcb.cpp (handleGetStackup) and BOARD_STACKUP::Serialize of pcbnew/board_stackup_manager/board_stackup.cpp.

use kelvin_engine::core::Engine;
use kelvin_engine::pcb::board_stackup::board_stackup;
use kelvin_engine::pcb::layer::UNDEFINED_LAYER;
use kelvin_engine::pcb::setup::{is_prm_specified, StackupItem, StackupItemType};
use kelvin_engine::settings::color4d::Color4d;

use super::info::validate_document;
use super::{board, PcbHandler};
use crate::enums::layer_to_proto;
use crate::kiapi::board::commands as bc;
use crate::kiapi::board::{
    board_stackup_layer, BoardEdgeConnector, BoardEdgeConnectorType, BoardEdgeSettings, BoardFinish, BoardImpedanceControl, BoardStackup, BoardStackupDielectricLayer,
    BoardStackupDielectricProperties, BoardStackupDielectricType, BoardStackupLayer, BoardStackupLayerType, BoardStackupSilkscreenLayer, BoardStackupSoldermaskLayer,
    EdgePlating,
};
use crate::kiapi::common::types as ct;
use crate::kiapi::common::ApiResponseStatus;

const KEY_CORE: &str = "core";
const KEY_PREPREG: &str = "prepreg";

fn distance(value: i32) -> Option<ct::Distance> {
    Some(ct::Distance { value_nm: i64::from(value) })
}

fn layer_type(item_type: StackupItemType) -> BoardStackupLayerType {
    match item_type {
        StackupItemType::Copper => BoardStackupLayerType::BsltCopper,
        StackupItemType::Dielectric => BoardStackupLayerType::BsltDielectric,
        StackupItemType::SolderPaste => BoardStackupLayerType::BsltSolderpaste,
        StackupItemType::SolderMask => BoardStackupLayerType::BsltSoldermask,
        StackupItemType::Silkscreen => BoardStackupLayerType::BsltSilkscreen,
    }
}

fn is_color_editable(item_type: StackupItemType) -> bool {
    matches!(item_type, StackupItemType::Dielectric | StackupItemType::SolderMask | StackupItemType::Silkscreen)
}

fn layer_message(item: &StackupItem) -> BoardStackupLayer {
    let first = item.sublayers.first().cloned().unwrap_or_default();
    let mut layer = BoardStackupLayer {
        thickness: distance(first.thickness),
        layer: layer_to_proto(item.layer),
        enabled: true,
        r#type: layer_type(item.item_type) as i32,
        ..Default::default()
    };
    if is_color_editable(item.item_type) && is_prm_specified(&first.color) {
        let color = Color4d::from_string(&first.color);
        layer.color = Some(ct::Color { r: color.r, g: color.g, b: color.b, a: color.a });
    }
    match item.item_type {
        StackupItemType::Copper => layer.material_name = "copper".to_owned(),
        StackupItemType::Dielectric => {
            let r#type = match item.type_name.as_str() {
                KEY_CORE => BoardStackupDielectricType::BsdtCore,
                KEY_PREPREG => BoardStackupDielectricType::BsdtPrepreg,
                _ => BoardStackupDielectricType::BsdtNone,
            };
            let layers = item
                .sublayers
                .iter()
                .map(|sublayer| BoardStackupDielectricProperties {
                    epsilon_r: sublayer.epsilon_r,
                    loss_tangent: sublayer.loss_tangent,
                    material_name: sublayer.material.clone(),
                    thickness: distance(sublayer.thickness),
                    thickness_locked: sublayer.thickness_locked,
                    ..Default::default()
                })
                .collect();
            layer.details = Some(board_stackup_layer::Details::Dielectric(BoardStackupDielectricLayer { layer: layers, r#type: r#type as i32 }));
        }
        StackupItemType::SolderMask => {
            layer.details = Some(board_stackup_layer::Details::Soldermask(BoardStackupSoldermaskLayer {
                epsilon_r: first.epsilon_r,
                loss_tangent: first.loss_tangent,
                material_name: first.material,
                thickness: distance(first.thickness),
            }));
        }
        StackupItemType::Silkscreen => {
            layer.details = Some(board_stackup_layer::Details::Silkscreen(BoardStackupSilkscreenLayer { material_name: first.material }));
        }
        StackupItemType::SolderPaste => {}
    }
    layer
}

impl PcbHandler {
    pub(super) fn handle_get_stackup(&self, engine: &Engine, request: &bc::GetBoardStackup) -> Result<bc::BoardStackupResponse, ApiResponseStatus> {
        validate_document(engine, request.board.as_ref())?;
        let (_, board) = board(engine)?;
        let stackup = board_stackup(board);
        let connector = match stackup.edge_connector_constraints {
            1 => BoardEdgeConnectorType::BectPlain,
            2 => BoardEdgeConnectorType::BectBeveled,
            _ => BoardEdgeConnectorType::BectNone,
        };
        let layers = stackup
            .items
            .iter()
            .map(|item| {
                let mut layer = layer_message(item);
                if item.item_type != StackupItemType::Dielectric && item.layer != UNDEFINED_LAYER {
                    layer.user_name = board.layer_name(item.layer);
                }
                layer
            })
            .collect();
        Ok(bc::BoardStackupResponse {
            stackup: Some(BoardStackup {
                finish: Some(BoardFinish { type_name: stackup.finish_type }),
                impedance: Some(BoardImpedanceControl { is_controlled: stackup.has_dielectric_constrains }),
                edge: Some(BoardEdgeSettings {
                    connector: Some(BoardEdgeConnector { r#type: connector as i32 }),
                    castellation: None,
                    plating: Some(EdgePlating { has_edge_plating: stackup.edge_plating }),
                }),
                layers,
            }),
        })
    }
}
