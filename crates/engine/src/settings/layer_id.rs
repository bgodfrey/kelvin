// Port of KiCad 10.0.8 common/layer_id.cpp and LSET::Name from common/lset.cpp.

use super::layer_ids::*;

pub fn lset_name(layer: i32) -> String {
    let fixed = match layer {
        F_CU => "F.Cu",
        B_CU => "B.Cu",
        B_ADHES => "B.Adhes",
        F_ADHES => "F.Adhes",
        B_PASTE => "B.Paste",
        F_PASTE => "F.Paste",
        B_SILKS => "B.SilkS",
        F_SILKS => "F.SilkS",
        B_MASK => "B.Mask",
        F_MASK => "F.Mask",
        DWGS_USER => "Dwgs.User",
        CMTS_USER => "Cmts.User",
        ECO1_USER => "Eco1.User",
        ECO2_USER => "Eco2.User",
        EDGE_CUTS => "Edge.Cuts",
        MARGIN => "Margin",
        F_CRTYD => "F.CrtYd",
        B_CRTYD => "B.CrtYd",
        F_FAB => "F.Fab",
        B_FAB => "B.Fab",
        RESCUE => "Rescue",
        _ if layer < 0 => "UNDEFINED",
        _ if layer & 1 == 1 => return format!("User.{}", (layer - RESCUE) / 2),
        _ => return format!("In{}.Cu", (layer - B_CU) / 2),
    };
    fixed.to_string()
}

pub fn is_copper_layer(layer: i32) -> bool {
    layer & 1 == 0 && (0..PCB_LAYER_ID_COUNT).contains(&layer)
}

