// Port of KiCad 10.0.8 gerbview/rs274x.cpp.

use super::image::{ApertureKind, HoleKind};
use super::macros::Macro;
use super::math::{IU_PER_MM, kiround};
use super::parser::{CommandState, Interpolation, Parser};
use super::x2::{Attribute, FileFunction, NET_COMPONENT, NET_NET, NET_PAD, format_string_from_gerber};
use crate::geom::V2;

const fn code(first: u8, second: u8) -> i32 {
    ((first as i32) << 8) + second as i32
}

const AXIS_SELECT: i32 = code(b'A', b'S');
const FORMAT_STATEMENT: i32 = code(b'F', b'S');
const MIRROR_IMAGE: i32 = code(b'M', b'I');
const MODE_OF_UNITS: i32 = code(b'M', b'O');
const INCH: i32 = code(b'I', b'N');
const MILLIMETER: i32 = code(b'M', b'M');
const OFFSET: i32 = code(b'O', b'F');
const SCALE_FACTOR: i32 = code(b'S', b'F');
const IMAGE_JUSTIFY: i32 = code(b'I', b'J');
const IMAGE_NAME: i32 = code(b'I', b'N');
const IMAGE_OFFSET: i32 = code(b'I', b'O');
const IMAGE_POLARITY: i32 = code(b'I', b'P');
const IMAGE_ROTATION: i32 = code(b'I', b'R');
const AP_DEFINITION: i32 = code(b'A', b'D');
const AP_MACRO: i32 = code(b'A', b'M');
const FILE_ATTRIBUTE: i32 = code(b'T', b'F');
const NET_ATTRIBUTE: i32 = code(b'T', b'O');
const APERTURE_ATTRIBUTE: i32 = code(b'T', b'A');
const REMOVE_ATTRIBUTE: i32 = code(b'T', b'D');
const KNOCKOUT: i32 = code(b'K', b'O');
const STEP_AND_REPEAT: i32 = code(b'S', b'R');
const ROTATE: i32 = code(b'R', b'O');
const LOAD_POLARITY: i32 = code(b'L', b'P');
const LOAD_NAME: i32 = code(b'L', b'N');

impl Parser {
    pub fn read_x_command_id(&mut self) -> i32 {
        if self.cur.peek() == 0 {
            return -1;
        }
        let first = self.cur.take() as i32;
        if self.cur.peek() == 0 {
            return -1;
        }
        let second = self.cur.take() as i32;
        ((first & 0xFF) << 8) + (second & 0xFF)
    }

    pub fn read_rs274x_command(&mut self) -> bool {
        self.cur.advance();
        loop {
            while !self.cur.at_end() {
                match self.cur.peek() {
                    b'%' => {
                        self.cur.advance();
                        self.command_state = CommandState::Idle;
                        return true;
                    }
                    b' ' | b'\r' | b'\n' | b'*' => self.cur.advance(),
                    _ => {
                        let command = self.read_x_command_id();
                        if !self.execute_rs274x_command(command) {
                            return false;
                        }
                    }
                }
            }
            if !self.cur.fgets() {
                return false;
            }
        }
    }

    fn skip_spaces(&mut self) {
        while self.cur.peek() == b' ' {
            self.cur.advance();
        }
    }

    fn read_iu_after(&mut self, conv_scale: f64) -> i32 {
        kiround(self.cur.read_double(true) * conv_scale)
    }

