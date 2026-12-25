// Port of KiCad 10.0.8 pcbnew/length_delay_calculation/tuning_profile_parameters_user_defined.h and .cpp, with
// TUNING_PROFILE_GEOMETRY_CONTEXT from tuning_profile_parameters_iface.h.

use std::collections::BTreeMap;

use crate::geom::shape_line_chain::ShapeLineChain;
use crate::pcb::layer::PcbLayerId;
use crate::pcb::track::is_copper_layer_lower_than;
use crate::project::project_file::NetClass;

use super::length_delay_calculation::{stackup_height, LengthBoard};
use super::length_delay_calculation_item::{ItemType, LengthDelayCalculationItem, MergeStatus};
use super::tuning_profiles::TuningProfile;

const PCB_IU_PER_MM: f64 = 1e6;

#[derive(Clone, Copy, Debug)]
pub struct TuningProfileGeometryContext<'a> {
    pub net_class: Option<&'a NetClass>,
    pub layer: PcbLayerId,
    pub width: i64,
    pub is_diff_pair_coupled: bool,
    pub diff_pair_coupling_gap: i64,
}

impl Default for TuningProfileGeometryContext<'_> {
    fn default() -> Self {
        TuningProfileGeometryContext {
            net_class: None,
            layer: crate::pcb::layer::UNDEFINED_LAYER,
            width: 0,
            is_diff_pair_coupled: false,
            diff_pair_coupling_gap: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct ViaOverrideCacheKey {
    signal_start: PcbLayerId,
    signal_end: PcbLayerId,
    via_start: PcbLayerId,
    via_end: PcbLayerId,
}

fn tuning_profile_name(net_class: Option<&NetClass>) -> &str {
    net_class.and_then(|nc| nc.tuning_profile.as_deref()).unwrap_or("")
}

#[derive(Clone, Debug, Default)]
pub struct TuningProfileParametersUserDefined {
    delay_profiles_cache: BTreeMap<String, TuningProfile>,
    via_overrides_cache: BTreeMap<String, BTreeMap<ViaOverrideCacheKey, i64>>,
}

impl TuningProfileParametersUserDefined {
    pub fn on_settings_changed(&mut self, profiles: &[TuningProfile]) {
        self.rebuild_caches(profiles);
    }

    pub fn get_propagation_delays(
        &self,
        board: &LengthBoard,
        items: &[LengthDelayCalculationItem<'_>],
        context: &TuningProfileGeometryContext<'_>,
    ) -> Vec<i64> {
        if items.is_empty() {
            return Vec::new();
        }
        let delay_profile_name = tuning_profile_name(items[0].get_effective_net_class());
        let Some(delay_profile) = self.get_tuning_profile(delay_profile_name) else {
            return vec![0; items.len()];
        };
        items.iter().map(|item| self.get_propagation_delay_with(board, item, context, delay_profile)).collect()
    }

    fn get_propagation_delay_with(
        &self,
        board: &LengthBoard,
        item: &LengthDelayCalculationItem<'_>,
        _context: &TuningProfileGeometryContext<'_>,
        delay_profile: &TuningProfile,
    ) -> i64 {
        if item.get_merge_status() == MergeStatus::MergedRetired {
            return 0;
        }

        match item.type_() {
            ItemType::Line => {
                let delay_unit = delay_profile
                    .track_propagation_entries_map
                    .get(&item.get_start_layer())
                    .map_or(0.0, |entry| f64::from(entry.get_delay(false)));
                (delay_unit * (item.get_line().length() as f64 / PCB_IU_PER_MM)) as i64
            }
            ItemType::Via => {
                if !delay_profile.enable_time_domain_tuning {
                    return 0;
                }
                let via = item.get_via();
                self.get_via_propagation_delay_with(
                    board,
                    item.get_start_layer(),
                    item.get_end_layer(),
                    via.start_layer,
                    via.end_layer,
                    delay_profile,
                )
            }
            ItemType::Pad => i64::from(item.get_pad().pad_to_die_delay),
            ItemType::Unknown => 0,
        }
    }

    pub fn get_via_propagation_delay(
        &self,
        board: &LengthBoard,
        signal_start_layer: PcbLayerId,
        signal_end_layer: PcbLayerId,
        via_start_layer: PcbLayerId,
        via_end_layer: PcbLayerId,
        context: &TuningProfileGeometryContext<'_>,
    ) -> i64 {
        match self.get_tuning_profile(tuning_profile_name(context.net_class)) {
            Some(profile) => {
                self.get_via_propagation_delay_with(board, signal_start_layer, signal_end_layer, via_start_layer, via_end_layer, profile)
            }
            None => 0,
        }
    }

    fn get_via_propagation_delay_with(
        &self,
        board: &LengthBoard,
        mut signal_start_layer: PcbLayerId,
        mut signal_end_layer: PcbLayerId,
        mut via_start_layer: PcbLayerId,
        mut via_end_layer: PcbLayerId,
        tuning_profile: &TuningProfile,
    ) -> i64 {
        if is_copper_layer_lower_than(signal_start_layer, signal_end_layer) {
            std::mem::swap(&mut signal_start_layer, &mut signal_end_layer);
        }
        if is_copper_layer_lower_than(via_start_layer, via_end_layer) {
            std::mem::swap(&mut via_start_layer, &mut via_end_layer);
        }

        let via_overrides = &self.via_overrides_cache[&tuning_profile.profile_name];
        let key = ViaOverrideCacheKey {
            signal_start: signal_start_layer,
            signal_end: signal_end_layer,
            via_start: via_start_layer,
            via_end: via_end_layer,
        };
        if let Some(delay) = via_overrides.get(&key) {
            return *delay;
        }

        let distance = f64::from(stackup_height(board, signal_start_layer, signal_end_layer));
        (f64::from(tuning_profile.via_propagation_delay) * (distance / PCB_IU_PER_MM)) as i64
    }

    pub fn get_tuning_profile(&self, delay_profile_name: &str) -> Option<&TuningProfile> {
        self.delay_profiles_cache.get(delay_profile_name)
    }

    fn get_track_delay_per_mm(&self, context: &TuningProfileGeometryContext<'_>) -> f64 {
        let Some(net_class) = context.net_class else {
            return 0.0;
        };
        let Some(profile) = self.get_tuning_profile(tuning_profile_name(Some(net_class))) else {
            return 0.0;
        };
        profile.track_propagation_entries_map.get(&context.layer).map_or(0.0, |entry| f64::from(entry.get_delay(false)))
    }

    pub fn can_calculate_length_for_delay(&self, context: &TuningProfileGeometryContext<'_>) -> bool {
        self.get_track_delay_per_mm(context) > 0.0
    }

    pub fn get_track_length_for_propagation_delay(&self, delay: i64, context: &TuningProfileGeometryContext<'_>) -> i64 {
        let delay_unit = self.get_track_delay_per_mm(context);
        if delay_unit <= 0.0 {
            return 0;
        }
        let length_in_mm = delay as f64 / delay_unit;
        (length_in_mm * PCB_IU_PER_MM) as i64
    }

    pub fn calculate_propagation_delay_for_shape_line_chain(
        &self,
        shape: &ShapeLineChain,
        context: &TuningProfileGeometryContext<'_>,
    ) -> i64 {
        let delay_unit = self.get_track_delay_per_mm(context);
        (delay_unit * (shape.length() as f64 / PCB_IU_PER_MM)) as i64
    }

    fn rebuild_caches(&mut self, profiles: &[TuningProfile]) {
        self.delay_profiles_cache.clear();
        self.via_overrides_cache.clear();

        for profile in profiles {
            self.delay_profiles_cache.insert(profile.profile_name.clone(), profile.clone());
            let via_overrides = self.via_overrides_cache.entry(profile.profile_name.clone()).or_default();
            for via_override in &profile.via_overrides {
                via_overrides.insert(
                    ViaOverrideCacheKey {
                        signal_start: via_override.signal_layer_from,
                        signal_end: via_override.signal_layer_to,
                        via_start: via_override.via_layer_from,
                        via_end: via_override.via_layer_to,
                    },
                    i64::from(via_override.delay),
                );
            }
        }
    }
}
