// Port of KiCad 10.0.8 pcbnew/pcb_io/geda/pcb_io_geda.cpp: parseInt, the board parseParameters and testFlags.

use crate::io_error::IoError;
use crate::geom::util::ki_round;
use crate::import::pcad::common::to_c_double;
use crate::pcb::units::IU_PER_MILS;

pub(super) const OLD_GPCB_UNIT_CONV: f64 = IU_PER_MILS;
pub(super) const NEW_GPCB_UNIT_CONV: f64 = 0.01 * IU_PER_MILS;

pub(super) fn parse_int(value: &str, scalar: f64) -> Result<i32, IoError> {
    let mut scalar = scalar;
    if value.ends_with("mm") {
        scalar *= 100000.0 / 25.4;
    } else if value.ends_with("mil") {
        scalar *= 100.0;
    }
    let mut parsed = f64::MAX;
    to_c_double(value, &mut parsed);
    if parsed == f64::MAX {
        return Err(IoError::new(format!("Cannot convert '{value}' to an integer.")));
    }
    Ok(ki_round(parsed * scalar))
}

pub(super) struct LineReader {
    lines: Vec<Vec<char>>,
    next: usize,
    current: Option<usize>,
}

impl LineReader {
    pub(super) fn new(bytes: &[u8]) -> LineReader {
        let mut lines = Vec::new();
        let mut line: Vec<char> = Vec::new();
        let mut at = 0;
        while at < bytes.len() {
            let byte = bytes[at];
            at += 1;
            if byte == b'\r' && bytes.get(at) == Some(&b'\n') {
                continue;
            }
            line.push(char::from(byte));
            if byte == b'\n' {
                lines.push(std::mem::take(&mut line));
            }
        }
        if !line.is_empty() {
            lines.push(line);
        }
        for line in &mut lines {
            if let Some(nul) = line.iter().position(|&c| c == '\0') {
                line.truncate(nul);
            }
        }
        LineReader { lines, next: 0, current: None }
    }

    pub(super) fn read_line(&mut self) -> bool {
        if self.next >= self.lines.len() {
            return false;
        }
        self.current = Some(self.next);
        self.next += 1;
        true
    }

    pub(super) fn line_number(&self) -> usize {
        self.next
    }

    fn line(&self) -> &[char] {
        self.current.map_or(&[], |index| &self.lines[index])
    }
}

pub(super) fn parse_parameters(reader: &mut LineReader) -> Vec<String> {
    let mut parameters: Vec<String> = Vec::new();
    let mut tmp = String::new();
    let mut line: Vec<char> = reader.line().to_vec();
    let mut at = 0;
    while at < line.len() {
        let key = line[at];
        at += 1;
        match key {
            '[' | '(' => {
                if !tmp.is_empty() {
                    parameters.push(std::mem::take(&mut tmp));
                }
                parameters.push(key.to_string());
                if parameters.len() == 1 {
                    return parameters;
                }
            }
            ']' | ')' => {
                if !tmp.is_empty() {
                    parameters.push(std::mem::take(&mut tmp));
                }
                parameters.push(key.to_string());
                return parameters;
            }
            '\n' | '\r' | '\t' | ' ' => {
                if key == '\n' || key == '\r' {
                    if !reader.read_line() {
                        return parameters;
                    }
                    line = reader.line().to_vec();
                    at = 0;
                }
                if !tmp.is_empty() {
                    parameters.push(std::mem::take(&mut tmp));
                }
            }
            '"' => {
                if line.get(at) == Some(&'"') {
                    at += 1;
                    tmp.clear();
                    parameters.push(String::new());
                    continue;
                }
                while at < line.len() {
                    let inner = line[at];
                    at += 1;
                    if inner == '"' {
                        parameters.push(std::mem::take(&mut tmp));
                        break;
                    }
                    tmp.push(inner);
                }
            }
            '#' => {
                if !reader.read_line() {
                    return parameters;
                }
                line = reader.line().to_vec();
                at = 0;
            }
            _ => tmp.push(key),
        }
    }
    parameters
}

fn to_long_hex(text: &str) -> Option<i64> {
    let trimmed = text.trim_start_matches(|c: char| c.is_ascii_whitespace());
    let (negative, rest) = match trimmed.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, trimmed.strip_prefix('+').unwrap_or(trimmed)),
    };
    let digits = rest.strip_prefix("0x").or_else(|| rest.strip_prefix("0X")).unwrap_or(rest);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let value = i64::from_str_radix(digits, 16).ok().filter(|&value| value <= i64::from(i32::MAX))?;
    Some(if negative { -value } else { value })
}

pub(super) fn test_flags(flag: &str, mask: i64, name: &str) -> bool {
    if let Some(number) = flag.strip_prefix("0x").or_else(|| flag.strip_prefix("0X")) {
        return to_long_hex(number).is_some_and(|flags| flags & mask != 0);
    }
    flag.contains(name)
}
