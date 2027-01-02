use std::collections::{BTreeMap, BTreeSet};
use crate::kiid::Kiid;
use crate::sch::{LibSymbol, screen::SchItem};

use super::args::{ArgDef, ArgKind, Args};
use super::commit::Commit;
use super::design::{DocId, Item};
pub(super) use super::zone_merge::{merge_filled, report_refused, zone_fill};
use super::zone_merge::zone_merge_filled;
use super::{pcb_item::BoardItem, pcb_transform::FlipContext};
use super::{
    CommandError, Effect, design_block, drawing_sheet, drc_rules, item_effects, item_properties, pcb_align, pcb_array, pcb_barcode, pcb_corner, pcb_image, pcb_import_graphics,
    pcb_arrange, pcb_autoplace, pcb_place_near, pcb_convert, pcb_convert_polys, pcb_create, pcb_delete, pcb_dimension, pcb_table_board, pcb_draw, pcb_edit, pcb_edit_attributes, xray_widen, pcb_fillet_tracks, pcb_group, pcb_item,
    pcb_embedded, sch_embedded, pcb_modify_lines, pcb_marker, pcb_origin, pcb_outset, pcb_properties, pcb_page, pcb_pack, pcb_polygon_boolean, pcb_property, pcb_route, pcb_route_pair, pcb_route_ribbon, pcb_shape_edit, pcb_swap, pcb_text,
    pcb_append, pcb_increment, pcb_microwave, pcb_repair, pcb_point, pcb_table_cells, pcb_table_create, pcb_table_edit, pcb_track, pcb_unroute, pcb_via, pcb_zone_create, pcb_zone_derived, project_ipc2581, sch_align, sch_annotate, sch_clipboard, sch_create, sch_cvpcb, sch_delete, sch_draw, sch_import_graphics, sch_move_to_sheet, sch_sheet_pin,
    sch_edit, sch_fields, sch_find, sch_global_edit, sch_increment, sch_item, sch_justify, sch_label, sch_net_rename, sch_properties, sch_repeat, sch_sheet,
    sch_pin_connect, sch_pin_helper, sch_remap, sch_rescue, sch_swap, sch_swap_labels, sch_swap_pins, sch_symbol, symbol_edit, sync, variants,
};

pub struct CommandDef {
    pub name: &'static str,
    pub effects: &'static [Effect],
    pub title: &'static str,
    pub description: &'static str,
    pub args: &'static [ArgDef],
    pub kicad_actions: &'static [&'static str],
    pub run: fn(&mut Commit, &Args) -> Result<(), CommandError>,
}

