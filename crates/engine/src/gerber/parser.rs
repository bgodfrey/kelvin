// Port of KiCad 10.0.8 gerbview/readgerb.cpp (LoadGerberFile), gerbview/rs274d.cpp, gerbview/rs274_read_XY_and_IJ_coordinates.cpp and gerbview/gerber_file_image.cpp (StepAndRepeatItem).

use super::cursor::{Cursor, parse_prefix};
use super::excellon::ExcellonState;
use super::image::{Aperture, ApertureKind, DrawItem, FIRST_DCODE, GerberImage, LayerParams, Shape};
use super::math::{add, angle_of, arc_to_segment_count, euclidean_norm, IU_PER_MM, kiround, rotate_point, scale_to_iu, sub};
use super::x2::{NET_COMPONENT, NET_NET, NET_PAD, NetAttributes};
use crate::claimed;
use crate::geom::V2;
use crate::io_error::IoError;

pub const REPEATED_ITEM: usize = 2;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Interpolation {
    Linear,
    ArcNegative,
    ArcPositive,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum ArcData {
    None,
    Center,
    Radius,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum CommandState {
    Idle,
    EndBlock,
    EnterRs274x,
}

pub(super) struct StepRepeat {
    pub step_x: f64,
    pub step_y: f64,
    pub x_count: i32,
    pub y_count: i32,
    pub metric: bool,
    pub collecting: bool,
    pub start_index: usize,
}

pub(super) struct Parser {
    pub img: GerberImage,
    pub cur: Cursor,
    pub streaming: bool,
    pub metric: bool,
    pub relative: bool,
    pub no_trailing_zeros: bool,
    pub fmt_scale: V2,
    pub fmt_len: V2,
    pub interpolation: Interpolation,
    pub current_tool: i32,
    pub last_pen_command: i32,
    pub command_state: CommandState,
    pub current_pos: V2,
    pub previous_pos: V2,
    pub ij_pos: V2,
    pub last_coord_is_ij: bool,
    pub arc_radius: i32,
    pub last_arc_data: ArcData,
    pub arc_360: bool,
    pub arc_command_seen: bool,
    pub polygon_fill: bool,
    pub exposure: bool,
    pub net_attributes: NetAttributes,
    pub aperture_function: String,
    pub layer_negative: bool,
    pub local_rotation: f64,
    pub offset: V2,
    pub scale: V2,
    pub swap_axis: bool,
    pub mirror_a: bool,
    pub mirror_b: bool,
    pub refused: Option<IoError>,
    pub step_repeat: StepRepeat,
    pub excellon: ExcellonState,
}

fn scale_list(index: i32) -> f64 {
    const FACTORS: [f64; 9] = [1000.0, 100.0, 10.0, 1.0, 0.1, 0.01, 0.001, 0.0001, 0.00001];
    let factor = FACTORS[index.clamp(0, 8) as usize];
    factor * IU_PER_MM * 0.0254
}

fn is_number(byte: u8) -> bool {
    byte.is_ascii_digit() || matches!(byte, b'-' | b'+' | b'.')
}

pub fn arc_start_end_center(start: V2, end: V2, relative_center: V2, clockwise: bool, multiquadrant: bool) -> (V2, V2, V2) {
    let mut center;
    if multiquadrant {
        center = add(start, relative_center);
    } else {
        center = relative_center;
        let delta = sub(end, start);
        if delta.x >= 0 && delta.y >= 0 {
            center.x = center.x.wrapping_neg();
        } else if delta.x >= 0 && delta.y < 0 {
        } else if delta.x < 0 && delta.y >= 0 {
            center.x = center.x.wrapping_neg();
            center.y = center.y.wrapping_neg();
        } else {
            center.y = center.y.wrapping_neg();
        }
        if !clockwise {
            center = V2::new(center.x.wrapping_neg(), center.y.wrapping_neg());
        }
        center = add(center, start);
    }
    if clockwise { (start, end, center) } else { (end, start, center) }
}

impl Parser {
    pub fn new(bytes: Vec<u8>) -> Parser {
        let mut img = GerberImage::default();
        img.attributes.push(NetAttributes::default());
        Parser {
            img,
            cur: Cursor::new(bytes),
            streaming: true,
            metric: false,
            relative: false,
            no_trailing_zeros: false,
            fmt_scale: V2::new(4, 4),
            fmt_len: V2::new(7, 7),
            interpolation: Interpolation::Linear,
            current_tool: 0,
            last_pen_command: 0,
            command_state: CommandState::Idle,
            current_pos: V2::ZERO,
            previous_pos: V2::ZERO,
            ij_pos: V2::ZERO,
            last_coord_is_ij: false,
            arc_radius: 0,
            last_arc_data: ArcData::None,
            arc_360: true,
            arc_command_seen: false,
            polygon_fill: false,
            exposure: false,
            net_attributes: NetAttributes::default(),
            aperture_function: String::new(),
            layer_negative: false,
            local_rotation: 0.0,
            offset: V2::ZERO,
            scale: V2::new(1, 1),
            swap_axis: false,
            mirror_a: false,
            mirror_b: false,
            refused: None,
            step_repeat: StepRepeat { step_x: 0.0, step_y: 0.0, x_count: 1, y_count: 1, metric: false, collecting: false, start_index: 0 },
            excellon: ExcellonState::default(),
        }
    }

    pub fn message(&mut self, text: String) {
        self.img.add_message(text);
    }

    pub fn load_gerber(&mut self) {
        while self.cur.fgets() {
            self.cur.purge();
            while !self.cur.at_end() {
                match self.cur.peek() {
                    b' ' | b'\r' | b'\n' => self.cur.advance(),
                    b'*' => {
                        self.command_state = CommandState::EndBlock;
                        self.cur.advance();
                    }
                    b'M' => {
                        self.command_state = CommandState::Idle;
                        self.cur.skip_to_end();
                    }
                    b'G' => {
                        let code = self.code_number();
                        self.execute_g_command(code);
                    }
                    b'D' => {
                        let code = self.code_number();
                        self.execute_dcode_command(code);
                    }
                    b'X' | b'Y' => {
                        self.current_pos = self.read_xy(false);
                        if self.cur.peek() == b'*' {
                            self.execute_dcode_command(self.last_pen_command);
                        }
                    }
                    b'I' | b'J' => {
                        self.ij_pos = self.read_ij();
                        if self.cur.peek() == b'*' {
                            self.execute_dcode_command(self.last_pen_command);
                        }
                    }
                    b'%' => {
                        if self.command_state != CommandState::EnterRs274x {
                            self.command_state = CommandState::EnterRs274x;
                            self.read_rs274x_command();
                        } else {
                            self.message("Expected RS274X Command".to_string());
                            self.command_state = CommandState::Idle;
                            self.cur.advance();
                        }
                    }
                    other => {
                        let shown = if other < 32 { '?' } else { other as char };
                        self.message(format!("Unexpected char 0x{other:02X} ({shown})"));
                        self.cur.advance();
                    }
                }
            }
        }
        self.finish_step_repeat_block();
    }

    pub fn code_number(&mut self) -> i32 {
        let rest = self.cur.rest();
        let mut index = 1;
        while index < rest.len() && matches!(rest[index], b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c) {
            index += 1;
        }
        let negative = index < rest.len() && rest[index] == b'-';
        if index < rest.len() && matches!(rest[index], b'-' | b'+') {
            index += 1;
        }
        let digits_start = index;
        let mut value: i64 = 0;
        while index < rest.len() && rest[index].is_ascii_digit() {
            value = value.saturating_mul(10).saturating_add((rest[index] - b'0') as i64);
            index += 1;
        }
        let advance = if index == digits_start { 1 } else { index };
        self.cur.advance_by(advance);
        let value = if negative { -value } else { value };
        if index == digits_start || value >= i32::MAX as i64 || value < i32::MIN as i64 { 0 } else { value as i32 }
    }

    fn read_coordinate_number(&mut self) -> (String, bool, i32) {
        let mut line = String::new();
        let mut has_point = false;
        let mut digits = 0;
        while is_number(self.cur.peek()) {
            let byte = self.cur.take();
            if byte == b'.' {
                has_point = true;
            }
            if byte.is_ascii_digit() {
                digits += 1;
            }
            line.push(byte as char);
        }
        (line, has_point, digits)
    }

    fn read_coordinate(&mut self, is_float: &mut bool, excellon: bool) -> (u8, i32) {
        let mut decimal_scale = 1.0;
        let type_coord = self.cur.take();
        let (line, has_point, digits) = self.read_coordinate_number();
        if has_point {
            *is_float = true;
        }
        let value = parse_prefix(line.as_bytes());
        let current_coord = if *is_float {
            scale_to_iu(value, self.metric)
        } else {
            let is_x = matches!(type_coord, b'X' | b'I');
            let fmt_scale = if is_x { self.fmt_scale.x } else { self.fmt_scale.y };
            if self.no_trailing_zeros {
                let digit_count = if is_x { self.fmt_len.x } else { self.fmt_len.y };
                if digits < digit_count || (excellon && digits > digit_count) {
                    decimal_scale = 10f64.powi(digit_count - digits);
                }
            }
            let mut real_scale = scale_list(fmt_scale);
            if self.metric {
                real_scale /= 25.4;
            }
            kiround(value * real_scale * decimal_scale)
        };
        (type_coord, current_coord)
    }

    pub fn read_xy(&mut self, excellon: bool) -> V2 {
        let mut pos = V2::ZERO;
        let mut is_float = false;
        if !self.relative {
            pos = self.current_pos;
        }
        while matches!(self.cur.peek(), b'X' | b'Y' | b'A') {
            let (type_coord, current_coord) = self.read_coordinate(&mut is_float, excellon);
            match type_coord {
                b'X' => pos.x = current_coord,
                b'Y' => pos.y = current_coord,
                _ => {
                    self.arc_radius = current_coord;
                    self.last_arc_data = ArcData::Radius;
                }
            }
        }
        if self.relative {
            pos = add(pos, self.current_pos);
        }
        self.current_pos = pos;
        pos
    }

    pub fn read_ij(&mut self) -> V2 {
        let mut pos = V2::ZERO;
        let mut is_float = false;
        while matches!(self.cur.peek(), b'I' | b'J') {
            let (type_coord, current_coord) = self.read_coordinate(&mut is_float, false);
            if type_coord == b'I' {
                pos.x = current_coord;
            } else {
                pos.y = current_coord;
            }
        }
        self.ij_pos = pos;
        self.last_arc_data = ArcData::Center;
        self.last_coord_is_ij = true;
        pos
    }

    pub fn aperture(&self, number: i32) -> Option<&Aperture> {
        self.img.apertures.get(&number)
    }

    pub fn aperture_or_create(&mut self, number: i32) -> &mut Aperture {
        self.img.apertures.entry(number).or_insert_with(|| Aperture::new(number))
    }

    fn layer_params_index(&mut self) -> u32 {
        let current = LayerParams {
            swap_axis: self.swap_axis,
            mirror_a: self.mirror_a,
            mirror_b: self.mirror_b,
            scale: self.scale,
            offset: self.offset,
            rotation: self.local_rotation,
        };
        if self.img.layer_params.last() != Some(&current) {
            self.img.layer_params.push(current);
        }
        (self.img.layer_params.len() - 1) as u32
    }

    fn attributes_index(&mut self) -> u32 {
        if self.img.attributes.last() != Some(&self.net_attributes) {
            self.img.attributes.push(self.net_attributes.clone());
        }
        let index = self.img.attributes.len() - 1;
        let kind = self.net_attributes.kind;
        if kind & (NET_COMPONENT | NET_PAD) != 0 {
            self.img.components.insert(self.net_attributes.component.clone());
        }
        if kind & NET_NET != 0 {
            self.img.net_names.insert(self.net_attributes.net_name.clone());
        }
        index as u32
    }

    pub fn push_item(&mut self, shape: Shape, size: V2, dcode: i32, with_attributes: bool) -> usize {
        let layer_params = self.layer_params_index();
        let attributes = if with_attributes { self.attributes_index() } else { 0 };
        self.img.items.push(DrawItem { shape, size, dcode, clear: self.layer_negative, layer_params, attributes, aperture_function: String::new() });
        self.img.items.len() - 1
    }

    pub fn may_repeat(&mut self, count: u64) -> bool {
        if self.refused.is_none() {
            self.refused = claimed::check("The number of repeated items", self.img.items.len() as u64 + count, REPEATED_ITEM, 0).err();
        }
        self.refused.is_none()
    }

    fn repeats(&self) -> u64 {
        u64::from(self.step_repeat.x_count.max(0).unsigned_abs()) * u64::from(self.step_repeat.y_count.max(0).unsigned_abs())
    }

    pub fn step_and_repeat_last(&mut self) {
        if self.step_repeat.collecting || (self.step_repeat.x_count < 2 && self.step_repeat.y_count < 2) {
            return;
        }
        if !self.may_repeat(self.repeats()) {
            return;
        }
        let template = self.img.items.last().expect("an item was just added").clone();
        for ii in 0..self.step_repeat.x_count {
            for jj in 0..self.step_repeat.y_count {
                if ii == 0 && jj == 0 {
                    continue;
                }
                let mut duplicate = template.clone();
                duplicate.shape.translate(V2::new(
                    scale_to_iu(ii as f64 * self.step_repeat.step_x, self.step_repeat.metric),
                    scale_to_iu(jj as f64 * self.step_repeat.step_y, self.step_repeat.metric),
                ));
                self.img.items.push(duplicate);
            }
        }
    }

    pub fn finish_step_repeat_block(&mut self) {
        if !self.step_repeat.collecting {
            return;
        }
        self.step_repeat.collecting = false;
        if self.step_repeat.x_count < 2 && self.step_repeat.y_count < 2 {
            return;
        }
        let start = self.step_repeat.start_index;
        if self.img.items.len() <= start {
            return;
        }
        if !self.may_repeat(self.repeats().saturating_mul((self.img.items.len() - start) as u64)) {
            return;
        }
        let block: Vec<DrawItem> = self.img.items[start..].to_vec();
        for ii in 0..self.step_repeat.x_count {
            for jj in 0..self.step_repeat.y_count {
                if ii == 0 && jj == 0 {
                    continue;
                }
                let by = V2::new(
                    scale_to_iu(ii as f64 * self.step_repeat.step_x, self.step_repeat.metric),
                    scale_to_iu(jj as f64 * self.step_repeat.step_y, self.step_repeat.metric),
                );
                for item in &block {
                    let mut duplicate = item.clone();
                    duplicate.shape.translate(by);
                    self.img.items.push(duplicate);
                }
            }
        }
    }

    pub fn fill_flash(&mut self, aperture: ApertureKind, dcode: i32, position: V2, size: V2) {
        let mut size = size;
        if aperture == ApertureKind::Circle {
            size.y = size.x;
        }
        self.push_item(Shape::Flash { position }, size, dcode, true);
    }

    pub fn fill_line(&mut self, dcode: i32, start: V2, end: V2, size: V2) {
        self.push_item(Shape::Line { start, end }, size, dcode, true);
    }

    pub fn fill_arc(&mut self, dcode: i32, start: V2, end: V2, relative_center: V2, size: V2, clockwise: bool, multiquadrant: bool) {
        let (arc_start, arc_end, center) = arc_start_end_center(start, end, relative_center, clockwise, multiquadrant);
        self.push_item(Shape::Arc { start: arc_start, end: arc_end, center }, size, dcode, true);
    }

    fn fill_arc_polygon(&mut self, index: usize, start: V2, end: V2, relative_center: V2, clockwise: bool, multiquadrant: bool) {
        let (dummy_start, dummy_end, center) = arc_start_end_center(start, end, relative_center, clockwise, multiquadrant);
        let attributes = self.attributes_index();
        let relative_start = sub(dummy_start, center);
        let relative_end = sub(dummy_end, center);
        let start_angle = angle_of(relative_start.x as f64, relative_start.y as f64);
        let mut end_angle = angle_of(relative_end.x as f64, relative_end.y as f64);
        if start_angle >= end_angle {
            end_angle += 360.0;
        }
        let arc_angle = start_angle - end_angle;
        let approximation_error = 500;
        let radius = euclidean_norm(sub(start, relative_center));
        let count = arc_to_segment_count(radius, approximation_error, arc_angle);
        let increment = arc_angle.abs() / count as f64;
        let item = &mut self.img.items[index];
        item.attributes = attributes;
        let Shape::Region { outline } = &mut item.shape else { return };
        for ii in 0..=count {
            let rotation = if clockwise { increment * ii as f64 } else { increment * (count - ii) as f64 };
            let point = if ii < count {
                rotate_point(relative_start, -rotation)
            } else if clockwise {
                relative_end
            } else {
                relative_start
            };
            outline.push(add(point, center));
        }
    }

    pub fn execute_g_command(&mut self, code: i32) -> bool {
        match code {
            55 => {}
            1 => self.interpolation = Interpolation::Linear,
            2 => self.interpolation = Interpolation::ArcNegative,
            3 => self.interpolation = Interpolation::ArcPositive,
            4 => {
                if self.cur.rest().starts_with(b" #@! ") {
                    self.cur.advance_by(5);
                    let mut buffer = Vec::new();
                    while self.cur.peek() != 0 && self.cur.peek() != b'*' {
                        buffer.push(self.cur.take());
                    }
                    buffer.extend_from_slice(b"*%");
                    self.execute_standalone(buffer);
                }
                self.cur.end_of_block();
            }
            54 => {
                let tool = self.code_number();
                if tool < FIRST_DCODE {
                    return false;
                }
                self.current_tool = tool;
                if let Some(aperture) = self.img.apertures.get_mut(&tool) {
                    aperture.in_use = true;
                }
            }
            70 => self.metric = false,
            71 => self.metric = true,
            74 => {
                self.arc_360 = false;
                self.interpolation = Interpolation::Linear;
                self.arc_command_seen = true;
            }
            75 => {
                self.arc_360 = true;
                self.arc_command_seen = true;
            }
            90 => self.relative = false,
            91 => self.relative = true,
            36 => {
                self.polygon_fill = true;
                self.exposure = false;
            }
            37 => {
                if self.exposure
                    && let Some(item) = self.img.items.last_mut()
                {
                    if let Shape::Region { outline } = &mut item.shape
                        && let Some(first) = outline.first().copied()
                    {
                        outline.push(first);
                    }
                    self.step_and_repeat_last();
                }
                self.exposure = false;
                self.polygon_fill = false;
                self.interpolation = Interpolation::Linear;
            }
            other => {
                self.message(format!("G{other:02} command not handled"));
                return false;
            }
        }
        true
    }

    fn execute_standalone(&mut self, buffer: Vec<u8>) {
        let saved = std::mem::replace(&mut self.cur, Cursor::single(buffer));
        let saved_streaming = std::mem::replace(&mut self.streaming, false);
        let code = self.read_x_command_id();
        self.execute_rs274x_command(code);
        self.cur = saved;
        self.streaming = saved_streaming;
    }

    pub fn execute_dcode_command(&mut self, command: i32) -> bool {
        if command >= FIRST_DCODE {
            self.current_tool = command;
            match self.img.apertures.get_mut(&command) {
                Some(aperture) => aperture.in_use = true,
                None => self.img.has_missing_dcode = true,
            }
            return true;
        }
        self.last_pen_command = command;
        if self.polygon_fill {
            match command {
                1 => {
                    if !self.exposure {
                        self.exposure = true;
                        let index = self.push_item(Shape::Region { outline: Vec::new() }, V2::ZERO, 0, true);
                        self.img.items[index].aperture_function = self.aperture_function.clone();
                    }
                    let index = self.img.items.len() - 1;
                    match self.interpolation {
                        Interpolation::ArcNegative | Interpolation::ArcPositive => {
                            if !self.arc_command_seen {
                                self.message("Invalid Gerber file: missing G74 or G75 arc command".to_string());
                                self.arc_command_seen = true;
                            }
                            let clockwise = self.interpolation == Interpolation::ArcPositive;
                            self.fill_arc_polygon(index, self.previous_pos, self.current_pos, self.ij_pos, clockwise, self.arc_360);
                        }
                        Interpolation::Linear => {
                            let (previous, current) = (self.previous_pos, self.current_pos);
                            if let Shape::Region { outline } = &mut self.img.items[index].shape {
                                if outline.is_empty() {
                                    outline.push(previous);
                                }
                                outline.push(current);
                            }
                        }
                    }
                    self.previous_pos = self.current_pos;
                }
                2 => {
                    if self.exposure && !self.img.items.is_empty() {
                        if let Some(Shape::Region { outline }) = self.img.items.last_mut().map(|item| &mut item.shape)
                            && let Some(first) = outline.first().copied()
                        {
                            outline.push(first);
                        }
                        self.step_and_repeat_last();
                    }
                    self.exposure = false;
                    self.previous_pos = self.current_pos;
                }
                _ => return false,
            }
            return true;
        }
        let (mut size, mut dcode, mut kind) = (V2::new(15, 15), 0, ApertureKind::Circle);
        if (command == 1 || command == 3) && let Some(tool) = self.aperture(self.current_tool) {
            (size, dcode, kind) = (tool.size, tool.number, tool.kind);
        }
        match command {
            1 => {
                self.exposure = true;
                match self.interpolation {
                    Interpolation::Linear => {
                        self.fill_line(dcode, self.previous_pos, self.current_pos, size);
                        self.step_and_repeat_last();
                    }
                    Interpolation::ArcNegative | Interpolation::ArcPositive => {
                        if self.last_coord_is_ij {
                            let clockwise = self.interpolation == Interpolation::ArcPositive;
                            self.fill_arc(dcode, self.previous_pos, self.current_pos, self.ij_pos, size, clockwise, self.arc_360);
                            self.last_coord_is_ij = false;
                        } else {
                            self.fill_line(dcode, self.previous_pos, self.current_pos, size);
                        }
                        self.step_and_repeat_last();
                    }
                }
                self.previous_pos = self.current_pos;
            }
            2 => {
                self.exposure = false;
                self.previous_pos = self.current_pos;
            }
            3 => {
                self.fill_flash(kind, dcode, self.current_pos, size);
                self.step_and_repeat_last();
                self.previous_pos = self.current_pos;
            }
            _ => return false,
        }
        true
    }
}
