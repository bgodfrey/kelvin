// Port of KiCad 10.0.8 common/io/cadstar/cadstar_archive_parser.cpp.

use std::collections::{BTreeMap, BTreeSet};

use crate::io_error::IoError;
use crate::geom::shape_arc::ShapeArc;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::vector2d::V2;

use super::archive::*;

pub const TXT_HEIGHT_RATIO: f64 = (24.0 - 5.0) / 24.0;
pub const FONT_NORMAL: i64 = 400;
pub const FONT_BOLD: i64 = 700;

pub const COMPONENT_NAME_ATTRID: &str = "__COMPONENT_NAME__";
pub const COMPONENT_NAME_2_ATTRID: &str = "__COMPONENT_NAME_2__";
pub const SYMBOL_NAME_ATTRID: &str = "__SYMBOL_NAME__";
pub const LINK_ORIGIN_ATTRID: &str = "__LINK_ORIGIN__";
pub const SIGNALNAME_ORIGIN_ATTRID: &str = "__SIGNALNAME_ORIGIN__";
pub const PART_NAME_ATTRID: &str = "__PART_NAME__";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum TextFieldName {
    DesignTitle,
    ShortJobname,
    LongJobname,
    NumOfSheets,
    SheetNumber,
    SheetName,
    VariantName,
    VariantDescription,
    RegUser,
    CompanyName,
    CurrentUser,
    Date,
    Time,
    MachineName,
    FromFile,
    Distance,
    UnitsShort,
    UnitsAbbrev,
    UnitsFull,
    Hyperlink,
}

pub fn cadstar_to_kicad_field(field: TextFieldName) -> Option<&'static str> {
    use TextFieldName::*;
    Some(match field {
        DesignTitle => "DESIGN_TITLE",
        ShortJobname => "SHORT_JOBNAME",
        LongJobname => "LONG_JOBNAME",
        NumOfSheets => "##",
        SheetNumber => "#",
        SheetName => "SHEETNAME",
        VariantName => "VARIANT_NAME",
        VariantDescription => "VARIANT_DESCRIPTION",
        RegUser => "REG_USER",
        CompanyName => "COMPANY_NAME",
        CurrentUser => "CURRENT_USER",
        Date => "DATE",
        Time => "TIME",
        MachineName => "MACHINE_NAME",
        _ => return None,
    })
}

#[derive(Debug, Clone, Default)]
pub struct ParserContext {
    pub filenames_to_text_map: BTreeMap<String, String>,
    pub text_to_hyperlinks_map: BTreeMap<String, String>,
    pub text_field_to_values_map: BTreeMap<TextFieldName, String>,
    pub inconsistent_text_fields: BTreeSet<TextFieldName>,
    pub log: Log,
}

#[derive(Debug, Clone, Default)]
pub struct Format {
    pub type_: String,
    pub some_int: i64,
    pub version: i64,
}

