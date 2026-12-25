// Port of KiCad 10.0.8 pcbnew/pcb_dimension.cpp, with parseDIMENSION from pcbnew/pcb_io/kicad_sexpr/pcb_io_kicad_sexpr_parser.cpp and format( const PCB_DIMENSION_BASE* ) of pcb_io_kicad_sexpr.cpp.

use crate::geom::V2;

use super::item::{PCB_DIM_ALIGNED_T, PCB_DIM_CENTER_T, PCB_DIM_LEADER_T, PCB_DIM_ORTHOGONAL_T, PCB_DIM_RADIAL_T};
use super::layer::DWGS_USER;
use super::lexer::{Result, Tok};
use super::out::{iu, quote, xy, Out};
use super::parser::{FpFrame, Parser};
use super::text::Text;
use super::trigo::{euclidean_norm, rotate_point, rotate_point_about, EdaAngle, ANGLE_180, ANGLE_270, ANGLE_360, ANGLE_90};
use super::units::{ki_round, mils_to_iu, mm_to_iu, IU_PER_MILS, IU_PER_MM};

pub(super) const ARROW_ANGLE_DEGREES: f64 = 27.5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DimUnits {
    Inch,
    Mils,
    Mm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArrowDirection {
    Inward,
    Outward,
}

#[derive(Debug, Clone, PartialEq)]
pub enum DimensionKind {
    Aligned { height: i32, extension_height: i32 },
    Orthogonal { height: i32, extension_height: i32, vertical: bool },
    Leader { text_border: i32 },
    Center,
    Radial { leader_length: i32 },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Dimension {
    pub kind: DimensionKind,
    pub text: Text,
    pub start: V2,
    pub end: V2,
    pub prefix: String,
    pub suffix: String,
    pub units: DimUnits,
    pub auto_units: bool,
    pub units_format: i32,
    pub precision: i32,
    pub override_text: Option<String>,
    pub suppress_zeroes: bool,
    pub line_thickness: i32,
    pub arrow_length: i32,
    pub arrow_direction: ArrowDirection,
    pub extension_offset: i32,
    pub text_position: i32,
    pub keep_text_aligned: bool,
}

const TEXT_POSITION_OUTSIDE: i32 = 0;
const TEXT_POSITION_INLINE: i32 = 1;
const TEXT_POSITION_MANUAL: i32 = 2;

impl Dimension {
    pub fn new(kind: DimensionKind) -> Dimension {
        let arrow_length = mils_to_iu(50.0);
        let extension_height = (f64::from(arrow_length) * EdaAngle(ARROW_ANGLE_DEGREES).sin()) as i32;
        let kind = match kind {
            DimensionKind::Aligned { height, .. } => DimensionKind::Aligned { height, extension_height },
            DimensionKind::Orthogonal { height, vertical, .. } => DimensionKind::Orthogonal { height, extension_height, vertical },
            DimensionKind::Radial { .. } => DimensionKind::Radial { leader_length: arrow_length * 3 },
            other => other,
        };
        let mut text = Text::new_on_board();
        text.layer = DWGS_USER;
        let mut dimension = Dimension {
            kind,
            text,
            start: V2::default(),
            end: V2::default(),
            prefix: String::new(),
            suffix: String::new(),
            units: DimUnits::Inch,
            auto_units: false,
            units_format: 1,
            precision: 4,
            override_text: None,
            suppress_zeroes: false,
            line_thickness: mm_to_iu(0.2),
            arrow_length,
            arrow_direction: ArrowDirection::Outward,
            extension_offset: 0,
            text_position: TEXT_POSITION_OUTSIDE,
            keep_text_aligned: true,
        };
        match dimension.kind {
            DimensionKind::Leader { .. } => {
                dimension.units_format = 0;
                dimension.override_text = Some("Leader".into());
                dimension.keep_text_aligned = false;
            }
            DimensionKind::Center => {
                dimension.units_format = 0;
                dimension.override_text = Some(String::new());
            }
            DimensionKind::Radial { .. } => {
                dimension.units_format = 0;
                dimension.prefix = "R ".into();
            }
            _ => {}
        }
        dimension
    }

    pub fn kicad_type(&self) -> i32 {
        match self.kind {
            DimensionKind::Aligned { .. } => PCB_DIM_ALIGNED_T,
            DimensionKind::Orthogonal { .. } => PCB_DIM_ORTHOGONAL_T,
            DimensionKind::Leader { .. } => PCB_DIM_LEADER_T,
            DimensionKind::Center => PCB_DIM_CENTER_T,
            DimensionKind::Radial { .. } => PCB_DIM_RADIAL_T,
        }
    }

    pub fn units_mode(&self) -> i32 {
        match (self.auto_units, self.units) {
            (true, _) => 3,
            (false, DimUnits::Inch) => 0,
            (false, DimUnits::Mils) => 1,
            (false, DimUnits::Mm) => 2,
        }
    }

    pub fn set_units_mode(&mut self, mode: i32) {
        match mode {
            0 => (self.auto_units, self.units) = (false, DimUnits::Inch),
            1 => (self.auto_units, self.units) = (false, DimUnits::Mils),
            2 => (self.auto_units, self.units) = (false, DimUnits::Mm),
            3 => (self.auto_units, self.units) = (true, DimUnits::Mm),
            _ => {}
        }
    }

    fn update_height(&mut self, crossbar_start: V2, crossbar_end: V2) {
        let DimensionKind::Aligned { height, .. } = &mut self.kind else {
            return;
        };
        let (hx, hy) = (f64::from(crossbar_start.x - self.start.x), f64::from(crossbar_start.y - self.start.y));
        let (cx, cy) = (f64::from(crossbar_end.x - crossbar_start.x), f64::from(crossbar_end.y - crossbar_start.y));
        let norm = euclidean_norm(hx, hy);
        *height = (if hx * cy - hy * cx > 0.0 { -norm } else { norm }) as i32;
    }

    pub fn crossbar(&self) -> Option<(V2, V2)> {
        match self.kind {
            DimensionKind::Aligned { height, .. } => {
                let dimension = self.end - self.start;
                let extension =
                    if height > 0 { V2 { x: -dimension.y, y: dimension.x } } else { V2 { x: dimension.y, y: -dimension.x } };
                let distance = scale(resize(extension, height), height.signum());
                Some((self.start + distance, self.end + distance))
            }
            DimensionKind::Orthogonal { height, vertical, .. } => {
                let extension = if vertical { V2 { x: height, y: 0 } } else { V2 { x: 0, y: height } };
                let crossbar_start = self.start + scale(resize(extension, height), height.signum());
                let crossbar_end = if vertical {
                    V2 { x: crossbar_start.x, y: self.end.y }
                } else {
                    V2 { x: self.end.x, y: crossbar_start.y }
                };
                Some((crossbar_start, crossbar_end))
            }
            _ => None,
        }
    }

    pub fn knee(&self) -> Option<V2> {
        match self.kind {
            DimensionKind::Radial { leader_length } => Some(self.end + resize(self.end - self.start, leader_length)),
            _ => None,
        }
    }

    pub fn set_height(&mut self, new_height: i32) {
        if let DimensionKind::Aligned { height, .. } | DimensionKind::Orthogonal { height, .. } = &mut self.kind {
            *height = new_height;
        }
    }

    pub fn set_leader_length(&mut self, length: i32) {
        if let DimensionKind::Radial { leader_length } = &mut self.kind {
            *leader_length = length;
        }
    }

    pub fn set_vertical(&mut self, is_vertical: bool) {
        if let DimensionKind::Orthogonal { vertical, .. } = &mut self.kind {
            *vertical = is_vertical;
        }
    }

    pub fn set_text_position_manual(&mut self) {
        self.text_position = TEXT_POSITION_MANUAL;
    }

    pub fn update(&mut self) {
        match self.kind {
            DimensionKind::Aligned { .. } => {
                let measured = vector_norm(self.end - self.start);
                let (crossbar_start, crossbar_end) = self.crossbar().expect("an aligned dimension has a crossbar");
                self.update_aligned_text(crossbar_start, crossbar_end, measured);
            }
            DimensionKind::Orthogonal { vertical, .. } => {
                let measurement = if vertical { self.end.y - self.start.y } else { self.end.x - self.start.x };
                let (crossbar_start, crossbar_end) = self.crossbar().expect("an orthogonal dimension has a crossbar");
                self.update_aligned_text(crossbar_start, crossbar_end, measurement.abs());
            }
            DimensionKind::Leader { .. } => self.update_base_text(0),
            DimensionKind::Center => {
                self.text.base.pos = self.start;
                self.update_base_text(0);
            }
            DimensionKind::Radial { .. } => {
                let measured = vector_norm(self.end - self.start);
                if self.keep_text_aligned {
                    let knee = self.knee().expect("a radial dimension has a knee");
                    let line = self.text.base.pos - knee;
                    let mut angle = (ANGLE_360 - EdaAngle::from_vector(f64::from(line.x), f64::from(line.y))).normalized();
                    if angle > ANGLE_90 && angle <= ANGLE_270 {
                        angle = angle - ANGLE_180;
                    }
                    self.set_text_angle(EdaAngle(f64::from(ki_round(angle.degrees()))));
                }
                self.update_base_text(measured);
            }
        }
    }

    pub fn rotate(&mut self, centre: V2, angle: EdaAngle) {
        let mut angle = angle;
        if let DimensionKind::Orthogonal { height, vertical, .. } = &mut self.kind {
            angle.normalize180();
            let (a45, a135) = (EdaAngle(45.0), EdaAngle(135.0));
            if angle > a45 && angle <= a135 {
                if !*vertical {
                    *vertical = true;
                } else {
                    *vertical = false;
                    *height = -*height;
                }
            } else if angle < -a45 && angle >= -a135 {
                if !*vertical {
                    *vertical = true;
                    *height = -*height;
                } else {
                    *vertical = false;
                }
            } else if angle > a135 || angle < -a135 {
                *height = -*height;
            }
        }
        let new_angle = (self.text.base.angle + angle).normalized();
        self.set_text_angle(new_angle);
        self.text.base.pos = rotate_point_about(self.text.base.pos, centre, angle);
        self.start = rotate_point_about(self.start, centre, angle);
        self.end = rotate_point_about(self.end, centre, angle);
        self.update();
    }

    pub fn mirror_top_bottom(&mut self, centre: V2, side_specific: bool) {
        match &mut self.kind {
            DimensionKind::Aligned { height, .. } => *height = -*height,
            DimensionKind::Orthogonal { height, vertical: false, .. } => *height = -*height,
            _ => {}
        }
        let mirror = |p: V2| V2 { x: p.x, y: -(p.y - centre.y) + centre.y };
        self.text.base.pos = mirror(self.text.base.pos);
        self.set_text_angle(-self.text.base.angle);
        self.start = mirror(self.start);
        self.end = mirror(self.end);
        if side_specific {
            self.text.base.mirrored = !self.text.base.mirrored;
        }
        self.update();
    }

    fn update_aligned_text(&mut self, crossbar_start: V2, crossbar_end: V2, measured: i32) {
        let delta = crossbar_end - crossbar_start;
        let center = V2 { x: ki_round(f64::from(delta.x) / 2.0), y: ki_round(f64::from(delta.y) / 2.0) };
        if self.text_position == TEXT_POSITION_OUTSIDE {
            let distance = self.text.base.effective_pen_width() + self.text.base.size.y;
            let rotation = if center.x == 0 {
                EdaAngle(90.0 * f64::from((-center.y).signum()))
            } else if center.x < 0 {
                EdaAngle(-90.0)
            } else {
                ANGLE_90
            };
            let offset = center + resize(rotate_point(center, rotation), distance);
            self.text.base.pos = crossbar_start + offset;
        } else if self.text_position == TEXT_POSITION_INLINE {
            self.text.base.pos = crossbar_start + center;
        }
        if self.keep_text_aligned {
            let mut angle = (ANGLE_360 - EdaAngle::from_vector(f64::from(center.x), f64::from(center.y))).normalized();
            if angle > ANGLE_90 && angle <= ANGLE_270 {
                angle = angle - ANGLE_180;
            }
            self.set_text_angle(angle);
        }
        self.update_base_text(measured);
    }

    fn set_text_angle(&mut self, angle: EdaAngle) {
        if self.text.base.angle != angle {
            self.text.base.set_text_angle(angle);
        }
    }

    fn update_base_text(&mut self, measured: i32) {
        let mut text = match &self.override_text {
            Some(value) => value.clone(),
            None => self.value_text(measured),
        };
        let units = match self.units {
            DimUnits::Mm => " mm",
            DimUnits::Mils => " mils",
            DimUnits::Inch => " in",
        };
        match self.units_format {
            1 => text.push_str(units),
            2 => text.push_str(&format!(" ({})", units.trim_start())),
            _ => {}
        }
        self.text.base.text = format!("{}{text}{}", self.prefix, self.suffix);
    }

    pub fn get_value_text(&self) -> String {
        let measured = match self.kind {
            DimensionKind::Aligned { .. } | DimensionKind::Radial { .. } => vector_norm(self.end - self.start),
            DimensionKind::Orthogonal { vertical: true, .. } => (self.end.y - self.start.y).abs(),
            DimensionKind::Orthogonal { vertical: false, .. } => (self.end.x - self.start.x).abs(),
            DimensionKind::Leader { .. } | DimensionKind::Center => 0,
        };
        self.value_text(measured)
    }

    fn value_text(&self, measured: i32) -> String {
        let mut precision = self.precision;
        if precision >= 6 {
            precision = match self.units {
                DimUnits::Inch => precision - 4,
                DimUnits::Mils => (precision - 7).max(0),
                DimUnits::Mm => precision - 5,
            };
        }
        let value = match self.units {
            DimUnits::Mm => f64::from(measured) / IU_PER_MM,
            DimUnits::Mils => f64::from(measured) / IU_PER_MILS,
            DimUnits::Inch => f64::from(measured) / IU_PER_MILS / 1000.0,
        };
        let mut text = format!("{value:.0$}", precision.max(0) as usize);
        if self.suppress_zeroes {
            while text.ends_with('0') {
                text.pop();
                if text.ends_with('.') {
                    text.pop();
                    break;
                }
            }
        }
        text
    }
}

fn fetch_units_from_string(text: &str) -> std::result::Result<(DimUnits, bool), String> {
    let stripped = text.trim_matches(|c: char| c.is_ascii_whitespace());
    let rest = stripped.trim_start_matches(|c: char| c.is_ascii_digit() || matches!(c, '.' | ',' | '-' | '+'));
    let unit: String = rest.trim_start().chars().take(2).collect::<String>().to_lowercase();
    match unit.as_str() {
        "mm" => Ok((DimUnits::Mm, false)),
        "mi" | "th" => Ok((DimUnits::Mils, true)),
        "in" | "\"" => Ok((DimUnits::Inch, true)),
        "um" | "\u{b5}m" | "\u{3bc}m" | "cm" | "de" | "ra" | "fs" | "ps" => Err(unit),
        _ => Ok((DimUnits::Mm, false)),
    }
}

pub(super) fn vector_norm(v: V2) -> i32 {
    ki_round(euclidean_norm(f64::from(v.x), f64::from(v.y)))
}

pub(super) fn scale(v: V2, factor: i32) -> V2 {
    V2 { x: v.x * factor, y: v.y * factor }
}

fn rescale(numerator: i64, value: i64, denominator: i64) -> i64 {
    let product = i128::from(numerator) * i128::from(value);
    let half = i128::from(denominator) / 2;
    let rounding = if (product < 0) ^ (denominator < 0) { -half } else { half };
    ((product + rounding) / i128::from(denominator)) as i64
}

pub(super) fn resize(v: V2, length: i32) -> V2 {
    if v.x == 0 && v.y == 0 {
        return V2::default();
    }
    let (new_x, new_y) = if v.x.abs() == v.y.abs() {
        let side = f64::from(length.abs()) * std::f64::consts::FRAC_1_SQRT_2;
        (side, side)
    } else {
        let (x_sq, y_sq) = (i64::from(v.x) * i64::from(v.x), i64::from(v.y) * i64::from(v.y));
        let length_sq = i64::from(length) * i64::from(length);
        let l_sq = x_sq + y_sq;
        ((rescale(length_sq, x_sq, l_sq) as f64).sqrt(), (rescale(length_sq, y_sq, l_sq) as f64).sqrt())
    };
    let signed = |coord: i32, magnitude: f64| if coord < 0 { -ki_round(magnitude) } else { ki_round(magnitude) };
    scale(V2 { x: signed(v.x, new_x), y: signed(v.y, new_y) }, length.signum())
}

impl Parser<'_> {
    pub fn parse_dimension(&mut self, frame: Option<&FpFrame>) -> Result<Dimension> {
        let mut locked = false;
        let mut tok = self.next()?;
        if self.is("locked") {
            locked = true;
            tok = self.next()?;
        }
        if tok != Tok::Left {
            self.need_left()?;
        }
        self.next()?;
        let legacy = self.is("width");
        let mut dim = if legacy {
            let mut dim = Dimension::new(DimensionKind::Aligned { height: 0, extension_height: 0 });
            dim.line_thickness = self.parse_board_units("dimension width value")?;
            self.need_right()?;
            dim
        } else {
            if !self.is("type") {
                return Err(self.lx.expecting("type"));
            }
            self.next()?;
            let kind = match self.lx.text() {
                "aligned" => DimensionKind::Aligned { height: 0, extension_height: 0 },
                "orthogonal" => DimensionKind::Orthogonal { height: 0, extension_height: 0, vertical: false },
                "leader" => DimensionKind::Leader { text_border: 0 },
                "center" => DimensionKind::Center,
                "radial" => DimensionKind::Radial { leader_length: 0 },
                other => return Err(self.lx.error(format!("Cannot parse unknown dimension type {other}"))),
            };
            self.need_right()?;
            Dimension::new(kind)
        };
        let mut style_known = false;
        while self.next_list()? {
            let key = self.keyword();
            match key.as_str() {
                "layer" => dim.text.layer = self.closing(Self::parse_board_item_layer)?,
                "tstamp" | "uuid" => dim.text.uuid = self.parse_uuid()?,
                "gr_text" => {
                    let (was_aligned, was_position) = (dim.keep_text_aligned, dim.text_position);
                    if !style_known {
                        dim.text_position = TEXT_POSITION_MANUAL;
                        dim.keep_text_aligned = false;
                    }
                    self.parse_dimension_text(&mut dim.text, frame)?;
                    if legacy {
                        // Forced by KiCad: SetText clears the render cache, which calls Update() on a dimension, and
                        // Update() replaces the text with the value in the dimension's units (inches, still).
                        dim.update();
                        let (units, found) = fetch_units_from_string(&dim.text.base.text)
                            .map_err(|unit| self.lx.error(format!("dimension units {unit} are not supported")))?;
                        dim.auto_units = !found;
                        dim.units = units;
                    }
                    if !style_known {
                        dim.keep_text_aligned = was_aligned;
                        dim.text_position = was_position;
                    }
                }
                "feature1" | "feature2" => {
                    self.need_left()?;
                    self.next()?;
                    if !self.is("pts") {
                        return Err(self.lx.expecting("pts"));
                    }
                    let point = self.parse_xy()?;
                    self.parse_xy()?;
                    self.need_right()?;
                    self.need_right()?;
                    if key == "feature1" {
                        dim.start = point;
                    } else {
                        dim.end = point;
                    }
                }
                "crossbar" => {
                    self.need_left()?;
                    self.next()?;
                    if self.is("pts") {
                        let point1 = self.parse_xy()?;
                        let point2 = self.parse_xy()?;
                        dim.update_height(point2, point1);
                        self.need_right()?;
                    }
                    self.need_right()?;
                }
                "arrow1a" | "arrow1b" | "arrow2a" | "arrow2b" => {
                    self.need_left()?;
                    self.next()?;
                    if !self.is("pts") {
                        return Err(self.lx.expecting("pts"));
                    }
                    self.parse_xy()?;
                    self.parse_xy()?;
                    self.need_right()?;
                    self.need_right()?;
                }
                "pts" => {
                    dim.start = self.parse_xy()?;
                    dim.end = self.parse_xy()?;
                    self.need_right()?;
                }
                "height" => {
                    let value = self.closing(|p| p.parse_board_units("dimension height value"))?;
                    if let DimensionKind::Aligned { height, .. } | DimensionKind::Orthogonal { height, .. } = &mut dim.kind {
                        *height = value;
                    }
                }
                "leader_length" => {
                    let value = self.closing(|p| p.parse_board_units("leader length value"))?;
                    if let DimensionKind::Radial { leader_length } = &mut dim.kind {
                        *leader_length = value;
                    }
                }
                "orientation" => {
                    let value = self.closing(|p| p.parse_int("orthogonal dimension orientation"))?;
                    if let DimensionKind::Orthogonal { vertical, .. } = &mut dim.kind {
                        *vertical = value.clamp(0, 1) == 1;
                    }
                }
                "format" => self.parse_dimension_format(&mut dim)?,
                "style" => {
                    style_known = true;
                    self.parse_dimension_style(&mut dim)?
                }
                "locked" => dim.text.locked = self.parse_maybe_absent_bool(true)?,
                _ => {
                    return Err(self.lx.expecting(
                        "layer, tstamp, uuid, gr_text, feature1, feature2, crossbar, arrow1a, arrow1b, arrow2a, or arrow2b",
                    ));
                }
            }
        }
        if locked {
            dim.text.locked = true;
        }
        dim.update();
        Ok(dim)
    }

    fn parse_dimension_text(&mut self, text: &mut Text, frame: Option<&FpFrame>) -> Result<()> {
        let mut tok = self.next()?;
        if self.is("locked") {
            text.locked = true;
            tok = self.next()?;
        }
        if !super::lexer::Lexer::is_symbol(tok) && tok != Tok::Number {
            return Err(self.lx.expecting("text value"));
        }
        text.base.text = self.text();
        self.need_left()?;
        self.parse_pcb_text_effects(text, frame, true)?;
        text.base.visible = true;
        Ok(())
    }

    fn parse_dimension_format(&mut self, dim: &mut Dimension) -> Result<()> {
        while self.next()? != Tok::Right {
            if self.lx.cur_tok() == Tok::Left {
                continue;
            }
            match self.lx.text() {
                "prefix" => dim.prefix = self.closing(Self::parse_text)?,
                "suffix" => dim.suffix = self.closing(Self::parse_text)?,
                "units" => {
                    let mode = self.parse_int("dimension units mode")?.clamp(0, 4);
                    dim.set_units_mode(mode);
                    self.need_right()?;
                }
                "units_format" => dim.units_format = self.closing(|p| p.parse_int("dimension units format"))?.clamp(0, 3),
                "precision" => dim.precision = self.closing(|p| p.parse_int("dimension precision"))?,
                "override_value" => {
                    self.lx.need_symbol_or_number()?;
                    dim.override_text = Some(self.text());
                    self.need_right()?;
                }
                "suppress_zeroes" => dim.suppress_zeroes = self.parse_maybe_absent_bool(true)?,
                _ => {
                    return Err(self.lx.expecting("prefix, suffix, units, units_format, precision, override_value, suppress_zeroes"));
                }
            }
        }
        Ok(())
    }

    fn parse_dimension_style(&mut self, dim: &mut Dimension) -> Result<()> {
        dim.keep_text_aligned = false;
        while self.next()? != Tok::Right {
            if self.lx.cur_tok() == Tok::Left {
                continue;
            }
            match self.lx.text() {
                "thickness" => dim.line_thickness = self.closing(|p| p.parse_board_units("extension line thickness value"))?,
                "arrow_direction" => {
                    self.next()?;
                    dim.arrow_direction = if self.is("inward") {
                        ArrowDirection::Inward
                    } else if self.is("outward") {
                        ArrowDirection::Outward
                    } else {
                        return Err(self.lx.expecting("inward or outward"));
                    };
                    self.need_right()?;
                }
                "arrow_length" => dim.arrow_length = self.closing(|p| p.parse_board_units("arrow length value"))?,
                "text_position_mode" => dim.text_position = self.closing(|p| p.parse_int("text position mode"))?.clamp(0, 3),
                "extension_height" => {
                    let value = self.parse_board_units("extension height value")?;
                    match &mut dim.kind {
                        DimensionKind::Aligned { extension_height, .. } | DimensionKind::Orthogonal { extension_height, .. } => {
                            *extension_height = value;
                        }
                        _ => return Err(self.lx.error("Invalid extension_height token")),
                    }
                    self.need_right()?;
                }
                "extension_offset" => dim.extension_offset = self.closing(|p| p.parse_board_units("extension offset value"))?,
                "keep_text_aligned" => dim.keep_text_aligned = self.parse_maybe_absent_bool(true)?,
                "text_frame" => {
                    let DimensionKind::Leader { text_border } = &mut dim.kind else {
                        return Err(self.lx.error("Invalid text_frame token"));
                    };
                    *text_border = self.lx.parse_int("text frame mode")?.clamp(0, 3);
                    self.need_right()?;
                }
                _ => {
                    return Err(self.lx.expecting(
                        "thickness, arrow_length, arrow_direction, text_position_mode, extension_height, extension_offset",
                    ));
                }
            }
        }
        Ok(())
    }
}

impl Out<'_> {
    pub fn format_dimension(&mut self, dim: &Dimension) {
        let kind = match dim.kind {
            DimensionKind::Aligned { .. } => "aligned",
            DimensionKind::Orthogonal { .. } => "orthogonal",
            DimensionKind::Leader { .. } => "leader",
            DimensionKind::Center => "center",
            DimensionKind::Radial { .. } => "radial",
        };
        self.print(&format!("(dimension (type {kind})"));
        if dim.text.locked || self.group_locked.contains(&dim.text.uuid) {
            self.format_bool("locked", true);
        }
        self.format_layer(dim.text.layer, false);
        self.format_uuid(&dim.text.uuid);
        self.print(&format!("(pts (xy {}) (xy {}))", xy(dim.start), xy(dim.end)));
        if let DimensionKind::Aligned { height, .. } | DimensionKind::Orthogonal { height, .. } = dim.kind {
            self.print(&format!("(height {})", iu(height)));
        }
        if let DimensionKind::Radial { leader_length } = dim.kind {
            self.print(&format!("(leader_length {})", iu(leader_length)));
        }
        if let DimensionKind::Orthogonal { vertical, .. } = dim.kind {
            self.print(&format!("(orientation {})", i32::from(vertical)));
        }
        let is_center = dim.kind == DimensionKind::Center;
        if !is_center {
            self.print(&format!(
                "(format (prefix {}) (suffix {}) (units {}) (units_format {}) (precision {})",
                quote(&dim.prefix),
                quote(&dim.suffix),
                dim.units_mode(),
                dim.units_format,
                dim.precision
            ));
            if let Some(value) = &dim.override_text {
                self.print(&format!("(override_value {})", quote(value)));
            }
            if dim.suppress_zeroes {
                self.format_bool("suppress_zeroes", true);
            }
            self.print(")");
        }
        self.print(&format!(
            "(style (thickness {}) (arrow_length {}) (text_position_mode {})",
            iu(dim.line_thickness),
            iu(dim.arrow_length),
            dim.text_position
        ));
        if let DimensionKind::Aligned { extension_height, .. } | DimensionKind::Orthogonal { extension_height, .. } = dim.kind {
            let direction = if dim.arrow_direction == ArrowDirection::Inward { "inward" } else { "outward" };
            self.print(&format!("(arrow_direction {direction})"));
            self.print(&format!("(extension_height {})", iu(extension_height)));
        }
        if let DimensionKind::Leader { text_border } = dim.kind {
            self.print(&format!("(text_frame {text_border})"));
        }
        self.print(&format!("(extension_offset {})", iu(dim.extension_offset)));
        if dim.keep_text_aligned {
            self.format_bool("keep_text_aligned", true);
        }
        self.print(")");
        if !is_center {
            self.format_text(&dim.text, None, None, false);
        }
        self.print(")");
    }
}
