mod associations;
pub(crate) mod board_footprint_properties;
mod cleanup_graphics;
mod cleanup_tracks;
mod create_array;
mod delete_items;
mod dogbone;
mod edit_text_and_graphics;
mod exchange_footprints;
pub mod filter_selection;
mod edit_tracks_and_vias;
pub mod track_via_properties;
pub(crate) mod footprint_checker;
mod test_points;
mod footprint_wizard;
mod footprint_properties;
mod get_footprint;
mod grid_origin;
pub mod move_point;
pub mod design_block_properties;
pub mod group_properties;
mod import_graphics;
mod import_netlist;
pub mod paste_special;
mod move_exact;
mod offset_item;
pub(crate) mod outset;
mod pad_primitives;
mod pad_properties;
mod pair_dimensions;
mod position_relative;
mod push_pad;
mod reannotate;
mod renumber_pads;
mod router_settings;
mod rule_area_properties;
mod imported_layers;
mod multichannel;
mod multichannel_generate;
mod swap_layers;
mod table_properties;
mod teardrops;
mod tuning_settings;
pub mod migrate_3d_models;
mod unused_pads;
mod update_pcb;
pub mod zone_manager;
mod zone_properties;

use super::Dialog;

pub use associations::FOOTPRINT_ASSOCIATIONS;
pub use board_footprint_properties::BOARD_FOOTPRINT_PROPERTIES;
pub use cleanup_graphics::{CLEANUP_GRAPHICS, CLEANUP_GRAPHICS_FOOTPRINT};
pub use cleanup_tracks::CLEANUP_TRACKS_AND_VIAS;
pub use create_array::CREATE_ARRAY;
pub(crate) use create_array::args as create_array_args;
pub use delete_items::DELETE_ITEMS;
pub use dogbone::DOGBONE_CORNERS;
pub use edit_text_and_graphics::{EDIT_TEXT_AND_GRAPHICS, EDIT_TEXT_AND_GRAPHICS_FOOTPRINT};
pub use exchange_footprints::{CHANGE_FOOTPRINTS, UPDATE_FOOTPRINTS};
pub use edit_tracks_and_vias::EDIT_TRACKS_AND_VIAS;
pub use footprint_checker::FOOTPRINT_CHECKER;
pub use footprint_wizard::FOOTPRINT_WIZARD;
pub use footprint_properties::FOOTPRINT_PROPERTIES;
pub use design_block_properties::DESIGN_BLOCK_PROPERTIES;
pub use group_properties::GROUP_PROPERTIES;
pub use get_footprint::GET_FOOTPRINT;
pub use filter_selection::FILTER_SELECTION;
pub use import_graphics::IMPORT_GRAPHICS;
pub use import_netlist::IMPORT_NETLIST;
pub use move_exact::MOVE_EXACT;
pub use offset_item::OFFSET_ITEM;
pub use position_relative::POSITION_RELATIVE;
pub use outset::OUTSET;
pub use grid_origin::GRID_ORIGIN;
pub use pad_properties::{BOARD_PAD_PROPERTIES, FOOTPRINT_PAD_PROPERTIES};
pub use push_pad::PUSH_PAD;
pub use reannotate::REANNOTATE;
pub use pair_dimensions::{PAIR_DIMENSIONS, base as pair_dimensions_base, fill as fill_pair_dimensions};
pub use renumber_pads::RENUMBER_PADS;
pub use router_settings::{ROUTER_SETTINGS, fill as fill_router_settings};
pub use rule_area_properties::RULE_AREA_PROPERTIES;
pub use imported_layers::IMPORTED_LAYERS;
pub use multichannel::{REPEAT_LAYOUT, is_reference_area, needs_reference as repeat_layout_needs_reference, why_not as repeat_layout_why_not};
pub use multichannel_generate::{GENERATE_RULE_AREAS, why_not as generate_rule_areas_why_not};
pub use swap_layers::SWAP_LAYERS;
pub use table_properties::{TABLE_PROPERTIES, syntax_help as table_syntax_help};
pub use track_via_properties::TRACK_VIA_PROPERTIES;
pub use teardrops::TEARDROPS;
pub use tuning_settings::{TUNING_SETTINGS, fill as fill_tuning_settings};
pub use migrate_3d_models::MIGRATE_3D_MODELS;
pub use unused_pads::UNUSED_PADS;
pub use update_pcb::{UPDATE_PCB, changed_options};
pub use zone_manager::{ZONE_MANAGER, pick as zone_manager_pick};
pub use zone_properties::{CONVERT_TO_COPPER_ZONE, CONVERT_TO_NON_COPPER_ZONE, COPPER_ZONE_PROPERTIES, LEGACY_TEARDROP_PROPERTIES, NON_COPPER_ZONE_PROPERTIES, open_convert_to_zone, open_zone_properties};
pub static DIALOGS: &[&Dialog] = &[
    &GRID_ORIGIN,
    &DESIGN_BLOCK_PROPERTIES,
    &MIGRATE_3D_MODELS,
    &TRACK_VIA_PROPERTIES,
    &MOVE_EXACT,
    &OFFSET_ITEM,
    &CREATE_ARRAY,
    &OUTSET,
    &PUSH_PAD,
    &UPDATE_PCB,
    &FOOTPRINT_PROPERTIES,
    &EDIT_TEXT_AND_GRAPHICS,
    &DELETE_ITEMS,
    &DOGBONE_CORNERS,
    &IMPORTED_LAYERS,
    &REPEAT_LAYOUT,
    &GENERATE_RULE_AREAS,
    &SWAP_LAYERS,
    &EDIT_TRACKS_AND_VIAS,
    &UNUSED_PADS,
    &COPPER_ZONE_PROPERTIES,
    &LEGACY_TEARDROP_PROPERTIES,
    &CONVERT_TO_COPPER_ZONE,
    &CONVERT_TO_NON_COPPER_ZONE,
    &FILTER_SELECTION,
    &NON_COPPER_ZONE_PROPERTIES,
    &BOARD_FOOTPRINT_PROPERTIES,
    &TEARDROPS,
    &BOARD_PAD_PROPERTIES,
    &FOOTPRINT_PAD_PROPERTIES,
    &RULE_AREA_PROPERTIES,
    &UPDATE_FOOTPRINTS,
    &CHANGE_FOOTPRINTS,
    &ZONE_MANAGER,
    &CLEANUP_GRAPHICS,
    &CLEANUP_GRAPHICS_FOOTPRINT,
    &CLEANUP_TRACKS_AND_VIAS,
    &POSITION_RELATIVE,
    &IMPORT_GRAPHICS,
    &TABLE_PROPERTIES,
    &REANNOTATE,
    &FOOTPRINT_ASSOCIATIONS,
    &FOOTPRINT_CHECKER,
    &test_points::TEST_POINTS,
    &FOOTPRINT_WIZARD,
    &GET_FOOTPRINT,
    &RENUMBER_PADS,
    &GROUP_PROPERTIES,
    &IMPORT_NETLIST,
];
const LENGTH: &str = "A length in nanometres.";
const ANGLE: &str = "An angle in degrees.";