pub fn layer_name(layer: i32) -> String {
    let fixed = match layer {
        UNSELECTED_LAYER | UNDEFINED_LAYER => "undefined",
        F_CU => "F.Cu",
        B_CU => "B.Cu",
        B_ADHES => "B.Adhesive",
        F_ADHES => "F.Adhesive",
        B_PASTE => "B.Paste",
        F_PASTE => "F.Paste",
        B_SILKS => "B.Silkscreen",
        F_SILKS => "F.Silkscreen",
        B_MASK => "B.Mask",
        F_MASK => "F.Mask",
        DWGS_USER => "User.Drawings",
        CMTS_USER => "User.Comments",
        ECO1_USER => "User.Eco1",
        ECO2_USER => "User.Eco2",
        EDGE_CUTS => "Edge.Cuts",
        MARGIN => "Margin",
        F_CRTYD => "F.Courtyard",
        B_CRTYD => "B.Courtyard",
        F_FAB => "F.Fab",
        B_FAB => "B.Fab",
        RESCUE => "Rescue",
        LAYER_WIRE => "Wires",
        LAYER_BUS => "Buses",
        LAYER_BUS_JUNCTION => "Bus junctions",
        LAYER_JUNCTION => "Junctions",
        LAYER_LOCLABEL => "Labels",
        LAYER_GLOBLABEL => "Global labels",
        LAYER_HIERLABEL => "Hierarchical labels",
        LAYER_PINNUM => "Pin numbers",
        LAYER_PINNAM => "Pin names",
        LAYER_REFERENCEPART => "Symbol references",
        LAYER_VALUEPART => "Symbol values",
        LAYER_FIELDS => "Symbol fields",
        LAYER_INTERSHEET_REFS => "Sheet references",
        LAYER_NETCLASS_REFS => "Net class references",
        LAYER_RULE_AREAS => "Rule areas",
        LAYER_DEVICE => "Symbol body outlines",
        LAYER_DEVICE_BACKGROUND => "Symbol body fills",
        LAYER_SHAPES_BACKGROUND => "Shape fills",
        LAYER_NOTES => "Schematic text & graphics",
        LAYER_PRIVATE_NOTES => "Symbol private text & graphics",
        LAYER_NOTES_BACKGROUND => "Schematic text & graphics backgrounds",
        LAYER_PIN => "Pins",
        LAYER_SHEET => "Sheet borders",
        LAYER_SHEET_BACKGROUND => "Sheet backgrounds",
        LAYER_SHEETNAME => "Sheet names",
        LAYER_SHEETFIELDS => "Sheet fields",
        LAYER_SHEETFILENAME => "Sheet file names",
        LAYER_SHEETLABEL => "Sheet pins",
        LAYER_NOCONNECT => "No-connect symbols",
        LAYER_DNP_MARKER => "DNP markers",
        LAYER_EXCLUDED_FROM_SIM => "Excluded-from-simulation markers",
        LAYER_ERC_WARN => "ERC warnings",
        LAYER_ERC_ERR => "ERC errors",
        LAYER_ERC_EXCLUSION => "ERC exclusions",
        LAYER_SCHEMATIC_ANCHOR => "Anchors",
        LAYER_SCHEMATIC_AUX_ITEMS => "Helper items",
        LAYER_SCHEMATIC_GRID => "Grid",
        LAYER_SCHEMATIC_GRID_AXES => "Axes",
        LAYER_SCHEMATIC_BACKGROUND => "Background",
        LAYER_SCHEMATIC_CURSOR => "Cursor",
        LAYER_HOVERED => "Hovered items",
        LAYER_BRIGHTENED => "Highlighted items",
        LAYER_HIDDEN => "Hidden items",
        LAYER_NET_COLOR_HIGHLIGHT => "Net color highlight",
        LAYER_DRAG_NET_COLLISION => "Drag net collisions",
        LAYER_SELECTION_SHADOWS => "Selection highlight",
        LAYER_SCHEMATIC_DRAWINGSHEET => "Drawing sheet",
        LAYER_SCHEMATIC_PAGE_LIMITS => "Page limits",
        LAYER_OP_VOLTAGES => "Operating point voltages",
        LAYER_OP_CURRENTS => "Operating point currents",
        LAYER_FOOTPRINTS_FR => "Footprints front",
        LAYER_FOOTPRINTS_BK => "Footprints back",
        LAYER_FP_VALUES => "Values",
        LAYER_FP_REFERENCES => "Reference designators",
        LAYER_FP_TEXT => "Footprint text",
        LAYER_TRACKS => "Tracks",
        LAYER_VIA_THROUGH => "Through vias",
        LAYER_VIA_BLIND => "Blind vias",
        LAYER_VIA_BURIED => "Buried vias",
        LAYER_VIA_MICROVIA => "Micro-vias",
        LAYER_VIA_HOLES => "Via holes",
        LAYER_VIA_HOLEWALLS => "Via hole walls",
        LAYER_PAD_PLATEDHOLES => "Plated holes",
        LAYER_PAD_HOLEWALLS => "Plated hole walls",
        LAYER_NON_PLATEDHOLES => "Non-plated holes",
        LAYER_RATSNEST => "Ratsnest",
        LAYER_DRC_WARNING => "DRC warnings",
        LAYER_DRC_ERROR => "DRC errors",
        LAYER_DRC_SHAPES => "DRC shapes",
        LAYER_DRC_EXCLUSION => "DRC exclusions",
        LAYER_MARKER_SHADOWS => "DRC marker shadows",
        LAYER_ANCHOR => "Anchors",
        LAYER_POINTS => "Points",
        LAYER_DRAWINGSHEET => "Drawing sheet",
        LAYER_PAGE_LIMITS => "Page limits",
        LAYER_CURSOR => "Cursor",
        LAYER_AUX_ITEMS => "Helper items",
        LAYER_GRID => "Grid",
        LAYER_GRID_AXES => "Grid axes",
        LAYER_PCB_BACKGROUND => "Background",
        LAYER_SELECT_OVERLAY => "Selection highlight",
        LAYER_LOCKED_ITEM_SHADOW => "Locked item shadow",
        LAYER_CONFLICTS_SHADOW => "Courtyard collision shadow",
        LAYER_BOARD_OUTLINE_AREA => "Board outline area",
        NETNAMES_LAYER_ID_START => "Track net names",
        LAYER_PAD_NETNAMES => "Pad net names",
        LAYER_VIA_NETNAMES => "Via net names",
        _ => "",
    };
    if !fixed.is_empty() {
        return fixed.to_string();
    }
    if layer > 0 && layer < PCB_LAYER_ID_COUNT && layer & 1 == 1 {
        format!("User.{}", (layer - USER_1) / 2 + 1)
    } else {
        format!("In{}.Cu", (layer - IN1_CU) / 2 + 1)
    }
}

