// Port of KiCad 10.0.8 pcbnew/router/pns_sizes_settings.h and pns_sizes_settings.cpp.

use std::collections::BTreeMap;

use crate::settings::layer_ids::{B_CU, F_CU};

use super::pns_via::ViaType;

#[derive(Clone, Debug, PartialEq)]
pub struct SizesSettings {
    pub clearance: i32,
    pub min_clearance: i32,
    pub track_width: i32,
    pub track_width_is_explicit: bool,
    pub board_min_track_width: i32,
    pub via_type: ViaType,
    pub via_diameter: i32,
    pub via_drill: i32,
    pub diff_pair_width: i32,
    pub diff_pair_gap: i32,
    pub diff_pair_via_gap: i32,
    pub diff_pair_via_gap_same_as_trace_gap: bool,
    pub hole_to_hole: i32,
    pub diff_pair_hole_to_hole: i32,
    pub diff_pair_copper_to_hole: i32,
    pub layer_pairs: BTreeMap<i32, i32>,
    pub clearance_source: String,
    pub width_source: String,
    pub diff_pair_width_source: String,
    pub diff_pair_gap_source: String,
}

impl Default for SizesSettings {
    fn default() -> SizesSettings {
        SizesSettings {
            clearance: 0,
            min_clearance: 0,
            track_width: 155000,
            track_width_is_explicit: true,
            board_min_track_width: 0,
            via_type: ViaType::Through,
            via_diameter: 600000,
            via_drill: 250000,
            diff_pair_width: 125000,
            diff_pair_gap: 180000,
            diff_pair_via_gap: 180000,
            diff_pair_via_gap_same_as_trace_gap: true,
            hole_to_hole: 0,
            diff_pair_hole_to_hole: 0,
            diff_pair_copper_to_hole: 0,
            layer_pairs: BTreeMap::new(),
            clearance_source: String::new(),
            width_source: String::new(),
            diff_pair_width_source: String::new(),
            diff_pair_gap_source: String::new(),
        }
    }
}

impl SizesSettings {
    pub fn clear_layer_pairs(&mut self) {
        self.layer_pairs.clear();
    }

    pub fn add_layer_pair(&mut self, l1: i32, l2: i32) {
        let top = l1.min(l2);
        let bottom = l1.max(l2);
        self.layer_pairs.insert(bottom, top);
        self.layer_pairs.insert(top, bottom);
    }

    pub fn diff_pair_via_gap(&self) -> i32 {
        if self.diff_pair_via_gap_same_as_trace_gap { self.diff_pair_gap } else { self.diff_pair_via_gap }
    }

    pub fn paired_layer(&self, layer_id: i32) -> Option<i32> {
        self.layer_pairs.get(&layer_id).copied()
    }

    pub(super) fn layer_after_via(&self, layer: i32) -> i32 {
        self.paired_layer(layer).unwrap_or_else(|| self.get_layer_top())
    }

    pub fn get_layer_top(&self) -> i32 {
        match self.layer_pairs.iter().next() {
            Some((first, _)) => *first,
            None => F_CU,
        }
    }

    pub fn get_layer_bottom(&self) -> i32 {
        match self.layer_pairs.iter().next() {
            Some((_, second)) => *second,
            None => B_CU,
        }
    }

    pub fn effective_diff_pair_via_gap(&self) -> i32 {
        let annular_ring = (self.via_diameter - self.via_drill) / 2;
        self.diff_pair_via_gap()
            .max(self.diff_pair_hole_to_hole - 2 * annular_ring)
            .max(self.diff_pair_copper_to_hole - annular_ring)
    }
}