impl Format {
    pub fn parse(&mut self, node: &XNode) -> Result<()> {
        self.type_ = attr(node, 0)?;
        self.some_int = attr_long(node, 1)?;
        self.version = attr_long(node, 2)?;
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct Timestamp {
    pub year: i64,
    pub month: i64,
    pub day: i64,
    pub hour: i64,
    pub minute: i64,
    pub second: i64,
}

impl Timestamp {
    pub fn parse(&mut self, node: &XNode) -> Result<()> {
        let mut values = [0i64; 6];
        for (i, value) in values.iter_mut().enumerate() {
            *value = to_long(&attr(node, i)?).ok_or_else(|| parsing_error("TIMESTAMP", "HEADER"))?;
        }
        [self.year, self.month, self.day, self.hour, self.minute, self.second] = values;
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Resolution {
    #[default]
    HundredthMicron,
}

#[derive(Debug, Clone, Default)]
pub struct Header {
    pub format: Format,
    pub job_file: String,
    pub job_title: String,
    pub generator: String,
    pub resolution: Resolution,
    pub timestamp: Timestamp,
}

impl Header {
    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        for c in &node.children {
            match c.name.as_str() {
                "FORMAT" => self.format.parse(c)?,
                "JOBFILE" => self.job_file = attr(c, 0)?,
                "JOBTITLE" => self.job_title = attr(c, 0)?,
                "GENERATOR" => self.generator = attr(c, 0)?,
                "RESOLUTION" => {
                    let sub = c.children.first().ok_or_else(|| unknown_node("", "HEADER->RESOLUTION"))?;
                    if sub.name == "METRIC" && attr(sub, 0)? == "HUNDREDTH" && attr(sub, 1)? == "MICRON" {
                        self.resolution = Resolution::HundredthMicron;
                    } else {
                        ctx.log.warn_unknown_node(&sub.name, "HEADER->RESOLUTION");
                    }
                }
                "TIMESTAMP" => self.timestamp.parse(c)?,
                _ => ctx.log.warn_unknown_node(&c.name, "HEADER"),
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct Variant {
    pub id: String,
    pub parent_id: String,
    pub name: String,
    pub description: String,
}

impl Variant {
    pub fn parse(&mut self, node: &XNode) -> Result<()> {
        self.id = attr(node, 0)?;
        if node.name == "VMASTER" {
            self.name = attr(node, 1)?;
            self.description = attr(node, 2)?;
        } else {
            self.parent_id = attr(node, 1)?;
            self.name = attr(node, 2)?;
            self.description = attr(node, 3)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct VariantHierarchy {
    pub variants: BTreeMap<String, Variant>,
}

impl VariantHierarchy {
    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        for c in &node.children {
            if c.name == "VMASTER" || c.name == "VARIANT" {
                let mut variant = Variant::default();
                variant.parse(c)?;
                insert_first(&mut self.variants, variant.id.clone(), variant);
            } else {
                ctx.log.warn_unknown_node(&c.name, &c.name);
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LineStyle {
    #[default]
    Solid,
    Dash,
    DashDot,
    DashDotDot,
    Dot,
}

#[derive(Debug, Clone, Default)]
pub struct LineCode {
    pub id: String,
    pub name: String,
    pub width: i64,
    pub style: LineStyle,
}

impl LineCode {
    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        self.id = attr(node, 0)?;
        self.name = attr(node, 1)?;
        let location = format!("LINECODE -> {}", self.name);
        self.width = to_long(&attr(node, 2)?).ok_or_else(|| parsing_error("Line Width", &location))?;
        let c = match node.children.first() {
            Some(c) if c.name == "STYLE" => c,
            other => return Err(unknown_node(other.map_or("", |c| c.name.as_str()), &location)),
        };
        let style = attr(c, 0)?;
        match style.as_str() {
            "SOLID" => self.style = LineStyle::Solid,
            "DASH" => self.style = LineStyle::Dash,
            "DASHDOT" => self.style = LineStyle::DashDot,
            "DASHDOTDOT" => self.style = LineStyle::DashDotDot,
            "DOT" => self.style = LineStyle::Dot,
            _ => ctx.log.warn_unknown_parameter(&format!("STYLE {style}"), &location),
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct Hatch {
    pub step: i64,
    pub line_width: i64,
    pub orient_angle: i64,
}

impl Hatch {
    pub fn parse(&mut self, node: &XNode) -> Result<()> {
        self.step = attr_long(node, 0)?;
        self.line_width = attr_long(node, 2)?;
        match node.children.first() {
            Some(c) if c.name == "ORIENT" => self.orient_angle = attr_long(c, 0)?,
            _ => return Err(missing_node("ORIENT", "HATCH")),
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct HatchCode {
    pub id: String,
    pub name: String,
    pub hatches: Vec<Hatch>,
}

impl HatchCode {
    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        self.id = attr(node, 0)?;
        self.name = attr(node, 1)?;
        let location = format!("HATCHCODE -> {}", self.name);
        for c in &node.children {
            if c.name != "HATCH" {
                ctx.log.warn_unknown_node(&c.name, &location);
                continue;
            }
            let mut hatch = Hatch::default();
            hatch.parse(c)?;
            self.hatches.push(hatch);
        }
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct Font {
    pub name: String,
    pub modifier1: i64,
    pub modifier2: i64,
    pub kerning_pairs: bool,
    pub italic: bool,
}

impl Default for Font {
    fn default() -> Font {
        Font { name: "CADSTAR".to_string(), modifier1: FONT_NORMAL, modifier2: 0, kerning_pairs: false, italic: false }
    }
}

impl Font {
    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        self.name = attr(node, 0)?;
        self.modifier1 = attr_long(node, 1)?;
        self.modifier2 = attr_long(node, 2)?;
        for c in &node.children {
            match c.name.as_str() {
                "ITALIC" => self.italic = true,
                "KERNING" => self.kerning_pairs = true,
                _ => ctx.log.warn_unknown_node(&c.name, &node.name),
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct TextCode {
    pub id: String,
    pub name: String,
    pub line_width: i64,
    pub height: i64,
    pub width: i64,
    pub font: Font,
}

impl TextCode {
    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        self.id = attr(node, 0)?;
        self.name = attr(node, 1)?;
        self.line_width = attr_long(node, 2)?;
        self.height = attr_long(node, 3)?;
        self.width = attr_long(node, 4)?;
        if let Some(c) = node.children.first() {
            if c.name == "FONT" {
                self.font.parse(c, ctx)?;
            } else {
                ctx.log.warn_unknown_node(&c.name, &node.name);
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct RouteReassign {
    pub layer_id: String,
    pub optimal_width: i64,
    pub min_width: i64,
    pub max_width: i64,
    pub necked_width: i64,
}

impl RouteReassign {
    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        self.layer_id = attr(node, 0)?;
        self.optimal_width = get_xml_attribute_id_long(node, 1, false)?;
        for c in &node.children {
            match c.name.as_str() {
                "NECKWIDTH" => self.necked_width = attr_long(c, 0)?,
                "SROUTEWIDTH" => self.optimal_width = attr_long(c, 0)?,
                "MINWIDTH" => self.min_width = attr_long(c, 0)?,
                "MAXWIDTH" => self.max_width = attr_long(c, 0)?,
                _ => ctx.log.warn_unknown_node(&c.name, &node.name),
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct RouteCode {
    pub id: String,
    pub name: String,
    pub optimal_width: i64,
    pub min_width: i64,
    pub max_width: i64,
    pub necked_width: i64,
    pub route_reassigns: Vec<RouteReassign>,
}

impl RouteCode {
    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        self.id = attr(node, 0)?;
        self.name = attr(node, 1)?;
        self.optimal_width = get_xml_attribute_id_long(node, 2, false)?;
        for c in &node.children {
            match c.name.as_str() {
                "NECKWIDTH" => self.necked_width = attr_long(c, 0)?,
                "SROUTEWIDTH" => self.optimal_width = attr_long(c, 0)?,
                "MINWIDTH" => self.min_width = attr_long(c, 0)?,
                "MAXWIDTH" => self.max_width = attr_long(c, 0)?,
                "ROUTEREASSIGN" => {
                    let mut reassign = RouteReassign::default();
                    reassign.parse(c, ctx)?;
                    self.route_reassigns.push(reassign);
                }
                _ => ctx.log.warn_unknown_node(&c.name, &node.name),
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct EValue {
    pub base: i64,
    pub exponent: i64,
}

impl EValue {
    pub fn get_double(&self) -> f64 {
        self.base as f64 * 10f64.powf(self.exponent as f64)
    }

    pub fn parse(&mut self, node: &XNode, parent_name: &str) -> Result<()> {
        match (to_long(&attr(node, 0)?), to_long(&attr(node, 1)?)) {
            (Some(base), Some(exponent)) => {
                self.base = base;
                self.exponent = exponent;
                Ok(())
            }
            _ => Err(parsing_error("Base and Exponent", &format!("{parent_name}->{parent_name}"))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

impl Default for Point {
    fn default() -> Point {
        Point { x: UNDEFINED_VALUE as i32, y: UNDEFINED_VALUE as i32 }
    }
}

impl Point {
    pub fn new(x: i32, y: i32) -> Point {
        Point { x, y }
    }

    pub fn v2(self) -> V2 {
        V2::new(self.x, self.y)
    }

    pub fn parse(&mut self, node: &XNode) -> Result<()> {
        self.x = attr_long(node, 0)? as i32;
        self.y = attr_long(node, 1)? as i32;
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LongPoint {
    pub x: i64,
    pub y: i64,
}

impl Default for LongPoint {
    fn default() -> LongPoint {
        LongPoint { x: UNDEFINED_VALUE, y: UNDEFINED_VALUE }
    }
}

impl LongPoint {
    pub fn parse(&mut self, node: Option<&XNode>) -> Result<()> {
        let node = node.ok_or_else(|| missing_node("PT", ""))?;
        self.x = attr_long(node, 0)?;
        self.y = attr_long(node, 1)?;
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum VertexType {
    #[default]
    Point,
    ClockwiseArc,
    ClockwiseSemicircle,
    AnticlockwiseArc,
    AnticlockwiseSemicircle,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Vertex {
    pub type_: VertexType,
    pub end: Point,
    pub center: Point,
}

impl Vertex {
    pub fn is_vertex(node: &XNode) -> bool {
        matches!(node.name.as_str(), "PT" | "ACWARC" | "CWARC" | "CWSEMI" | "ACWSEMI")
    }

    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        match node.name.as_str() {
            "PT" => {
                self.type_ = VertexType::Point;
                self.center = Point::default();
                self.end.parse(node)?;
            }
            "ACWARC" | "CWARC" => {
                self.type_ = if node.name == "ACWARC" { VertexType::AnticlockwiseArc } else { VertexType::ClockwiseArc };
                let pts = parse_all_child_points(node, ctx, true, 2)?;
                self.center = pts[0];
                self.end = pts[1];
            }
            "ACWSEMI" | "CWSEMI" => {
                self.type_ = if node.name == "ACWSEMI" { VertexType::AnticlockwiseSemicircle } else { VertexType::ClockwiseSemicircle };
                self.center = Point::default();
                let pts = parse_all_child_points(node, ctx, true, 1)?;
                self.end = pts[0];
            }
            _ => {}
        }
        Ok(())
    }

    pub fn append_to_chain(&self, chain: &mut ShapeLineChain, to_kicad: &dyn Fn(V2) -> V2, accuracy: i32) {
        if self.type_ == VertexType::Point {
            chain.append(to_kicad(self.end.v2()), false);
            return;
        }
        if chain.point_count() == 0 {
            return;
        }
        let arc = self.build_arc(chain.cpoint(-1), to_kicad);
        chain.append_arc_with_error(&arc, accuracy);
    }

    pub fn build_arc(&self, prev_point: V2, to_kicad: &dyn Fn(V2) -> V2) -> ShapeArc {
        let start_point = prev_point;
        let end_point = to_kicad(self.end.v2());
        let center_point = if matches!(self.type_, VertexType::AnticlockwiseSemicircle | VertexType::ClockwiseSemicircle) {
            (start_point / 2.0) + (end_point / 2.0)
        } else {
            to_kicad(self.center.v2())
        };
        let mut clockwise = matches!(self.type_, VertexType::ClockwiseArc | VertexType::ClockwiseSemicircle);
        let transform = to_kicad(V2::new(500, 500)) - to_kicad(V2::new(0, 0));
        if (transform.x > 0 && transform.y < 0) || (transform.x < 0 && transform.y > 0) {
            clockwise = !clockwise;
        }
        let mut arc = ShapeArc::default();
        arc.construct_from_start_end_center(start_point, end_point, center_point, clockwise, 0.0);
        arc
    }
}

#[derive(Debug, Clone, Default)]
pub struct Cutout {
    pub vertices: Vec<Vertex>,
}

impl Cutout {
    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        self.vertices = parse_all_child_vertices(node, ctx, true)?;
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ShapeType {
    #[default]
    OpenShape,
    Outline,
    Solid,
    Hatched,
}

#[derive(Debug, Clone, Default)]
pub struct Shape {
    pub type_: ShapeType,
    pub vertices: Vec<Vertex>,
    pub cutouts: Vec<Cutout>,
    pub hatch_code_id: String,
}

impl Shape {
    pub fn is_shape(node: &XNode) -> bool {
        matches!(node.name.as_str(), "OPENSHAPE" | "OUTLINE" | "SOLID" | "HATCHED")
    }

    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        match node.name.as_str() {
            "OPENSHAPE" => {
                self.type_ = ShapeType::OpenShape;
                self.vertices = parse_all_child_vertices(node, ctx, true)?;
                self.cutouts.clear();
                self.hatch_code_id = String::new();
            }
            "OUTLINE" | "SOLID" | "HATCHED" => {
                self.type_ = match node.name.as_str() {
                    "OUTLINE" => ShapeType::Outline,
                    "SOLID" => ShapeType::Solid,
                    _ => ShapeType::Hatched,
                };
                self.vertices = parse_all_child_vertices(node, ctx, false)?;
                self.cutouts = parse_all_child_cutouts(node, ctx, false)?;
                self.hatch_code_id = if self.type_ == ShapeType::Hatched { attr(node, 0)? } else { String::new() };
            }
            _ => {}
        }
        Ok(())
    }

    pub fn outline_as_chain(&self, to_kicad: &dyn Fn(V2) -> V2, max_error: i32) -> ShapeLineChain {
        let mut outline = ShapeLineChain::new();
        if self.vertices.is_empty() {
            return outline;
        }
        for vertex in &self.vertices {
            vertex.append_to_chain(&mut outline, to_kicad, max_error);
        }
        if self.type_ != ShapeType::OpenShape {
            outline.set_closed(true);
            let first = outline.cpoint(0);
            outline.append(first, true);
        }
        outline
    }

    pub fn convert_to_poly_set(&self, to_kicad: &dyn Fn(V2) -> V2, max_error: i32) -> ShapePolySet {
        let mut polyset = ShapePolySet::new();
        if self.type_ == ShapeType::OpenShape {
            return polyset;
        }
        polyset.add_outline(&self.outline_as_chain(to_kicad, max_error));
        for cutout in &self.cutouts {
            if cutout.vertices.is_empty() {
                continue;
            }
            let mut hole = ShapeLineChain::new();
            for vertex in &cutout.vertices {
                vertex.append_to_chain(&mut hole, to_kicad, max_error);
            }
            hole.set_closed(true);
            cutout.vertices[0].append_to_chain(&mut hole, to_kicad, max_error);
            polyset.add_hole(&hole, -1);
        }
        polyset
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Units {
    #[default]
    Design,
    Thou,
    Inch,
    Micrometre,
    Mm,
    Centimeter,
    Meter,
}

pub fn parse_units(node: &XNode, ctx: &mut ParserContext) -> Result<Units> {
    let unit = attr(node, 0)?;
    Ok(match unit.as_str() {
        "CENTIMETER" => Units::Centimeter,
        "INCH" => Units::Inch,
        "METER" => Units::Meter,
        "MICROMETRE" => Units::Micrometre,
        "MM" => Units::Mm,
        "THOU" => Units::Thou,
        "DESIGN" => Units::Design,
        _ => {
            ctx.log.warn_unknown_parameter(&unit, "UNITS");
            Units::Design
        }
    })
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AngUnits {
    #[default]
    Degrees,
    Radians,
}

pub fn parse_angunits(node: &XNode, ctx: &mut ParserContext) -> Result<AngUnits> {
    let value = attr(node, 0)?;
    Ok(match value.as_str() {
        "DEGREES" => AngUnits::Degrees,
        "RADIANS" => AngUnits::Radians,
        _ => {
            ctx.log.warn_unknown_parameter(&value, &node.name);
            AngUnits::Degrees
        }
    })
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum GridType {
    #[default]
    FractionalGrid,
    StepGrid,
}

#[derive(Debug, Clone, Default)]
pub struct Grid {
    pub type_: GridType,
    pub name: String,
    pub param1: i64,
    pub param2: i64,
}

impl Grid {
    pub fn is_grid(node: Option<&XNode>) -> bool {
        node.is_some_and(|n| n.name == "FRACTIONALGRID" || n.name == "STEPGRID")
    }

    pub fn parse(&mut self, node: &XNode) -> Result<()> {
        self.type_ = if node.name == "FRACTIONALGRID" { GridType::FractionalGrid } else { GridType::StepGrid };
        self.name = attr(node, 0)?;
        self.param1 = attr_long(node, 1)?;
        self.param2 = attr_long(node, 2)?;
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct Grids {
    pub working_grid: Grid,
    pub screen_grid: Grid,
    pub user_grids: Vec<Grid>,
}

impl Grids {
    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        for c in &node.children {
            match c.name.as_str() {
                "WORKINGGRID" | "SCREENGRID" => {
                    let grid_node = c.children.first();
                    let location = format!("GRIDS -> {}", c.name);
                    if !Grid::is_grid(grid_node) {
                        ctx.log.warn_unknown_node(grid_node.map_or("(empty)", |n| n.name.as_str()), &location);
                    } else if c.name == "WORKINGGRID" {
                        self.working_grid.parse(grid_node.expect("grid"))?;
                    } else {
                        self.screen_grid.parse(grid_node.expect("grid"))?;
                    }
                }
                _ if Grid::is_grid(Some(c)) => {
                    let mut grid = Grid::default();
                    grid.parse(c)?;
                    self.user_grids.push(grid);
                }
                _ => ctx.log.warn_unknown_node(&c.name, "GRIDS"),
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct Settings {
    pub units: Units,
    pub unit_displ_precision: i64,
    pub interline_gap: i64,
    pub barline_gap: i64,
    pub allow_barred_text: bool,
    pub angular_precision: i64,
    pub pin_no_offset: i64,
    pub pin_no_angle: i64,
    pub design_origin: LongPoint,
    pub design_area: (Point, Point),
    pub design_ref: LongPoint,
    pub design_limit: LongPoint,
}

impl Settings {
    pub fn parse_sub_node(&mut self, c: &XNode, ctx: &mut ParserContext) -> Result<bool> {
        match c.name.as_str() {
            "UNITS" => self.units = parse_units(c, ctx)?,
            "UNITSPRECISION" => self.unit_displ_precision = attr_long(c, 0)?,
            "INTERLINEGAP" => self.interline_gap = attr_long(c, 0)?,
            "BARLINEGAP" => self.barline_gap = attr_long(c, 0)?,
            "ALLOWBARTEXT" => self.allow_barred_text = true,
            "ANGULARPRECISION" => self.angular_precision = attr_long(c, 0)?,
            "DESIGNORIGIN" | "DESIGNREF" => self.design_origin.parse(c.children.first())?,
            "DESIGNAREA" => {
                let pts = parse_all_child_points(c, ctx, true, 2)?;
                self.design_area = (pts[0], pts[1]);
            }
            "DESIGNLIMIT" => self.design_limit.parse(c.children.first())?,
            "PINNOOFFSET" => self.pin_no_offset = attr_long(c, 0)?,
            "PINNOANGLE" => self.pin_no_angle = attr_long(c, 0)?,
            _ => return Ok(false),
        }
        Ok(true)
    }

    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        for c in &node.children {
            if !self.parse_sub_node(c, ctx)? {
                ctx.log.warn_unknown_node(&c.name, "SETTINGS");
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Alignment {
    #[default]
    NoAlignment,
    TopLeft,
    TopCenter,
    TopRight,
    CenterLeft,
    CenterCenter,
    CenterRight,
    BottomLeft,
    BottomCenter,
    BottomRight,
}

pub fn parse_alignment(node: &XNode, ctx: &mut ParserContext) -> Result<Alignment> {
    let value = attr(node, 0)?;
    Ok(match value.as_str() {
        "BOTTOMCENTER" => Alignment::BottomCenter,
        "BOTTOMLEFT" => Alignment::BottomLeft,
        "BOTTOMRIGHT" => Alignment::BottomRight,
        "CENTERCENTER" => Alignment::CenterCenter,
        "CENTERLEFT" => Alignment::CenterLeft,
        "CENTERRIGHT" => Alignment::CenterRight,
        "TOPCENTER" => Alignment::TopCenter,
        "TOPLEFT" => Alignment::TopLeft,
        "TOPRIGHT" => Alignment::TopRight,
        _ => {
            ctx.log.warn_unknown_parameter(&value, "ALIGN");
            Alignment::NoAlignment
        }
    })
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Justification {
    #[default]
    Left,
    Center,
    Right,
}

pub fn parse_justification(node: &XNode, ctx: &mut ParserContext) -> Result<Justification> {
    let value = attr(node, 0)?;
    Ok(match value.as_str() {
        "LEFT" => Justification::Left,
        "RIGHT" => Justification::Right,
        "CENTER" => Justification::Center,
        _ => {
            ctx.log.warn_unknown_parameter(&value, "JUSTIFICATION");
            Justification::Left
        }
    })
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Readability {
    #[default]
    BottomToTop,
    TopToBottom,
}

pub fn parse_readability(node: &XNode, ctx: &mut ParserContext) -> Result<Readability> {
    let value = attr(node, 0)?;
    Ok(match value.as_str() {
        "BOTTOM_TO_TOP" => Readability::BottomToTop,
        "TOP_TO_BOTTOM" => Readability::TopToBottom,
        _ => {
            ctx.log.warn_unknown_parameter(&value, "READABILITY");
            Readability::BottomToTop
        }
    })
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SwapRule {
    NoSwap,
    UseSwapLayer,
    #[default]
    Both,
}

pub fn parse_swap_rule(node: &XNode, ctx: &mut ParserContext) -> Result<SwapRule> {
    let value = attr(node, 0)?;
    Ok(match value.as_str() {
        "NO_SWAP" => SwapRule::NoSwap,
        "USE_SWAP_LAYER" => SwapRule::UseSwapLayer,
        _ => {
            ctx.log.warn_unknown_parameter(&value, "SWAPRULE");
            SwapRule::NoSwap
        }
    })
}

pub fn parse_all_child_points(node: &XNode, ctx: &mut ParserContext, test_all_child_nodes: bool, expected_num_points: i64) -> Result<Vec<Point>> {
    let mut points = Vec::new();
    for c in &node.children {
        if c.name == "PT" {
            let mut pt = Point::default();
            pt.parse(c)?;
            points.push(pt);
        } else if test_all_child_nodes {
            ctx.log.warn_unknown_node(&c.name, &node.name);
        }
    }
    if expected_num_points != UNDEFINED_VALUE && points.len() as i64 != expected_num_points {
        return Err(IoError::new(format!(
            "Unexpected number of points in '{}'. Found {} but expected {}.",
            node.name,
            points.len(),
            expected_num_points
        )));
    }
    Ok(points)
}

pub fn parse_all_child_vertices(node: &XNode, ctx: &mut ParserContext, test_all_child_nodes: bool) -> Result<Vec<Vertex>> {
    let mut vertices = Vec::new();
    for c in &node.children {
        if Vertex::is_vertex(c) {
            let mut vertex = Vertex::default();
            vertex.parse(c, ctx)?;
            vertices.push(vertex);
        } else if test_all_child_nodes {
            ctx.log.warn_unknown_node(&c.name, &node.name);
        }
    }
    Ok(vertices)
}

pub fn parse_all_child_cutouts(node: &XNode, ctx: &mut ParserContext, test_all_child_nodes: bool) -> Result<Vec<Cutout>> {
    let mut cutouts = Vec::new();
    for c in &node.children {
        if c.name == "CUTOUT" {
            let mut cutout = Cutout::default();
            cutout.parse(c, ctx)?;
            cutouts.push(cutout);
        } else if test_all_child_nodes {
            ctx.log.warn_unknown_node(&c.name, &node.name);
        }
    }
    Ok(cutouts)
}

pub fn parse_child_e_value(node: &XNode, ctx: &mut ParserContext, value: &mut EValue) -> Result<()> {
    let child = node.children.first().ok_or_else(|| missing_node("E", &node.name))?;
    if child.name == "E" {
        value.parse(child, &node.name)
    } else {
        ctx.log.warn_unknown_node(&child.name, &node.name);
        Ok(())
    }
}

pub fn escape_field_text(text: &str) -> String {
    text.replace('\n', "\\n").replace('\r', "\\r").replace('\t', "\\t")
}

pub fn handle_text_overbar(text: &str) -> String {
    crate::pcb::overbar::convert_to_new_overbar_notation(&text.replace('\'', "~"))
}

pub fn generate_lib_name(ref_name: &str, alternate_name: &str) -> String {
    use crate::font::strings::{escape_string, EscapeContext};
    if alternate_name.is_empty() {
        escape_string(ref_name, EscapeContext::LibId)
    } else {
        escape_string(&format!("{ref_name} ({alternate_name})"), EscapeContext::LibId)
    }
}