pub static COMMANDS: &[CommandDef] = &[
    CommandDef {
        name: super::CREATE_PROJECT_CALL,
        effects: &[Effect::StagesFiles],
        title: "Create project file",
        description: "Writes <name>.kicad_pro and <name>.kicad_prl beside a schematic that was opened without a project file, as KiCad's \
                      Save As with \"Create a new project for this schematic\" writes them, holding the schematic's bus aliases and \
                      sheet names, and opens the project, so the next save keeps the bus aliases. Refuses when a project is open \
                      or the project file exists. Not undoable.",
        args: &[],
        kicad_actions: &[],
        run: super::sch_project::create,
    },
    CommandDef {
        name: "schematic.create",
        effects: &[],
        title: "Create an empty schematic beside the board",
        description: "Adds an empty root sheet named after the project, or after the board file, to a design that has a board and \
                      no schematic; the next save writes it. Refuses when a schematic is open or a file of that name exists.",
        args: &[],
        kicad_actions: &[],
        run: super::pcb_from_board::create_schematic,
    },
    CommandDef {
        name: "board.link_symbols",
        effects: &[],
        title: "Link footprints to their symbols",
        description: "Writes into each footprint the link to the symbol of the same reference on the root sheet: the symbol path, \
                      sheet name, sheet file and footprint filters. It changes no net, field, position or copper.",
        args: &[],
        kicad_actions: &[],
        run: super::pcb_from_board::link_symbols,
    },
    CommandDef {
        name: "item.add",
        effects: &[],
        title: "Add items",
        description: "Adds items written as KiCad file text to a document, as a paste does: a group keeps only members \
                      from the same text, and a symbol needs its library symbol in the document or in a (lib_symbols ...) \
                      list in the text. A sheet gives each symbol below it an instance on its new sheet paths, as \
                      KiCad's sheet dialog does for a file that the schematic already uses. On a board, a net name that \
                      the board lacks is added. Every uuid must be new to the document.",
        args: &[
            ArgDef::new("document", ArgKind::Text, "The document, as summary names it; leave it out when the design has one."),
            ArgDef::new("text", ArgKind::Text, "One or more items in KiCad file syntax, such as (wire (pts (xy 0 0) (xy 10 0)) (uuid \"…\")).")
                .required(),
        ],
        kicad_actions: &["common.Interactive.paste"],
        run: item_add,
    },
    CommandDef {
        name: "item.delete",
        effects: &[],
        title: "Delete items",
        description: "Deletes items. Deleting a group or a generator deletes its members; an item in a group leaves \
                      the group. On a schematic, as KiCad's delete does: a sheet pin leaves its sheet, a table cell \
                      loses its text, and at each connection point of a deleted item a junction that is deleted or no \
                      longer needed goes, and the wires that end there merge. Board tracks are not merged. On a board, a                       footprint field is hidden, a footprint text leaves its footprint, and a pad leaves it only when                       free pads are allowed.",
        args: &[
            ArgDef::new("ids", ArgKind::Ids, "The items to delete; on a schematic also sheet pins and table cells.").required(),
            ArgDef::new("tidy_wires", ArgKind::Bool, "On a schematic, also delete the wires, labels and power symbols that served only the pins of the deleted symbols. Labels and power symbols that other pins use stay on their net."),
        ],
        kicad_actions: &["common.Interactive.delete"],
        run: item_delete,
    },
    CommandDef {
        name: "item.move",
        effects: &[],
        title: "Move items",
        description: "Moves items by an offset in nanometres; moving a group or a generator moves its members. \
                      Connected wires and tracks do not follow. A schematic offset is a multiple of 100 nm.",
        args: &[
            ArgDef::new("ids", ArgKind::Ids, "The items to move.").required(),
            ArgDef::new("dx", ArgKind::Integer, "The offset to the right, in nanometres.").default("0"),
            ArgDef::new("dy", ArgKind::Integer, "The offset down, in nanometres.").default("0"),
        ],
        kicad_actions: &["eeschema.InteractiveMove.move", "pcbnew.InteractiveMove.move"],
        run: item_move,
    },
    CommandDef {
        name: "item.replace",
        effects: &[],
        title: "Replace item",
        description: "Replaces one item with new KiCad file text of the same kind and uuid, as the item query writes it. \
                      A group or a generator keeps its members.",
        args: &[
            ArgDef::new("id", ArgKind::Id, "The item to replace.").required(),
            ArgDef::new("text", ArgKind::Text, "The new item in KiCad file syntax.").required(),
        ],
        kicad_actions: &[],
        run: item_replace,
    },
    sch_create::SYMBOL_PLACE,
    super::sch_power_flag::ADD_POWER_FLAG,
    super::sch_tidy::SCHEMATIC_TIDY,
    sch_create::WIRE_ADD,
    sch_create::BUS_ADD,
    sch_create::LINE_ADD,
    sch_create::WIRE_CONNECT,
    sch_create::LABEL_ADD,
    sch_create::JUNCTION_ADD,
    sch_create::NO_CONNECT_ADD,
    sch_create::SHEET_ADD,
    super::sch_import::SHEET_ADD_FROM_FILE,
    super::sch_import::SHEET_IMPORT,
    sch_sheet_pin::SHEET_PIN_ADD,
    sch_sheet_pin::SHEET_PIN_SET,
    sch_draw::BUS_ENTRY_ADD,
    sch_draw::TEXT_ADD,
    sch_draw::TEXT_BOX_ADD,
    sch_draw::SHAPE_ADD,
    sch_import_graphics::IMPORT_GRAPHICS,
    super::sch_place::TABLE_ADD,
    super::sch_table_cells::ADD_ROW_ABOVE,
    super::sch_table_cells::ADD_ROW_BELOW,
    super::sch_table_cells::ADD_COLUMN_BEFORE,
    super::sch_table_cells::ADD_COLUMN_AFTER,
    super::sch_table_cells::DELETE_ROWS,
    super::sch_table_cells::DELETE_COLUMNS,
    super::sch_table_cells::MERGE_CELLS,
    super::sch_table_cells::UNMERGE_CELLS,
    super::sch_table_cells::EXPORT_TABLE_CSV,
    super::sch_table_edit::EDIT_TABLE,
    super::sch_place::RULE_AREA_ADD,
    super::sch_place::IMAGE_ADD,
    super::image_properties::IMAGE_EDIT,
    sch_annotate::ANNOTATE,
    sch_annotate::ANNOTATION_CLEAR,
    sch_edit::ITEM_ROTATE,
    sch_edit::ITEM_MIRROR,
    sch_edit::ITEM_AUTOPLACE_FIELDS,
    sch_properties::ITEM_SET_ATTRIBUTE,
    sch_properties::FIELD_SET,
    sch_sheet::SHEET_SET_PAGE_NUMBER,
    super::sch_page::SET_PAGE_SETTINGS,
    sch_sheet::SHEET_CLEANUP_PINS,
    sch_sheet::SHEET_AUTOPLACE_PINS,
    sch_sheet::SHEET_SYNC_PIN,
    sch_sheet::SHEET_ADD_LABELS,
    sch_sheet::SHEET_SAVE_COPY,
    sch_label::LABEL_CONVERT,
    sch_net_rename::NET_RENAME,
    super::reference_rename::REFERENCE_RENAME,
    super::reference_rename::RENAME_NETS,
    sch_justify::TEXT_JUSTIFY,
    sch_global_edit::SCH_EDIT_TEXT_AND_GRAPHICS,
    sch_increment::TEXT_INCREMENT,
    super::sch_bus_migration::BUS_MIGRATION_APPLY,
    sch_clipboard::CLIPBOARD_PASTE,
    super::circuit::CIRCUIT_PASTE,
    sch_clipboard::ITEM_DUPLICATE,
    sch_align::ITEM_ALIGN,
    sch_move_to_sheet::ITEM_MOVE_TO_SHEET,
    sch_swap::ITEM_SWAP,
    sch_swap_labels::PIN_SWAP_LABELS,
    sch_swap_labels::SYMBOL_SWAP_UNIT_LABELS,
    sch_pin_connect::PIN_CONNECT,
    sch_pin_helper::PIN_HELPER,
    sch_swap_pins::PIN_SWAP_PINS,
    super::chip_pins::SWAP,
    super::chip_pins::SWAP_PAIRS,
    super::chip_pins::SWAP_GATES,
    super::pcb_timing::SAVE,
    super::pcb_timing::REMOVE,
    super::pcb_timing_tune::RETUNE,
    sch_rescue::PROJECT_RESCUE_SYMBOLS,
    sch_remap::PROJECT_REMAP_SYMBOLS,
    sch_repeat::ITEM_REPEAT,
    sch_repeat::ITEM_SAVE_REPEAT,
    sch_symbol::SYMBOL_SET_UNIT,
    sch_symbol::SYMBOL_SET_BODY_STYLE,
    sch_fields::SYMBOL_SET_FIELDS,
    sch_find::SCHEMATIC_REPLACE_ALL,
    sch_find::SCHEMATIC_REPLACE,
    drc_rules::DRC_RULES_SET,
    super::checks::DRC_EXCLUDE,
    super::checks::DRC_INCLUDE,
    super::checks::DRC_SET_SEVERITY,
    super::checks::ERC_EXCLUDE,
    super::checks::ERC_INCLUDE,
    super::checks::ERC_SET_SEVERITY,
    sch_cvpcb::SYMBOL_ASSIGN_FOOTPRINTS,
    sch_cvpcb::SYMBOL_AUTO_ASSIGN_FOOTPRINTS,
    sch_cvpcb::SYMBOL_IMPORT_FOOTPRINT_ASSIGNMENTS,
    sch_cvpcb::SYMBOL_CONVERT_LEGACY_FOOTPRINTS,
    sch_cvpcb::FOOTPRINT_SET_EQUIVALENCE_FILES,
    CommandDef {
        name: "item.set",
        effects: &[],
        title: "Set property",
        description: "Sets one property of an item as the properties panel does, with the side effects of KiCad's setter. \
                      The item.properties query lists the properties with type, unit, choices, and whether they are writable. \
                      A length is in nanometres (a multiple of 100 in a schematic), an angle in degrees, a choice by name or \
                      number, a colour as {r, g, b, a} between 0 and 1, an optional value as null or a number.",
        args: &[
            ArgDef::new("id", ArgKind::Id, "The item, or an item that it holds: a pad, a footprint field, a symbol pin, a sheet pin, a table cell.").required(),
            ArgDef::new("field", ArgKind::Text, "A field name of a schematic symbol, sheet or label, matched without case; id then names the item that holds it. Left out, the property of id itself is set."),
            ArgDef::new("property", ArgKind::Text, "The property name, as item.properties lists it.").required(),
            ArgDef::new("value", ArgKind::Json, "The new value, typed as item.properties lists the property: a number in its unit (a length is a whole number of nm, a multiple of 100 in a schematic), true or false, text, a choice name or number, {\"r\":1,\"g\":0,\"b\":0,\"a\":1} for a colour, or null to clear an optional value. For example 2540000, true or \"F.Cu\".").required(),
        ],
        kicad_actions: &["eeschema.InteractiveEdit.properties", "pcbnew.InteractiveEdit.properties"],
        run: item_set,
    },
    drawing_sheet::ITEM_ADD,
    drawing_sheet::ITEM_DELETE,
    drawing_sheet::ITEM_MOVE,
    drawing_sheet::ITEM_SET,
    drawing_sheet::POINT_SET,
    drawing_sheet::SETTINGS_SET,
    drawing_sheet::SETTINGS_RESET,
    drawing_sheet::PREVIEW_SET,
    drawing_sheet::APPEND,
    pcb_route::ROUTE,
    pcb_route_pair::ROUTE_DIFF_PAIR,
    pcb_route_ribbon::ROUTE_RIBBON,
    super::sch_drag::ITEM_DRAG,
    super::sch_drag::WIRE_BREAK,
    super::sch_drag::WIRE_SLICE,
    super::sch_drag::ITEM_ALIGN_TO_GRID,
    super::sch_symbol::SYMBOL_PLACE_UNIT,
    super::sch_annotate::ANNOTATION_INCREMENT,
    super::sch_point_editor::SHAPE_ADD_CORNER,
    super::sch_point_editor::SHAPE_REMOVE_CORNER,
    super::sch_point_editor::ITEM_MOVE_POINT,
    super::sim_model_editor::SIM_SET_MODEL,
    super::sim_model_editor::SIM_SET_LIBRARY_MODEL,
    super::sim_tuner::SIM_UPDATE_TUNER_VALUE,
    super::sch_bus::BUS_UNFOLD,
    super::sch_fields::SYMBOL_ADD_FIELD,
    super::sch_fields::SYMBOL_RENAME_FIELD,
    super::sch_fields::SYMBOL_REMOVE_FIELD,
    super::sch_symbol_field_rows::SYMBOL_FIELD_ADD,
    super::sch_symbol_field_rows::SYMBOL_FIELD_DELETE,
    super::sch_symbol_field_rows::SYMBOL_FIELD_MOVE,
    super::sch_pin_alt::SYMBOL_PIN_ALT,
    super::sch_pin_display::SYMBOL_PIN_DISPLAY,
    super::sch_change_symbols::SYMBOL_UPDATE,
    super::sch_symbol_editor::SYMBOL_UPDATE_FROM_EDITOR,
    CommandDef {
        name: "variant.add",
        effects: &[],
        title: "Add design variant",
        description: "Adds a design variant to the schematic or the board and makes it the current variant, as KiCad's \
                      new-variant dialog does. The name is trimmed; it must not be empty, \"< Default >\", or a name that \
                      exists without regard to case.",
        args: &[
            ArgDef::new("editor", ArgKind::Text, "The variant list: schematic or board.").required().values(variants::EDITORS),
            ArgDef::new("name", ArgKind::Text, "The new variant name.").required(),
            ArgDef::new("description", ArgKind::Text, "An optional description."),
            ArgDef::new("verbatim", ArgKind::Bool, "Take the names and the description exactly as given, and leave the current variant as it is: the behaviour of the IPC API commands."),
        ],
        kicad_actions: &["eeschema.EditorControl.addVariant"],
        run: variants::variant_add,
    },
    CommandDef {
        name: "variant.delete",
        effects: &[],
        title: "Remove design variant",
        description: "Removes a design variant: the list, the description, and the variant data of every symbol and sheet \
                      instance or every footprint lose it. The current variant becomes the default when it was this one.",
        args: &[
            ArgDef::new("editor", ArgKind::Text, "The variant list: schematic or board.").required().values(variants::EDITORS),
            ArgDef::new("name", ArgKind::Text, "The variant name.").required(),
        ],
        kicad_actions: &["eeschema.EditorControl.removeVariant"],
        run: variants::variant_delete,
    },
    CommandDef {
        name: "variant.rename",
        effects: &[],
        title: "Rename design variant",
        description: "Renames a design variant in the list, its description, the current variant, and every instance or \
                      footprint that holds it.",
        args: &[
            ArgDef::new("editor", ArgKind::Text, "The variant list: schematic or board.").required().values(variants::EDITORS),
            ArgDef::new("name", ArgKind::Text, "The variant name.").required(),
            ArgDef::new("new_name", ArgKind::Text, "The new name.").required(),
            ArgDef::new("verbatim", ArgKind::Bool, "Take the names and the description exactly as given, and leave the current variant as it is: the behaviour of the IPC API commands."),
        ],
        kicad_actions: &[],
        run: variants::variant_rename,
    },
    CommandDef {
        name: "variant.copy",
        effects: &[],
        title: "Copy design variant",
        description: "Makes a new design variant with the data of an existing one in every instance or footprint. The new \
                      variant takes the source's description unless one is given.",
        args: &[
            ArgDef::new("editor", ArgKind::Text, "The variant list: schematic or board.").required().values(variants::EDITORS),
            ArgDef::new("name", ArgKind::Text, "The source variant.").required(),
            ArgDef::new("new_name", ArgKind::Text, "The new variant name.").required(),
            ArgDef::new("description", ArgKind::Text, "An optional description for the new variant."),
            ArgDef::new("verbatim", ArgKind::Bool, "Take the names and the description exactly as given, and leave the current variant as it is: the behaviour of the IPC API commands."),
        ],
        kicad_actions: &[],
        run: variants::variant_copy,
    },
    CommandDef {
        name: "variant.set_description",
        effects: &[],
        title: "Edit variant description",
        description: "Sets the description of a design variant; an empty description removes it. A schematic description \
                      is saved in the project file.",
        args: &[
            ArgDef::new("editor", ArgKind::Text, "The variant list: schematic or board.").required().values(variants::EDITORS),
            ArgDef::new("name", ArgKind::Text, "The variant name.").required(),
            ArgDef::new("description", ArgKind::Text, "The description.").required(),
            ArgDef::new("verbatim", ArgKind::Bool, "Take the names and the description exactly as given, and leave the current variant as it is: the behaviour of the IPC API commands."),
        ],
        kicad_actions: &["eeschema.EditorControl.editVariantDescription"],
        run: variants::variant_set_description,
    },
    CommandDef {
        name: "variant.set_current",
        effects: &[],
        title: "Select design variant",
        description: "Selects the current design variant of the schematic or the board; an empty name or \"< Default >\" \
                      selects the default variant. No file stores the current variant.",
        args: &[
            ArgDef::new("editor", ArgKind::Text, "The variant list: schematic or board.").required().values(variants::EDITORS),
            ArgDef::new("name", ArgKind::Text, "The variant name.").required(),
        ],
        kicad_actions: &[],
        run: variants::variant_set_current,
    },
    CommandDef {
        name: "variant.set_attribute",
        effects: &[],
        title: "Set variant attribute",
        description: "Sets DNP or an exclusion of a symbol or sheet instance, or of a footprint, for one design variant, \
                      as KiCad's setters do: a variant that the instance lacks is made only when the value differs from \
                      the item's own. An empty variant sets the item's own attribute. A sheet's board exclusion has no \
                      variant; a footprint has dnp, exclude_from_bom, and exclude_from_pos_files.",
        args: &[
            ArgDef::new("id", ArgKind::Id, "A symbol, sheet, or footprint.").required(),
            ArgDef::new("variant", ArgKind::Text, "The variant name; empty for the item's own attribute.").default("\"\""),
            ArgDef::new("attribute", ArgKind::Text, "The attribute.").required().values(variants::ATTRIBUTES),
            ArgDef::new("value", ArgKind::Json, "A JSON boolean: true sets the attribute, false clears it. A string is refused.").required(),
            ArgDef::new("sheet_path", ArgKind::Text, "The sheet path of the instance, such as /uuid/uuid; the first path that shows the item's sheet by default."),
        ],
        kicad_actions: &[],
        run: variants::variant_set_attribute,
    },
    CommandDef {
        name: "variant.set_field",
        effects: &[],
        title: "Set variant field",
        description: "Sets the text of one field of a symbol or sheet instance, or of a footprint, for one design variant. \
                      A symbol or sheet variant holds the text only while it differs from the field's own text. The \
                      reference has no variant value.",
        args: &[
            ArgDef::new("id", ArgKind::Id, "A symbol, sheet, or footprint.").required(),
            ArgDef::new("variant", ArgKind::Text, "The variant name; empty for the field's own text of a symbol or sheet.").default("\"\""),
            ArgDef::new("field", ArgKind::Text, "The field name, such as Value.").required(),
            ArgDef::new("text", ArgKind::Text, "The new text.").required(),
            ArgDef::new("sheet_path", ArgKind::Text, "The sheet path of the instance, such as /uuid/uuid; the first path that shows the item's sheet by default."),
        ],
        kicad_actions: &[],
        run: variants::variant_set_field,
    },
    pcb_edit::ITEM_ROTATE,
    pcb_edit::ITEM_FLIP,
    pcb_edit::ITEM_MIRROR,
    pcb_edit::ITEM_DUPLICATE,
    pcb_edit::MOVE_EXACT,
    pcb_property::LOCK,
    pcb_group::GROUP,
    pcb_group::UNGROUP,
    pcb_group::ADD_TO_GROUP,
    pcb_group::REMOVE_FROM_GROUP,
    pcb_group::GROUP_SET,
    pcb_align::ALIGN,
    pcb_align::DISTRIBUTE,
    pcb_swap::SWAP,
    pcb_edit_attributes::JUSTIFY_TEXT,
    pcb_edit_attributes::CHANGE_TRACK_WIDTH,
    xray_widen::WIDEN_FOR_VOLTAGE_DROP,
    pcb_edit_attributes::TOGGLE_FOOTPRINT_ATTRIBUTE,
    pcb_increment::TEXT_INCREMENT,
    pcb_shape_edit::HEAL_SHAPES,
    pcb_shape_edit::SIMPLIFY_POLYGONS,
    pcb_corner::ADD_CORNER,
    pcb_corner::REMOVE_CORNER,
    pcb_corner::CHAMFER_CORNER,
    pcb_corner::MOVE_POINT,
    pcb_corner::SET_VERTICES,
    pcb_modify_lines::FILLET_LINES,
    pcb_modify_lines::CHAMFER_LINES,
    pcb_modify_lines::DOGBONE_CORNERS,
    pcb_modify_lines::EXTEND_LINES,
    pcb_polygon_boolean::MERGE_POLYGONS,
    pcb_polygon_boolean::SUBTRACT_POLYGONS,
    pcb_polygon_boolean::INTERSECT_POLYGONS,
    pcb_delete::DELETE,
    pcb_fillet_tracks::FILLET_TRACKS,
    pcb_outset::OUTSET,
    pcb_arrange::ARRANGE,
    pcb_autoplace::AUTOPLACE_SELECTED,
    pcb_autoplace::AUTOPLACE_OFFBOARD,
    pcb_autoplace::PLACE_FOOTPRINTS,
    pcb_place_near::layout::pattern::TEST_POINTS,
    pcb_place_near::layout::pattern::STRETCH,
    pcb_place_near::layout::pattern::PLACE_PATTERN,
    pcb_place_near::layout::PLACE_GROUP,
    pcb_place_near::layout::DECOUPLE,
    pcb_place_near::converge::OPEN_CHANNEL,
    pcb_convert::CONVERT_TO_ARC,
    pcb_convert::CONVERT_TO_LINES,
    pcb_convert::CONVERT_TO_TRACKS,
    pcb_convert_polys::CONVERT_TO_POLYGON,
    pcb_convert_polys::CONVERT_TO_ZONE,
    pcb_convert_polys::CONVERT_TO_RULE_AREA,
    pcb_array::CREATE_ARRAY,
    pcb_pack::PACK_FOOTPRINTS,
    pcb_create::PLACE_FOOTPRINT,
    pcb_via::ADD_VIA,
    super::stitch_vias::STITCH_VIAS,
    super::shape_traces::SHAPE_TRACES,
    super::pcb_escape::ESCAPE,
    super::pcb_lengths::MATCH_LENGTHS,
    super::pcb_pair::ROUTE_PAIRS,
    super::pcb_fanout::FANOUT,
    super::stackup_preset::APPLY,
    super::fab_apply::APPLY_HOUSE,
    super::fab_apply::COPY_SETUP,
    super::footprint_defaults::SET_DEFAULTS,
    super::impedance_targets::SET,
    super::signal_type::SET,
    pcb_draw::ADD_LINE,
    pcb_draw::ADD_RECTANGLE,
    pcb_draw::ADD_CIRCLE,
    pcb_draw::ADD_ARC,
    pcb_draw::ADD_BEZIER,
    pcb_marker::INJECT_MARKER,
    pcb_origin::SET_TITLE_BLOCK,
    pcb_origin::SET_ORIGIN,
    pcb_properties::SET_PROPERTIES,
    pcb_properties::SET_VARIANTS,
    pcb_properties::ADD_FOOTPRINT_FIELD,
    pcb_page::SET_PAGE_SETTINGS,
    pcb_embedded::SET_EMBEDDED_FILES,
    pcb_embedded::ADD_EMBEDDED_FILE,
    pcb_embedded::REMOVE_EMBEDDED_FILE,
    pcb_embedded::SET_EMBEDDED_FONTS,
    sch_embedded::ADD_EMBEDDED_FILE,
    sch_embedded::REMOVE_EMBEDDED_FILE,
    sch_embedded::SET_EMBEDDED_FONTS,
    pcb_text::ADD_TEXT,
    pcb_text::ADD_TEXT_BOX,
    super::pcb_global_edit::EDIT_TEXT_AND_GRAPHICS,
    super::pcb_global_delete::DELETE_ITEMS,
    super::pcb_swap_layers::SWAP_LAYERS,
    super::pcb_global_tracks::EDIT_TRACKS_AND_VIAS,
    super::pcb_track_via_properties::SET_TRACK_VIA_PROPERTIES,
    super::pcb_step_sizes::STEP_SIZES,
    super::pcb_unused_pad_layers::REMOVE_UNUSED_PAD_LAYERS,
    super::pcb_zone_edit::EDIT_ZONE,
    super::pcb_global_teardrops::EDIT_TEARDROPS,
    super::pcb_pad_properties::SET_PAD_PROPERTIES,
    super::pcb_paste::SET_PASTE,
    super::pcb_footprint_fields::EDIT_FOOTPRINT_FIELDS,
    super::pcb_footprint_fields::PATCH_FIELDS,
    super::pcb_footprint_properties::SET_FOOTPRINT_PROPERTIES,
    super::pcb_collect_models::COLLECT_3D_MODELS,
    super::pcb_migrate_3d::MIGRATE_3D_MODELS,
    super::pcb_migrate_3d::AUTO_MIGRATE_3D_MODELS,
    super::sch_back_annotate::UPDATE_FROM_BOARD,
    super::pcb_footprint_models::SET_FOOTPRINT_MODELS,
    super::pcb_footprint_embedded::ADD_FOOTPRINT_EMBEDDED_FILE,
    super::pcb_footprint_embedded::REMOVE_FOOTPRINT_EMBEDDED_FILE,
    super::pcb_footprint_embedded::SET_FOOTPRINT_EMBEDDED_FONTS,
    pcb_barcode::ADD_BARCODE,
    pcb_barcode::EDIT_BARCODE,
    pcb_image::ADD_REFERENCE_IMAGE,
    pcb_import_graphics::IMPORT_GRAPHICS,
    pcb_track::ADD_TRACK,
    pcb_track::ADD_TRACK_ARC,
    pcb_zone_create::ADD_POLYGON,
    pcb_zone_create::ADD_ZONE,
    pcb_zone_create::ADD_RULE_AREA,
    pcb_zone_derived::ADD_ZONE_CUTOUT,
    pcb_point::ADD_POINT,
    pcb_table_create::ADD_TABLE,
    pcb_table_edit::EDIT_TABLE,
    project_ipc2581::PROJECT_SET_IPC2581_BOM,
    pcb_table_cells::ADD_ROW_ABOVE,
    pcb_table_cells::ADD_ROW_BELOW,
    pcb_table_cells::ADD_COLUMN_BEFORE,
    pcb_table_cells::ADD_COLUMN_AFTER,
    pcb_table_cells::DELETE_ROWS,
    pcb_table_cells::DELETE_COLUMNS,
    pcb_table_cells::MERGE_CELLS,
    pcb_table_cells::UNMERGE_CELLS,
    pcb_table_cells::EXPORT_TABLE_CSV,
    pcb_append::APPEND_BOARD,
    pcb_repair::REPAIR_BOARD,
    pcb_repair::REPAIR_FOOTPRINT,
    pcb_microwave::ADD_GAP,
    pcb_microwave::ADD_STUB,
    pcb_microwave::ADD_STUB_ARC,
    pcb_microwave::ADD_POLYGON,
    pcb_microwave::ADD_INDUCTOR,
    pcb_unroute::UNROUTE_SELECTED,
    pcb_unroute::UNROUTE_SEGMENT,
    pcb_zone_derived::ADD_ZONE_SIMILAR,
    pcb_dimension::ADD_DIMENSION_ALIGNED,
    pcb_dimension::ADD_DIMENSION_ORTHOGONAL,
    pcb_dimension::ADD_DIMENSION_CENTER,
    pcb_dimension::ADD_DIMENSION_RADIAL,
    pcb_dimension::ADD_DIMENSION_LEADER,
    pcb_table_board::ADD_BOARD_CHARACTERISTICS,
    pcb_table_board::ADD_STACKUP_TABLE,
    CommandDef {
        name: "zone.fill",
        effects: &[],
        title: "Fill all zones",
        description: "Fills every zone of the board as KiCad's Fill All Zones does, with the rules of the project: \
                      clearances, thermal reliefs, minimum width, island removal and the flashing of pads and vias \
                      on layers that remove unconnected copper. Footprint zones keep their fills.",
        args: &[],
        kicad_actions: &["pcbnew.ZoneFiller.zoneFillAll"],
        run: zone_fill,
    },
    CommandDef {
        name: "zone.merge_filled",
        effects: &[],
        title: "Fill all zones",
        description: "Internal: puts the fills that a background run made (`Engine::hand_over_filled_board`) into the board as one undo step. It fails without them.",
        args: &[],
        kicad_actions: &[],
        run: zone_merge_filled,
    },
    super::setup::TEXT_VARIABLES,
    super::setup::NET_CLASSES,
    super::rule_preset::APPLY,
    super::net_rules::SET_NET_RULE,
    super::setup::NET_CLASSES_MERGE,
    super::setup::SET_ENABLED_LAYERS,
    super::setup::NETCLASS_ASSIGN,
    super::setup::BOARD_SEVERITIES,
    super::setup::SCHEMATIC_SEVERITIES,
    super::setup::CONSTRAINTS_SET,
    super::setup::PREDEFINED_SIZES,
    super::setup::TEARDROPS,
    super::setup::TUNING_PATTERNS,
    super::setup::MASK_PASTE,
    super::setup::FORMATTING,
    super::setup::PLOT_SETTINGS,
    super::setup::COMPONENT_CLASSES,
    super::setup::CUSTOM_RULES,
    super::setup::LAYERS,
    super::track_direction::SET_TRACK_DIRECTION,
    super::rigid_flex::SET,
    super::track_direction::SET_ROUTE_COSTS,
    super::setup::DEFAULTS,
    super::setup::STACKUP,
    super::setup::FINISH,
    super::setup::HATCH_OFFSETS,
    super::setup::TUNING_PROFILES,
    super::setup::SCHEMATIC_FORMATTING,
    super::setup::SCHEMATIC_ANNOTATION,
    super::setup::FIELD_NAME_TEMPLATES,
    super::setup::PIN_MAP_SET,
    super::setup::BUS_ALIASES_SET,
    super::setup::BOM_PRESETS,
    super::setup::NET_COLOR,
    super::setup::VIEWPORTS_3D,
    super::setup::LAYER_PRESETS,
    super::setup::VIEWPORTS_2D,
    super::pcb_zone_manager::AUTO_ASSIGN_PRIORITIES,
    super::pcb_autoroute::AUTOROUTE_SELECTED,
    super::pcb_route_auto::AUTOROUTE,
    super::pcb_route_auto_job::MERGE_AUTOROUTED,
    super::pcb_route_auto_job::AUTOROUTE_ACCEPT,
    super::pcb_zone_tools::MERGE,
    super::pcb_zone_tools::DUPLICATE,
    super::pcb_zone_tools::MOVE_PRIORITY,
    super::pcb_zone_tools::UNFILL,
    super::pcb_zone_tools::FILL_SELECTED,
    super::pcb_zone_tools::FILL_DIRTY,
    super::pcb_zone_priorities::SET_ZONE_PRIORITIES,
    super::pcb_cleanup_graphics::CLEANUP_GRAPHICS,
    super::pcb_multichannel::REPEAT_LAYOUT,
    super::pcb_multichannel_sheet::REPEAT_SHEET,
    super::pcb_multichannel_generate::GENERATE_RULE_AREAS,
    super::pcb_cleanup_tracks::CLEANUP_TRACKS_AND_VIAS,
    super::pcb_optimize_tracks::OPTIMIZE_TRACKS,
    super::pcb_associations::FOOTPRINT_ASSOCIATIONS,
    super::pcb_reannotate::REANNOTATE,
    super::distances::SET,
    super::distances::SET_HEIGHT,
    super::distances::RELEASE,
    super::pcb_position_relative::POSITION_RELATIVE,
    super::pcb_position_relative::OFFSET,
    super::pcb_tidy_silk::TIDY,
    super::pcb_specctra::IMPORT_SPECCTRA_SESSION,
    super::pcb_swap_nets::SWAP_PAD_NETS,
    super::pcb_swap_nets::SWAP_GATE_NETS,
    super::pcb_generators::REGENERATE,
    super::pcb_generators::MOVE,
    super::pcb_generators::EDIT,
    super::pcb_generators::PLACE,
    sync::UPDATE_FROM_SCHEMATIC,
    sync::IMPORT_NETLIST,
    sync::EXCHANGE_FOOTPRINTS,
    super::footprint_edit::CHECKER,
    super::footprint_edit::LOAD_FROM_BOARD,
    super::pcb_find::BOARD_FIND,
    super::pcb_find::FIND_FOOTPRINT,
    super::footprint_edit::EXPORT_FOOTPRINTS,
    super::footprint_edit::NEW,
    super::footprint_edit::WIZARD_BUILD,
    super::footprint_edit::LIBRARY_ADD,
    super::footprint_edit::LIBRARY_CREATE,
    super::footprint_edit::EDIT,
    super::footprint_edit::CLOSE,
    super::footprint_edit::SAVE_AS,
    super::footprint_edit::RENAME,
    super::footprint_edit::DUPLICATE,
    super::footprint_edit::DELETE,
    super::footprint_edit::PASTE,
    super::footprint_edit::IMPORT,
    super::footprint_edit::REVERT,
    super::footprint_edit::SET_PROPERTIES,
    super::footprint_edit::ITEM_ADD,
    super::footprint_edit::ITEM_REPLACE,
    super::footprint_edit::ITEM_DELETE,
    super::footprint_edit::ITEM_MOVE,
    super::footprint_edit::ITEM_ROTATE,
    super::footprint_edit::ITEM_FLIP,
    super::footprint_edit::ITEM_MIRROR,
    super::footprint_edit::ITEM_DUPLICATE,
    super::footprint_edit::ITEM_GROUP,
    super::footprint_edit::ITEM_UNGROUP,
    super::footprint_edit::PLACE_PAD,
    super::footprint_edit::EXPLODE_PAD,
    super::footprint_edit::SET_ANCHOR,
    super::footprint_edit::RECOMBINE_PAD,
    super::footprint_edit::CLEANUP_GRAPHICS,
    super::footprint_edit::RENUMBER_PADS,
    super::footprint_edit::COPY_PAD_SETTINGS,
    super::footprint_edit::APPLY_PAD_SETTINGS,
    super::footprint_edit::PUSH_PAD_SETTINGS,
    super::footprint_edit::SET_PAD_PROPERTIES,
    super::footprint_edit::EDIT_PADS,
    super::footprint_edit::EDIT_FIELDS,
    super::footprint_edit::ADD_EMBEDDED_FILE,
    super::footprint_edit::REMOVE_EMBEDDED_FILE,
    super::footprint_edit::SET_EMBEDDED_FONTS,
    super::footprint_edit::SAVE_TO_BOARD,
    symbol_edit::SYMBOL_LIBRARY_CREATE,
    symbol_edit::SYMBOL_LIBRARY_ADD,
    symbol_edit::LIBRARY_SET_PINNED,
    symbol_edit::LIB_SYMBOL_CREATE,
    symbol_edit::LIB_SYMBOL_FROM_PINS,
    symbol_edit::LIB_SYMBOL_DELETE,
    symbol_edit::LIB_SYMBOL_RENAME,
    symbol_edit::LIB_SYMBOL_DUPLICATE,
    symbol_edit::LIB_SYMBOL_ADD,
    symbol_edit::SCHEMATIC_EXPORT_SYMBOLS,
    symbol_edit::SYMBOL_SET_LIBRARY_LINKS,
    symbol_edit::SYMBOL_LIBRARY_APPLY_FIELDS_TABLE,
    symbol_edit::LIB_SYMBOL_FLATTEN,
    symbol_edit::LIB_SYMBOL_SET_PROPERTIES,
    symbol_edit::LIB_SYMBOL_ADD_EMBEDDED_FILE,
    symbol_edit::LIB_SYMBOL_REMOVE_EMBEDDED_FILE,
    symbol_edit::LIB_FIELD_SET,
    symbol_edit::LIB_FIELD_MOVE,
    symbol_edit::LIB_FIELD_REMOVE,
    symbol_edit::LIB_SYMBOL_UPDATE_FIELDS,
    symbol_edit::SYMBOL_LIBRARY_SAVE_AS,
    symbol_edit::LIB_SYMBOL_SAVE_AS,
    symbol_edit::LIB_SYMBOL_EXPORT,
    symbol_edit::LIB_SYMBOL_EXPORT_SVG,
    symbol_edit::LIB_SYMBOL_IMPORT,
    symbol_edit::LIB_SYMBOL_MOVE_ANCHOR,
    symbol_edit::LIB_PIN_ADD,
    symbol_edit::LIB_PIN_SET,
    symbol_edit::LIB_PIN_REPEAT,
    symbol_edit::LIB_PIN_PUSH,
    symbol_edit::LIB_PIN_CONVERT_STACKED,
    symbol_edit::LIB_PIN_EXPLODE_STACKED,
    symbol_edit::LIB_PIN_IMPORT_TABLE,
    symbol_edit::LIB_SHAPE_ADD,
    symbol_edit::LIB_SHAPE_SET,
    symbol_edit::LIB_SHAPE_MOVE_POINT,
    symbol_edit::LIB_SHAPE_ADD_CORNER,
    symbol_edit::LIB_SHAPE_REMOVE_CORNER,
    symbol_edit::LIB_IMPORT_GRAPHICS,
    symbol_edit::LIB_TEXT_ADD,
    symbol_edit::LIB_TEXT_BOX_ADD,
    symbol_edit::LIB_ITEM_MOVE,
    symbol_edit::LIB_ITEM_ROTATE,
    symbol_edit::LIB_ITEM_MIRROR,
    symbol_edit::LIB_ITEM_SWAP,
    symbol_edit::LIB_ITEM_DELETE,
    symbol_edit::LIB_ITEM_PASTE,
    symbol_edit::LIB_ITEM_DUPLICATE,
    design_block::CREATE_LIBRARY,
    design_block::DELETE,
    design_block::SET_PROPERTIES,
    design_block::SAVE_SHEET,
    design_block::UPDATE_FROM_SHEET,
    design_block::SAVE_BOARD,
    design_block::UPDATE_FROM_BOARD,
    design_block::SAVE_SELECTION,
    design_block::UPDATE_FROM_SELECTION,
    design_block::SAVE_TO_LINKED,
    design_block::PLACE,
    design_block::PLACE_LINKED,
    design_block::APPLY_LAYOUT,
    design_block::PLACE_AS_SHEET,
    super::parts_library::PART_IMPORT,
    super::components::COMPONENT_PLACE,
    super::components::COMPONENT_UPDATE,
    super::lceda::DEVICE_IMPORT,
    super::partreel::IMPORT,
    super::lceda::FOOTPRINT_IMPORT,
];

