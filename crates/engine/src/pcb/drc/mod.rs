// Port of KiCad 10.0.8 pcbnew/drc/.

pub mod annular_width;
pub mod cache;
pub mod code;
pub mod connection_width;
pub mod connectivity;
pub mod copper_clearance;
mod copper_outside_board;
pub mod courtyard_clearance;
pub mod creepage;
mod creepage_graph;
mod creepage_shapes;
pub mod describe;
pub mod diff_pair_coupling;
pub mod disallow;
pub mod dp_suffix;
pub mod edge_clearance;
pub mod engine;
pub mod eval;
mod eval_report;
pub mod footprint_checks;
pub mod footprint_diff;
pub mod footprint_needs_update;
pub mod geometry;
pub mod hole_size;
pub mod interactive_courtyard_clearance;
pub mod hole_to_hole;
pub mod incremental;
pub mod inspection;
mod inspection_clearance;
mod inspection_diff;
pub mod item_props;
pub mod job;
pub mod library_parity;
pub mod line_width;
pub mod marker_list;
pub mod matched_length;
pub mod misc;
pub mod net_rules;
mod off_board;
pub mod phase;
mod misc_outline;
pub mod physical_clearance;
pub mod provider;
pub mod registry;
pub mod report;
pub mod rtree;
pub mod rule_editor;
pub mod rule_text;
pub mod show_matches;
pub mod run;
pub mod schematic_parity;
pub mod silk_clearance;
pub mod sliver_checker;
pub mod solder_mask;
pub mod text_dims;
pub mod text_mirroring;
pub mod track_angle;
pub mod track_segment_length;
pub mod track_width;
pub mod via_diameter;
pub mod via_stack;
pub mod zone_connections;
pub mod zone_query;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod incremental_formal_tests;
#[cfg(test)]
mod incremental_sweep_tests;
#[cfg(test)]
mod incremental_tests;
#[cfg(test)]
mod tests_clearance;
#[cfg(test)]
pub(crate) mod tests_maintained;
#[cfg(test)]
mod tests_misc;
#[cfg(test)]
mod tests_zone_filler;
