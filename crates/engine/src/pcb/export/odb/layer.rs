// Port of KiCad 10.0.8 pcbnew/pcb_io/odbpp/odb_entity.cpp (ODB_LAYER_ENTITY).

use std::collections::BTreeMap;

use crate::pcb::board_stackup::synchronize_with_board;
use crate::pcb::layer::*;
use crate::pcb::pad::PadAttrib;
use crate::pcb::setup::StackupItemType;
use crate::pcb::track::BoardTrack;
use crate::pcb::units::mm_to_iu;

use super::component::ComponentsManager;
use super::eda::{FeatureIdType, SubnetRef};
use super::features::FeaturesManager;
use super::util::{gen_legal_entity_name, DrillTools};
use super::{Item, Odb};

pub struct LayerEntity {
    pub items: BTreeMap<i32, Vec<Item>>,
    pub layer: PcbLayerId,
    pub tools: Option<DrillTools>,
    pub components: Option<ComponentsManager>,
    pub features: FeaturesManager,
    pub feature_ids: Vec<(SubnetRef, FeatureIdType, usize)>,
    pub features_text: String,
}

impl Odb<'_> {
    pub(super) fn new_layer_entity(&self, items: BTreeMap<i32, Vec<Item>>, layer: PcbLayerId, name: &str) -> LayerEntity {
        LayerEntity {
            items,
            layer,
            tools: None,
            components: None,
            features: FeaturesManager::new(self.units, name),
            feature_ids: Vec::new(),
            features_text: String::new(),
        }
    }

    pub(super) fn init_layer_entity(&self, name: &str, entity: &mut LayerEntity) {
        if name.contains("drill") {
            self.init_drill_data(name, entity);
            self.init_feature_data(entity);
        } else if ["filling", "capping", "covering", "plugging", "tenting"].iter().any(|kind| name.contains(kind)) {
            self.init_auxilliary_data(name, entity);
            self.init_feature_data(entity);
        } else if entity.layer != UNDEFINED_LAYER {
            self.init_feature_data(entity);
        }
        entity.feature_ids = std::mem::take(&mut entity.features.feature_ids);
        entity.features_text = entity.features.generate_feature_file();
        entity.features = FeaturesManager::new(self.units, name);
    }

    fn init_feature_data(&self, entity: &mut LayerEntity) {
        if entity.items.is_empty() {
            return;
        }
        for &code in &self.net_order {
            let Some(items) = entity.items.get_mut(&code) else { continue };
            items.sort_by_key(|&item| item.order(self.board));
            if items.is_empty() {
                continue;
            }
            self.init_feature_list(&mut entity.features, entity.layer, items);
        }
    }

    fn init_drill_data(&self, name: &str, entity: &mut LayerEntity) {
        let board = self.board;
        entity.items.clear();
        let mut tools = DrillTools::new(self.units.units_str);
        let units = self.units;
        let Some(span) = self.drill_span_names.iter().find(|(_, n)| n.as_str() == name).map(|(span, _)| *span) else {
            entity.tools = Some(tools);
            return;
        };
        let is_backdrill = span.is_backdrill;
        let is_non_plated = span.is_non_plated;
        let is_npth_layer = is_non_plated && !is_backdrill;
        let is_plated_drill_layer = !is_non_plated && !is_backdrill;
        if is_npth_layer || is_plated_drill_layer {
            if let Some(pads) = self.slot_holes.get(&(span.top_layer(), span.bottom_layer())) {
                for &(fi, pi) in pads {
                    let pad = &board.footprints[fi].pads[pi];
                    let pad_is_npth = pad.attribute == PadAttrib::Npth;
                    if is_npth_layer != pad_is_npth {
                        continue;
                    }
                    let drill = pad.padstack.drill.size;
                    tools.add_drill_tool(&units, if pad_is_npth { "NON_PLATED" } else { "PLATED" }, drill.x.min(drill.y), "STANDARD");
                    entity.items.entry(pad.net.max(0)).or_default().push(Item::Pad(fi, pi));
                }
            }
        }
        for &item in self.drill_layers.get(&span).map(Vec::as_slice).unwrap_or_default() {
            match item {
                Item::Track(index) => {
                    let BoardTrack::Via(via) = &board.tracks[index] else { continue };
                    if is_backdrill {
                        let matches = |drill: &crate::pcb::padstack::DrillProps| {
                            drill.start == span.start && drill.end == span.end && (drill.size.x > 0 || drill.size.y > 0)
                        };
                        let padstack = &via.padstack;
                        let drill = if matches(&padstack.secondary_drill) {
                            &padstack.secondary_drill
                        } else if matches(&padstack.tertiary_drill) {
                            &padstack.tertiary_drill
                        } else {
                            continue;
                        };
                        let mut diameter = drill.size.x;
                        if drill.size.y > 0 {
                            diameter = if diameter > 0 { diameter.min(drill.size.y) } else { drill.size.y };
                        }
                        if diameter <= 0 {
                            continue;
                        }
                        tools.add_drill_tool(&units, "NON_PLATED", diameter, "BLIND");
                    } else if is_non_plated {
                        tools.add_drill_tool(&units, "NON_PLATED", via.drill_value(&board.legacy, board.net_name(via.net)), "STANDARD");
                    } else {
                        tools.add_drill_tool(&units, "VIA", via.drill_value(&board.legacy, board.net_name(via.net)), "STANDARD");
                    }
                    entity.items.entry(via.net.max(0)).or_default().push(item);
                }
                Item::Pad(fi, pi) => {
                    let pad = &board.footprints[fi].pads[pi];
                    let pad_is_npth = pad.attribute == PadAttrib::Npth;
                    if (is_npth_layer && !pad_is_npth) || (!is_non_plated && pad_is_npth) {
                        continue;
                    }
                    let drill = pad.padstack.drill.size;
                    let drill_size = if drill.x != drill.y { drill.x.min(drill.y) } else { drill.x };
                    let label = if pad_is_npth || is_non_plated { "NON_PLATED" } else { "PLATED" };
                    tools.add_drill_tool(&units, label, drill_size, if is_backdrill { "BLIND" } else { "STANDARD" });
                    entity.items.entry(pad.net.max(0)).or_default().push(item);
                }
                _ => {}
            }
        }
        entity.tools = Some(tools);
    }

    fn init_auxilliary_data(&self, name: &str, entity: &mut LayerEntity) {
        entity.items.clear();
        for (&(kind, first, second), vias) in &self.auxiliary_layers {
            let Some(layer_name) = self.auxiliary_layer_name(kind, first, second) else { return };
            if gen_legal_entity_name(&layer_name) == name {
                for &index in vias {
                    if let BoardTrack::Via(via) = &self.board.tracks[index] {
                        entity.items.entry(via.net.max(0)).or_default().push(Item::Track(index));
                    }
                }
                break;
            }
        }
    }

    pub(super) fn gen_attr_list(&self, name: &str, entity: &LayerEntity) -> String {
        let stackup = synchronize_with_board(self.board);
        let item = if entity.layer != UNDEFINED_LAYER {
            stackup.items.iter().find(|item| item.layer == entity.layer)
        } else {
            stackup.items.iter().find(|item| {
                item.item_type == StackupItemType::Dielectric
                    && gen_legal_entity_name(&format!("DIELECTRIC_{}", item.dielectric_layer_id)) == name
            })
        };
        let mut out = String::new();
        let Some(item) = item else { return out };
        let prms = &item.sublayers[0];
        let units = &self.units;
        let thickness = prms.thickness;
        if thickness > 0 {
            out.push_str(&format!(".layer_dielectric={}\n", units.data2string(f64::from(thickness))));
        }
        if item.item_type == StackupItemType::Copper {
            let mm = f64::from(thickness) / f64::from(mm_to_iu(1.0));
            let weight = if units.units_str == "MM" { mm * 1000.0 } else { mm / 0.035 };
            out.push_str(&format!(".copper_weight={}\n", units.double2string(weight)));
        }
        if matches!(item.item_type, StackupItemType::Dielectric | StackupItemType::SolderMask) {
            if prms.epsilon_r > 0.0 {
                out.push_str(&format!(".dielectric_constant={}\n", units.double2string(prms.epsilon_r)));
            }
            if prms.loss_tangent > 0.0 {
                out.push_str(&format!(".loss_tangent={}\n", units.double2string(prms.loss_tangent)));
            }
        }
        if !prms.material.is_empty() {
            out.push_str(&format!(".material={}\n", gen_legal_entity_name(&prms.material)));
        }
        out
    }
}