    pub fn execute_rs274x_command(&mut self, command: i32) -> bool {
        let mut ok = true;
        let mut conv_scale = IU_PER_MM * 25.4;
        if self.metric {
            conv_scale /= 25.4;
        }
        match command {
            FORMAT_STATEMENT => ok = self.format_statement(),
            AXIS_SELECT => {
                self.swap_axis = self.cur.starts_with_ignore_case("AYBX");
            }
            MIRROR_IMAGE => {
                self.mirror_a = false;
                self.mirror_b = false;
                while self.cur.peek() != 0 && self.cur.peek() != b'*' {
                    match self.cur.peek() {
                        b'A' => {
                            self.cur.advance();
                            if self.cur.peek() == b'1' {
                                self.mirror_a = true;
                            }
                        }
                        b'B' => {
                            self.cur.advance();
                            if self.cur.peek() == b'1' {
                                self.mirror_b = true;
                            }
                        }
                        _ => self.cur.advance(),
                    }
                }
            }
            MODE_OF_UNITS => {
                let unit = self.read_x_command_id();
                if unit == INCH {
                    self.metric = false;
                } else if unit == MILLIMETER {
                    self.metric = true;
                }
            }
            FILE_ATTRIBUTE => {
                let attribute = Attribute::parse(&mut self.cur, self.streaming);
                if attribute.is_file_function() {
                    self.img.file_function = Some(FileFunction::new(&attribute));
                    self.img.is_x2 = true;
                } else if attribute.is_file_md5() {
                    self.img.md5 = attribute.param(1).to_string();
                } else if attribute.is_file_part() {
                    self.img.part = attribute.param(1).to_string();
                }
            }
            APERTURE_ATTRIBUTE => {
                let attribute = Attribute::parse(&mut self.cur, self.streaming);
                if attribute.name() == ".AperFunction" {
                    self.aperture_function = attribute.param(1).to_string();
                    for index in 2..attribute.params.len() {
                        self.aperture_function.push(',');
                        self.aperture_function.push_str(attribute.param(index));
                    }
                }
            }
            NET_ATTRIBUTE => {
                let attribute = Attribute::parse(&mut self.cur, self.streaming);
                match attribute.name() {
                    ".N" => {
                        self.net_attributes.kind |= NET_NET;
                        self.net_attributes.net_name = format_string_from_gerber(attribute.param(1));
                    }
                    ".C" => {
                        self.net_attributes.kind |= NET_COMPONENT;
                        self.net_attributes.component = format_string_from_gerber(attribute.param(1));
                    }
                    ".P" => {
                        self.net_attributes.kind |= NET_PAD;
                        self.net_attributes.component = format_string_from_gerber(attribute.param(1));
                        self.net_attributes.pad_name = format_string_from_gerber(attribute.param(2));
                        self.net_attributes.pad_pin_function = if attribute.params.len() > 3 { format_string_from_gerber(attribute.param(3)) } else { String::new() };
                    }
                    _ => {}
                }
            }
            REMOVE_ATTRIBUTE => {
                let attribute = Attribute::parse(&mut self.cur, self.streaming);
                let name = attribute.param(0).to_string();
                self.net_attributes.clear_attribute(&name);
                if name.is_empty() || name == ".AperFunction" {
                    self.aperture_function.clear();
                }
            }
            OFFSET => {
                self.offset = V2::ZERO;
                while self.cur.peek() != b'*' && !self.cur.at_end() {
                    match self.cur.peek() {
                        b'A' => {
                            self.cur.advance();
                            self.offset.x = self.read_iu_after(conv_scale);
                        }
                        b'B' => {
                            self.cur.advance();
                            self.offset.y = self.read_iu_after(conv_scale);
                        }
                        _ => self.cur.advance(),
                    }
                }
            }
            SCALE_FACTOR => {
                self.scale = V2::new(1, 1);
                while self.cur.peek() != b'*' && !self.cur.at_end() {
                    match self.cur.peek() {
                        b'A' => {
                            self.cur.advance();
                            self.scale.x = self.cur.read_double(true) as i32;
                        }
                        b'B' => {
                            self.cur.advance();
                            self.scale.y = self.cur.read_double(true) as i32;
                        }
                        _ => self.cur.advance(),
                    }
                }
            }
            IMAGE_OFFSET => {
                self.img.image_offset = V2::ZERO;
                while self.cur.peek() != b'*' && !self.cur.at_end() {
                    match self.cur.peek() {
                        b'A' => {
                            self.cur.advance();
                            self.img.image_offset.x = self.read_iu_after(conv_scale);
                        }
                        b'B' => {
                            self.cur.advance();
                            self.img.image_offset.y = self.read_iu_after(conv_scale);
                        }
                        _ => self.cur.advance(),
                    }
                }
            }
            IMAGE_ROTATION => {
                if self.cur.starts_with_ignore_case("0*") {
                    self.img.image_rotation = 0;
                } else if self.cur.starts_with_ignore_case("90*") {
                    self.img.image_rotation = 90;
                } else if self.cur.starts_with_ignore_case("180*") {
                    self.img.image_rotation = 180;
                } else if self.cur.starts_with_ignore_case("270*") {
                    self.img.image_rotation = 270;
                } else {
                    self.message("RS274X: Command \"IR\" rotation value not allowed".to_string());
                }
            }
            STEP_AND_REPEAT => self.step_and_repeat_command(),
            IMAGE_JUSTIFY => self.image_justify(conv_scale),
            KNOCKOUT => {
                self.interpolation = Interpolation::Linear;
                self.message("RS274X: Command KNOCKOUT ignored by GerbView".to_string());
            }
            ROTATE => {
                self.interpolation = Interpolation::Linear;
                self.local_rotation = self.cur.read_double(true);
            }
            IMAGE_NAME => {
                let mut name = Vec::new();
                while self.cur.peek() != b'*' && !self.cur.at_end() {
                    name.push(self.cur.take());
                }
                self.img.image_name = String::from_utf8_lossy(&name).into_owned();
            }
            LOAD_NAME => {
                while self.cur.peek() != 0 && self.cur.peek() != b'*' {
                    self.cur.advance();
                }
            }
            IMAGE_POLARITY => {
                if self.cur.starts_with_ignore_case("NEG") {
                    self.img.image_negative = true;
                    self.message("IPNEG Gerber command is deprecated since 2012. Skip it".to_string());
                } else {
                    self.img.image_negative = false;
                }
            }
            LOAD_POLARITY => self.layer_negative = self.cur.peek() == b'C',
            AP_MACRO => {
                let mut messages = Vec::new();
                let parsed = Macro::read(&mut self.cur, self.metric, &mut messages);
                for message in messages {
                    self.message(message);
                }
                if let Some(parsed) = parsed
                    && !self.img.macros.iter().any(|existing| existing.name == parsed.name)
                {
                    self.img.macros.push(parsed);
                }
            }
            AP_DEFINITION => ok = self.aperture_definition(conv_scale),
            _ => ok = false,
        }
        if !self.cur.end_of_block() {
            ok = false;
        }
        ok
    }