#[cfg(debug_assertions)]
static TEST_PANIC: CommandDef = CommandDef {
    name: "test.panic",
    effects: &[],
    title: "Test panic",
    description: "Panics inside the command, so tests can prove the failure path.",
    args: &[],
    kicad_actions: &[],
    run: test_panic,
};

#[cfg(debug_assertions)]
fn test_panic(_commit: &mut Commit, _args: &Args) -> Result<(), CommandError> {
    panic!("test.panic: a command that panics")
}

pub fn find_command(name: &str) -> Option<&'static CommandDef> {
    #[cfg(debug_assertions)]
    if name == TEST_PANIC.name {
        return Some(&TEST_PANIC);
    }
    COMMANDS.iter().find(|def| def.name == name)
}

struct ParsedText {
    items: Vec<Item>,
    lib_symbols: BTreeMap<String, LibSymbol>,
    nets: Option<Vec<String>>,
}

fn parse_text(commit: &Commit, doc: DocId, text: &str) -> Result<ParsedText, CommandError> {
    match doc {
        DocId::Screen(_) => {
            let (items, lib_symbols) = sch_item::parse_text(text).map_err(CommandError::Text)?;
            Ok(ParsedText { items: items.into_iter().map(Item::Sch).collect(), lib_symbols, nets: None })
        }
        DocId::Board => {
            let (items, nets) = pcb_item::parse_text(commit.design().pcb(), text).map_err(CommandError::Text)?;
            Ok(ParsedText { items: items.into_iter().map(Item::Board).collect(), lib_symbols: BTreeMap::new(), nets: Some(nets) })
        }
        DocId::DrawingSheet => Err(CommandError::Refused("a drawing sheet has no item text; the ds_item commands change it".to_string())),
        DocId::Footprint(_) => {
            let footprint = super::footprint_edit::parse_footprint_text(text)?;
            Ok(ParsedText { items: vec![Item::Board(pcb_item::BoardItem::Footprint(footprint))], lib_symbols: BTreeMap::new(), nets: None })
        }
        DocId::SymbolLib(_) => unreachable!("a symbol library is not a document that a name gives"),
    }
}

