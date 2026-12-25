// Port of KiCad 10.0.8 gerbview/excellon_read_drill_file.cpp, gerbview/excellon_image.h and gerbview/excellon_defaults.h.

use super::cursor::Cursor;
use super::image::{Aperture, ApertureKind, FIRST_DCODE};
use super::math::{IU_PER_MM, angle_of, kiround, rotate_point_f};
use super::parser::{ArcData, Interpolation, Parser};
use super::x2::{Attribute, FileFunction};
use crate::geom::V2;

const FMT_MANTISSA_MM: i32 = 3;
const FMT_MANTISSA_INCH: i32 = 4;
const FMT_INTEGER_MM: i32 = 3;
const FMT_INTEGER_INCH: i32 = 2;
const ROUTE_CCW: i32 = 1;
const ROUTE_CW: i32 = -1;

#[derive(Clone, Copy, Debug)]
pub struct ExcellonDefaults {
    pub metric: bool,
    pub leading_zero: bool,
    pub mm_integer_len: i32,
    pub mm_mantissa_len: i32,
    pub inch_integer_len: i32,
    pub inch_mantissa_len: i32,
}

impl Default for ExcellonDefaults {
    fn default() -> ExcellonDefaults {
        ExcellonDefaults {
            metric: false,
            leading_zero: true,
            mm_integer_len: FMT_INTEGER_MM,
            mm_mantissa_len: FMT_MANTISSA_MM,
            inch_integer_len: FMT_INTEGER_INCH,
            inch_mantissa_len: FMT_MANTISSA_INCH,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct RouteCoord {
    pos: V2,
    center: V2,
    radius: i32,
    mode: i32,
    arc_data: ArcData,
}

#[derive(Default)]
pub(super) struct ExcellonState {
    program: bool,
    slot_on: bool,
    route_mode_on: bool,
    route_positions: Vec<RouteCoord>,
    has_format: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum HeaderCommand {
    End,
    ToolDown,
    ToolUp,
    EndFile,
    Message,
    LongMessage,
    Header,
    EndHeader,
    BeginPattern,
    EndPattern,
    CannedText,
    Metric,
    Imperial,
    MetricHeader,
    ImperialHeader,
    DetectBroken,
    IncrementalHeader,
    ToolChangeStop,
    AutomaticSpeed,
    AxisVersion,
    ResetCommand,
    AutomaticToolChange,
    Format,
    FormatAltium,
    HeaderSkip,
    Skip,
    ToolInformation,
}

const HEADER_COMMANDS: [(&str, HeaderCommand); 31] = [
    ("M0", HeaderCommand::End),
    ("M00", HeaderCommand::End),
    ("M15", HeaderCommand::ToolDown),
    ("M16", HeaderCommand::ToolUp),
    ("M17", HeaderCommand::ToolUp),
    ("M30", HeaderCommand::EndFile),
    ("M47", HeaderCommand::Message),
    ("M45", HeaderCommand::LongMessage),
    ("M48", HeaderCommand::Header),
    ("M95", HeaderCommand::EndHeader),
    ("METRIC", HeaderCommand::MetricHeader),
    ("INCH", HeaderCommand::ImperialHeader),
    ("M71", HeaderCommand::Metric),
    ("M72", HeaderCommand::Imperial),
    ("M25", HeaderCommand::BeginPattern),
    ("M01", HeaderCommand::EndPattern),
    ("M97", HeaderCommand::CannedText),
    ("M98", HeaderCommand::CannedText),
    ("DETECT", HeaderCommand::DetectBroken),
    ("ICI", HeaderCommand::IncrementalHeader),
    ("FMAT", HeaderCommand::Format),
    (";FILE_FORMAT", HeaderCommand::FormatAltium),
    (";", HeaderCommand::HeaderSkip),
    ("ATC", HeaderCommand::AutomaticToolChange),
    ("TCST", HeaderCommand::ToolChangeStop),
    ("AFS", HeaderCommand::AutomaticSpeed),
    ("VER", HeaderCommand::AxisVersion),
    ("R", HeaderCommand::ResetCommand),
    ("%", HeaderCommand::EndHeader),
    ("/", HeaderCommand::Skip),
    ("T", HeaderCommand::ToolInformation),
];

fn compute_center(start: V2, end: V2, radius: &mut i32, rotate_ccw: bool) -> V2 {
    let delta = (end.x as f64 - start.x as f64, end.y as f64 - start.y as f64);
    let min_radius = (delta.0 * delta.0 + delta.1 * delta.1).sqrt() * 2.0;
    if min_radius <= *radius as f64 {
        *radius = kiround(min_radius);
        return V2::new((start.x + end.x + 1) / 2, (start.y + end.y + 1) / 2);
    }
    let segment_angle = angle_of(delta.0, delta.1);
    let horizontal = rotate_point_f(delta.0, delta.1, segment_angle);
    let c_x = horizontal.0 / 2.0;
    let c_y1 = ((*radius as f64) * (*radius as f64) - c_x * c_x).sqrt();
    let c_y2 = -c_y1;
    let arc_angle = |c_y: f64| {
        let center = rotate_point_f(c_x, c_y, -segment_angle);
        let mut angle = angle_of(delta.0 - center.0, delta.1 - center.1) - angle_of(0.0 - center.0, 0.0 - center.1);
        if !rotate_ccw {
            if angle < 0.0 {
                angle += 360.0;
            }
        } else if angle > 0.0 {
            angle -= 360.0;
        }
        (center, angle)
    };
    let (center1, angle1) = arc_angle(c_y1);
    let (center2, _) = arc_angle(c_y2);
    let chosen = if angle1.abs() <= 180.0 { center1 } else { center2 };
    V2::new(kiround(chosen.0).wrapping_add(start.x), kiround(chosen.1).wrapping_add(start.y))
}

impl Parser {
    pub fn load_excellon(&mut self, defaults: ExcellonDefaults) {
        self.select_units(false, None);
        self.excellon.has_format = false;
        self.no_trailing_zeros = true;
        self.no_trailing_zeros = defaults.leading_zero;
        self.metric = defaults.metric;
        while self.cur.fgets() {
            self.cur.purge();
            if self.cur.at_end() {
                continue;
            }
            if !self.excellon.program {
                self.execute_header_and_m_command();
                self.select_units(self.metric, Some(defaults));
            } else {
                match self.cur.peek() {
                    b';' | b'M' => {
                        self.execute_header_and_m_command();
                    }
                    b'G' => {
                        self.execute_excellon_g_command();
                    }
                    b'R' => {
                        self.execute_repeat_command();
                    }
                    b'X' | b'Y' => {
                        self.execute_drill_command();
                    }
                    b'I' | b'J' => {
                        self.ij_pos = self.read_ij();
                        if self.cur.peek() == b'*' {
                            self.execute_drill_command();
                        }
                    }
                    b'T' => {
                        self.select_tool();
                    }
                    b'%' => {}
                    other => self.message(format!("Unexpected symbol 0x{other:02X} <{}>", other as char)),
                }
            }
        }
        let mut cursor = Cursor::single(b".FileFunction,Other,Drill*".to_vec());
        let attribute = Attribute::parse(&mut cursor, false);
        self.img.file_function = Some(FileFunction::new(&attribute));
    }

    fn select_units(&mut self, metric: bool, defaults: Option<ExcellonDefaults>) {
        self.metric = metric;
        if self.excellon.has_format {
            return;
        }
        let (mantissa, integer) = match (metric, defaults) {
            (true, Some(d)) => (d.mm_mantissa_len, d.mm_integer_len),
            (true, None) => (FMT_MANTISSA_MM, FMT_INTEGER_MM),
            (false, Some(d)) => (d.inch_mantissa_len, d.inch_integer_len),
            (false, None) => (FMT_MANTISSA_INCH, FMT_INTEGER_INCH),
        };
        self.fmt_scale = V2::new(mantissa, mantissa);
        self.fmt_len = V2::new(integer + mantissa, integer + mantissa);
    }

    fn structured_comment(&mut self) {
        let rest = self.cur.rest();
        let Some(body) = rest.strip_prefix(b"; #@! ").or_else(|| rest.strip_prefix(b";#@! ")) else { return };
        let mut buffer = body.to_vec();
        if let Some(star) = buffer.iter().position(|&b| b == b'*') {
            buffer.truncate(star);
        }
        buffer.extend_from_slice(b"*%");
        let mut cursor = Cursor::single(buffer);
        let first = cursor.take();
        let second = cursor.take();
        if (first, second) == (b'T', b'F') {
            let attribute = Attribute::parse(&mut cursor, false);
            if attribute.is_file_function() {
                self.img.drill_comment_function = Some(FileFunction::new(&attribute));
            }
        }
    }

    fn execute_header_and_m_command(&mut self) -> bool {
        self.structured_comment();
        let found = HEADER_COMMANDS.iter().find(|(name, _)| self.cur.rest().starts_with(name.as_bytes())).copied();
        let Some((name, command)) = found else {
            let text = String::from_utf8_lossy(self.cur.rest()).into_owned();
            self.message(format!("Unknown Excellon command <{text}>"));
            self.cur.skip_to_end();
            return false;
        };
        self.cur.advance_by(name.len());
        match command {
            HeaderCommand::Skip => {}
            HeaderCommand::End | HeaderCommand::EndFile => {
                if self.excellon.route_mode_on {
                    self.finish_route_command();
                }
            }
            HeaderCommand::Header => self.excellon.program = false,
            HeaderCommand::EndHeader => self.excellon.program = true,
            HeaderCommand::FormatAltium => self.read_file_format(),
            HeaderCommand::Metric => self.select_units(true, None),
            HeaderCommand::ImperialHeader | HeaderCommand::MetricHeader => {
                self.select_units(command == HeaderCommand::MetricHeader, None);
                if self.cur.peek() == b',' {
                    self.cur.advance();
                    self.no_trailing_zeros = self.cur.peek() != b'T';
                }
            }
            HeaderCommand::Imperial => self.select_units(false, None),
            HeaderCommand::IncrementalHeader => {
                if self.cur.peek() != b',' {
                    self.message("ICI command has no parameter".to_string());
                } else {
                    self.cur.advance();
                    if self.cur.starts_with_ignore_case("OFF") {
                        self.relative = false;
                    } else if self.cur.starts_with_ignore_case("ON") {
                        self.relative = true;
                    } else {
                        self.message("ICI command has incorrect parameter".to_string());
                    }
                }
            }
            HeaderCommand::ToolInformation => {
                self.read_tool_information();
            }
            HeaderCommand::ToolDown => {
                let positions = &mut self.excellon.route_positions;
                if positions.len() > 1 {
                    let keep = positions.len() - 1;
                    positions.drain(..keep);
                }
            }
            HeaderCommand::ToolUp => self.finish_route_command(),
            HeaderCommand::Message
            | HeaderCommand::LongMessage
            | HeaderCommand::BeginPattern
            | HeaderCommand::EndPattern
            | HeaderCommand::CannedText
            | HeaderCommand::DetectBroken
            | HeaderCommand::ToolChangeStop
            | HeaderCommand::AutomaticSpeed
            | HeaderCommand::AxisVersion
            | HeaderCommand::ResetCommand
            | HeaderCommand::AutomaticToolChange
            | HeaderCommand::Format
            | HeaderCommand::HeaderSkip => {}
        }
        self.cur.skip_to_end();
        true
    }

    fn read_file_format(&mut self) {
        if self.cur.peek() != b'=' {
            return;
        }
        self.cur.advance();
        if !self.cur.peek().is_ascii_digit() {
            return;
        }
        let characteristic = (self.cur.take() - b'0') as i32;
        if self.cur.peek() != b':' {
            return;
        }
        self.cur.advance();
        if !self.cur.peek().is_ascii_digit() {
            return;
        }
        let mantissa = (self.cur.peek() - b'0') as i32;
        self.excellon.has_format = true;
        self.fmt_len = V2::new(characteristic + mantissa, characteristic + mantissa);
        self.fmt_scale = V2::new(mantissa, mantissa);
    }

    fn read_tool_information(&mut self) -> bool {
        if self.cur.peek() == b'T' {
            self.cur.advance();
        }
        let number = self.cur.read_int(false);
        while matches!(self.cur.peek(), b'F' | b'S') {
            self.cur.advance();
            self.cur.read_int(false);
        }
        if self.cur.peek() == 0 {
            self.message("Tool definition shape not found".to_string());
        } else if self.cur.peek() != b'C' {
            self.message(format!("Tool definition '{}' not supported", self.cur.peek() as char));
        }
        if self.cur.peek() != 0 {
            self.cur.advance();
        }
        let diameter = self.cur.read_double(false);
        self.img.has_dcode = true;
        let mut conv_scale = IU_PER_MM * 25.4;
        if self.metric {
            conv_scale /= 25.4;
        }
        let size = kiround(diameter * conv_scale);
        let aperture = self.aperture_or_create(number.wrapping_add(FIRST_DCODE));
        aperture.size = V2::new(size, size);
        aperture.kind = ApertureKind::Circle;
        aperture.defined = true;
        true
    }

    fn select_tool(&mut self) -> bool {
        let start_text: Vec<u8> = self.cur.rest().to_vec();
        let tool_id = self.code_number();
        if tool_id >= 0 {
            let dcode_id = tool_id.wrapping_add(FIRST_DCODE);
            self.current_tool = dcode_id;
            if !self.img.apertures.contains_key(&dcode_id) && tool_id > 0 {
                let after = self.cur.rest().to_vec();
                let consumed = start_text.len() - after.len();
                self.cur.rewind(consumed);
                self.read_tool_information();
            }
            self.aperture_or_create(dcode_id).in_use = true;
        }
        self.cur.skip_to_end();
        tool_id >= 0
    }

    fn execute_repeat_command(&mut self) -> bool {
        let count = self.code_number();
        if count <= 0 {
            return false;
        }
        let start = self.current_pos;
        let saved_relative = self.relative;
        self.relative = true;
        let moved = self.read_xy(true);
        let step = V2::new(moved.x.wrapping_sub(start.x), moved.y.wrapping_sub(start.y));
        self.relative = saved_relative;
        self.current_pos = start;
        let Some(tool) = self.aperture(self.current_tool).cloned() else {
            self.message(format!("Tool {} not defined", self.current_tool));
            return false;
        };
        if !self.may_repeat(u64::from(count.unsigned_abs())) {
            return false;
        }
        for _ in 0..count {
            self.current_pos = V2::new(self.current_pos.x.wrapping_add(step.x), self.current_pos.y.wrapping_add(step.y));
            self.flash_tool(&tool);
        }
        self.previous_pos = self.current_pos;
        true
    }

    fn flash_tool(&mut self, tool: &Aperture) {
        self.fill_flash(tool.kind, tool.number, self.current_pos, tool.size);
        self.step_and_repeat_last();
    }

    fn execute_drill_command(&mut self) -> bool {
        loop {
            match self.cur.peek() {
                b'X' | b'Y' => {
                    self.read_xy(true);
                    if matches!(self.cur.peek(), b'I' | b'J') {
                        self.read_ij();
                    }
                }
                b'G' => {
                    self.previous_pos = self.current_pos;
                    self.execute_excellon_g_command();
                }
                0 => {
                    if self.excellon.route_mode_on {
                        let mode = match self.interpolation {
                            Interpolation::ArcNegative => ROUTE_CW,
                            Interpolation::ArcPositive => ROUTE_CCW,
                            Interpolation::Linear => 0,
                        };
                        let point = if self.last_arc_data == ArcData::Center {
                            RouteCoord { pos: self.current_pos, center: self.ij_pos, radius: 0, mode, arc_data: ArcData::Center }
                        } else {
                            RouteCoord { pos: self.current_pos, center: V2::ZERO, radius: self.arc_radius, mode, arc_data: ArcData::Radius }
                        };
                        self.excellon.route_positions.push(point);
                        return true;
                    }
                    let Some(tool) = self.aperture(self.current_tool).cloned() else {
                        self.message(format!("Tool {} not defined", self.current_tool));
                        return false;
                    };
                    if self.excellon.slot_on {
                        self.fill_line(tool.number, self.previous_pos, self.current_pos, tool.size);
                        self.step_and_repeat_last();
                        self.excellon.slot_on = false;
                    } else {
                        self.flash_tool(&tool);
                    }
                    self.previous_pos = self.current_pos;
                    return true;
                }
                _ => self.cur.advance(),
            }
        }
    }

    fn execute_excellon_g_command(&mut self) -> bool {
        const COMMANDS: [&str; 9] = ["G90", "G91", "G00", "G05", "G85", "G01", "G02", "G03", "G93"];
        let text = String::from_utf8_lossy(self.cur.rest()).into_owned();
        let Some(command) = COMMANDS.iter().find(|name| self.cur.rest().starts_with(name.as_bytes())).copied() else {
            self.message(format!("Unknown Excellon G Code: <{text}>"));
            self.cur.skip_to_end();
            return false;
        };
        self.cur.advance_by(command.len());
        match command {
            "G93" => {
                self.read_xy(true);
                self.offset = self.current_pos;
            }
            "G00" => {
                self.excellon.slot_on = false;
                if self.excellon.route_mode_on {
                    self.finish_route_command();
                }
                self.excellon.route_mode_on = true;
                self.excellon.route_positions.clear();
                self.last_arc_data = ArcData::None;
                self.read_xy(true);
                self.excellon.route_positions.push(RouteCoord { pos: self.current_pos, center: V2::ZERO, radius: 0, mode: 0, arc_data: ArcData::None });
            }
            "G05" => {
                self.excellon.slot_on = false;
                if self.excellon.route_mode_on {
                    self.finish_route_command();
                }
                self.excellon.route_mode_on = false;
                self.excellon.route_positions.clear();
                self.last_arc_data = ArcData::None;
            }
            "G85" => self.excellon.slot_on = true,
            "G01" => {
                self.last_arc_data = ArcData::None;
                self.interpolation = Interpolation::Linear;
                self.read_xy(true);
                self.excellon.route_positions.push(RouteCoord { pos: self.current_pos, center: V2::ZERO, radius: 0, mode: 0, arc_data: ArcData::None });
            }
            "G02" | "G03" => {
                let mode = if command == "G02" { ROUTE_CW } else { ROUTE_CCW };
                self.interpolation = if command == "G02" { Interpolation::ArcNegative } else { Interpolation::ArcPositive };
                self.read_xy(true);
                if matches!(self.cur.peek(), b'I' | b'J') {
                    self.read_ij();
                }
                let point = if self.last_arc_data == ArcData::Center {
                    RouteCoord { pos: self.current_pos, center: self.ij_pos, radius: 0, mode, arc_data: ArcData::Center }
                } else {
                    RouteCoord { pos: self.current_pos, center: V2::ZERO, radius: self.arc_radius, mode, arc_data: ArcData::Radius }
                };
                self.excellon.route_positions.push(point);
            }
            "G90" => self.relative = false,
            _ => self.relative = true,
        }
        true
    }

    fn finish_route_command(&mut self) {
        if !self.excellon.route_mode_on {
            return;
        }
        let Some(tool) = self.aperture(self.current_tool).cloned() else {
            self.message(format!("Unknown tool code {}", self.current_tool));
            return;
        };
        let positions = std::mem::take(&mut self.excellon.route_positions);
        for pair in positions.windows(2) {
            let (previous, current) = (pair[0], pair[1]);
            if current.mode == 0 {
                self.fill_line(tool.number, previous.pos, current.pos, tool.size);
            } else {
                let rotate_ccw = current.mode == ROUTE_CW;
                let mut radius = current.radius;
                let center = if current.arc_data == ArcData::Center {
                    current.center
                } else {
                    compute_center(previous.pos, current.pos, &mut radius, rotate_ccw)
                };
                let relative_center = V2::new(center.x.wrapping_sub(previous.pos.x), center.y.wrapping_sub(previous.pos.y));
                self.fill_arc(tool.number, previous.pos, current.pos, relative_center, tool.size, !rotate_ccw, true);
            }
            self.step_and_repeat_last();
        }
        self.excellon.route_positions.clear();
        self.excellon.route_mode_on = false;
    }
}
