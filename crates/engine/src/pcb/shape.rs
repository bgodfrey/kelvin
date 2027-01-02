// Port of KiCad 10.0.8 common/eda_shape.cpp, common/stroke_params.cpp, pcbnew/pcb_shape.cpp and the shape parts of pcbnew/pcb_io/kicad_sexpr.

use crate::geom::box2::Box2I;
use crate::geom::ellipse_shape::EllipseShape;
use crate::geom::V2;
use crate::kiid::Kiid;

use super::layer::*;
use super::line_ending::LineEnding;
use super::lexer::{Result, Tok};
use super::out::{fp_xy, iu, Out, CTL_OMIT_PAD_NETS};
use super::parser::{FpFrame, Parser};
use super::polyline::LineChain;
use super::trigo::{calc_arc_center, rotate_point_about, EdaAngle, ANGLE_0, ANGLE_360};
use super::units::{format_double2str, ki_round, mm_to_iu};

pub const ARC_HIGH_DEF: i32 = 5000;
pub const DEFAULT_LINE_WIDTH_MM: f64 = 0.1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ShapeType {
    Segment = 0,
    Rectangle,
    Arc,
    Circle,
    Poly,
    Bezier,
    Ellipse,
    EllipseArc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FillType {
    NoFill = 1,
    FilledShape,
    FilledWithBgBodyColor,
    FilledWithColor,
    Hatch,
    ReverseHatch,
    CrossHatch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LineStyle {
    Default = -1,
    Solid = 0,
    Dash,
    Dot,
    DashDot,
    DashDotDot,
}

impl LineStyle {
    pub fn token(self) -> &'static str {
        match self {
            LineStyle::Dash => "dash",
            LineStyle::Dot => "dot",
            LineStyle::DashDot => "dash_dot",
            LineStyle::DashDotDot => "dash_dot_dot",
            LineStyle::Solid => "solid",
            LineStyle::Default => "default",
        }
    }

    pub fn from_token(token: &str) -> Option<LineStyle> {
        Some(match token {
            "dash" => LineStyle::Dash,
            "dot" => LineStyle::Dot,
            "dash_dot" => LineStyle::DashDot,
            "dash_dot_dot" => LineStyle::DashDotDot,
            "solid" => LineStyle::Solid,
            "default" => LineStyle::Default,
            _ => return None,
        })
    }

    pub fn from_value(value: i64) -> LineStyle {
        match value {
            0 => LineStyle::Solid,
            1 => LineStyle::Dash,
            2 => LineStyle::Dot,
            3 => LineStyle::DashDot,
            4 => LineStyle::DashDotDot,
            _ => LineStyle::Default,
        }
    }

    pub fn or_solid(self) -> LineStyle {
        if self == LineStyle::Default { LineStyle::Solid } else { self }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct StrokeColor {
    pub r: i32,
    pub g: i32,
    pub b: i32,
    pub a: f64,
}

impl StrokeColor {
    pub fn is_unspecified(&self) -> bool {
        self.r == 0 && self.g == 0 && self.b == 0 && self.a == 0.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stroke {
    pub width: i32,
    pub style: LineStyle,
    pub color: StrokeColor,
}

impl Stroke {
    pub fn new(width: i32, style: LineStyle) -> Stroke {
        Stroke { width, style, color: StrokeColor::default() }
    }

    pub fn format(&self, out: &mut Out) {
        if self.color.is_unspecified() {
            out.print(&format!("(stroke (width {}) (type {}))", iu(self.width), self.style.token()));
        } else {
            out.print(&format!(
                "(stroke (width {}) (type {}) (color {} {} {} {}))",
                iu(self.width),
                self.style.token(),
                self.color.r,
                self.color.g,
                self.color.b,
                format_double2str(self.color.a)
            ));
        }
    }
}

impl Parser<'_> {
    pub fn parse_stroke(&mut self, stroke: &mut Stroke) -> Result<()> {
        while self.next_list()? {
            if self.is("width") {
                stroke.width = ki_round(self.parse_double("stroke width")? * super::units::IU_PER_MM);
                self.need_right()?;
            } else if self.is("type") {
                self.next()?;
                let style = LineStyle::from_token(self.lx.text());
                stroke.style = style.ok_or_else(|| self.lx.expecting("solid, dash, dash_dot, dash_dot_dot, dot or default"))?;
                self.need_right()?;
            } else if self.is("color") {
                let component = |p: &mut Parser, what: &str| -> Result<i32> {
                    p.lx.need_number(what)?;
                    Ok(super::lexer::strtol(p.lx.text(), 10) as i32)
                };
                let r = component(self, "red")?;
                let g = component(self, "green")?;
                let b = component(self, "blue")?;
                let a = self.parse_double("alpha")?.clamp(0.0, 1.0);
                stroke.color = StrokeColor { r, g, b, a };
                self.need_right()?;
            } else {
                return Err(self.lx.expecting("width, type, or color"));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ArcMidData {
    pub start: V2,
    pub end: V2,
    pub center: V2,
    pub mid: V2,
}

pub type PolySet = Vec<Vec<LineChain>>;

pub fn poly_set_total_vertices(poly: &PolySet) -> usize {
    poly.iter().flatten().map(LineChain::point_count).sum()
}

pub fn poly_set_vertices(poly: &PolySet) -> impl Iterator<Item = V2> + '_ {
    poly.iter().flatten().flat_map(|chain| chain.points.iter().copied())
}

pub fn poly_set_rotate(poly: &mut PolySet, angle: EdaAngle, centre: V2) {
    for chain in poly.iter_mut().flatten() {
        chain.rotate(angle, centre);
    }
}

pub fn poly_set_move(poly: &mut PolySet, offset: V2) {
    for chain in poly.iter_mut().flatten() {
        chain.translate(offset);
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ShapeExtra {
    pub arc_center: V2,
    pub arc_mid_data: ArcMidData,
    pub bezier_c1: V2,
    pub bezier_c2: V2,
    pub poly: PolySet,
    pub fill_color: StrokeColor,
    pub stored_bezier_points: Option<Vec<V2>>,
    pub endings: [LineEnding; 2],
    pub ellipse: EllipseShape,
}

static NO_EXTRA: ShapeExtra = ShapeExtra {
    arc_center: V2::ZERO,
    arc_mid_data: ArcMidData { start: V2::ZERO, end: V2::ZERO, center: V2::ZERO, mid: V2::ZERO },
    bezier_c1: V2::ZERO,
    bezier_c2: V2::ZERO,
    poly: Vec::new(),
    fill_color: StrokeColor { r: 0, g: 0, b: 0, a: 0.0 },
    stored_bezier_points: None,
    endings: [LineEnding::NONE; 2],
    ellipse: EllipseShape { center: V2::ZERO, major: 0, minor: 0, rotation: 0.0, start: 0.0, end: 0.0 },
};

#[derive(Clone, Default)]
pub struct Extra(Option<Box<ShapeExtra>>);

impl Extra {
    pub fn is_allocated(&self) -> bool {
        self.0.is_some()
    }

    fn get(&self) -> &ShapeExtra {
        self.0.as_deref().unwrap_or(&NO_EXTRA)
    }

    pub fn make_mut(&mut self) -> &mut ShapeExtra {
        self.0.get_or_insert_with(|| Box::new(NO_EXTRA.clone()))
    }
}

impl PartialEq for Extra {
    fn eq(&self, other: &Extra) -> bool {
        self.get() == other.get()
    }
}

impl std::fmt::Debug for Extra {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        self.get().fmt(f)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct EdaShape {
    pub shape: ShapeType,
    pub start: V2,
    pub end: V2,
    pub corner_radius: i32,
    pub stroke: Stroke,
    pub fill: FillType,
    pub proxy_item: bool,
    pub extra: Extra,
}

impl std::ops::Deref for EdaShape {
    type Target = ShapeExtra;

    fn deref(&self) -> &ShapeExtra {
        self.extra.get()
    }
}

impl std::ops::DerefMut for EdaShape {
    fn deref_mut(&mut self) -> &mut ShapeExtra {
        self.extra.make_mut()
    }
}

impl EdaShape {
    pub fn new(shape: ShapeType) -> EdaShape {
        EdaShape {
            shape,
            start: V2::default(),
            end: V2::default(),
            corner_radius: 0,
            stroke: Stroke::new(mm_to_iu(DEFAULT_LINE_WIDTH_MM), LineStyle::Default),
            fill: FillType::NoFill,
            proxy_item: false,
            extra: Extra::default(),
        }
    }

    pub fn is_any_fill(&self) -> bool {
        self.fill != FillType::NoFill
    }

    pub fn is_poly_shape_valid(&self) -> bool {
        self.poly.first().and_then(|p| p.first()).is_some_and(|outline| outline.point_count() > 2)
    }

    pub fn set_corner_radius(&mut self, radius: i32) {
        if self.shape == ShapeType::Rectangle {
            let width = (self.end.x - self.start.x).abs();
            let height = (self.end.y - self.start.y).abs();
            let max_radius = width.min(height) / 2;
            self.corner_radius = radius.clamp(0, max_radius.max(0));
        } else {
            self.corner_radius = radius;
        }
    }

    pub fn is_ellipse(&self) -> bool {
        matches!(self.shape, ShapeType::Ellipse | ShapeType::EllipseArc)
    }

    pub fn update_ellipse_ends(&mut self) {
        let ellipse = self.ellipse;
        match self.shape {
            ShapeType::Ellipse => (self.start, self.end) = (ellipse.center, ellipse.major_end()),
            ShapeType::EllipseArc => {
                self.arc_center = ellipse.center;
                (self.start, self.end) = (ellipse.point_at(ellipse.start), ellipse.point_at(ellipse.end));
            }
            _ => {}
        }
    }

    pub(super) fn center(&self) -> V2 {
        match self.shape {
            ShapeType::Arc => self.arc_center,
            ShapeType::Circle => self.start,
            _ => V2 { x: self.start.x.wrapping_add(self.end.x) / 2, y: self.start.y.wrapping_add(self.end.y) / 2 },
        }
    }

    pub fn calc_arc_angles(&self) -> (EdaAngle, EdaAngle) {
        let c = self.center();
        let radial = |p: V2| (f64::from(p.x.wrapping_sub(c.x)), f64::from(p.y.wrapping_sub(c.y)));
        let (start_x, start_y) = radial(self.start);
        let (end_x, end_y) = radial(self.end);
        let start = EdaAngle::from_vector(start_x, start_y);
        let mut end = EdaAngle::from_vector(end_x, end_y);
        if end == start {
            end = start + ANGLE_360;
        }
        while end < start {
            end = end + ANGLE_360;
        }
        (start, end)
    }

    pub fn arc_angle(&self) -> EdaAngle {
        let (start, end) = self.calc_arc_angles();
        end - start
    }

    pub fn arc_mid(&self) -> V2 {
        let data = &self.arc_mid_data;
        if data.start == self.start && data.end == self.end && data.center == self.arc_center {
            return data.mid;
        }
        rotate_point_about(self.start, self.arc_center, EdaAngle(-self.arc_angle().0 / 2.0))
    }

    pub fn set_arc_geometry(&mut self, start: V2, mid: V2, end: V2) {
        self.set_arc_with_center(start, mid, end, calc_arc_center(start, mid, end));
    }

    fn set_arc_with_center(&mut self, start: V2, mid: V2, end: V2, center: V2) {
        self.arc_mid_data = ArcMidData::default();
        self.start = start;
        self.end = end;
        self.arc_center = center;
        let new_mid = self.arc_mid();
        self.arc_mid_data = ArcMidData { start, end, center: self.arc_center, mid };
        let dist = (f64::from(new_mid.x.wrapping_sub(mid.x)), f64::from(new_mid.y.wrapping_sub(mid.y)));
        let dist2 = (f64::from(new_mid.x.wrapping_sub(self.arc_center.x)), f64::from(new_mid.y.wrapping_sub(self.arc_center.y)));
        if dist.0 * dist.0 + dist.1 * dist.1 > dist2.0 * dist2.0 + dist2.1 * dist2.1 {
            std::mem::swap(&mut self.start, &mut self.end);
        }
    }

    pub fn set_arc_angle_and_end(&mut self, angle: EdaAngle, check_negative_angle: bool) {
        let mut normalized = angle;
        self.end = rotate_point_about(self.start, self.arc_center, -normalized.normalize720());
        if check_negative_angle && angle < ANGLE_0 {
            std::mem::swap(&mut self.start, &mut self.end);
        }
    }

    pub fn scale(&mut self, factor: f64) {
        let scale_point = |point: &mut V2| {
            point.x = ki_round(f64::from(point.x) * factor);
            point.y = ki_round(f64::from(point.y) * factor);
        };
        match self.shape {
            ShapeType::Arc => {
                scale_point(&mut self.arc_center);
                scale_point(&mut self.start);
                scale_point(&mut self.end);
            }
            ShapeType::Segment | ShapeType::Rectangle | ShapeType::Circle => {
                scale_point(&mut self.start);
                scale_point(&mut self.end);
            }
            ShapeType::Poly => {
                let mut outline = LineChain { closed: true, ..LineChain::default() };
                for point in self.poly.iter().flatten().flat_map(|chain| chain.points.iter().copied()) {
                    let mut scaled = point;
                    scale_point(&mut scaled);
                    outline.append(scaled);
                }
                self.poly = vec![vec![outline]];
            }
            ShapeType::Bezier => {
                scale_point(&mut self.start);
                scale_point(&mut self.end);
                scale_point(&mut self.bezier_c1);
                scale_point(&mut self.bezier_c2);
            }
            ShapeType::Ellipse | ShapeType::EllipseArc => {
                let ellipse = &mut self.ellipse;
                scale_point(&mut ellipse.center);
                ellipse.major = ki_round((f64::from(ellipse.major) * factor).abs());
                ellipse.minor = ki_round((f64::from(ellipse.minor) * factor).abs());
                self.update_ellipse_ends();
            }
        }
    }

    pub fn move_by(&mut self, offset: V2) {
        match self.shape {
            ShapeType::Arc => {
                self.arc_center = self.arc_center + offset;
                let data = &mut self.arc_mid_data;
                data.center = data.center + offset;
                data.start = data.start + offset;
                data.end = data.end + offset;
                data.mid = data.mid + offset;
                self.start = self.start + offset;
                self.end = self.end + offset;
            }
            ShapeType::Segment | ShapeType::Rectangle | ShapeType::Circle => {
                self.start = self.start + offset;
                self.end = self.end + offset;
            }
            ShapeType::Poly => poly_set_move(&mut self.poly, offset),
            ShapeType::Bezier => {
                self.start = self.start + offset;
                self.end = self.end + offset;
                self.bezier_c1 = self.bezier_c1 + offset;
                self.bezier_c2 = self.bezier_c2 + offset;
            }
            ShapeType::Ellipse | ShapeType::EllipseArc => {
                self.ellipse.center = self.ellipse.center + offset;
                self.update_ellipse_ends();
            }
        }
    }

    pub fn rotate(&mut self, centre: V2, angle: EdaAngle, max_error: i32) {
        let rot = |p: &mut V2| *p = rotate_point_about(*p, centre, angle);
        match self.shape {
            ShapeType::Segment | ShapeType::Circle => {
                rot(&mut self.start);
                rot(&mut self.end);
            }
            ShapeType::Arc => {
                rot(&mut self.start);
                rot(&mut self.end);
                rot(&mut self.arc_center);
                rot(&mut self.arc_mid_data.start);
                rot(&mut self.arc_mid_data.end);
                rot(&mut self.arc_mid_data.mid);
                rot(&mut self.arc_mid_data.center);
            }
            ShapeType::Rectangle => {
                if angle.is_cardinal() {
                    rot(&mut self.start);
                    rot(&mut self.end);
                } else {
                    let width = self.end.x - self.start.x;
                    let height = self.end.y - self.start.y;
                    self.shape = ShapeType::Poly;
                    self.poly = super::roundrect::rounded_rect_to_polygon(self.start, width, height, self.corner_radius, max_error);
                    poly_set_rotate(&mut self.poly, angle, centre);
                }
            }
            ShapeType::Poly => poly_set_rotate(&mut self.poly, angle, centre),
            ShapeType::Bezier => {
                rot(&mut self.start);
                rot(&mut self.end);
                rot(&mut self.bezier_c1);
                rot(&mut self.bezier_c2);
            }
            ShapeType::Ellipse | ShapeType::EllipseArc => {
                rot(&mut self.ellipse.center);
                self.ellipse.rotation -= angle.0;
                self.update_ellipse_ends();
            }
        }
    }

    pub fn normalize_rect(&mut self) {
        if self.shape == ShapeType::Rectangle {
            let rect = Box2I::by_corners(self.start, self.end);
            self.start = rect.position();
            self.end = rect.end();
        }
    }

    pub fn normalize(&mut self) {
        match self.shape {
            ShapeType::Rectangle => self.normalize_rect(),
            ShapeType::Poly => {
                let [outline] = self.poly.as_slice() else { return };
                let Some(chain) = outline.first() else { return };
                let points = &chain.points;
                if points.len() != 4 || !chain.closed {
                    return;
                }
                let seg = |i: usize| (points[i], points[(i + 1) % 4]);
                let horizontal = |(a, b): (V2, V2)| a.y == b.y;
                let vertical = |(a, b): (V2, V2)| a.x == b.x;
                let (s0, s1) = (seg(0), seg(1));
                if horizontal(s0) && vertical(s1) && horizontal(seg(2)) && vertical(seg(3)) {
                    self.shape = ShapeType::Rectangle;
                    self.start = V2::new(s0.0.x.min(s0.1.x), s1.0.y.min(s1.1.y));
                    self.end = V2::new(s0.0.x.max(s0.1.x), s1.0.y.max(s1.1.y));
                } else if vertical(s0) && horizontal(s1) && vertical(seg(2)) && horizontal(seg(3)) {
                    self.shape = ShapeType::Rectangle;
                    self.start = V2::new(s1.0.x.min(s1.1.x), s0.0.y.min(s0.1.y));
                    self.end = V2::new(s1.0.x.max(s1.1.x), s0.0.y.max(s0.1.y));
                }
            }
            _ => {}
        }
    }

    pub fn compare(&self, other: &EdaShape) -> i32 {
        const EPSILON: i32 = 2;
        macro_rules! test {
            ($a:expr, $b:expr) => {
                if $a != $b {
                    return ($a as i32).wrapping_sub($b as i32);
                }
            };
        }
        macro_rules! test_e {
            ($a:expr, $b:expr) => {
                let d = ($a as i32).wrapping_sub($b as i32);
                if d.wrapping_abs() > EPSILON {
                    return d;
                }
            };
        }
        macro_rules! test_pt {
            ($a:expr, $b:expr) => {
                test_e!($a.x, $b.x);
                test_e!($a.y, $b.y);
            };
        }
        test_pt!(self.start, other.start);
        test_pt!(self.end, other.end);
        test!(self.shape as i32, other.shape as i32);
        match self.shape {
            ShapeType::Rectangle => {
                test!(self.corner_radius, other.corner_radius);
            }
            ShapeType::Arc => {
                let (a, b) = (self.arc_mid(), other.arc_mid());
                test_pt!(a, b);
            }
            ShapeType::Bezier => {
                test_pt!(self.bezier_c1, other.bezier_c1);
                test_pt!(self.bezier_c2, other.bezier_c2);
            }
            ShapeType::Poly => {
                test!(poly_set_total_vertices(&self.poly) as i32, poly_set_total_vertices(&other.poly) as i32);
            }
            ShapeType::Ellipse | ShapeType::EllipseArc => {
                let (a, b) = (self.ellipse, other.ellipse);
                test_pt!(a.center, b.center);
                test_e!(a.major, b.major);
                test_e!(a.minor, b.minor);
                test!(a.rotation, b.rotation);
                test!(a.start, b.start);
                test!(a.end, b.end);
            }
            _ => {}
        }
        for (a, b) in poly_set_vertices(&self.poly).zip(poly_set_vertices(&other.poly)) {
            test_pt!(a, b);
        }
        test_e!(self.stroke.width, other.stroke.width);
        test!(self.stroke.style as i32, other.stroke.style as i32);
        test!(self.fill as i32, other.fill as i32);
        0
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    pub base: EdaShape,
    pub layer: PcbLayerId,
    pub has_solder_mask: bool,
    pub local_solder_mask_margin: Option<i32>,
    pub net: i32,
    pub locked: bool,
    pub uuid: Kiid,
}

impl Shape {
    pub fn new(shape: ShapeType) -> Shape {
        Shape {
            base: EdaShape::new(shape),
            layer: F_CU,
            has_solder_mask: false,
            local_solder_mask_margin: None,
            net: 0,
            locked: false,
            uuid: Kiid::random(),
        }
    }

    pub fn set_layer(&mut self, layer: PcbLayerId) {
        self.layer = layer;
        if !layer.is_copper() {
            self.net = 0;
        }
    }

    pub fn layer_set(&self) -> Lset {
        let mut set = Lset::of(&[self.layer]);
        if self.has_solder_mask {
            if set.contains(F_CU) {
                set.set(F_MASK);
            }
            if set.contains(B_CU) {
                set.set(B_MASK);
            }
        }
        set
    }

    pub fn set_layer_set(&mut self, set: Lset) {
        for layer in set.seq() {
            if layer.is_copper() {
                self.set_layer(layer);
            } else if layer == F_MASK || layer == B_MASK {
                self.has_solder_mask = true;
            }
        }
    }
}

impl Parser<'_> {
    fn parse_start_end(&mut self, first: &str, second: &str) -> Result<(V2, V2)> {
        self.next()?;
        if !self.is(first) {
            return Err(self.lx.expecting(first));
        }
        let a = self.closing(Self::parse_xy_values)?;
        self.need_keyword(second)?;
        let b = self.closing(Self::parse_xy_values)?;
        Ok((a, b))
    }

    pub fn parse_pcb_shape(&mut self, frame: Option<&FpFrame>) -> Result<Shape> {
        let shape_type = match self.lx.text().trim_start_matches("fp_").trim_start_matches("gr_") {
            "arc" => ShapeType::Arc,
            "circle" => ShapeType::Circle,
            "curve" => ShapeType::Bezier,
            "rect" | "bbox" => ShapeType::Rectangle,
            "line" | "vector" => ShapeType::Segment,
            "poly" => ShapeType::Poly,
            "ellipse" => ShapeType::Ellipse,
            "ellipse_arc" => ShapeType::EllipseArc,
            _ => return Err(self.lx.expecting("a shape")),
        };
        let mut shape = Shape::new(shape_type);
        let mut stroke = Stroke::new(0, LineStyle::Solid);
        self.next()?;
        if self.is("locked") {
            shape.locked = true;
            self.next()?;
        }
        if self.lx.cur_tok() != Tok::Left {
            return Err(self.lx.expecting("("));
        }
        match shape_type {
            ShapeType::Arc => {
                if self.required_version <= super::LEGACY_ARC_FORMATTING {
                    let (center, start) = self.parse_start_end("start", "end")?;
                    shape.base.arc_center = center;
                    shape.base.start = start;
                    self.need_keyword("angle")?;
                    let angle = self.parse_double("arc angle")?;
                    shape.base.set_arc_angle_and_end(EdaAngle(angle), true);
                    self.need_right()?;
                } else {
                    self.next()?;
                    if !self.is("start") {
                        return Err(self.lx.expecting("start"));
                    }
                    let start = self.closing(Self::parse_xy_values)?;
                    self.need_keyword("mid")?;
                    let mid = self.closing(Self::parse_xy_values)?;
                    self.need_keyword("end")?;
                    let end = self.closing(Self::parse_xy_values)?;
                    if self.kicad11_geometry {
                        shape.base.set_arc_with_center(start, mid, end, crate::geom::trigo::arc_center_11(start, mid, end));
                    } else {
                        shape.base.set_arc_geometry(start, mid, end);
                    }
                }
            }
            ShapeType::Circle => {
                let (center, end) = self.parse_start_end("center", "end")?;
                shape.base.start = center;
                shape.base.end = end;
            }
            ShapeType::Bezier => {
                self.next()?;
                if !self.is("pts") {
                    return Err(self.lx.expecting("pts"));
                }
                shape.base.start = self.parse_xy()?;
                shape.base.bezier_c1 = self.parse_xy()?;
                shape.base.bezier_c2 = self.parse_xy()?;
                shape.base.end = self.parse_xy()?;
                self.need_right()?;
            }
            ShapeType::Rectangle => {
                let (start, end) = self.parse_start_end("start", "end")?;
                shape.base.start = start;
                shape.base.end = end;
                if frame.is_none() {
                    shape.base.normalize_rect();
                }
            }
            ShapeType::Segment => {
                let (start, end) = self.parse_start_end("start", "end")?;
                shape.base.start = start;
                shape.base.end = end;
            }
            ShapeType::Poly => {
                let mut outline = LineChain::default();
                outline.set_closed(true);
                self.next()?;
                if !self.is("pts") {
                    return Err(self.lx.expecting("pts"));
                }
                while self.next()? != Tok::Right {
                    self.parse_outline_points(&mut outline)?;
                }
                shape.base.poly = vec![vec![outline]];
            }
            ShapeType::Ellipse | ShapeType::EllipseArc => {
                self.next()?;
                if !self.is("center") {
                    return Err(self.lx.expecting("center"));
                }
                shape.base.ellipse.center = self.closing(Self::parse_xy_values)?;
                shape.base.ellipse.end = 360.0;
            }
        }

        let mut found_fill = false;
        while self.next_list()? {
            let token = self.keyword();
            match token.as_str() {
                "angle" => {
                    self.parse_double("arc angle")?;
                    self.need_right()?;
                }
                "layer" => {
                    let layer = self.parse_board_item_layer()?;
                    shape.set_layer(layer);
                    self.need_right()?;
                }
                "layers" => {
                    let set = self.parse_board_item_layers_as_mask()?;
                    shape.set_layer_set(set);
                }
                "solder_mask_margin" => shape.local_solder_mask_margin = Some(self.closing(|p| p.parse_board_units("local solder mask margin value"))?),
                "width" => stroke.width = self.closing(|p| p.parse_board_units("width"))?,
                "radius" => {
                    let radius = self.parse_board_units("corner radius")?;
                    shape.base.set_corner_radius(radius);
                    self.need_right()?;
                }
                "stroke" => self.parse_stroke(&mut stroke)?,
                "major_radius" => shape.base.ellipse.major = self.closing(|p| p.parse_board_units("major radius"))?,
                "minor_radius" => shape.base.ellipse.minor = self.closing(|p| p.parse_board_units("minor radius"))?,
                "rotation_angle" => shape.base.ellipse.rotation = self.closing(|p| p.parse_double("rotation angle"))?,
                "start_angle" => shape.base.ellipse.start = self.closing(|p| p.parse_double("start angle"))?,
                "end_angle" => shape.base.ellipse.end = self.closing(|p| p.parse_double("end angle"))?,
                "start_shape" => shape.base.endings[0] = self.parse_line_ending()?,
                "end_shape" => shape.base.endings[1] = self.parse_line_ending()?,
                "tstamp" | "uuid" => shape.uuid = self.parse_uuid()?,
                "fill" => {
                    found_fill = true;
                    while self.next()? != Tok::Right {
                        if self.lx.cur_tok() == Tok::Left {
                            self.next()?;
                        }
                        shape.base.fill = match self.lx.text() {
                            "yes" | "solid" => FillType::FilledShape,
                            "none" | "no" => FillType::NoFill,
                            "hatch" => FillType::Hatch,
                            "reverse_hatch" => FillType::ReverseHatch,
                            "cross_hatch" => FillType::CrossHatch,
                            _ => return Err(self.lx.expecting("yes, no, solid, none, hatch, reverse_hatch or cross_hatch")),
                        };
                    }
                }
                "status" => {
                    self.lx.parse_hex()?;
                    self.need_right()?;
                }
                "locked" => shape.locked = self.parse_maybe_absent_bool(true)?,
                "net" => {
                    if let Some(code) = self.parse_net(shape.layer.is_copper())? {
                        shape.net = code;
                    }
                }
                _ => return Err(self.lx.expecting("layer, width, fill, tstamp, uuid, locked, net, status, or solder_mask_margin")),
            }
        }

        if !found_fill {
            let st = shape.base.shape;
            if stroke.width == 0 && (st == ShapeType::Rectangle || st == ShapeType::Circle) {
                shape.base.fill = FillType::FilledShape;
            } else if st == ShapeType::Poly && shape.layer != EDGE_CUTS {
                shape.base.fill = FillType::FilledShape;
            }
        }
        if stroke.width <= 0 && !shape.base.is_any_fill() {
            stroke.width = mm_to_iu(DEFAULT_LINE_WIDTH_MM);
        }
        if crate::backplane::compatible() {
            stroke.width = stroke.width.max(0);
        }
        shape.base.stroke = stroke;
        shape.base.update_ellipse_ends();
        if let Some(frame) = frame {
            if crate::backplane::compatible() && shape.base.shape == ShapeType::Poly {
                shape.base.poly.iter_mut().flatten().for_each(|chain| chain.set_closed(true));
            }
            let max_error = self.max_error();
            shape.base.rotate(V2::default(), frame.orient, max_error);
            shape.base.move_by(frame.pos);
            if self.kicad11_geometry && shape.base.shape == ShapeType::Arc && self.required_version > super::LEGACY_ARC_FORMATTING {
                let ArcMidData { start, mid, end, .. } = shape.base.arc_mid_data;
                shape.base.set_arc_with_center(start, mid, end, crate::geom::trigo::arc_center_11(start, mid, end));
            }
        }
        Ok(shape)
    }
}

impl Out<'_> {
    pub fn format_shape(&mut self, shape: &Shape, frame: Option<&FpFrame>) {
        let prefix = if frame.is_some() { "fp" } else { "gr" };
        let s = &shape.base;
        match s.shape {
            ShapeType::Segment => {
                self.print(&format!("({prefix}_line (start {}) (end {})", fp_xy(s.start, frame), fp_xy(s.end, frame)))
            }
            ShapeType::Rectangle => {
                self.print(&format!("({prefix}_rect (start {}) (end {})", fp_xy(s.start, frame), fp_xy(s.end, frame)));
                if s.corner_radius > 0 {
                    self.print(&format!(" (radius {})", iu(s.corner_radius)));
                }
            }
            ShapeType::Circle => {
                self.print(&format!("({prefix}_circle (center {}) (end {})", fp_xy(s.start, frame), fp_xy(s.end, frame)))
            }
            ShapeType::Arc => self.print(&format!(
                "({prefix}_arc (start {}) (mid {}) (end {})",
                fp_xy(s.start, frame),
                fp_xy(s.arc_mid(), frame),
                fp_xy(s.end, frame)
            )),
            ShapeType::Poly => {
                if !s.is_poly_shape_valid() {
                    return;
                }
                self.print(&format!("({prefix}_poly"));
                self.format_poly_pts(&s.poly[0][0], frame);
            }
            ShapeType::Bezier => self.print(&format!(
                "({prefix}_curve (pts (xy {}) (xy {}) (xy {}) (xy {}))",
                fp_xy(s.start, frame),
                fp_xy(s.bezier_c1, frame),
                fp_xy(s.bezier_c2, frame),
                fp_xy(s.end, frame)
            )),
            ShapeType::Ellipse | ShapeType::EllipseArc => {
                let e = s.ellipse;
                let arc = s.shape == ShapeType::EllipseArc;
                let turn = frame.map_or(0.0, |f| f.orient.0);
                self.print(&format!(
                    "({prefix}_{} (center {}) (major_radius {}) (minor_radius {}) (rotation_angle {})",
                    if arc { "ellipse_arc" } else { "ellipse" },
                    fp_xy(e.center, frame),
                    iu(e.major),
                    iu(e.minor),
                    format_double2str(e.rotation + turn)
                ));
                if arc {
                    self.print(&format!(" (start_angle {}) (end_angle {})", format_double2str(e.start), format_double2str(e.end)));
                }
            }
        }
        s.stroke.format(self);
        self.format_line_endings(s);
        if matches!(s.shape, ShapeType::Poly | ShapeType::Rectangle | ShapeType::Circle | ShapeType::Ellipse) {
            match s.fill {
                FillType::Hatch => self.print("(fill hatch)"),
                FillType::ReverseHatch => self.print("(fill reverse_hatch)"),
                FillType::CrossHatch => self.print("(fill cross_hatch)"),
                FillType::FilledShape => self.format_bool("fill", true),
                _ => self.format_bool("fill", false),
            }
        }
        if shape.locked || self.group_locked.contains(&shape.uuid) {
            self.format_bool("locked", true);
        }
        let layers = shape.layer_set();
        if layers.count() > 1 {
            self.format_layers(layers, false, false);
        } else {
            self.format_layer(shape.layer, false);
        }
        if shape.has_solder_mask && shape.layer.is_external_copper() {
            if let Some(margin) = shape.local_solder_mask_margin {
                self.print(&format!("(solder_mask_margin {})", iu(margin)));
            }
        }
        if self.ctl & CTL_OMIT_PAD_NETS == 0 && shape.net > 0 {
            let name = super::out::quote(self.net_name(shape.net));
            self.print(&format!("(net {name})"));
        }
        self.format_uuid(&shape.uuid);
        self.print(")");
    }
}