fn stage(commit: &mut Commit, doc: DocId, parsed: &ParsedText) -> Result<(), CommandError> {
    if let Some(nets) = &parsed.nets {
        commit.set_nets(nets.clone());
    }
    stage_lib_symbols(commit, doc, &parsed.items, &parsed.lib_symbols)
}

fn stage_lib_symbols(commit: &mut Commit, doc: DocId, items: &[Item], lib_symbols: &BTreeMap<String, LibSymbol>) -> Result<(), CommandError> {
    for item in items {
        let Item::Sch(SchItem::Symbol(symbol)) = item else { continue };
        let name = symbol.sch_symbol_library_name();
        if commit.design().lib_symbol(doc, &name).is_none()
            && let Some(lib_symbol) = lib_symbols.get(&name)
        {
            commit.insert_lib_symbol(doc, &name, lib_symbol.clone())?;
        }
    }
    Ok(())
}

fn item_add(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let doc = super::args::document_for_commit(commit, args)?;
    let parsed = parse_text(commit, doc, args.text("text"))?;
    if parsed.items.is_empty() {
        return Err(CommandError::bad_argument("text", "the text holds no item"));
    }
    stage(commit, doc, &parsed)?;
    for item in parsed.items {
        let sheet = match &item {
            Item::Sch(SchItem::Sheet(sheet)) => Some(sheet.uuid),
            _ => None,
        };
        commit.add(doc, item)?;
        if let Some(sheet) = sheet {
            sch_create::add_new_symbol_instances(commit, sheet)?;
        }
    }
    Ok(())
}

