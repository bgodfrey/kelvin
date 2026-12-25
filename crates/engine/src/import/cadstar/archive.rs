// Port of KiCad 10.0.8 common/io/cadstar/cadstar_archive_parser.cpp (LoadArchiveFile and the attribute helpers).

use std::fmt;

use crate::import::common::wx_log::WxLog;
use crate::pcb::lexer::{Lexer, Tok};

#[derive(Debug, Clone, PartialEq)]
pub struct IoError(pub String);

impl fmt::Display for IoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for IoError {}

pub type Result<T> = std::result::Result<T, IoError>;

pub const UNDEFINED_VALUE: i64 = -1;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct XNode {
    pub name: String,
    pub attrs: Vec<String>,
    pub children: Vec<XNode>,
}

pub fn missing_node(nodename: &str, location: &str) -> IoError {
    IoError(format!("Missing node '{nodename}' in '{location}'"))
}

pub fn unknown_node(nodename: &str, location: &str) -> IoError {
    IoError(format!("Unknown node '{nodename}' in '{location}'"))
}

pub fn missing_parameter(param: &str, location: &str) -> IoError {
    IoError(format!("Missing Parameter '{param}' in '{location}'"))
}

pub fn unknown_parameter(param: &str, location: &str) -> IoError {
    IoError(format!("Unknown Parameter '{param}' in '{location}'"))
}

pub fn parsing_error(param: &str, location: &str) -> IoError {
    IoError(format!("Unable to parse '{param}' in '{location}'"))
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Log {
    pub messages: Vec<LogMessage>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Message,
    Warning,
    Error,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LogMessage {
    pub severity: Severity,
    pub text: String,
}

impl Log {
    pub fn warning(&mut self, text: String) {
        self.messages.push(LogMessage { severity: Severity::Warning, text });
    }

    pub fn error(&mut self, text: String) {
        self.messages.push(LogMessage { severity: Severity::Error, text });
    }

    pub fn message(&mut self, text: String) {
        self.messages.push(LogMessage { severity: Severity::Message, text });
    }

    pub fn warn_unknown_node(&mut self, nodename: &str, location: &str) {
        self.warning(format!("Unknown node '{nodename}' in '{location}'"));
    }

    pub fn warn_unknown_parameter(&mut self, param: &str, location: &str) {
        self.warning(format!("Unknown Parameter '{param}' in '{location}'"));
    }
}

pub fn wx_log_lines(log: &Log, wx_log: &mut WxLog) {
    for message in &log.messages {
        match message.severity {
            Severity::Message => wx_log.message(&message.text),
            Severity::Warning => wx_log.warning(&message.text),
            Severity::Error => wx_log.error(&message.text),
        }
    }
}

const WINDOWS_1252_HIGH: [char; 32] = [
    '\u{20AC}', '\u{0081}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}', '\u{02C6}', '\u{2030}', '\u{0160}',
    '\u{2039}', '\u{0152}', '\u{008D}', '\u{017D}', '\u{008F}', '\u{0090}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}',
    '\u{2013}', '\u{2014}', '\u{02DC}', '\u{2122}', '\u{0161}', '\u{203A}', '\u{0153}', '\u{009D}', '\u{017E}', '\u{0178}',
];

pub fn decode_windows_1252(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len());
    for (i, &byte) in bytes.iter().enumerate() {
        match byte {
            b'\r' if bytes.get(i + 1) == Some(&b'\n') => {}
            0x80..=0x9f => text.push(WINDOWS_1252_HIGH[(byte - 0x80) as usize]),
            _ => text.push(byte as char),
        }
    }
    text
}

fn not_valid() -> IoError {
    IoError("The selected file is not valid or might be corrupt!".to_string())
}

pub fn load_archive_file(text: &str, file_type_identifier: &str) -> Result<XNode> {
    let mut lexer = Lexer::new(text);
    let mut stack: Vec<XNode> = Vec::new();
    let mut root: Option<XNode> = None;
    let mut cadstar_file_check_done = false;
    loop {
        let tok = lexer.next_tok().map_err(|e| IoError(e.message))?;
        match tok {
            Tok::Eof => break,
            Tok::Right => {
                let node = stack.pop().ok_or_else(not_valid)?;
                match stack.last_mut() {
                    Some(parent) => parent.children.push(node),
                    None => {
                        if root.is_none() {
                            root = Some(node);
                        }
                    }
                }
            }
            Tok::Left => {
                lexer.next_tok().map_err(|e| IoError(e.message))?;
                let name = lexer.text().to_string();
                match stack.last_mut() {
                    Some(parent) => parent.attrs.push(name.clone()),
                    None => {
                        if root.is_none() && !cadstar_file_check_done {
                            if name != file_type_identifier {
                                return Err(not_valid());
                            }
                            cadstar_file_check_done = true;
                        }
                    }
                }
                stack.push(XNode { name, attrs: Vec::new(), children: Vec::new() });
            }
            _ => match stack.last_mut() {
                Some(node) => node.attrs.push(lexer.text().to_string()),
                None => return Err(not_valid()),
            },
        }
    }
    if !stack.is_empty() {
        return Err(not_valid());
    }
    root.ok_or_else(not_valid)
}

pub fn to_long(text: &str) -> Option<i64> {
    let trimmed = text.trim_start_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c']);
    let (negative, digits) = match trimmed.as_bytes().first() {
        Some(b'-') => (true, &trimmed[1..]),
        Some(b'+') => (false, &trimmed[1..]),
        _ => (false, trimmed),
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let magnitude: i128 = digits.parse().ok()?;
    let value = if negative { -magnitude } else { magnitude };
    if value < i32::MIN as i128 || value > i32::MAX as i128 {
        return None;
    }
    Some(value as i64)
}

pub fn get_xml_attribute_id_string(node: &XNode, id: usize, is_required: bool) -> Result<String> {
    match node.attrs.get(id) {
        Some(value) => Ok(value.clone()),
        None if is_required => Err(missing_parameter(&id.to_string(), &node.name)),
        None => Ok(String::new()),
    }
}

pub fn get_xml_attribute_id_long(node: &XNode, id: usize, is_required: bool) -> Result<i64> {
    match to_long(&get_xml_attribute_id_string(node, id, is_required)?) {
        Some(value) => Ok(value),
        None if is_required => Err(parsing_error(&id.to_string(), &node.name)),
        None => Ok(UNDEFINED_VALUE),
    }
}

pub fn attr(node: &XNode, id: usize) -> Result<String> {
    get_xml_attribute_id_string(node, id, true)
}

pub fn attr_long(node: &XNode, id: usize) -> Result<i64> {
    get_xml_attribute_id_long(node, id, true)
}

pub fn check_no_child_nodes(node: &XNode, log: &mut Log) {
    if let Some(child) = node.children.first() {
        log.warn_unknown_node(&child.name, &node.name);
    }
}

pub fn check_no_next_nodes(parent: &XNode, index: usize, log: &mut Log) {
    if let Some(next) = parent.children.get(index + 1) {
        log.warn_unknown_node(&next.name, &parent.name);
    }
}

pub fn insert_first<K: Ord, V>(map: &mut std::collections::BTreeMap<K, V>, key: K, value: V) {
    map.entry(key).or_insert(value);
}
