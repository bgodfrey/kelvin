// Port of KiCad 10.0.8 gerbview/X2_gerber_attributes.cpp, include/gbr_netlist_metadata.h (GBR_NETLIST_METADATA) and common/gbr_metadata.cpp (FormatStringFromGerber).

use super::cursor::Cursor;

#[derive(Clone, Debug, Default)]
pub struct Attribute {
    pub params: Vec<String>,
}

impl Attribute {
    pub fn parse(cursor: &mut Cursor, streaming: bool) -> Attribute {
        let mut attribute = Attribute::default();
        let mut data: Vec<u8> = Vec::new();
        loop {
            while cursor.peek() != 0 {
                match cursor.peek() {
                    b'%' => return attribute,
                    b' ' | b'\r' | b'\n' => cursor.advance(),
                    b'*' => {
                        attribute.params.push(String::from_utf8_lossy(&data).into_owned());
                        data.clear();
                        cursor.advance();
                    }
                    b',' => {
                        cursor.advance();
                        attribute.params.push(String::from_utf8_lossy(&data).into_owned());
                        data.clear();
                    }
                    byte => {
                        data.push(byte);
                        cursor.advance();
                    }
                }
            }
            if !streaming || !cursor.fgets() {
                return attribute;
            }
        }
    }

    pub fn name(&self) -> &str {
        self.params.first().map_or("", String::as_str)
    }

    pub fn param(&self, index: usize) -> &str {
        self.params.get(index).map_or("", String::as_str)
    }

    pub fn is_file_function(&self) -> bool {
        self.name() == ".FileFunction"
    }

    pub fn is_file_md5(&self) -> bool {
        self.name() == ".MD5"
    }

    pub fn is_file_part(&self) -> bool {
        self.name() == ".Part"
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileFunction {
    pub params: Vec<String>,
}

impl FileFunction {
    pub fn new(attribute: &Attribute) -> FileFunction {
        let mut params = attribute.params.clone();
        while params.len() < 7 {
            params.push(String::new());
        }
        FileFunction { params }
    }

    pub fn file_type(&self) -> &str {
        &self.params[1]
    }

    pub fn is_copper(&self) -> bool {
        self.file_type().eq_ignore_ascii_case("Copper")
    }

    pub fn is_drill_file(&self) -> bool {
        self.file_type().eq_ignore_ascii_case("Plated") || self.file_type().eq_ignore_ascii_case("NonPlated")
    }

    pub fn layer_id(&self) -> &str {
        &self.params[2]
    }

    pub fn drill_layer_pair(&self) -> String {
        format!("{},{}", self.params[2], self.params[3])
    }

    pub fn brd_layer_side(&self) -> &str {
        if self.is_copper() { &self.params[3] } else { &self.params[2] }
    }

    pub fn lp_type(&self) -> &str {
        &self.params[4]
    }

    pub fn route_type(&self) -> &str {
        &self.params[5]
    }

    pub fn z_order(&self) -> (i32, i32) {
        let mut order = 100;
        let mut sub_order = 0;
        if self.is_copper() {
            order = 0;
            if let Some(number) = self.layer_id().get(1..).and_then(|n| n.parse::<i64>().ok()) {
                sub_order = -(number as i32);
            }
        }
        for (kind, rank) in [("Soldermask", 1), ("Legend", 2), ("Paste", 3), ("Glue", 4)] {
            if self.file_type().eq_ignore_ascii_case(kind) {
                order = if self.layer_id().eq_ignore_ascii_case("Bot") { -rank } else { rank };
            }
        }
        (order, sub_order)
    }

    pub fn identity(&self) -> String {
        let mut end = self.params.len();
        while end > 1 && self.params[end - 1].is_empty() {
            end -= 1;
        }
        self.params[1..end].join(",")
    }
}

pub const NET_PAD: u8 = 1;
pub const NET_NET: u8 = 2;
pub const NET_COMPONENT: u8 = 4;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NetAttributes {
    pub kind: u8,
    pub pad_name: String,
    pub pad_pin_function: String,
    pub component: String,
    pub net_name: String,
}

impl NetAttributes {
    pub fn clear_attribute(&mut self, name: &str) {
        if self.kind == 0 || name.is_empty() || name == ".CN" {
            *self = NetAttributes::default();
            return;
        }
        match name {
            ".C" => {
                self.kind &= !NET_COMPONENT;
                self.component.clear();
            }
            ".N" => {
                self.kind &= !NET_NET;
                self.net_name.clear();
            }
            ".P" => {
                self.kind &= !NET_PAD;
                self.pad_name.clear();
                self.pad_pin_function.clear();
            }
            _ => {}
        }
    }
}

fn hex_value(code: u8) -> Option<u32> {
    match code {
        b'0'..=b'9' => Some((code - b'0') as u32),
        b'A'..=b'F' => Some((code - b'A') as u32 + 10),
        b'a'..=b'f' => Some((code - b'a') as u32 + 10),
        _ => None,
    }
}

pub fn format_string_from_gerber(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '\\' && index + 5 < chars.len() && chars[index + 1] == 'u' {
            let digits: Option<Vec<u32>> = (0..4).map(|offset| u8::try_from(chars[index + offset + 2]).ok().and_then(hex_value)).collect();
            if let Some(digits) = digits {
                let value = digits.iter().fold(0u32, |acc, digit| (acc << 4) | digit);
                if value >= ' ' as u32
                    && let Some(character) = char::from_u32(value)
                {
                    out.push(character);
                }
                index += 6;
                continue;
            }
        }
        out.push(chars[index]);
        index += 1;
    }
    out
}