fn item_delete(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let (ids, fields) = super::sch_field_items::split(commit.design(), args.ids("ids"));
    super::sch_field_items::hide(commit, &fields)?;
    let spots = if args.opt_bool("tidy_wires") == Some(true) { super::sch_leftovers::pin_spots(commit.design(), &ids) } else { BTreeMap::new() };
    let board_ids = sch_delete::delete_schematic_items(commit, &ids)?;
    for (screen, spots) in spots {
        super::sch_leftovers::drop_leftovers(commit, DocId::Screen(screen), &spots)?;
    }
    let deleted_schematic = ids.len() != board_ids.len();
    let dropped_pads: Vec<Kiid> = board_ids
        .iter()
        .copied()
        .filter(|id| pcb_item::pad_owner(commit.design(), *id).is_some_and(|owner| !board_ids.contains(&owner)))
        .collect();
    let (board_ids, inside) = super::pcb_footprint_children::split(commit, &board_ids, false)?;
    if !deleted_schematic
        && fields.is_empty()
        && board_ids.is_empty()
        && inside.is_empty()
        && let Some(pad) = dropped_pads.first()
    {
        return Err(CommandError::Refused(format!("{pad} is a pad. A pad is not deleted by itself: delete its footprint, or open the footprint editor.")));
    }
    for child in inside {
        super::pcb_footprint_children::delete(commit, child)?;
    }
    for run in commit.expand_groups(&board_ids)?.chunk_by(|a, b| a.0 == b.0) {
        let ids: Vec<Kiid> = run.iter().map(|(_, id)| *id).collect();
        commit.remove_present(run[0].0, &ids)?;
    }
    Ok(())
}

