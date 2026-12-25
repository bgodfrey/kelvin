// Port of KiCad 10.0.8 pcbnew/layer_pairs.cpp.
// The classes LAYER_PAIR and LAYER_PAIR_INFO of include/project/board_project_settings.h and PARAM_LAYER_PAIRS of
// common/project/board_project_settings.cpp (the "board.layer_pairs" list of the project file) are here too.

use serde_json::Value;

use super::project_file::ProjectFile;
use crate::pcb::layer::{B_CU, F_CU, PcbLayerId};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayerPair {
    pub layer_a: PcbLayerId,
    pub layer_b: PcbLayerId,
}

impl LayerPair {
    pub fn new(layer_a: PcbLayerId, layer_b: PcbLayerId) -> LayerPair {
        LayerPair { layer_a, layer_b }
    }

    pub fn has_same_layers(&self, other: &LayerPair) -> bool {
        (self.layer_a == other.layer_a && self.layer_b == other.layer_b) || (self.layer_a == other.layer_b && self.layer_b == other.layer_a)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LayerPairInfo {
    pub pair: LayerPair,
    pub enabled: bool,
    pub name: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LayerPairSettings {
    pairs: Vec<LayerPairInfo>,
    last_manual_pair: Option<LayerPair>,
    current_pair: LayerPair,
}

impl Default for LayerPairSettings {
    fn default() -> LayerPairSettings {
        LayerPairSettings { pairs: Vec::new(), last_manual_pair: None, current_pair: LayerPair::new(F_CU, B_CU) }
    }
}

impl LayerPairSettings {
    pub fn from_project(project: Option<&ProjectFile>) -> LayerPairSettings {
        let mut settings = LayerPairSettings::default();
        if let Some(project) = project {
            settings.set_layer_pairs(&layer_pair_infos(project));
        }
        settings.set_current_layer_pair(LayerPair::new(F_CU, B_CU));
        settings
    }

    fn add_layer_pair_internal(&mut self, info: LayerPairInfo) -> bool {
        if self.pairs.iter().any(|existing| info.pair.has_same_layers(&existing.pair)) {
            return false;
        }
        if self.last_manual_pair.is_some_and(|manual| manual.has_same_layers(&info.pair)) {
            self.last_manual_pair = None;
        }
        self.pairs.push(info);
        true
    }

    pub fn add_layer_pair(&mut self, info: LayerPairInfo) -> bool {
        self.add_layer_pair_internal(info)
    }

    pub fn layer_pairs(&self) -> &[LayerPairInfo] {
        &self.pairs
    }

    pub fn enabled_layer_pairs(&self) -> (Vec<LayerPairInfo>, Option<usize>) {
        let mut enabled = Vec::new();
        let mut current = None;
        if let Some(manual) = self.last_manual_pair {
            enabled.push(LayerPairInfo { pair: manual, enabled: true, name: Some("Manual".to_owned()) });
            if self.current_pair.has_same_layers(&manual) {
                current = Some(0);
            }
        }
        for info in self.pairs.iter().filter(|info| info.enabled) {
            enabled.push(info.clone());
            if self.current_pair.has_same_layers(&info.pair) {
                current = Some(enabled.len() - 1);
            }
        }
        (enabled, current)
    }

    pub fn set_layer_pairs(&mut self, pairs: &[LayerPairInfo]) {
        self.pairs.clear();
        for info in pairs {
            self.add_layer_pair_internal(info.clone());
        }
    }

    pub fn layer_pairs_json(&self) -> Value {
        Value::Array(
            self.pairs
                .iter()
                .map(|info| {
                    let mut item = serde_json::json!({ "topLayer": info.pair.layer_a.0, "bottomLayer": info.pair.layer_b.0, "enabled": info.enabled });
                    if let Some(name) = &info.name {
                        item["name"] = Value::String(name.clone());
                    }
                    item
                })
                .collect(),
        )
    }

    pub fn current_layer_pair(&self) -> LayerPair {
        self.current_pair
    }

    pub fn set_current_layer_pair(&mut self, pair: LayerPair) {
        self.current_pair = pair;
        if !self.pairs.iter().any(|info| info.enabled && info.pair.has_same_layers(&pair)) {
            self.last_manual_pair = Some(pair);
        }
    }
}

pub fn layer_pair_infos(project: &ProjectFile) -> Vec<LayerPairInfo> {
    let Some(Value::Array(items)) = project.get("board.layer_pairs") else { return Vec::new() };
    items
        .iter()
        .filter_map(|item| {
            let layer = |key: &str| item.get(key).and_then(Value::as_i64).and_then(|id| i32::try_from(id).ok()).map(PcbLayerId);
            let pair = LayerPair::new(layer("topLayer")?, layer("bottomLayer")?);
            let enabled = item.get("enabled").and_then(Value::as_bool).unwrap_or(true);
            let name = item.get("name").and_then(Value::as_str).map(str::to_owned);
            Some(LayerPairInfo { pair, enabled, name })
        })
        .collect()
}
