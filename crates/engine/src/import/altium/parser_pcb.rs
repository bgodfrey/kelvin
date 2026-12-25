// Port of KiCad 10.0.8 pcbnew/pcb_io/altium/altium_parser_pcb.cpp: the enums, the helpers, and the records that
// are property lists.

use std::collections::{BTreeMap, BTreeSet};

use super::binary_parser::AltiumBinaryParser;
use super::props_utils::{
    read_double, read_int, read_kicad_unit, read_kicad_unit_checked, read_string, Props,
};
use super::{AltiumError, Log};
use crate::geom::vector2d::V2;

pub const ALTIUM_NET_UNCONNECTED: u16 = u16::MAX;
pub const ALTIUM_COMPONENT_NONE: u16 = u16::MAX;
pub const ALTIUM_POLYGON_NONE: u16 = u16::MAX;
pub const ALTIUM_POLYGON_BOARD: u16 = u16::MAX - 1;

pub const ALTIUM_KEEPOUT_VIA: u8 = 0x01;
pub const ALTIUM_KEEPOUT_TRACK: u8 = 0x02;
pub const ALTIUM_KEEPOUT_COPPER: u8 = 0x04;
pub const ALTIUM_KEEPOUT_SMD_PAD: u8 = 0x08;
pub const ALTIUM_KEEPOUT_TH_PAD: u8 = 0x10;
pub const ALTIUM_KEEPOUT_ALL: u8 = 0x1F;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AltiumUnit {
    Unknown,
    Inch,
    Mils,
    Mm,
    Cm,
}

pub mod class_kind {
    pub const UNKNOWN: i32 = -1;
    pub const NET_CLASS: i32 = 0;
    pub const SOURCE_SCHEMATIC_CLASS: i32 = 1;
    pub const FROM_TO: i32 = 2;
    pub const PAD_CLASS: i32 = 3;
    pub const LAYER_CLASS: i32 = 4;
    pub const UNKNOWN_CLASS: i32 = 5;
    pub const DIFF_PAIR_CLASS: i32 = 6;
    pub const POLYGON_CLASS: i32 = 7;
}