fn item_move(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let (ids, texts) = super::pcb_footprint_children::split_texts(commit, args.ids("ids"));
    let (ids, fields) = super::sch_field_items::split(commit.design(), &ids);
    if let Some(first) = fields.first() {
        let delta = commit.design().offset(first.doc, args.int("dx"), args.int("dy"))?;
        super::sch_field_items::move_by(commit, &fields, delta)?;
    }
    for child in texts {
        let delta = commit.design().offset(DocId::Board, args.int("dx"), args.int("dy"))?;
        super::pcb_footprint_children::move_by(commit, child, delta)?;
    }
    let (pads, others): (Vec<Kiid>, Vec<Kiid>) = ids.iter().partition(|&&id| pcb_item::pad_owner(commit.design(), id).is_some());
    let pads: Vec<Kiid> = {
        let mut seen = BTreeSet::new();
        pads.into_iter().filter(|id| seen.insert(*id)).collect()
    };
    for (doc, id) in commit.expand_groups(&others)? {
        let delta = commit.design().offset(doc, args.int("dx"), args.int("dy"))?;
        commit.translate(doc, id, delta)?;
    }
    for pad in pads {
        let owner = pcb_item::pad_owner(commit.design(), pad).expect("a pad has an owner");
        if others.contains(&owner) {
            continue;
        }
        let delta = commit.design().offset(DocId::Board, args.int("dx"), args.int("dy"))?;
        commit.check_pad_move(owner, pad, delta)?;
        commit.modify(DocId::Board, owner, |item| {
            if let Item::Board(BoardItem::Footprint(footprint)) = item {
                pcb_item::move_pad(footprint, pad, delta);
            }
        })?;
    }
    Ok(())
}

