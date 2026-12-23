use crate::kicad11::blocks_route;
use super::CommandError;
use super::design::Design;

const ROUTING: &[&str] = &[
    "board.autoroute",
    "board.autoroute_selected",
    "board.fanout",
    "board.move_tuning_pattern",
    "board.place_tuning_pattern",
    "board.route",
    "board.route_diff_pair",
    "board.route_selected_anchors",
    "board.stitch_vias",
    "board.xray_widen",
];

fn readable_for_routing(design: &Design) -> Result<(), CommandError> {
    let found = design.board.as_ref().and_then(|(_, board)| blocks_route(&board.unread()));
    found.map_or(Ok(()), |message| Err(CommandError::Refused(message)))
}

const COMMANDS: &[&str] = &[
    "board.add_barcode",
    "board.add_board_characteristics",
    "board.add_dimension_aligned",
    "board.add_dimension_center",
    "board.add_dimension_leader",
    "board.add_dimension_orthogonal",
    "board.add_dimension_radial",
    "board.add_footprint_embedded_file",
    "board.add_footprint_field",
    "board.add_microwave_gap",
    "board.add_microwave_inductor",
    "board.add_microwave_stub",
    "board.add_microwave_stub_arc",
    "board.add_point",
    "board.add_reference_image",
    "board.add_rule_area",
    "board.add_stackup_table",
    "board.add_table",
    "board.add_text",
    "board.add_text_box",
    "board.add_track",
    "board.add_via",
    "board.add_zone",
    "board.add_zone_cutout",
    "board.add_zone_similar",
    "board.auto_migrate_3d_models",
    "board.autoplace_offboard",
    "board.autoplace_selected",
    "board.autoroute",
    "board.autoroute_selected",
    "board.collect_3d_models",
    "board.decouple",
    "board.delete_items",
    "board.edit_barcode",
    "board.edit_text_and_graphics",
    "board.edit_tracks_and_vias",
    "board.edit_zone",
    "board.exchange_footprints",
    "board.export_table_csv",
    "board.find_footprint",
    "board.footprint_associations",
    "board.generate_rule_areas",
    "board.import_graphics",
    "board.migrate_3d_models",
    "board.move_tuning_pattern",
    "board.open_channel",
    "board.optimize_tracks",
    "board.place_group",
    "board.place_tuning_pattern",
    "board.regenerate_generators",
    "board.remove_embedded_file",
    "board.remove_footprint_embedded_file",
    "board.remove_unused_pad_layers",
    "board.repeat_layout",
    "board.route",
    "board.route_diff_pair",
    "board.set_footprint_embedded_fonts",
    "board.set_footprint_models",
    "board.set_footprint_properties",
    "board.set_pad_properties",
    "board.step_sizes",
    "board.swap_layers",
    "board.table_add_column_after",
    "board.table_add_column_before",
    "board.table_add_row_above",
    "board.table_add_row_below",
    "board.table_delete_columns",
    "board.table_delete_rows",
    "board.table_merge_cells",
    "board.table_unmerge_cells",
    "board_finish.set",
    "board_group.set",
    "board_item.add_to_group",
    "board_item.align",
    "board_item.chamfer_lines",
    "board_item.change_track_width",
    "board_item.convert_to_arc",
    "board_item.convert_to_lines",
    "board_item.convert_to_polygon",
    "board_item.convert_to_rule_area",
    "board_item.convert_to_tracks",
    "board_item.convert_to_zone",
    "board_item.create_array",
    "board_item.delete",
    "board_item.distribute",
    "board_item.dogbone_corners",
    "board_item.extend_lines",
    "board_item.fillet_lines",
    "board_item.fillet_tracks",
    "board_item.group",
    "board_item.heal_shapes",
    "board_item.intersect_polygons",
    "board_item.justify_text",
    "board_item.lock",
    "board_item.merge_polygons",
    "board_item.move_exact",
    "board_item.offset",
    "board_item.outset",
    "board_item.pack_footprints",
    "board_item.position_relative",
    "board_item.remove_from_group",
    "board_item.set_track_via_properties",
    "board_item.simplify_polygons",
    "board_item.subtract_polygons",
    "board_item.swap",
    "board_item.toggle_footprint_attribute",
    "board_item.ungroup",
    "board_stackup.set",
    "board_text.increment",
    "design_block.apply_layout",
    "drc_rules.set",
    "footprint.load_from_board",
    "zone.duplicate",
    "zone.merge",
    "zone.move_priority",
    "zone.set_priorities",
    "zone.unfill",
];

const QUERIES: &[&str] = &["board.multichannel_areas", "board.netclass_assignment", "board.route_selected_anchors", "board.rule_area_sources", "board.snap", "board.unresolved_wrl_references", "pcb.courtyard_conflicts"];

pub(super) fn command(design: &Design, name: &str, args: &serde_json::Value) -> Result<(), CommandError> {
    let on_a_footprint = args.get("document").is_some_and(|document| !document.is_null());
    if ROUTING.contains(&name) {
        readable_for_routing(design)?;
    }
    if COMMANDS.contains(&name) && !on_a_footprint { design.loaded_board().map(drop) } else { Ok(()) }
}

pub(super) fn query(design: &Design, name: &str) -> Result<(), CommandError> {
    if ROUTING.contains(&name) {
        readable_for_routing(design)?;
    }
    if QUERIES.contains(&name) { design.loaded_board().map(drop) } else { Ok(()) }
}