    fn format_statement(&mut self) -> bool {
        let mut ok = true;
        let (mut x_known, mut y_known) = (false, false);
        while self.cur.peek() != b'*' {
            match self.cur.peek() {
                b' ' => self.cur.advance(),
                option @ (b'D' | b'L') => {
                    if option == b'D' {
                        self.message(format!("RS274X: Invalid GERBER format command 'D' at line {}", self.cur.line_number));
                    }
                    self.no_trailing_zeros = false;
                    self.cur.advance();
                }
                b'T' => {
                    self.no_trailing_zeros = true;
                    self.cur.advance();
                }
                b'A' => {
                    self.relative = false;
                    self.cur.advance();
                }
                b'I' => {
                    self.relative = true;
                    self.cur.advance();
                }
                b'G' | b'N' => {
                    self.cur.advance();
                    self.cur.advance();
                }
                b'M' => {
                    self.cur.advance();
                    if self.cur.peek().is_ascii_digit() {
                        self.cur.advance();
                    }
                }
                axis @ (b'X' | b'Y') => {
                    self.cur.advance();
                    let integer_digits = self.cur.take() as i32 - b'0' as i32;
                    let decimals = self.cur.peek() as i32 - b'0' as i32;
                    if axis == b'X' {
                        x_known = true;
                        self.fmt_scale.x = decimals;
                        self.fmt_len.x = integer_digits + decimals;
                        self.fmt_scale.x = self.fmt_scale.x.clamp(0, 7);
                    } else {
                        y_known = true;
                        self.fmt_scale.y = decimals;
                        self.fmt_len.y = integer_digits + decimals;
                        self.fmt_scale.y = self.fmt_scale.y.clamp(0, 7);
                    }
                    self.cur.advance();
                }
                other => {
                    self.message(format!("Unknown id ({}) in FS command", other as char));
                    self.cur.end_of_block();
                    ok = false;
                    break;
                }
            }
            if self.cur.at_end() {
                break;
            }
        }
        if !x_known || !y_known {
            self.message("RS274X: Format Statement (FS) without X or Y format".to_string());
        }
        ok
    }

    fn step_and_repeat_command(&mut self) {
        self.finish_step_repeat_block();
        self.interpolation = Interpolation::Linear;
        self.step_repeat.step_x = 0.0;
        self.step_repeat.step_y = 0.0;
        self.step_repeat.x_count = 1;
        self.step_repeat.y_count = 1;
        self.step_repeat.metric = self.metric;
        while self.cur.peek() != 0 && self.cur.peek() != b'*' {
            match self.cur.peek() {
                b'I' => {
                    self.cur.advance();
                    self.step_repeat.step_x = self.cur.read_double(true);
                }
                b'J' => {
                    self.cur.advance();
                    self.step_repeat.step_y = self.cur.read_double(true);
                }
                b'X' => {
                    self.cur.advance();
                    self.step_repeat.x_count = self.cur.read_int(true);
                }
                b'Y' => {
                    self.cur.advance();
                    self.step_repeat.y_count = self.cur.read_int(true);
                }
                _ => self.cur.advance(),
            }
        }
        if self.step_repeat.x_count > 1 || self.step_repeat.y_count > 1 {
            self.step_repeat.collecting = true;
            self.step_repeat.start_index = self.img.items.len();
        }
    }

