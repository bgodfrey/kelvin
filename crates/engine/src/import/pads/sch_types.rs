// Port of KiCad 10.0.8 eeschema/sch_io/pads/pads_sch_parser.h: the records of a PADS Logic schematic export.

use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UnitType {
    #[default]
    Mils,
    Metric,
    Inches,
}

#[derive(Debug, Clone, Default)]
pub struct FileHeader {
    pub product: &'static str,
    pub version: String,
    pub codepage: String,
    pub description: String,
    pub valid: bool,
}

#[derive(Debug, Clone)]
pub struct SheetSize {
    pub width: f64,
    pub height: f64,
    pub name: String,
}

impl Default for SheetSize {
    fn default() -> SheetSize {
        SheetSize { width: 11000.0, height: 8500.0, name: String::new() }
    }
}

#[derive(Debug, Clone)]
pub struct Parameters {
    pub units: UnitType,
    pub grid_x: f64,
    pub grid_y: f64,
    pub border_template: String,
    pub job_name: String,
    pub sheet_size: SheetSize,
    pub text_size: f64,
    pub line_width: f64,
    pub cur_sheet: i32,
    pub conn_width: i32,
    pub bus_width: i32,
    pub bus_angle: i32,
    pub pin_name_h: i32,
    pub pin_name_w: i32,
    pub ref_name_h: i32,
    pub ref_name_w: i32,
    pub part_name_h: i32,
    pub part_name_w: i32,
    pub pin_no_h: i32,
    pub pin_no_w: i32,
    pub net_name_h: i32,
    pub net_name_w: i32,
    pub text_h: i32,
    pub text_w: i32,
    pub dot_grid: i32,
    pub tied_dot_size: i32,
    pub real_width: i32,
    pub font_mode: String,
    pub default_font: String,
    pub fields: BTreeMap<String, String>,
}