pub mod dimension_kind {
    pub const UNKNOWN: i32 = 0;
    pub const LINEAR: i32 = 1;
    pub const ANGULAR: i32 = 2;
    pub const RADIAL: i32 = 3;
    pub const LEADER: i32 = 4;
    pub const DATUM: i32 = 5;
    pub const BASELINE: i32 = 6;
    pub const CENTER: i32 = 7;
    pub const UNKNOWN_2: i32 = 8;
    pub const LINEAR_DIAMETER: i32 = 9;
    pub const RADIAL_DIAMETER: i32 = 10;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum AltiumRegionKind {
    Unknown,
    Copper,
    PolygonCutout,
    DashedOutline,
    Unknown3,
    CavityDefinition,
    BoardCutout,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum AltiumRuleKind {
    Unknown = 0,
    Clearance = 1,
    DiffPairRoutings = 2,
    Height = 3,
    HoleSize = 4,
    HoleToHoleClearance = 5,
    Width = 6,
    PasteMaskExpansion = 7,
    SolderMaskExpansion = 8,
    PlaneClearance = 9,
    PolygonConnect = 10,
    RoutingVias = 11,
    BoardOutlineClearance = 12,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AltiumConnectStyle {
    Unknown,
    Direct,
    Relief,
    None,
}

pub mod record {
    pub const UNKNOWN: i32 = -1;
    pub const ARC: i32 = 1;
    pub const PAD: i32 = 2;
    pub const VIA: i32 = 3;
    pub const TRACK: i32 = 4;
    pub const TEXT: i32 = 5;
    pub const FILL: i32 = 6;
    pub const REGION: i32 = 11;
    pub const MODEL: i32 = 12;
}

pub mod pad_shape {
    pub const UNKNOWN: u8 = 0;
    pub const CIRCLE: u8 = 1;
    pub const RECT: u8 = 2;
    pub const OCTAGONAL: u8 = 3;
}

pub mod pad_shape_alt {
    pub const UNKNOWN: u8 = 0;
    pub const CIRCLE: u8 = 1;
    pub const RECT: u8 = 2;
    pub const OCTAGONAL: u8 = 3;
    pub const ROUNDRECT: u8 = 9;
}

pub mod pad_hole_shape {
    pub const ROUND: u8 = 0;
    pub const SQUARE: u8 = 1;
    pub const SLOT: u8 = 2;
}

pub mod pad_mode {
    pub const SIMPLE: u8 = 0;
    pub const TOP_MIDDLE_BOTTOM: u8 = 1;
    pub const FULL_STACK: u8 = 2;
}

pub mod mode {
    pub const UNKNOWN: i32 = -1;
    pub const NONE: i32 = 0;
    pub const RULE: i32 = 1;
    pub const MANUAL: i32 = 2;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AltiumPolygonHatchstyle {
    Unknown,
    Solid,
    Degree45,
    Degree90,
    Horizontal,
    Vertical,
    None,
}

pub mod text_position {
    pub const MANUAL: i32 = 0;
    pub const LEFT_TOP: i32 = 1;
    pub const LEFT_CENTER: i32 = 2;
    pub const LEFT_BOTTOM: i32 = 3;
    pub const CENTER_TOP: i32 = 4;
    pub const CENTER_CENTER: i32 = 5;
    pub const CENTER_BOTTOM: i32 = 6;
    pub const RIGHT_TOP: i32 = 7;
    pub const RIGHT_CENTER: i32 = 8;
    pub const RIGHT_BOTTOM: i32 = 9;
}

pub mod text_type {
    pub const UNKNOWN: u8 = 0xFF;
    pub const STROKE: u8 = 0;
    pub const TRUETYPE: u8 = 1;
    pub const BARCODE: u8 = 2;
}

pub mod barcode_type {
    pub const CODE39: u8 = 0;
    pub const CODE128: u8 = 1;
}

pub mod layer {
    pub const UNKNOWN: u32 = 0;
    pub const TOP_LAYER: u32 = 1;
    pub const MID_LAYER_1: u32 = 2;
    pub const MID_LAYER_30: u32 = 31;
    pub const BOTTOM_LAYER: u32 = 32;
    pub const TOP_OVERLAY: u32 = 33;
    pub const BOTTOM_OVERLAY: u32 = 34;
    pub const TOP_PASTE: u32 = 35;
    pub const BOTTOM_PASTE: u32 = 36;
    pub const TOP_SOLDER: u32 = 37;
    pub const BOTTOM_SOLDER: u32 = 38;
    pub const INTERNAL_PLANE_1: u32 = 39;
    pub const INTERNAL_PLANE_16: u32 = 54;
    pub const DRILL_GUIDE: u32 = 55;
    pub const KEEP_OUT_LAYER: u32 = 56;
    pub const MECHANICAL_1: u32 = 57;
    pub const MECHANICAL_16: u32 = 72;
    pub const DRILL_DRAWING: u32 = 73;
    pub const MULTI_LAYER: u32 = 74;
    pub const CONNECTIONS: u32 = 75;
    pub const BACKGROUND: u32 = 76;
    pub const DRC_ERROR_MARKERS: u32 = 77;
    pub const SELECTIONS: u32 = 78;
    pub const VISIBLE_GRID_1: u32 = 79;
    pub const VISIBLE_GRID_2: u32 = 80;
    pub const PAD_HOLES: u32 = 81;
    pub const VIA_HOLES: u32 = 82;
    pub const V7_START: u32 = 0x0100_0000;
    pub const V7_COPPER_BASE: u32 = 0x0100_0000;
    pub const V7_TOP_LAYER: u32 = V7_COPPER_BASE + 1;
    pub const V7_BOTTOM_LAYER: u32 = V7_COPPER_BASE + 65535;
    pub const V7_MECHANICAL_BASE: u32 = 0x0102_0000;
    pub const V7_MECHANICAL_1: u32 = V7_MECHANICAL_BASE + 1;
    pub const V7_MECHANICAL_17: u32 = V7_MECHANICAL_BASE + 17;
    pub const V7_MECHANICAL_LAST: u32 = V7_MECHANICAL_BASE + 65535;
    pub const V8_OTHER_BASE: u32 = 0x0103_0000;
    pub const V8_TOP_OVERLAY: u32 = V8_OTHER_BASE + 6;
    pub const V8_BOTTOM_OVERLAY: u32 = V8_OTHER_BASE + 7;
    pub const V8_TOP_PASTE: u32 = V8_OTHER_BASE + 8;
    pub const V8_BOTTOM_PASTE: u32 = V8_OTHER_BASE + 9;
    pub const V8_TOP_SOLDER: u32 = V8_OTHER_BASE + 10;
    pub const V8_BOTTOM_SOLDER: u32 = V8_OTHER_BASE + 11;
    pub const V8_DRILL_GUIDE: u32 = V8_OTHER_BASE + 12;
    pub const V8_KEEP_OUT_LAYER: u32 = V8_OTHER_BASE + 13;
    pub const V8_DRILL_DRAWING: u32 = V8_OTHER_BASE + 14;
    pub const V8_MULTI_LAYER: u32 = V8_OTHER_BASE + 15;
    pub const V8_CONNECTIONS: u32 = V8_OTHER_BASE + 16;
    pub const V8_BACKGROUND: u32 = V8_OTHER_BASE + 17;
    pub const V8_DRC_ERROR_MARKERS: u32 = V8_OTHER_BASE + 18;
    pub const V8_SELECTIONS: u32 = V8_OTHER_BASE + 19;
    pub const V8_VISIBLE_GRID_1: u32 = V8_OTHER_BASE + 20;
    pub const V8_VISIBLE_GRID_2: u32 = V8_OTHER_BASE + 21;
    pub const V8_PAD_HOLES: u32 = V8_OTHER_BASE + 22;
    pub const V8_VIA_HOLES: u32 = V8_OTHER_BASE + 23;
    pub const V8_TOP_PAD_MASTER: u32 = V8_OTHER_BASE + 24;
    pub const V8_BOTTOM_PAD_MASTER: u32 = V8_OTHER_BASE + 25;
    pub const V8_DRC_DETAIL_MARKERS: u32 = V8_OTHER_BASE + 26;
}

pub mod mechkind {
    pub const UNKNOWN: i32 = 0;
    pub const ASSEMBLY_TOP: i32 = 0x01;
    pub const ASSEMBLY_BOT: i32 = 0x02;
    pub const ASSEMBLY_NOTES: i32 = 0x03;
    pub const BOARD: i32 = 0x04;
    pub const COATING_TOP: i32 = 0x05;
    pub const COATING_BOT: i32 = 0x06;
    pub const COMPONENT_CENTER_TOP: i32 = 0x07;
    pub const COMPONENT_CENTER_BOT: i32 = 0x08;
    pub const COMPONENT_OUTLINE_TOP: i32 = 0x09;
    pub const COMPONENT_OUTLINE_BOT: i32 = 0x0A;
    pub const COURTYARD_TOP: i32 = 0x0B;
    pub const COURTYARD_BOT: i32 = 0x0C;
    pub const DESIGNATOR_TOP: i32 = 0x0D;
    pub const DESIGNATOR_BOT: i32 = 0x0E;
    pub const DIMENSIONS: i32 = 0x0F;
    pub const DIMENSIONS_TOP: i32 = 0x10;
    pub const DIMENSIONS_BOT: i32 = 0x11;
    pub const FAB_NOTES: i32 = 0x12;
    pub const GLUE_POINTS_TOP: i32 = 0x13;
    pub const GLUE_POINTS_BOT: i32 = 0x14;
    pub const GOLD_PLATING_TOP: i32 = 0x15;
    pub const GOLD_PLATING_BOT: i32 = 0x16;
    pub const VALUE_TOP: i32 = 0x17;
    pub const VALUE_BOT: i32 = 0x18;
    pub const V_CUT: i32 = 0x19;
    pub const BODY_3D_TOP: i32 = 0x1A;
    pub const BODY_3D_BOT: i32 = 0x1B;
    pub const ROUTE_TOOL_PATH: i32 = 0x1C;
    pub const SHEET: i32 = 0x1D;
    pub const BOARD_SHAPE: i32 = 0x1E;
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AltiumVertice {
    pub is_round: bool,
    pub radius: i32,
    pub startangle: f64,
    pub endangle: f64,
    pub position: V2,
    pub center: V2,
}

impl AltiumVertice {
    pub fn at(position: V2) -> AltiumVertice {
        AltiumVertice { is_round: false, radius: 0, startangle: 0.0, endangle: 0.0, position, center: V2::new(0, 0) }
    }
}

pub fn altium_versioned_layer(v6: u32, v7: u32) -> u32 {
    if (layer::V7_MECHANICAL_17..=layer::V7_MECHANICAL_LAST).contains(&v7) {
        return v7;
    }
    v6
}

pub fn altium_scope_expr_matches_polygon(expr: &str) -> bool {
    let upper = expr.to_uppercase();
    upper.contains("INPOLY") || upper.contains("ISPOLY")
}

pub fn select_altium_polygon_rule(rules_by_priority_asc: &[ARule6]) -> Option<&ARule6> {
    rules_by_priority_asc.iter().find(|rule| {
        rule.enabled && (altium_scope_expr_matches_polygon(&rule.scope1expr) || altium_scope_expr_matches_polygon(&rule.scope2expr))
    })
}

pub fn altium_via_side_is_tented(tent_flag: bool, manual: bool, from_hole: bool, hole_size: u32, mask_expansion: i32, land_diameter: i32) -> bool {
    if tent_flag {
        return true;
    }
    if manual && from_hole {
        let opening = i64::from(hole_size) + 2 * i64::from(mask_expansion);
        return opening <= i64::from(land_diameter);
    }
    false
}

pub fn altium_slot_drill_size(hole_size: u32, slot_size: u32, slot_rotation: f64) -> (V2, bool) {
    let mut rotation = slot_rotation % 360.0;
    if rotation < 0.0 {
        rotation += 360.0;
    }
    if rotation.abs() < 1e-9 || (rotation - 180.0).abs() < 1e-9 {
        return (V2::new(slot_size as i32, hole_size as i32), true);
    }
    if (rotation - 90.0).abs() < 1e-9 || (rotation - 270.0).abs() < 1e-9 {
        return (V2::new(hole_size as i32, slot_size as i32), true);
    }
    (V2::new(slot_size as i32, hole_size as i32), false)
}

pub fn altium_layer_from_name(name: &str, log: &mut Log) -> u32 {
    if name.is_empty() {
        return layer::UNKNOWN;
    }
    let fixed = match name {
        "TOP" => Some(layer::TOP_LAYER),
        "BOTTOM" => Some(layer::BOTTOM_LAYER),
        "TOPOVERLAY" => Some(layer::TOP_OVERLAY),
        "BOTTOMOVERLAY" => Some(layer::BOTTOM_OVERLAY),
        "TOPPASTE" => Some(layer::TOP_PASTE),
        "BOTTOMPASTE" => Some(layer::BOTTOM_PASTE),
        "TOPSOLDER" => Some(layer::TOP_SOLDER),
        "BOTTOMSOLDER" => Some(layer::BOTTOM_SOLDER),
        "DRILLGUIDE" => Some(layer::DRILL_GUIDE),
        "KEEPOUT" => Some(layer::KEEP_OUT_LAYER),
        "DRILLDRAWING" => Some(layer::DRILL_DRAWING),
        "MULTILAYER" => Some(layer::MULTI_LAYER),
        "CONNECTIONS" => Some(layer::CONNECTIONS),
        "BACKGROUND" => Some(layer::BACKGROUND),
        "DRCERRORMARKERS" => Some(layer::DRC_ERROR_MARKERS),
        "SELECTIONS" => Some(layer::SELECTIONS),
        "VISIBLEGRID1" => Some(layer::VISIBLE_GRID_1),
        "VISIBLEGRID2" => Some(layer::VISIBLE_GRID_2),
        "PADHOLES" => Some(layer::PAD_HOLES),
        "VIAHOLES" => Some(layer::VIA_HOLES),
        _ => None,
    };
    if let Some(found) = fixed {
        return found;
    }
    let numbered = |prefix: &str, first: u32, count: u32| {
        name.strip_prefix(prefix)
            .filter(|digits| !digits.is_empty() && !digits.starts_with('0') && digits.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|digits| digits.parse::<u32>().ok())
            .filter(|n| (1..=count).contains(n))
            .map(|n| first + n - 1)
    };
    if let Some(found) = numbered("MID", layer::MID_LAYER_1, 30)
        .or_else(|| numbered("PLANE", layer::INTERNAL_PLANE_1, 16))
        .or_else(|| numbered("MECHANICAL", layer::MECHANICAL_1, 16))
    {
        return found;
    }
    if let Some(rest) = name.strip_prefix("MECHANICAL") && let Some(value) = wx_to_ulong(rest) {
        return (layer::V7_MECHANICAL_BASE as i32).wrapping_add(value as i32) as u32;
    }
    log.push(format!("Unknown mapping of the Altium layer '{name}'."));
    layer::UNKNOWN
}

fn wx_to_ulong(text: &str) -> Option<u64> {
    let trimmed = text.trim_start_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c']);
    let (negative, digits) = match trimmed.as_bytes().first() {
        Some(b'-') => (true, &trimmed[1..]),
        Some(b'+') => (false, &trimmed[1..]),
        _ => (false, trimmed),
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let value = digits.parse::<u32>().ok()? as u64;
    Some(if negative { (value as u32).wrapping_neg() as u64 } else { value })
}

pub fn altium_mechkind_from_name(name: &str, log: &mut Log) -> i32 {
    use mechkind::*;
    match name {
        "AssemblyTop" => ASSEMBLY_TOP,
        "AssemblyBottom" => ASSEMBLY_BOT,
        "AssemblyNotes" => ASSEMBLY_NOTES,
        "Board" => BOARD,
        "CoatingTop" => COATING_TOP,
        "CoatingBottom" => COATING_BOT,
        "ComponentCenterTop" => COMPONENT_CENTER_TOP,
        "ComponentCenterBottom" => COMPONENT_CENTER_BOT,
        "ComponentOutlineTop" => COMPONENT_OUTLINE_TOP,
        "ComponentOutlineBottom" => COMPONENT_OUTLINE_BOT,
        "CourtyardTop" => COURTYARD_TOP,
        "CourtyardBottom" => COURTYARD_BOT,
        "DesignatorTop" => DESIGNATOR_TOP,
        "DesignatorBottom" => DESIGNATOR_BOT,
        "Dimensions" => DIMENSIONS,
        "DimensionsTop" => DIMENSIONS_TOP,
        "DimensionsBottom" => DIMENSIONS_BOT,
        "FabNotes" => FAB_NOTES,
        "GluePointsTop" => GLUE_POINTS_TOP,
        "GluePointsBottom" => GLUE_POINTS_BOT,
        "GoldPlatingTop" => GOLD_PLATING_TOP,
        "GoldPlatingBottom" => GOLD_PLATING_BOT,
        "ValueTop" => VALUE_TOP,
        "ValueBottom" => VALUE_BOT,
        "VCut" => V_CUT,
        "3DBodyTop" => BODY_3D_TOP,
        "3DBodyBottom" => BODY_3D_BOT,
        "RouteToolPath" => ROUTE_TOOL_PATH,
        "Sheet" => SHEET,
        "BoardShape" => BOARD_SHAPE,
        _ => {
            log.push(format!("Unknown mapping of the Altium layer kind '{name}'."));
            UNKNOWN
        }
    }
}

pub fn altium_parse_polygons(props: &Props, vertices: &mut Vec<AltiumVertice>) -> i32 {
    let mut discarded = 0;
    for i in 0.. {
        let (vxi, vyi) = (format!("VX{i}"), format!("VY{i}"));
        if !props.contains_key(&vxi) || !props.contains_key(&vyi) {
            break;
        }
        let mut any_clamped = false;
        let mut read_unit = |key: &str| {
            let (value, clamped) = read_kicad_unit_checked(props, key, "0mil");
            any_clamped |= clamped;
            value
        };
        let is_round = read_int(props, &format!("KIND{i}"), 0) != 0;
        let radius = read_unit(&format!("R{i}"));
        let sa = read_double(props, &format!("SA{i}"), 0.0);
        let ea = read_double(props, &format!("EA{i}"), 0.0);
        let vp = V2::new(read_unit(&vxi), -read_unit(&vyi));
        let cp = V2::new(read_unit(&format!("CX{i}")), -read_unit(&format!("CY{i}")));
        if any_clamped {
            discarded += 1;
            continue;
        }
        vertices.push(AltiumVertice { is_round, radius, startangle: sa, endangle: ea, position: vp, center: cp });
    }
    discarded
}

pub fn read_altium_mode_from_properties(props: &Props, key: &str, log: &mut Log) -> i32 {
    match read_string(props, key, "").as_str() {
        "None" => mode::NONE,
        "Rule" => mode::RULE,
        "Manual" => mode::MANUAL,
        other => {
            log.push(format!("Unknown Mode string: '{other}'."));
            mode::UNKNOWN
        }
    }
}

fn read_altium_record_from_properties(props: &Props, key: &str, log: &mut Log) -> i32 {
    match read_string(props, key, "").as_str() {
        "Arc" => record::ARC,
        "Pad" => record::PAD,
        "Via" => record::VIA,
        "Track" => record::TRACK,
        "Text" => record::TEXT,
        "Fill" => record::FILL,
        "Region" => record::REGION,
        "Model" => record::MODEL,
        other => {
            log.push(format!("Unknown Record name string: '{other}'."));
            record::UNKNOWN
        }
    }
}

pub fn expect_subrecord_length_at_least(stream: &str, subrecord: &str, expected: usize, actual: usize) -> Result<(), AltiumError> {
    if actual < expected {
        return Err(AltiumError(format!(
            "{stream} stream {subrecord} has length {actual}, which is unexpected (expected at least {expected})"
        )));
    }
    Ok(())
}

pub(super) fn no_props(props: &Props, message: &str) -> Result<(), AltiumError> {
    if props.is_empty() {
        return Err(AltiumError(message.to_string()));
    }
    Ok(())
}

pub(super) fn parsed(reader: &AltiumBinaryParser, message: &str) -> Result<(), AltiumError> {
    if reader.has_parsing_error() {
        return Err(AltiumError(message.to_string()));
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtendedPrimitiveInformationType {
    Unknown,
    Mask,
}

#[derive(Debug, Clone)]
pub struct AExtendedPrimitiveInformation {
    pub primitive_index: i32,
    pub primitive_object_id: i32,
    pub info_type: ExtendedPrimitiveInformationType,
    pub pastemaskexpansionmode: i32,
    pub pastemaskexpansionmanual: i32,
    pub soldermaskexpansionmode: i32,
    pub soldermaskexpansionmanual: i32,
}

impl AExtendedPrimitiveInformation {
    pub fn read(reader: &mut AltiumBinaryParser, log: &mut Log) -> Result<AExtendedPrimitiveInformation, AltiumError> {
        let props = reader.read_properties();
        no_props(&props, "ExtendedPrimitiveInformation stream has no properties!")?;
        let primitive_index = read_int(&props, "PRIMITIVEINDEX", -1);
        let primitive_object_id = read_altium_record_from_properties(&props, "PRIMITIVEOBJECTID", log);
        let info_type = match read_string(&props, "TYPE", "").as_str() {
            "Mask" => ExtendedPrimitiveInformationType::Mask,
            other => {
                log.push(format!("Unknown Extended Primitive Information type: '{other}'."));
                ExtendedPrimitiveInformationType::Unknown
            }
        };
        Ok(AExtendedPrimitiveInformation {
            primitive_index,
            primitive_object_id,
            info_type,
            pastemaskexpansionmode: read_altium_mode_from_properties(&props, "PASTEMASKEXPANSIONMODE", log),
            pastemaskexpansionmanual: read_kicad_unit(&props, "PASTEMASKEXPANSION_MANUAL", "0mil"),
            soldermaskexpansionmode: read_altium_mode_from_properties(&props, "SOLDERMASKEXPANSIONMODE", log),
            soldermaskexpansionmanual: read_kicad_unit(&props, "SOLDERMASKEXPANSION_MANUAL", "0mil"),
        })
    }
}

#[derive(Debug, Clone)]
pub struct ABoard6LayerStackup {
    pub layer_id: u32,
    pub name: String,
    pub next_id: usize,
    pub prev_id: usize,
    pub copperthick: i32,
    pub dielectricconst: f64,
    pub dielectricthick: i32,
    pub dielectricmaterial: String,
    pub dielectriclosstangent: f64,
    pub mechenabled: bool,
    pub mechkind: i32,
}

impl ABoard6LayerStackup {
    pub fn read(props: &Props, prefix: &str, layer_id_fallback: u32, log: &mut Log) -> ABoard6LayerStackup {
        let key = |suffix: &str| format!("{prefix}{suffix}");
        let mechenabled = !read_string(props, &key("MECHENABLED"), "").contains("FALSE");
        let mut mechkind = mechkind::UNKNOWN;
        if mechenabled {
            let kind = read_string(props, &key("MECHKIND"), "");
            if !kind.is_empty() {
                mechkind = altium_mechkind_from_name(&kind, log);
            }
        }
        ABoard6LayerStackup {
            layer_id: read_int(props, &key("LAYERID"), layer_id_fallback as i32) as u32,
            name: read_string(props, &key("NAME"), ""),
            next_id: read_int(props, &key("NEXT"), 0) as isize as usize,
            prev_id: read_int(props, &key("PREV"), 0) as isize as usize,
            copperthick: read_kicad_unit(props, &key("COPTHICK"), "1.4mil"),
            dielectricconst: read_double(props, &key("DIELCONST"), 0.0),
            dielectricthick: read_kicad_unit(props, &key("DIELHEIGHT"), "60mil"),
            dielectricmaterial: read_string(props, &key("DIELMATERIAL"), "FR-4"),
            dielectriclosstangent: 0.0,
            mechenabled,
            mechkind,
        }
    }
}

fn make_altium_dielectric_key(material: &str, height: i32, constant: f64) -> String {
    format!("{material}|{height}|{}", (constant * 1000.0).round() as i64 as i32)
}

fn read_altium_dielectric_loss_tangents(props: &Props) -> BTreeMap<String, f64> {
    let mut tangents: BTreeMap<String, f64> = BTreeMap::new();
    let mut ambiguous = BTreeSet::new();
    for family in ["V9_STACK_LAYER", "LAYER_V8_"] {
        for i in 0.. {
            let prefix = format!("{family}{i}");
            if !props.contains_key(&format!("{prefix}NAME")) {
                break;
            }
            if !props.contains_key(&format!("{prefix}DIELLOSSTANGENT")) {
                continue;
            }
            let material = read_string(props, &format!("{prefix}DIELMATERIAL"), "");
            let height = read_kicad_unit(props, &format!("{prefix}DIELHEIGHT"), "0mil");
            let constant = read_double(props, &format!("{prefix}DIELCONST"), 0.0);
            let tangent = read_double(props, &format!("{prefix}DIELLOSSTANGENT"), 0.0);
            let key = make_altium_dielectric_key(&material, height, constant);
            match tangents.get(&key) {
                Some(existing) => {
                    if (existing - tangent).abs() > 1e-9 {
                        ambiguous.insert(key);
                    }
                }
                None => {
                    tangents.insert(key, tangent);
                }
            }
        }
    }
    for key in &ambiguous {
        tangents.remove(key);
    }
    tangents
}

pub(super) fn read_altium_stackup_from_properties(props: &Props, log: &mut Log) -> Vec<ABoard6LayerStackup> {
    let mut stackup = Vec::new();
    for i in 1.. {
        let prefix = format!("LAYER{i}");
        if !props.contains_key(&format!("{prefix}NAME")) {
            break;
        }
        stackup.push(ABoard6LayerStackup::read(props, &prefix, i, log));
    }
    for i in 0.. {
        let prefix = format!("LAYERV7_{i}");
        if !props.contains_key(&format!("{prefix}NAME")) {
            break;
        }
        stackup.push(ABoard6LayerStackup::read(props, &prefix, 0, log));
    }
    let tangents = read_altium_dielectric_loss_tangents(props);
    if !tangents.is_empty() {
        for l in &mut stackup {
            let key = make_altium_dielectric_key(&l.dielectricmaterial, l.dielectricthick, l.dielectricconst);
            if let Some(tangent) = tangents.get(&key) {
                l.dielectriclosstangent = *tangent;
            }
        }
    }
    stackup
}

pub(super) fn unique_layer_names(stackup: &mut [ABoard6LayerStackup]) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for l in stackup {
        let original = l.name.clone();
        let mut ii = 2;
        while !names.insert(l.name.clone()) {
            l.name = format!("{original} {ii}");
            ii += 1;
        }
    }
    names
}

pub use super::parser_pcb_props::*;