    fn image_justify(&mut self, conv_scale: f64) {
        let (mut center_x, mut center_y) = (false, false);
        let mut offset = V2::ZERO;
        while self.cur.peek() != 0 && self.cur.peek() != b'*' {
            match self.cur.peek() {
                axis @ (b'A' | b'B') => {
                    self.cur.advance();
                    let centered = matches!(self.cur.peek(), b'C' | b'L');
                    if centered {
                        self.cur.advance();
                        if axis == b'A' {
                            center_x = true;
                        } else {
                            center_y = true;
                        }
                    } else {
                        let value = kiround(self.cur.read_double(true) * conv_scale);
                        if axis == b'A' {
                            offset.x = value;
                        } else {
                            offset.y = value;
                        }
                    }
                }
                _ => self.cur.advance(),
            }
        }
        if center_x {
            offset.x = 0;
        }
        if center_y {
            offset.y = 0;
        }
        self.img.image_justify_offset = offset;
    }

    fn next_modifier(&mut self) -> bool {
        self.skip_spaces();
        let found = self.cur.peek() == b'X';
        if found {
            self.cur.advance();
        }
        found
    }

    fn read_aperture_hole(&mut self, number: i32, conv_scale: f64) {
        if self.next_modifier() {
            let drill = self.read_iu_after(conv_scale);
            let aperture = self.aperture_or_create(number);
            aperture.drill = V2::new(drill, drill);
            aperture.hole = HoleKind::Round;
        }
        if self.next_modifier() {
            let drill = self.read_iu_after(conv_scale);
            let aperture = self.aperture_or_create(number);
            aperture.drill.y = drill;
            aperture.hole = HoleKind::Rect;
        }
        self.aperture_or_create(number).defined = true;
    }

    fn aperture_definition(&mut self, conv_scale: f64) -> bool {
        if self.cur.take() != b'D' {
            return false;
        }
        self.img.has_dcode = true;
        let number = self.cur.read_int(true);
        let aperture_function = self.aperture_function.clone();
        self.aperture_or_create(number).function = aperture_function;
        if self.cur.peek_at(1) == b',' {
            let standard = self.cur.take();
            self.cur.advance();
            let size_x = kiround(self.cur.read_double(true) * conv_scale);
            {
                let aperture = self.aperture_or_create(number);
                aperture.size = V2::new(size_x, size_x);
            }
            match standard {
                b'C' => {
                    self.aperture_or_create(number).kind = ApertureKind::Circle;
                    self.read_aperture_hole(number, conv_scale);
                }
                b'O' | b'R' => {
                    self.aperture_or_create(number).kind = if standard == b'O' { ApertureKind::Oval } else { ApertureKind::Rect };
                    if self.next_modifier() {
                        let size_y = self.read_iu_after(conv_scale);
                        self.aperture_or_create(number).size.y = size_y;
                    }
                    self.read_aperture_hole(number, conv_scale);
                }
                b'P' => {
                    self.aperture_or_create(number).kind = ApertureKind::Polygon;
                    if self.next_modifier() {
                        let edges = self.cur.read_int(true);
                        self.aperture_or_create(number).edge_count = edges;
                    }
                    if self.next_modifier() {
                        let rotation = self.cur.read_double(true);
                        self.aperture_or_create(number).rotation = rotation;
                    }
                    self.read_aperture_hole(number, conv_scale);
                }
                _ => {}
            }
            return true;
        }
        let mut name = Vec::new();
        while self.cur.peek() != 0 && self.cur.peek() != b'*' && self.cur.peek() != b',' {
            name.push(self.cur.take());
        }
        let name = String::from_utf8_lossy(&name).into_owned();
        let mut ok = true;
        if self.cur.peek() == b',' {
            self.cur.advance();
            while self.cur.peek() != 0 && self.cur.peek() != b'*' {
                let param = self.cur.read_double(true);
                self.aperture_or_create(number).macro_params.push(param);
                let next = self.cur.peek();
                if !(matches!(next, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c | b'X' | b'x' | b'*')) {
                    self.message(format!("RS274X: aperture macro {name} has invalid template parameters\n"));
                    ok = false;
                    break;
                }
                while matches!(self.cur.peek(), b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c) {
                    self.cur.advance();
                }
                if matches!(self.cur.peek(), b'X' | b'x') {
                    self.cur.advance();
                }
            }
        }
        match self.img.macros.iter().position(|candidate| candidate.name == name) {
            Some(index) => {
                let aperture = self.aperture_or_create(number);
                aperture.kind = ApertureKind::Macro;
                aperture.macro_index = Some(index);
                aperture.defined = true;
            }
            None => {
                self.message(format!("RS274X: aperture macro {name} not found\n"));
                ok = false;
            }
        }
        ok
    }
}