pub fn flip_layer(layer: i32, copper_layers_count: i32) -> i32 {
    match layer {
        B_CU => F_CU,
        F_CU => B_CU,
        B_SILKS => F_SILKS,
        F_SILKS => B_SILKS,
        B_ADHES => F_ADHES,
        F_ADHES => B_ADHES,
        B_MASK => F_MASK,
        F_MASK => B_MASK,
        B_PASTE => F_PASTE,
        F_PASTE => B_PASTE,
        B_CRTYD => F_CRTYD,
        F_CRTYD => B_CRTYD,
        B_FAB => F_FAB,
        F_FAB => B_FAB,
        _ if is_copper_layer(layer) && copper_layers_count >= 4 => {
            let inner_index = (layer - IN1_CU) / 2;
            let max_index = copper_layers_count - 3;
            let flipped_index = (copper_layers_count - 3 - inner_index).max(0).min(max_index);
            IN1_CU + flipped_index * 2
        }
        _ => layer,
    }
}

pub fn board_layer_from_legacy_id(legacy_id: i32) -> i32 {
    match legacy_id {
        0 => F_CU,
        31 => B_CU,
        id if id < 0 => {
            if id == UNDEFINED_LAYER || id == UNSELECTED_LAYER { id } else { UNDEFINED_LAYER }
        }
        id if id < 31 => IN1_CU + (id - 1) * 2,
        32 => B_ADHES,
        33 => F_ADHES,
        34 => B_PASTE,
        35 => F_PASTE,
        36 => B_SILKS,
        37 => F_SILKS,
        38 => B_MASK,
        39 => F_MASK,
        40 => DWGS_USER,
        41 => CMTS_USER,
        42 => ECO1_USER,
        43 => ECO2_USER,
        44 => EDGE_CUTS,
        45 => MARGIN,
        46 => B_CRTYD,
        47 => F_CRTYD,
        48 => B_FAB,
        49 => F_FAB,
        50..=58 => USER_1 + (legacy_id - 50) * 2,
        59 => RESCUE,
        _ => UNDEFINED_LAYER,
    }
}

const FIXED_3D_LAYERS: [(i32, i32); 10] = [
    (LAYER_3D_COPPER_TOP, F_CU),
    (LAYER_3D_COPPER_BOTTOM, B_CU),
    (LAYER_3D_SILKSCREEN_BOTTOM, B_SILKS),
    (LAYER_3D_SILKSCREEN_TOP, F_SILKS),
    (LAYER_3D_SOLDERMASK_BOTTOM, B_MASK),
    (LAYER_3D_SOLDERMASK_TOP, F_MASK),
    (LAYER_3D_USER_COMMENTS, CMTS_USER),
    (LAYER_3D_USER_DRAWINGS, DWGS_USER),
    (LAYER_3D_USER_ECO1, ECO1_USER),
    (LAYER_3D_USER_ECO2, ECO2_USER),
];

pub fn map_3d_layer_to_pcb_layer(layer: i32) -> i32 {
    if let Some((_, pcb)) = FIXED_3D_LAYERS.iter().find(|(layer_3d, _)| *layer_3d == layer) {
        return *pcb;
    }
    if (LAYER_3D_USER_1..=LAYER_3D_USER_45).contains(&layer) {
        return USER_1 + (layer - LAYER_3D_USER_1) * 2;
    }
    UNDEFINED_LAYER
}

pub fn map_pcb_layer_to_3d_layer(layer: i32) -> i32 {
    if let Some((layer_3d, _)) = FIXED_3D_LAYERS.iter().find(|(_, pcb)| *pcb == layer) {
        return *layer_3d;
    }
    if (USER_1..=USER_45).contains(&layer) && (layer - USER_1) % 2 == 0 {
        return LAYER_3D_USER_1 + (layer - USER_1) / 2;
    }
    UNDEFINED_LAYER
}
