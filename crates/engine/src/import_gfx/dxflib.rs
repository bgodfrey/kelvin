// Port of KiCad 10.0.8 thirdparty/dxflib_qcad/dl_dxf.cpp (the reader: in, readDxfGroups, getStrippedLine, processDXFGroup and
// the add... functions that build an entity from its group codes) and dl_dxf.h (the value conversions), dl_entities.h and
// dl_creationadapter.h (the entity data and the callbacks).

use std::collections::BTreeMap;

pub const DL_DXF_MAXLINE: usize = 1024;
pub const DL_DXF_MAXGROUPCODE: i32 = 1100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectType {
    Unknown,
    Setting,
    Layer,
    Linetype,
    Block,
    EndBlk,
    Style,
    Point,
    Line,
    XLine,
    Ray,
    Polyline,
    LwPolyline,
    Vertex,
    Spline,
    Arc,
    Circle,
    Ellipse,
    Insert,
    Text,
    MText,
    ArcAlignedText,
    Attrib,
    Dimension,
    Leader,
    Hatch,
    Image,
    ImageDef,
    Trace,
    Face3d,
    Solid,
    SeqEnd,
    XRecord,
    Dictionary,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Attributes {
    pub layer: String,
    pub color: i32,
    pub color24: i32,
    pub width: i32,
    pub linetype: String,
    pub handle: i32,
}

impl Default for Attributes {
    fn default() -> Attributes {
        Attributes { layer: "0".to_string(), color: 0, color24: -1, width: 0, linetype: "BYLAYER".to_string(), handle: -1 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Extrusion {
    pub direction: [f64; 3],
    pub elevation: f64,
}

impl Default for Extrusion {
    fn default() -> Extrusion {
        Extrusion { direction: [0.0, 0.0, 1.0], elevation: 0.0 }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct StyleData {
    pub name: String,
    pub flags: i32,
    pub fixed_text_height: f64,
    pub width_factor: f64,
    pub oblique_angle: f64,
    pub text_generation_flags: i32,
    pub last_height_used: f64,
    pub primary_font_file: String,
    pub big_font_file: String,
    pub bold: bool,
    pub italic: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointData {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub thickness: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LineData {
    pub x1: f64,
    pub y1: f64,
    pub z1: f64,
    pub x2: f64,
    pub y2: f64,
    pub z2: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PolylineData {
    pub number: i32,
    pub m: i32,
    pub n: i32,
    pub flags: i32,
    pub elevation: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VertexData {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub bulge: f64,
    pub start_width: f64,
    pub end_width: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SplineData {
    pub degree: i32,
    pub n_knots: i32,
    pub n_control: i32,
    pub n_fit: i32,
    pub flags: i32,
    pub tangent_start: [f64; 3],
    pub tangent_end: [f64; 3],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ControlPointData {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub w: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArcData {
    pub cx: f64,
    pub cy: f64,
    pub cz: f64,
    pub radius: f64,
    pub angle1: f64,
    pub angle2: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CircleData {
    pub cx: f64,
    pub cy: f64,
    pub cz: f64,
    pub radius: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EllipseData {
    pub cx: f64,
    pub cy: f64,
    pub cz: f64,
    pub mx: f64,
    pub my: f64,
    pub mz: f64,
    pub ratio: f64,
    pub angle1: f64,
    pub angle2: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct InsertData {
    pub name: String,
    pub ipx: f64,
    pub ipy: f64,
    pub ipz: f64,
    pub sx: f64,
    pub sy: f64,
    pub sz: f64,
    pub angle: f64,
    pub cols: i32,
    pub rows: i32,
    pub col_spacing: f64,
    pub row_spacing: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextData {
    pub ipx: f64,
    pub ipy: f64,
    pub ipz: f64,
    pub apx: f64,
    pub apy: f64,
    pub apz: f64,
    pub height: f64,
    pub x_scale: f64,
    pub text_generation_flags: i32,
    pub h_justification: i32,
    pub v_justification: i32,
    pub text: String,
    pub style: String,
    pub angle: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MTextData {
    pub ipx: f64,
    pub ipy: f64,
    pub ipz: f64,
    pub dirx: f64,
    pub diry: f64,
    pub dirz: f64,
    pub height: f64,
    pub width: f64,
    pub attachment_point: i32,
    pub drawing_direction: i32,
    pub line_spacing_style: i32,
    pub line_spacing_factor: f64,
    pub text: String,
    pub style: String,
    pub angle: f64,
}

pub trait Creation {
    fn set_attributes(&mut self, _attributes: &Attributes) {}
    fn set_extrusion(&mut self, _extrusion: Extrusion) {}
    fn set_variable_int(&mut self, _key: &str, _value: i32, _code: i32) {}
    fn set_variable_string(&mut self, _key: &str, _value: &str, _code: i32) {}
    fn add_layer(&mut self, _name: &str, _flags: i32) {}
    fn add_block(&mut self, _name: &str, _flags: i32, _bpx: f64, _bpy: f64, _bpz: f64) {}
    fn end_block(&mut self) {}
    fn add_text_style(&mut self, _data: &StyleData) {}
    fn add_point(&mut self, _data: &PointData) {}
    fn add_line(&mut self, _data: &LineData) {}
    fn add_polyline(&mut self, _data: &PolylineData) {}
    fn add_vertex(&mut self, _data: &VertexData) {}
    fn add_spline(&mut self, _data: &SplineData) {}
    fn add_control_point(&mut self, _data: &ControlPointData) {}
    fn add_fit_point(&mut self, _x: f64, _y: f64, _z: f64) {}
    fn add_knot(&mut self, _k: f64) {}
    fn add_arc(&mut self, _data: &ArcData) {}
    fn add_circle(&mut self, _data: &CircleData) {}
    fn add_ellipse(&mut self, _data: &EllipseData) {}
    fn add_insert(&mut self, _data: &InsertData) {}
    fn add_text(&mut self, _data: &TextData) {}
    fn add_mtext(&mut self, _data: &MTextData) {}
    fn add_mtext_chunk(&mut self, _text: &str) {}
    fn end_entity(&mut self) {}
}

struct Cursor<'a> {
    data: &'a [u8],
    position: usize,
    eof: bool,
}

impl Cursor<'_> {
    fn fgets(&mut self, size: usize) -> Option<&[u8]> {
        if self.position >= self.data.len() {
            self.eof = true;
            return None;
        }
        let start = self.position;
        let limit = (start + size - 1).min(self.data.len());
        let mut end = start;
        let mut newline = false;
        while end < limit {
            let byte = self.data[end];
            end += 1;
            if byte == b'\n' {
                newline = true;
                break;
            }
        }
        if !newline && end == self.data.len() && end - start < size - 1 {
            self.eof = true;
        }
        self.position = end;
        Some(&self.data[start..end])
    }

    fn stripped_line(&mut self, line: &mut Vec<u8>, strip_space: bool) -> bool {
        if self.eof {
            line.clear();
            return false;
        }
        if let Some(read) = self.fgets(DL_DXF_MAXLINE) && !read.is_empty() {
            let mut text = read.to_vec();
            if let Some(nul) = text.iter().position(|&byte| byte == 0) {
                text.truncate(nul);
            }
            let mut last = text.len();
            while last > 0 && (text[last - 1] == 10 || text[last - 1] == 13 || (strip_space && (text[last - 1] == b' ' || text[last - 1] == b'\t'))) {
                last -= 1;
            }
            text.truncate(last);
            let mut first = 0;
            if strip_space {
                while first < text.len() && (text[first] == b' ' || text[first] == b'\t') {
                    first += 1;
                }
            }
            *line = text[first..].to_vec();
        }
        true
    }
}

pub fn to_int(value: &str) -> i32 {
    let bytes = value.as_bytes();
    let mut index = 0;
    while index < bytes.len() && (bytes[index] == b' ' || (9..=13).contains(&bytes[index])) {
        index += 1;
    }
    let mut negative = false;
    if index < bytes.len() && (bytes[index] == b'+' || bytes[index] == b'-') {
        negative = bytes[index] == b'-';
        index += 1;
    }
    let mut result: i64 = 0;
    while index < bytes.len() && bytes[index].is_ascii_digit() {
        result = (result * 10 + i64::from(bytes[index] - b'0')).min(i64::from(i32::MAX) + 1);
        index += 1;
    }
    let result = if negative { -result } else { result };
    result.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

pub fn to_int16(value: &str) -> i32 {
    let trimmed = value.trim_start_matches([' ', '\t', '\n', '\x0b', '\x0c', '\r']);
    let (negative, digits) = match trimmed.as_bytes().first() {
        Some(b'-') => (true, &trimmed[1..]),
        Some(b'+') => (false, &trimmed[1..]),
        _ => (false, trimmed),
    };
    let digits = digits.strip_prefix("0x").or_else(|| digits.strip_prefix("0X")).unwrap_or(digits);
    let mut result: i64 = 0;
    for character in digits.chars() {
        let Some(digit) = character.to_digit(16) else { break };
        result = (result * 16 + i64::from(digit)).min(i64::from(i32::MAX) + 1);
    }
    let result = if negative { -result } else { result };
    result.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

pub fn to_real(value: &str) -> f64 {
    let text = value.replace(',', ".");
    let bytes = text.trim_start().as_bytes();
    let mut end = 0;
    if end < bytes.len() && (bytes[end] == b'+' || bytes[end] == b'-') {
        end += 1;
    }
    let digits_start = end;
    while end < bytes.len() && bytes[end].is_ascii_digit() {
        end += 1;
    }
    let mut digit_count = end - digits_start;
    if end < bytes.len() && bytes[end] == b'.' {
        end += 1;
        let fraction_start = end;
        while end < bytes.len() && bytes[end].is_ascii_digit() {
            end += 1;
        }
        digit_count += end - fraction_start;
    }
    if digit_count == 0 {
        return 0.0;
    }
    let mantissa_end = end;
    if end < bytes.len() && (bytes[end] == b'e' || bytes[end] == b'E') {
        let mut exponent_end = end + 1;
        if exponent_end < bytes.len() && (bytes[exponent_end] == b'+' || bytes[exponent_end] == b'-') {
            exponent_end += 1;
        }
        let exponent_digits = exponent_end;
        while exponent_end < bytes.len() && bytes[exponent_end].is_ascii_digit() {
            exponent_end += 1;
        }
        end = if exponent_end > exponent_digits { exponent_end } else { mantissa_end };
    }
    std::str::from_utf8(&bytes[..end]).ok().and_then(|number| number.parse::<f64>().ok()).unwrap_or(0.0)
}

pub fn get_lib_version(value: &str) -> i32 {
    let dots: Vec<usize> = value.char_indices().filter(|(_, character)| *character == '.').map(|(index, _)| index).take(3).collect();
    if dots.len() < 2 {
        return 0;
    }
    let number = |text: &str| to_int(text);
    let first = number(&value[..dots[0]]);
    let second = number(&value[dots[0] + 1..dots[1]]);
    let third_end = dots.get(2).copied().unwrap_or(value.len());
    let third = number(&value[dots[1] + 1..third_end]);
    let fourth = if dots.len() >= 3 { number(&value[dots[2] + 1..]) } else { 0 };
    (first << 24).wrapping_add(second << 16).wrapping_add(third << 8).wrapping_add(fourth)
}

pub struct Reader {
    values: BTreeMap<i32, String>,
    group_code: i32,
    group_value: String,
    current_object_type: ObjectType,
    setting_key: String,
    lib_version: i32,
    attrib: Attributes,
    vertices: Vec<f64>,
    max_vertices: i32,
    vertex_index: i32,
    knots: Vec<f64>,
    max_knots: i32,
    knot_index: i32,
    weights: Vec<f64>,
    weight_index: i32,
    control_points: Vec<f64>,
    max_control_points: i32,
    control_point_index: i32,
    fit_points: Vec<f64>,
    max_fit_points: i32,
    fit_point_index: i32,
}

impl Default for Reader {
    fn default() -> Reader {
        Reader::new()
    }
}

impl Reader {
    pub fn new() -> Reader {
        Reader {
            values: BTreeMap::new(),
            group_code: 0,
            group_value: String::new(),
            current_object_type: ObjectType::Unknown,
            setting_key: String::new(),
            lib_version: 0,
            attrib: Attributes::default(),
            vertices: Vec::new(),
            max_vertices: 0,
            vertex_index: 0,
            knots: Vec::new(),
            max_knots: 0,
            knot_index: 0,
            weights: Vec::new(),
            weight_index: 0,
            control_points: Vec::new(),
            max_control_points: 0,
            control_point_index: 0,
            fit_points: Vec::new(),
            max_fit_points: 0,
            fit_point_index: 0,
        }
    }

    pub fn read<C: Creation>(&mut self, data: &[u8], creation: &mut C) {
        self.current_object_type = ObjectType::Unknown;
        let mut cursor = Cursor { data, position: 0, eof: false };
        let mut code_line = Vec::new();
        let mut value_line = Vec::new();
        loop {
            if cursor.stripped_line(&mut code_line, true) && cursor.stripped_line(&mut value_line, false) {
                self.group_code = to_int(&latin1(&code_line));
                self.group_value = latin1(&value_line);
                let (code, value) = (self.group_code, self.group_value.clone());
                self.process_group(creation, code, &value);
            }
            if cursor.eof {
                break;
            }
        }
    }

    fn has_value(&self, code: i32) -> bool {
        self.values.contains_key(&code)
    }

    fn int_value(&self, code: i32, default: i32) -> i32 {
        self.values.get(&code).map_or(default, |value| to_int(value))
    }

    fn real_value(&self, code: i32, default: f64) -> f64 {
        self.values.get(&code).map_or(default, |value| to_real(value))
    }

    fn string_value(&self, code: i32, default: &str) -> String {
        self.values.get(&code).cloned().unwrap_or_else(|| default.to_string())
    }

    fn process_group<C: Creation>(&mut self, creation: &mut C, group_code: i32, group_value: &str) {
        if group_code == 999 {
            if !group_value.is_empty() && group_value.starts_with("dxflib") {
                self.lib_version = get_lib_version(group_value.get(7..).unwrap_or(""));
            }
        } else if group_code == 0 || group_code == 9 {
            let layer = self.string_value(8, "0");
            let width = if self.has_value(39) && !self.has_value(370) {
                self.int_value(39, -1)
            } else if self.has_value(370) {
                self.int_value(370, -1)
            } else {
                -1
            };
            let color = self.int_value(62, 256);
            let color24 = self.int_value(420, -1);
            let handle = self.values.get(&5).map_or(-1, |value| to_int16(value));
            let linetype = self.string_value(6, "BYLAYER");
            self.attrib = Attributes { layer, color, color24, width, linetype, handle };
            creation.set_attributes(&self.attrib);
            let elevation_code = if self.current_object_type == ObjectType::LwPolyline { 38 } else { 30 };
            creation.set_extrusion(Extrusion {
                direction: [self.real_value(210, 0.0), self.real_value(220, 0.0), self.real_value(230, 1.0)],
                elevation: self.real_value(elevation_code, 0.0),
            });
            self.add_previous(creation);
            self.values.clear();
            self.setting_key.clear();
            let previous = self.current_object_type;
            if group_value.starts_with('$') {
                self.current_object_type = ObjectType::Setting;
                self.setting_key = group_value.to_string();
            } else {
                self.current_object_type = object_type_of(group_value);
            }
            if previous == ObjectType::Vertex && self.current_object_type != ObjectType::Vertex {
                creation.end_entity();
            }
        } else if group_code < DL_DXF_MAXGROUPCODE {
            let mut handled = false;
            match self.current_object_type {
                ObjectType::MText => handled = self.handle_mtext_data(creation),
                ObjectType::LwPolyline => handled = self.handle_lwpolyline_data(),
                ObjectType::Spline => handled = self.handle_spline_data(),
                _ => {}
            }
            if self.current_object_type != ObjectType::XRecord {
                handled = self.handle_xdata();
            }
            if !handled {
                self.values.insert(group_code, group_value.to_string());
            }
        }
    }

    fn add_previous<C: Creation>(&mut self, creation: &mut C) {
        match self.current_object_type {
            ObjectType::Setting => self.add_setting(creation),
            ObjectType::Layer => self.add_layer(creation),
            ObjectType::Block => self.add_block(creation),
            ObjectType::EndBlk => creation.end_block(),
            ObjectType::Style => self.add_text_style(creation),
            ObjectType::Point => {
                let data = PointData { x: self.real_value(10, 0.0), y: self.real_value(20, 0.0), z: self.real_value(30, 0.0), thickness: self.real_value(39, 0.0) };
                creation.add_point(&data);
            }
            ObjectType::Line => {
                let data = LineData {
                    x1: self.real_value(10, 0.0),
                    y1: self.real_value(20, 0.0),
                    z1: self.real_value(30, 0.0),
                    x2: self.real_value(11, 0.0),
                    y2: self.real_value(21, 0.0),
                    z2: self.real_value(31, 0.0),
                };
                creation.add_line(&data);
            }
            ObjectType::Polyline | ObjectType::LwPolyline => self.add_polyline(creation),
            ObjectType::Vertex => self.add_vertex(creation),
            ObjectType::Spline => self.add_spline(creation),
            ObjectType::Arc => {
                let data = ArcData {
                    cx: self.real_value(10, 0.0),
                    cy: self.real_value(20, 0.0),
                    cz: self.real_value(30, 0.0),
                    radius: self.real_value(40, 0.0),
                    angle1: self.real_value(50, 0.0),
                    angle2: self.real_value(51, 0.0),
                };
                creation.add_arc(&data);
            }
            ObjectType::Circle => {
                let data = CircleData { cx: self.real_value(10, 0.0), cy: self.real_value(20, 0.0), cz: self.real_value(30, 0.0), radius: self.real_value(40, 0.0) };
                creation.add_circle(&data);
            }
            ObjectType::Ellipse => {
                let data = EllipseData {
                    cx: self.real_value(10, 0.0),
                    cy: self.real_value(20, 0.0),
                    cz: self.real_value(30, 0.0),
                    mx: self.real_value(11, 0.0),
                    my: self.real_value(21, 0.0),
                    mz: self.real_value(31, 0.0),
                    ratio: self.real_value(40, 1.0),
                    angle1: self.real_value(41, 0.0),
                    angle2: self.real_value(42, 2.0 * std::f64::consts::PI),
                };
                creation.add_ellipse(&data);
            }
            ObjectType::Insert => self.add_insert(creation),
            ObjectType::MText => self.add_mtext(creation),
            ObjectType::Text => self.add_text(creation),
            _ => {}
        }
    }

    fn add_setting<C: Creation>(&mut self, creation: &mut C) {
        let Some((&c, _)) = self.values.iter().next() else { return };
        let key = self.setting_key.clone();
        if (0..=9).contains(&c) {
            let value = self.string_value(c, "");
            creation.set_variable_string(&key, &value, c);
        } else if (60..=99).contains(&c) {
            creation.set_variable_int(&key, self.int_value(c, 0), c);
        } else if c >= 0 && !(10..=59).contains(&c) {
            let value = self.string_value(c, "");
            creation.set_variable_string(&key, &value, c);
        }
    }

    fn add_layer<C: Creation>(&mut self, creation: &mut C) {
        let name = self.string_value(2, "");
        if name.is_empty() {
            return;
        }
        creation.add_layer(&name, self.int_value(70, 0));
    }

    fn add_block<C: Creation>(&mut self, creation: &mut C) {
        let name = self.string_value(2, "");
        if name.is_empty() {
            return;
        }
        creation.add_block(&name, self.int_value(70, 0), self.real_value(10, 0.0), self.real_value(20, 0.0), self.real_value(30, 0.0));
    }

    fn add_text_style<C: Creation>(&mut self, creation: &mut C) {
        let name = self.string_value(2, "");
        if name.is_empty() {
            return;
        }
        let data = StyleData {
            name,
            flags: self.int_value(70, 0),
            fixed_text_height: self.real_value(40, 0.0),
            width_factor: self.real_value(41, 0.0),
            oblique_angle: self.real_value(50, 0.0),
            text_generation_flags: self.int_value(71, 0),
            last_height_used: self.real_value(42, 0.0),
            primary_font_file: self.string_value(3, ""),
            big_font_file: self.string_value(4, ""),
            bold: false,
            italic: false,
        };
        creation.add_text_style(&data);
    }

    fn add_polyline<C: Creation>(&mut self, creation: &mut C) {
        let data = PolylineData { number: self.max_vertices, m: self.int_value(71, 0), n: self.int_value(72, 0), flags: self.int_value(70, 0), elevation: self.real_value(38, 0.0) };
        creation.add_polyline(&data);
        self.max_vertices = self.max_vertices.min(self.vertex_index + 1);
        if self.current_object_type == ObjectType::LwPolyline {
            for index in 0..self.max_vertices.max(0) as usize {
                let vertex = &self.vertices[index * 4..index * 4 + 4];
                let data = VertexData { x: vertex[0], y: vertex[1], z: vertex[2], bulge: vertex[3], start_width: 0.0, end_width: 0.0 };
                creation.add_vertex(&data);
            }
            creation.end_entity();
        }
    }

    fn add_vertex<C: Creation>(&mut self, creation: &mut C) {
        let flags = self.int_value(70, 0);
        if (flags & 128) != 0 && (flags & 64) == 0 {
            return;
        }
        let data = VertexData {
            x: self.real_value(10, 0.0),
            y: self.real_value(20, 0.0),
            z: self.real_value(30, 0.0),
            bulge: self.real_value(42, 0.0),
            start_width: self.real_value(40, 0.0),
            end_width: self.real_value(41, 0.0),
        };
        creation.add_vertex(&data);
    }

    fn add_spline<C: Creation>(&mut self, creation: &mut C) {
        let data = SplineData {
            degree: self.int_value(71, 3),
            n_knots: self.max_knots,
            n_control: self.max_control_points,
            n_fit: self.max_fit_points,
            flags: self.int_value(70, 4),
            tangent_start: [self.real_value(12, 0.0), self.real_value(22, 0.0), self.real_value(32, 0.0)],
            tangent_end: [self.real_value(13, 0.0), self.real_value(23, 0.0), self.real_value(33, 0.0)],
        };
        creation.add_spline(&data);
        for index in 0..self.max_control_points.max(0) as usize {
            let point = &self.control_points[index * 3..index * 3 + 3];
            creation.add_control_point(&ControlPointData { x: point[0], y: point[1], z: point[2], w: self.weights[index] });
        }
        for index in 0..self.max_fit_points.max(0) as usize {
            let point = &self.fit_points[index * 3..index * 3 + 3];
            creation.add_fit_point(point[0], point[1], point[2]);
        }
        for index in 0..self.max_knots.max(0) as usize {
            creation.add_knot(self.knots[index]);
        }
        creation.end_entity();
    }

    fn add_insert<C: Creation>(&mut self, creation: &mut C) {
        let name = self.string_value(2, "");
        if name.is_empty() {
            return;
        }
        let data = InsertData {
            name,
            ipx: self.real_value(10, 0.0),
            ipy: self.real_value(20, 0.0),
            ipz: self.real_value(30, 0.0),
            sx: self.real_value(41, 1.0),
            sy: self.real_value(42, 1.0),
            sz: self.real_value(43, 1.0),
            angle: self.real_value(50, 0.0),
            cols: self.int_value(70, 1),
            rows: self.int_value(71, 1),
            col_spacing: self.real_value(44, 0.0),
            row_spacing: self.real_value(45, 0.0),
        };
        creation.add_insert(&data);
    }

    fn add_mtext<C: Creation>(&mut self, creation: &mut C) {
        let mut angle = 0.0;
        if self.has_value(50) {
            angle = if self.lib_version <= 0x0200_0200 { self.real_value(50, 0.0) } else { (self.real_value(50, 0.0) * 2.0 * std::f64::consts::PI) / 360.0 };
        } else if self.has_value(11) && self.has_value(21) {
            let x = self.real_value(11, 0.0);
            let y = self.real_value(21, 0.0);
            angle = if x.abs() < 1.0e-6 {
                if y > 0.0 { std::f64::consts::PI / 2.0 } else { std::f64::consts::PI / 2.0 * 3.0 }
            } else {
                (y / x).atan()
            };
        }
        let data = MTextData {
            ipx: self.real_value(10, 0.0),
            ipy: self.real_value(20, 0.0),
            ipz: self.real_value(30, 0.0),
            dirx: self.real_value(11, 0.0),
            diry: self.real_value(21, 0.0),
            dirz: self.real_value(31, 0.0),
            height: self.real_value(40, 2.5),
            width: self.real_value(41, 0.0),
            attachment_point: self.int_value(71, 1),
            drawing_direction: self.int_value(72, 1),
            line_spacing_style: self.int_value(73, 1),
            line_spacing_factor: self.real_value(44, 1.0),
            text: self.string_value(1, ""),
            style: self.string_value(7, ""),
            angle,
        };
        creation.add_mtext(&data);
    }

    fn add_text<C: Creation>(&mut self, creation: &mut C) {
        let data = TextData {
            ipx: self.real_value(10, 0.0),
            ipy: self.real_value(20, 0.0),
            ipz: self.real_value(30, 0.0),
            apx: self.real_value(11, f64::NAN),
            apy: self.real_value(21, f64::NAN),
            apz: self.real_value(31, f64::NAN),
            height: self.real_value(40, 2.5),
            x_scale: self.real_value(41, 1.0),
            text_generation_flags: self.int_value(71, 0),
            h_justification: self.int_value(72, 0),
            v_justification: self.int_value(73, 0),
            text: self.string_value(1, ""),
            style: self.string_value(7, ""),
            angle: (self.real_value(50, 0.0) * 2.0 * std::f64::consts::PI) / 360.0,
        };
        creation.add_text(&data);
    }

    fn handle_xdata(&self) -> bool {
        (1000..=1071).contains(&self.group_code)
    }

    fn handle_mtext_data<C: Creation>(&mut self, creation: &mut C) -> bool {
        if self.group_code == 3 {
            creation.add_mtext_chunk(&self.group_value);
            return true;
        }
        false
    }

    fn handle_lwpolyline_data(&mut self) -> bool {
        let code = self.group_code;
        let value = to_real(&self.group_value);
        if code == 90 {
            self.max_vertices = to_int(&self.group_value);
            if self.max_vertices > 0 {
                self.vertices = vec![0.0; 4 * self.max_vertices as usize];
            }
            self.vertex_index = -1;
            true
        } else if code == 10 || code == 20 || code == 30 || code == 42 {
            if self.vertex_index < self.max_vertices - 1 && code == 10 {
                self.vertex_index += 1;
            }
            if code <= 30 {
                if self.vertex_index >= 0 && self.vertex_index < self.max_vertices {
                    self.vertices[4 * self.vertex_index as usize + (code / 10 - 1) as usize] = value;
                }
            } else if code == 42 && self.vertex_index < self.max_vertices && self.vertex_index >= 0 {
                self.vertices[4 * self.vertex_index as usize + 3] = value;
            }
            true
        } else {
            false
        }
    }

    fn handle_spline_data(&mut self) -> bool {
        let code = self.group_code;
        let value = to_real(&self.group_value);
        match code {
            72 => {
                self.max_knots = to_int(&self.group_value);
                if self.max_knots > 0 {
                    self.knots = vec![0.0; self.max_knots as usize];
                }
                self.knot_index = -1;
                true
            }
            73 => {
                self.max_control_points = to_int(&self.group_value);
                if self.max_control_points > 0 {
                    self.control_points = vec![0.0; 3 * self.max_control_points as usize];
                    self.weights = vec![1.0; self.max_control_points as usize];
                }
                self.control_point_index = -1;
                self.weight_index = -1;
                true
            }
            74 => {
                self.max_fit_points = to_int(&self.group_value);
                if self.max_fit_points > 0 {
                    self.fit_points = vec![0.0; 3 * self.max_fit_points as usize];
                }
                self.fit_point_index = -1;
                true
            }
            40 => {
                if self.knot_index < self.max_knots - 1 {
                    self.knot_index += 1;
                    self.knots[self.knot_index as usize] = value;
                }
                true
            }
            10 | 20 | 30 => {
                if self.control_point_index < self.max_control_points - 1 && code == 10 {
                    self.control_point_index += 1;
                }
                if self.control_point_index >= 0 && self.control_point_index < self.max_control_points {
                    self.control_points[3 * self.control_point_index as usize + (code / 10 - 1) as usize] = value;
                }
                true
            }
            11 | 21 | 31 => {
                if self.fit_point_index < self.max_fit_points - 1 && code == 11 {
                    self.fit_point_index += 1;
                }
                if self.fit_point_index >= 0 && self.fit_point_index < self.max_fit_points {
                    self.fit_points[3 * self.fit_point_index as usize + ((code - 1) / 10 - 1) as usize] = value;
                }
                true
            }
            41 => {
                if self.weight_index < self.max_control_points - 1 {
                    self.weight_index += 1;
                }
                if self.weight_index >= 0 && self.weight_index < self.max_control_points {
                    self.weights[self.weight_index as usize] = value;
                }
                true
            }
            _ => false,
        }
    }
}

fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&byte| char::from(byte)).collect()
}

fn object_type_of(name: &str) -> ObjectType {
    match name {
        "LAYER" => ObjectType::Layer,
        "LTYPE" => ObjectType::Linetype,
        "BLOCK" => ObjectType::Block,
        "ENDBLK" => ObjectType::EndBlk,
        "STYLE" => ObjectType::Style,
        "POINT" => ObjectType::Point,
        "LINE" => ObjectType::Line,
        "XLINE" => ObjectType::XLine,
        "RAY" => ObjectType::Ray,
        "POLYLINE" => ObjectType::Polyline,
        "LWPOLYLINE" => ObjectType::LwPolyline,
        "VERTEX" => ObjectType::Vertex,
        "SPLINE" => ObjectType::Spline,
        "ARC" => ObjectType::Arc,
        "ELLIPSE" => ObjectType::Ellipse,
        "CIRCLE" => ObjectType::Circle,
        "INSERT" => ObjectType::Insert,
        "TEXT" => ObjectType::Text,
        "MTEXT" => ObjectType::MText,
        "ARCALIGNEDTEXT" => ObjectType::ArcAlignedText,
        "ATTRIB" => ObjectType::Attrib,
        "DIMENSION" => ObjectType::Dimension,
        "LEADER" => ObjectType::Leader,
        "HATCH" => ObjectType::Hatch,
        "IMAGE" => ObjectType::Image,
        "IMAGEDEF" => ObjectType::ImageDef,
        "TRACE" => ObjectType::Trace,
        "SOLID" => ObjectType::Solid,
        "3DFACE" => ObjectType::Face3d,
        "SEQEND" => ObjectType::SeqEnd,
        "XRECORD" => ObjectType::XRecord,
        "DICTIONARY" => ObjectType::Dictionary,
        _ => ObjectType::Unknown,
    }
}