impl Default for Parameters {
    fn default() -> Parameters {
        Parameters {
            units: UnitType::Mils,
            grid_x: 100.0,
            grid_y: 100.0,
            border_template: String::new(),
            job_name: String::new(),
            sheet_size: SheetSize::default(),
            text_size: 60.0,
            line_width: 1.0,
            cur_sheet: 0,
            conn_width: 0,
            bus_width: 0,
            bus_angle: 0,
            pin_name_h: 0,
            pin_name_w: 0,
            ref_name_h: 0,
            ref_name_w: 0,
            part_name_h: 0,
            part_name_w: 0,
            pin_no_h: 0,
            pin_no_w: 0,
            net_name_h: 0,
            net_name_w: 0,
            text_h: 0,
            text_w: 0,
            dot_grid: 0,
            tied_dot_size: 0,
            real_width: 0,
            font_mode: String::new(),
            default_font: String::new(),
            fields: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ArcData {
    pub bulge: f64,
    pub angle: f64,
    pub bbox_x1: f64,
    pub bbox_y1: f64,
    pub bbox_x2: f64,
    pub bbox_y2: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct GraphicPoint {
    pub coord: Point,
    pub arc: Option<ArcData>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PinType {
    Passive,
    Input,
    Output,
    Bidirectional,
    Tristate,
    OpenCollector,
    OpenEmitter,
    Power,
    #[default]
    Unspecified,
}

#[derive(Debug, Clone)]
pub struct SymbolPin {
    pub name: String,
    pub number: String,
    pub position: Point,
    pub pin_type: PinType,
    pub length: f64,
    pub rotation: f64,
    pub inverted: bool,
    pub clock: bool,
    pub side: i32,
    pub pn_h: i32,
    pub pn_w: i32,
    pub pn_angle: i32,
    pub pn_just: i32,
    pub pl_h: i32,
    pub pl_w: i32,
    pub pl_angle: i32,
    pub pl_just: i32,
    pub pin_decal_name: String,
    pub pn_offset: Point,
    pub pn_off_angle: i32,
    pub pn_off_just: i32,
    pub pl_offset: Point,
    pub pl_off_angle: i32,
    pub pl_off_just: i32,
    pub p_flags: i32,
}

impl Default for SymbolPin {
    fn default() -> SymbolPin {
        SymbolPin {
            name: String::new(),
            number: String::new(),
            position: Point::default(),
            pin_type: PinType::Unspecified,
            length: 200.0,
            rotation: 0.0,
            inverted: false,
            clock: false,
            side: 0,
            pn_h: 0,
            pn_w: 0,
            pn_angle: 0,
            pn_just: 0,
            pl_h: 0,
            pl_w: 0,
            pl_angle: 0,
            pl_just: 0,
            pin_decal_name: String::new(),
            pn_offset: Point::default(),
            pn_off_angle: 0,
            pn_off_just: 0,
            pl_offset: Point::default(),
            pl_off_angle: 0,
            pl_off_just: 0,
            p_flags: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GraphicType {
    #[default]
    Line,
    Rectangle,
    Circle,
    Arc,
    Polyline,
}

#[derive(Debug, Clone)]
pub struct SymbolGraphic {
    pub graphic_type: GraphicType,
    pub line_width: f64,
    pub filled: bool,
    pub line_style: i32,
    pub points: Vec<GraphicPoint>,
    pub center: Point,
    pub radius: f64,
    pub start_angle: f64,
    pub end_angle: f64,
}

impl Default for SymbolGraphic {
    fn default() -> SymbolGraphic {
        SymbolGraphic {
            graphic_type: GraphicType::Line,
            line_width: 0.0,
            filled: false,
            line_style: 255,
            points: Vec::new(),
            center: Point::default(),
            radius: 0.0,
            start_angle: 0.0,
            end_angle: 0.0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SymbolText {
    pub content: String,
    pub position: Point,
    pub size: f64,
    pub rotation: f64,
    pub visible: bool,
    pub justification: i32,
    pub width_factor: i32,
    pub attr_flag: i32,
    pub font_name: String,
}

impl Default for SymbolText {
    fn default() -> SymbolText {
        SymbolText {
            content: String::new(),
            position: Point::default(),
            size: 60.0,
            rotation: 0.0,
            visible: true,
            justification: 0,
            width_factor: 0,
            attr_flag: 0,
            font_name: String::new(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct CaedecalAttr {
    pub position: Point,
    pub angle: i32,
    pub justification: i32,
    pub height: i32,
    pub width: i32,
    pub visibility: i32,
    pub font_name: String,
    pub attr_name: String,
}

#[derive(Debug, Clone)]
pub struct SymbolDef {
    pub name: String,
    pub timestamp: String,
    pub gate_count: i32,
    pub current_gate: i32,
    pub pins: Vec<SymbolPin>,
    pub graphics: Vec<SymbolGraphic>,
    pub texts: Vec<SymbolText>,
    pub f1: i32,
    pub f2: i32,
    pub height: i32,
    pub width: i32,
    pub h2: i32,
    pub w2: i32,
    pub num_attrs: i32,
    pub num_pieces: i32,
    pub has_polarity: i32,
    pub num_pins: i32,
    pub pin_origin_code: i32,
    pub is_pin_decal: i32,
    pub font1: String,
    pub font2: String,
    pub attrs: Vec<CaedecalAttr>,
}

impl Default for SymbolDef {
    fn default() -> SymbolDef {
        SymbolDef {
            name: String::new(),
            timestamp: String::new(),
            gate_count: 1,
            current_gate: 1,
            pins: Vec::new(),
            graphics: Vec::new(),
            texts: Vec::new(),
            f1: 0,
            f2: 0,
            height: 0,
            width: 0,
            h2: 0,
            w2: 0,
            num_attrs: 0,
            num_pieces: 0,
            has_polarity: 0,
            num_pins: 0,
            pin_origin_code: 0,
            is_pin_decal: 0,
            font1: String::new(),
            font2: String::new(),
            attrs: Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct PartAttribute {
    pub name: String,
    pub value: String,
    pub position: Point,
    pub rotation: f64,
    pub size: f64,
    pub visible: bool,
    pub justification: i32,
    pub height: i32,
    pub width: i32,
    pub visibility: i32,
    pub font_name: String,
}

impl Default for PartAttribute {
    fn default() -> PartAttribute {
        PartAttribute {
            name: String::new(),
            value: String::new(),
            position: Point::default(),
            rotation: 0.0,
            size: 60.0,
            visible: true,
            justification: 0,
            height: 0,
            width: 0,
            visibility: 0,
            font_name: String::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct PinOverride {
    pub height: i32,
    pub width: i32,
    pub angle: i32,
    pub justification: i32,
}

#[derive(Debug, Clone)]
pub struct PartPlacement {
    pub reference: String,
    pub symbol_name: String,
    pub part_type: String,
    pub position: Point,
    pub rotation: f64,
    pub mirror_flags: i32,
    pub power_net_name: String,
    pub sheet_number: i32,
    pub gate_number: i32,
    pub attributes: Vec<PartAttribute>,
    pub h1: i32,
    pub w1: i32,
    pub h2: i32,
    pub w2: i32,
    pub num_attrs: i32,
    pub num_displayed_values: i32,
    pub num_pins: i32,
    pub gate_index: i32,
    pub pin_origin_code: i32,
    pub font1: String,
    pub font2: String,
    pub attr_overrides: BTreeMap<String, String>,
    pub pin_overrides: Vec<PinOverride>,
}

impl Default for PartPlacement {
    fn default() -> PartPlacement {
        PartPlacement {
            reference: String::new(),
            symbol_name: String::new(),
            part_type: String::new(),
            position: Point::default(),
            rotation: 0.0,
            mirror_flags: 0,
            power_net_name: String::new(),
            sheet_number: 1,
            gate_number: 1,
            attributes: Vec::new(),
            h1: 0,
            w1: 0,
            h2: 0,
            w2: 0,
            num_attrs: 0,
            num_displayed_values: 0,
            num_pins: 0,
            gate_index: 0,
            pin_origin_code: 0,
            font1: String::new(),
            font2: String::new(),
            attr_overrides: BTreeMap::new(),
            pin_overrides: Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct WireSegment {
    pub start: Point,
    pub end: Point,
    pub sheet_number: i32,
    pub endpoint_a: String,
    pub endpoint_b: String,
    pub vertex_count: i32,
    pub flags: i32,
    pub vertices: Vec<Point>,
}

impl Default for WireSegment {
    fn default() -> WireSegment {
        WireSegment {
            start: Point::default(),
            end: Point::default(),
            sheet_number: 1,
            endpoint_a: String::new(),
            endpoint_b: String::new(),
            vertex_count: 0,
            flags: 0,
            vertices: Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct PinConnection {
    pub reference: String,
    pub pin_number: String,
    pub sheet_number: i32,
}

impl Default for PinConnection {
    fn default() -> PinConnection {
        PinConnection { reference: String::new(), pin_number: String::new(), sheet_number: 1 }
    }
}

#[derive(Debug, Clone, Default)]
pub struct SchSignal {
    pub name: String,
    pub wires: Vec<WireSegment>,
    pub connections: Vec<PinConnection>,
    pub flags1: i32,
    pub flags2: i32,
    pub function: String,
}

#[derive(Debug, Clone)]
pub struct OffPageConnector {
    pub signal_name: String,
    pub source_sheet: i32,
    pub target_sheet: i32,
    pub position: Point,
    pub id: i32,
    pub symbol_lib: String,
    pub rotation: i32,
    pub flags1: i32,
    pub flags2: i32,
}

impl Default for OffPageConnector {
    fn default() -> OffPageConnector {
        OffPageConnector {
            signal_name: String::new(),
            source_sheet: 1,
            target_sheet: 1,
            position: Point::default(),
            id: 0,
            symbol_lib: String::new(),
            rotation: 0,
            flags1: 0,
            flags2: 0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SheetHeader {
    pub sheet_num: i32,
    pub sheet_name: String,
    pub parent_num: i32,
    pub parent_name: String,
}

impl Default for SheetHeader {
    fn default() -> SheetHeader {
        SheetHeader { sheet_num: 0, sheet_name: String::new(), parent_num: -1, parent_name: String::new() }
    }
}

#[derive(Debug, Clone)]
pub struct TiedDot {
    pub id: i32,
    pub position: Point,
    pub sheet_number: i32,
}

impl Default for TiedDot {
    fn default() -> TiedDot {
        TiedDot { id: 0, position: Point::default(), sheet_number: 1 }
    }
}

#[derive(Debug, Clone, Default)]
pub struct TextItem {
    pub position: Point,
    pub rotation: i32,
    pub justification: i32,
    pub height: i32,
    pub width_factor: i32,
    pub attr_flag: i32,
    pub sheet_number: i32,
    pub font_name: String,
    pub content: String,
}

#[derive(Debug, Clone, Default)]
pub struct LinesItem {
    pub name: String,
    pub origin: Point,
    pub param1: i32,
    pub param2: i32,
    pub sheet_number: i32,
    pub primitives: Vec<SymbolGraphic>,
    pub texts: Vec<TextItem>,
}

#[derive(Debug, Clone, Default)]
pub struct NetnameLabel {
    pub net_name: String,
    pub anchor_ref: String,
    pub x_offset: i32,
    pub y_offset: i32,
    pub rotation: i32,
    pub justification: i32,
    pub f3: i32,
    pub f4: i32,
    pub f5: i32,
    pub f6: i32,
    pub f7: i32,
    pub height: i32,
    pub width_pct: i32,
    pub font_name: String,
}

#[derive(Debug, Clone)]
pub struct ParttypePin {
    pub pin_id: String,
    pub swap_group: i32,
    pub pin_type: u8,
    pub pin_name: String,
}

impl Default for ParttypePin {
    fn default() -> ParttypePin {
        ParttypePin { pin_id: String::new(), swap_group: 0, pin_type: b'U', pin_name: String::new() }
    }
}

#[derive(Debug, Clone, Default)]
pub struct GateDef {
    pub num_decal_variants: i32,
    pub num_pins: i32,
    pub swap_flag: i32,
    pub decal_names: Vec<String>,
    pub pins: Vec<ParttypePin>,
}

#[derive(Debug, Clone, Default)]
pub struct SpecialVariant {
    pub decal_name: String,
    pub pin_type: String,
    pub net_suffix: String,
}

#[derive(Debug, Clone, Default)]
pub struct ParttypeSigpin {
    pub pin_number: String,
    pub net_name: String,
}

#[derive(Debug, Clone, Default)]
pub struct ParttypeDef {
    pub name: String,
    pub category: String,
    pub num_physical: i32,
    pub num_sigpins: i32,
    pub unused: i32,
    pub num_swap_groups: i32,
    pub timestamp: String,
    pub gates: Vec<GateDef>,
    pub special_keyword: String,
    pub special_variants: Vec<SpecialVariant>,
    pub is_connector: bool,
    pub sigpins: Vec<ParttypeSigpin>,
    pub swap_lines: Vec<String>,
}
