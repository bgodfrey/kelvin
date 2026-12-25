// Port of KiCad 10.0.8 pcbnew/pcb_io/pads/pads_parser.h: the records of a PADS ASCII file.

use std::collections::BTreeMap;

use super::stream::Iss;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UnitType {
    #[default]
    Mils,
    Metric,
    Inches,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Arc {
    pub cx: f64,
    pub cy: f64,
    pub radius: f64,
    pub start_angle: f64,
    pub delta_angle: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ArcPoint {
    pub x: f64,
    pub y: f64,
    pub is_arc: bool,
    pub arc: Arc,
}

impl ArcPoint {
    pub fn new(x: f64, y: f64) -> ArcPoint {
        ArcPoint { x, y, is_arc: false, arc: Arc::default() }
    }

    pub fn with_arc(x: f64, y: f64, arc: Arc) -> ArcPoint {
        ArcPoint { x, y, is_arc: true, arc }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PadsFileType {
    #[default]
    Pcb,
    LibLine,
    LibSchDecal,
    LibPcbDecal,
    LibPartType,
}

#[derive(Debug, Clone, Default)]
pub struct FileHeader {
    pub product: String,
    pub version: String,
    pub units: String,
    pub mode: String,
    pub encoding: String,
    pub file_type: PadsFileType,
}

#[derive(Debug, Clone)]
pub struct Parameters {
    pub units: UnitType,
    pub layer_count: i32,
    pub layer_count_text: String,
    pub origin: Point,
    pub user_grid: f64,
    pub thermal_line_width: f64,
    pub thermal_smd_width: f64,
    pub thermal_flags: i32,
    pub thermal_min_clearance: f64,
    pub thermal_min_spokes: i32,
    pub drill_oversize: f64,
    pub default_signal_via: String,
}

impl Default for Parameters {
    fn default() -> Parameters {
        Parameters {
            units: UnitType::Mils,
            layer_count: 2,
            layer_count_text: String::new(),
            origin: Point::default(),
            user_grid: 0.0,
            thermal_line_width: 30.0,
            thermal_smd_width: 20.0,
            thermal_flags: 0,
            thermal_min_clearance: 5.0,
            thermal_min_spokes: 4,
            drill_oversize: 0.0,
            default_signal_via: String::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct DesignRules {
    pub min_clearance: f64,
    pub default_clearance: f64,
    pub min_track_width: f64,
    pub default_track_width: f64,
    pub min_via_size: f64,
    pub default_via_size: f64,
    pub min_via_drill: f64,
    pub default_via_drill: f64,
    pub hole_to_hole: f64,
    pub silk_clearance: f64,
    pub mask_clearance: f64,
    pub copper_edge_clearance: f64,
}

impl Default for DesignRules {
    fn default() -> DesignRules {
        DesignRules {
            min_clearance: 8.0,
            default_clearance: 10.0,
            min_track_width: 6.0,
            default_track_width: 10.0,
            min_via_size: 20.0,
            default_via_size: 40.0,
            min_via_drill: 10.0,
            default_via_drill: 20.0,
            hole_to_hole: 10.0,
            silk_clearance: 5.0,
            mask_clearance: 3.0,
            copper_edge_clearance: 10.0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Attribute {
    pub visible: bool,
    pub x: f64,
    pub y: f64,
    pub orientation: f64,
    pub level: i32,
    pub height: f64,
    pub width: f64,
    pub mirrored: bool,
    pub hjust: String,
    pub vjust: String,
    pub right_reading: bool,
    pub font_info: String,
    pub name: String,
}

impl Attribute {
    pub(super) fn parse(line: &str, mirrored: &[&str]) -> Attribute {
        let mut attr = Attribute::default();
        let mut iss = Iss::new(line);
        let (mut visible_str, mut mirrored_str, mut right_reading_str) = (String::new(), String::new(), String::new());
        iss.word(&mut visible_str);
        iss.f64(&mut attr.x);
        iss.f64(&mut attr.y);
        iss.f64(&mut attr.orientation);
        iss.i32(&mut attr.level);
        iss.f64(&mut attr.height);
        iss.f64(&mut attr.width);
        iss.word(&mut mirrored_str);
        iss.word(&mut attr.hjust);
        iss.word(&mut attr.vjust);
        if !iss.fail() {
            attr.visible = matches!(visible_str.as_str(), "VALUE" | "FULL_NAME" | "NAME" | "FULL_BOTH" | "BOTH");
            attr.mirrored = mirrored.contains(&mirrored_str.as_str());
            iss.word(&mut right_reading_str);
            attr.right_reading = right_reading_str == "Y" || right_reading_str == "ORTHO";
        }
        attr
    }
}

impl Default for Attribute {
    fn default() -> Attribute {
        Attribute {
            visible: true,
            x: 0.0,
            y: 0.0,
            orientation: 0.0,
            level: 0,
            height: 0.0,
            width: 0.0,
            mirrored: false,
            hjust: String::new(),
            vjust: String::new(),
            right_reading: false,
            font_info: String::new(),
            name: String::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Part {
    pub name: String,
    pub decal: String,
    pub part_type: String,
    pub alternate_decals: Vec<String>,
    pub alt_decal_index: i32,
    pub value: String,
    pub units: String,
    pub location: Point,
    pub rotation: f64,
    pub bottom_layer: bool,
    pub glued: bool,
    pub explicit_decal: bool,
    pub attributes: Vec<Attribute>,
    pub reuse_instance: String,
    pub reuse_part: String,
}

impl Default for Part {
    fn default() -> Part {
        Part {
            name: String::new(),
            decal: String::new(),
            part_type: String::new(),
            alternate_decals: Vec::new(),
            alt_decal_index: -1,
            value: String::new(),
            units: String::new(),
            location: Point::default(),
            rotation: 0.0,
            bottom_layer: false,
            glued: false,
            explicit_decal: false,
            attributes: Vec::new(),
            reuse_instance: String::new(),
            reuse_part: String::new(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct NetPin {
    pub ref_des: String,
    pub pin_name: String,
    pub reuse_instance: String,
    pub reuse_signal: String,
}

#[derive(Debug, Clone, Default)]
pub struct Net {
    pub name: String,
    pub pins: Vec<NetPin>,
}

#[derive(Debug, Clone, Default)]
pub struct NetClassDef {
    pub name: String,
    pub clearance: f64,
    pub track_width: f64,
    pub via_size: f64,
    pub via_drill: f64,
    pub diff_pair_gap: f64,
    pub diff_pair_width: f64,
    pub net_names: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct DiffPairDef {
    pub name: String,
    pub positive_net: String,
    pub negative_net: String,
    pub gap: f64,
    pub width: f64,
}

#[derive(Debug, Clone, Default)]
pub struct Teardrop {
    pub pad_width: f64,
    pub pad_length: f64,
    pub pad_flags: i32,
    pub net_width: f64,
    pub net_length: f64,
    pub net_flags: i32,
    pub has_pad_teardrop: bool,
    pub has_net_teardrop: bool,
}

#[derive(Debug, Clone, Default)]
pub struct JumperMarker {
    pub name: String,
    pub is_start: bool,
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Default)]
pub struct JumperDef {
    pub name: String,
    pub via_enabled: bool,
    pub wirebond: bool,
    pub display_silk: bool,
    pub glued: bool,
    pub min_length: f64,
    pub max_length: f64,
    pub length_increment: f64,
    pub padstack: String,
    pub end_padstack: String,
    pub labels: Vec<Attribute>,
}

#[derive(Debug, Clone, Default)]
pub struct Track {
    pub layer: i32,
    pub width: f64,
    pub points: Vec<ArcPoint>,
}

#[derive(Debug, Clone)]
pub struct PadStackLayer {
    pub layer: i32,
    pub shape: String,
    pub size_a: f64,
    pub size_b: f64,
    pub offset_x: f64,
    pub offset_y: f64,
    pub rotation: f64,
    pub drill: f64,
    pub plated: bool,
    pub inner_diameter: f64,
    pub corner_radius: f64,
    pub chamfered: bool,
    pub finger_offset: f64,
    pub slot_orientation: f64,
    pub slot_length: f64,
    pub slot_offset: f64,
    pub thermal_spoke_orientation: f64,
    pub thermal_outer_diameter: f64,
    pub thermal_spoke_width: f64,
    pub thermal_spoke_count: i32,
}

impl Default for PadStackLayer {
    fn default() -> PadStackLayer {
        PadStackLayer {
            layer: 0,
            shape: String::new(),
            size_a: 0.0,
            size_b: 0.0,
            offset_x: 0.0,
            offset_y: 0.0,
            rotation: 0.0,
            drill: 0.0,
            plated: true,
            inner_diameter: 0.0,
            corner_radius: 0.0,
            chamfered: false,
            finger_offset: 0.0,
            slot_orientation: 0.0,
            slot_length: 0.0,
            slot_offset: 0.0,
            thermal_spoke_orientation: 0.0,
            thermal_outer_diameter: 0.0,
            thermal_spoke_width: 0.0,
            thermal_spoke_count: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ViaType {
    #[default]
    Through,
    Blind,
    Buried,
    Microvia,
}

#[derive(Debug, Clone, Default)]
pub struct ViaDef {
    pub name: String,
    pub drill: f64,
    pub size: f64,
    pub stack: Vec<PadStackLayer>,
    pub start_layer: i32,
    pub end_layer: i32,
    pub via_type: ViaType,
    pub drill_start: i32,
    pub drill_end: i32,
    pub has_mask_front: bool,
    pub has_mask_back: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Via {
    pub name: String,
    pub location: Point,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PourStyle {
    #[default]
    Solid,
    Hatched,
    VoidOut,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThermalType {
    #[default]
    None,
    Pad,
    Via,
}

#[derive(Debug, Clone)]
pub struct Pour {
    pub name: String,
    pub net_name: String,
    pub layer: i32,
    pub priority: i32,
    pub width: f64,
    pub points: Vec<ArcPoint>,
    pub is_cutout: bool,
    pub owner_pour: String,
    pub style: PourStyle,
    pub hatch_grid: f64,
    pub hatch_width: f64,
    pub thermal_type: ThermalType,
    pub thermal_spoke_width: f64,
    pub thermal_spoke_count: i32,
    pub thermal_gap: f64,
}

impl Default for Pour {
    fn default() -> Pour {
        Pour {
            name: String::new(),
            net_name: String::new(),
            layer: 0,
            priority: 0,
            width: 0.0,
            points: Vec::new(),
            is_cutout: false,
            owner_pour: String::new(),
            style: PourStyle::Solid,
            hatch_grid: 0.0,
            hatch_width: 0.0,
            thermal_type: ThermalType::None,
            thermal_spoke_width: 0.0,
            thermal_spoke_count: 4,
            thermal_gap: 0.0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct DecalItem {
    pub item_type: String,
    pub layer: i32,
    pub width: f64,
    pub points: Vec<ArcPoint>,
    pub pinnum: i32,
    pub restrictions: String,
    pub is_tag_open: bool,
    pub is_tag_close: bool,
}

impl Default for DecalItem {
    fn default() -> DecalItem {
        DecalItem {
            item_type: String::new(),
            layer: 0,
            width: 0.0,
            points: Vec::new(),
            pinnum: -1,
            restrictions: String::new(),
            is_tag_open: false,
            is_tag_close: false,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Terminal {
    pub x: f64,
    pub y: f64,
    pub name: String,
}

#[derive(Debug, Clone, Default)]
pub struct PartDecal {
    pub name: String,
    pub units: String,
    pub items: Vec<DecalItem>,
    pub attributes: Vec<Attribute>,
    pub terminals: Vec<Terminal>,
    pub pad_stacks: BTreeMap<i32, Vec<PadStackLayer>>,
}

#[derive(Debug, Clone, Default)]
pub struct SigPin {
    pub pin_number: String,
    pub width: f64,
    pub signal_name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PinElecType {
    #[default]
    Undefined,
    Source,
    Bidirectional,
    OpenCollector,
    Tristate,
    Load,
    Terminator,
    Power,
    Ground,
}

#[derive(Debug, Clone, Default)]
pub struct GatePin {
    pub pin_number: String,
    pub swap_type: i32,
    pub elec_type: PinElecType,
    pub func_name: String,
}

#[derive(Debug, Clone, Default)]
pub struct GateDef {
    pub gate_swap_type: i32,
    pub pins: Vec<GatePin>,
}

#[derive(Debug, Clone, Default)]
pub struct PartType {
    pub name: String,
    pub decal_name: String,
    pub pin_pad_map: BTreeMap<String, i32>,
    pub attributes: BTreeMap<String, String>,
    pub signal_pins: Vec<SigPin>,
    pub gates: Vec<GateDef>,
}

#[derive(Debug, Clone, Default)]
pub struct Route {
    pub net_name: String,
    pub tracks: Vec<Track>,
    pub vias: Vec<Via>,
    pub pins: Vec<NetPin>,
    pub teardrops: Vec<Teardrop>,
    pub jumpers: Vec<JumperMarker>,
}

#[derive(Debug, Clone, Default)]
pub struct Text {
    pub content: String,
    pub location: Point,
    pub height: f64,
    pub width: f64,
    pub layer: i32,
    pub rotation: f64,
    pub mirrored: bool,
    pub hjust: String,
    pub vjust: String,
    pub ndim: i32,
    pub reuse_instance: String,
    pub font_style: String,
    pub font_height: f64,
    pub font_descent: f64,
    pub font_face: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PadsLineStyle {
    #[default]
    Solid = 0,
    Dashed = 1,
    Dotted = 2,
    DashDotted = 3,
    DashDoubleDotted = 4,
}

#[derive(Debug, Clone, Default)]
pub struct Line {
    pub layer: i32,
    pub width: f64,
    pub start: Point,
    pub end: Point,
}

#[derive(Debug, Clone, Default)]
pub struct GraphicLine {
    pub name: String,
    pub layer: i32,
    pub width: f64,
    pub style: PadsLineStyle,
    pub closed: bool,
    pub filled: bool,
    pub points: Vec<ArcPoint>,
    pub reuse_instance: String,
}

#[derive(Debug, Clone, Default)]
pub struct Polyline {
    pub layer: i32,
    pub width: f64,
    pub closed: bool,
    pub points: Vec<ArcPoint>,
}

#[derive(Debug, Clone, Default)]
pub struct CopperShape {
    pub name: String,
    pub net_name: String,
    pub layer: i32,
    pub width: f64,
    pub filled: bool,
    pub is_cutout: bool,
    pub outline: Vec<ArcPoint>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PadsLayerFunction {
    #[default]
    Unknown,
    Routing,
    Plane,
    Mixed,
    Unassigned,
    SolderMask,
    PasteMask,
    SilkScreen,
    Assembly,
    Documentation,
    Drill,
}

#[derive(Debug, Clone, Default)]
pub struct LayerInfo {
    pub number: i32,
    pub name: String,
    pub layer_type: PadsLayerFunction,
    pub is_copper: bool,
    pub required: bool,
    pub layer_thickness: f64,
    pub copper_thickness: f64,
    pub dielectric_constant: f64,
}

#[derive(Debug, Clone, Default)]
pub struct ReuseNet {
    pub merge: bool,
    pub name: String,
}

#[derive(Debug, Clone, Default)]
pub struct ReuseInstance {
    pub instance_name: String,
    pub part_naming: String,
    pub net_naming: String,
    pub location: Point,
    pub rotation: f64,
    pub glued: bool,
}

#[derive(Debug, Clone, Default)]
pub struct ReuseBlock {
    pub name: String,
    pub timestamp: i64,
    pub part_naming: String,
    pub net_naming: String,
    pub part_names: Vec<String>,
    pub nets: Vec<ReuseNet>,
    pub instances: Vec<ReuseInstance>,
}

#[derive(Debug, Clone, Default)]
pub struct Cluster {
    pub name: String,
    pub id: i32,
    pub net_names: Vec<String>,
    pub segment_refs: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct TestPoint {
    pub point_type: String,
    pub x: f64,
    pub y: f64,
    pub side: i32,
    pub net_name: String,
    pub symbol_name: String,
}

#[derive(Debug, Clone)]
pub struct Dimension {
    pub name: String,
    pub x: f64,
    pub y: f64,
    pub crossbar_pos: f64,
    pub is_horizontal: bool,
    pub layer: i32,
    pub points: Vec<Point>,
    pub text: String,
    pub text_height: f64,
    pub text_width: f64,
    pub rotation: f64,
}

impl Default for Dimension {
    fn default() -> Dimension {
        Dimension {
            name: String::new(),
            x: 0.0,
            y: 0.0,
            crossbar_pos: 0.0,
            is_horizontal: true,
            layer: 0,
            points: Vec::new(),
            text: String::new(),
            text_height: 0.0,
            text_width: 0.0,
            rotation: 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum KeepoutType {
    #[default]
    All,
    Route,
    Via,
    Copper,
    Placement,
}

#[derive(Debug, Clone)]
pub struct Keepout {
    pub keepout_type: KeepoutType,
    pub outline: Vec<ArcPoint>,
    pub layers: Vec<i32>,
    pub no_traces: bool,
    pub no_vias: bool,
    pub no_copper: bool,
    pub no_components: bool,
    pub height_restriction: bool,
    pub max_height: f64,
    pub no_test_points: bool,
    pub no_accordion: bool,
}

impl Default for Keepout {
    fn default() -> Keepout {
        Keepout {
            keepout_type: KeepoutType::All,
            outline: Vec::new(),
            layers: Vec::new(),
            no_traces: true,
            no_vias: true,
            no_copper: true,
            no_components: false,
            height_restriction: false,
            max_height: 0.0,
            no_test_points: false,
            no_accordion: false,
        }
    }
}