fn item_replace(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = args.id("id");
    let doc = commit.find(id)?;
    let mut parsed = parse_text(commit, doc, args.text("text"))?;
    if parsed.items.len() != 1 {
        return Err(CommandError::argument("text", format!("the text holds {} items, not one", parsed.items.len())));
    }
    let mut item = parsed.items.remove(0);
    if item.uuid() != id {
        return Err(CommandError::argument("text", format!("the item's uuid is {}, not {id}", item.uuid())));
    }
    let slot = commit.design().locate(doc, id).ok_or(CommandError::UnknownItem(id))?;
    let current = commit.design().get(doc, slot);
    if item.kind() != current.kind() {
        return Err(CommandError::argument("text", format!("the item is a {}, and {id} is a {}", item.kind(), current.kind())));
    }
    if let (Some(new), Some(old)) = (item.members_mut(), current.members()) {
        new.clone_from(old);
    }
    parsed.items = vec![item];
    stage(commit, doc, &parsed)?;
    let item = parsed.items.remove(0);
    commit.replace(doc, id, item)
}

fn item_set(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    set_item_property(commit, args.id("id"), args.opt_text("field"), args.text("property"), args.json("value"))
}

pub(super) fn set_item_property(commit: &mut Commit, id: Kiid, field: Option<&str>, property: &str, value: &serde_json::Value) -> Result<(), CommandError> {
    let (doc, holder) = item_properties::holder(commit.design(), id)?;
    if doc == DocId::Board && pcb_property::completes(commit.design(), id, property) {
        let context = FlipContext::new(commit.design().pcb());
        return pcb_property::set_property(commit, &context, id, property, value);
    }
    if matches!(doc, DocId::Footprint(_)) && matches!(property, "Position X" | "Position Y")
        && let Some(to) = value.as_i64().and_then(|to| i32::try_from(to).ok())
    {
        return super::footprint_edit::place_child(commit, doc, id, property == "Position X", to);
    }
    let slot = commit.design().locate(doc, holder).ok_or(CommandError::UnknownItem(id))?;
    let mut item = commit.design().get(doc, slot);
    let target = item_properties::Target { id, field };
    let effects = item_properties::set_property(commit.design(), doc, &mut item, target, property, value)?;
    commit.replace(doc, holder, item)?;
    item_effects::apply(commit, doc, holder, effects)
}
