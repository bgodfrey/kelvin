// Port of KiCad 10.0.8 common/richio.cpp (FILE_LINE_READER) and common/string_utils.cpp (ReadDelimitedText, StrPurge,
// ReplaceIllegalFileNameChars, From_UTF8), with the C library calls that the legacy readers make on a line buffer.

pub struct CLine(pub Vec<u8>);

pub const DELIMS: &[u8] = b" \t\r\n";

use crate::ctext::is_c_space;

impl CLine {
    pub fn new(bytes: &[u8]) -> CLine {
        let mut line = bytes.to_vec();
        line.push(0);
        CLine(line)
    }

    pub fn at(&self, index: usize) -> u8 {
        self.0.get(index).copied().unwrap_or(0)
    }

    pub fn c_str(&self, index: usize) -> &[u8] {
        let rest = &self.0[index.min(self.0.len() - 1)..];
        &rest[..rest.iter().position(|&b| b == 0).unwrap_or(rest.len())]
    }

    pub fn starts_with_ci(&self, x: &str) -> bool {
        let text = self.c_str(0);
        text.len() >= x.len() && text[..x.len()].eq_ignore_ascii_case(x.as_bytes())
    }

    pub fn testline(&self, x: &str) -> bool {
        self.starts_with_ci(x) && (self.at(x.len()) == 0 || DELIMS.contains(&self.at(x.len())))
    }

    pub fn strtok(&mut self, start: Option<usize>, save: &mut usize) -> Option<usize> {
        let mut pos = start.unwrap_or(*save);
        while self.at(pos) != 0 && DELIMS.contains(&self.at(pos)) {
            pos += 1;
        }
        if self.at(pos) == 0 {
            *save = pos;
            return None;
        }
        let token = pos;
        while self.at(pos) != 0 && !DELIMS.contains(&self.at(pos)) {
            pos += 1;
        }
        if self.at(pos) == 0 {
            *save = pos;
        } else {
            self.0[pos] = 0;
            *save = pos + 1;
        }
        Some(token)
    }

    pub fn int_parse(&self, start: usize) -> (i32, usize) {
        let mut pos = start;
        while is_c_space(self.at(pos)) {
            pos += 1;
        }
        let negative = self.at(pos) == b'-';
        if matches!(self.at(pos), b'-' | b'+') {
            pos += 1;
        }
        let digits = pos;
        let mut value: i64 = 0;
        while self.at(pos).is_ascii_digit() {
            value = (value * 10 + i64::from(self.at(pos) - b'0')).min(i64::from(i32::MAX) + 1);
            pos += 1;
        }
        if pos == digits {
            return (0, start);
        }
        let value = if negative { -value } else { value };
        (value.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32, pos)
    }

    pub fn hex_parse(&self, start: usize) -> (u32, usize) {
        let mut pos = start;
        while is_c_space(self.at(pos)) {
            pos += 1;
        }
        let negative = self.at(pos) == b'-';
        if matches!(self.at(pos), b'-' | b'+') {
            pos += 1;
        }
        if self.at(pos) == b'0' && matches!(self.at(pos + 1), b'x' | b'X') && self.at(pos + 2).is_ascii_hexdigit() {
            pos += 2;
        }
        let digits = pos;
        let mut value: u64 = 0;
        while self.at(pos).is_ascii_hexdigit() {
            value = (value * 16 + u64::from((self.at(pos) as char).to_digit(16).expect("a hex digit"))).min(u64::from(u32::MAX) + 1);
            pos += 1;
        }
        if pos == digits {
            return (0, start);
        }
        let value = if value > u64::from(u32::MAX) { u32::MAX } else { value as u32 };
        (if negative { value.wrapping_neg() } else { value }, pos)
    }

    pub fn float_parse(&self, start: usize) -> Option<(f64, usize)> {
        let mut pos = start;
        while is_c_space(self.at(pos)) {
            pos += 1;
        }
        let begin = pos;
        if self.at(pos) == b'-' {
            pos += 1;
        }
        let int_digits = pos;
        while self.at(pos).is_ascii_digit() {
            pos += 1;
        }
        let mut digit_count = pos - int_digits;
        if self.at(pos) == b'.' {
            pos += 1;
            let frac = pos;
            while self.at(pos).is_ascii_digit() {
                pos += 1;
            }
            digit_count += pos - frac;
        }
        if digit_count == 0 {
            let word = self.c_str(int_digits);
            for name in ["infinity", "inf", "nan"] {
                if word.len() >= name.len() && word[..name.len()].eq_ignore_ascii_case(name.as_bytes()) {
                    let value = if name == "nan" { f64::NAN } else { f64::INFINITY };
                    let value = if self.at(begin) == b'-' { -value } else { value };
                    return Some((value, int_digits + name.len()));
                }
            }
            return None;
        }
        if matches!(self.at(pos), b'e' | b'E') {
            let mut exp = pos + 1;
            if matches!(self.at(exp), b'-' | b'+') {
                exp += 1;
            }
            if self.at(exp).is_ascii_digit() {
                while self.at(exp).is_ascii_digit() {
                    exp += 1;
                }
                pos = exp;
            }
        }
        let text = std::str::from_utf8(&self.0[begin..pos]).expect("ASCII number");
        Some((text.parse().expect("a validated number"), pos))
    }

    pub fn read_delimited_text_limited(&self, start: usize, dest_size: usize) -> (Vec<u8>, usize) {
        let mut dest = Vec::new();
        if dest_size == 0 {
            return (dest, 0);
        }
        let limit = dest_size - 1;
        let mut inside = false;
        let mut pos = start;
        loop {
            if dest.len() >= limit {
                break;
            }
            let cc = self.at(pos);
            pos += 1;
            if cc == 0 {
                break;
            }
            if cc == b'"' {
                if inside {
                    break;
                }
                inside = true;
            } else if inside {
                if cc == b'\\' {
                    let escaped = self.at(pos);
                    pos += 1;
                    if escaped == 0 {
                        break;
                    }
                    if escaped != b'"' && escaped != b'\\' {
                        dest.push(b'\\');
                    }
                    if dest.len() < limit {
                        dest.push(escaped);
                    }
                } else {
                    dest.push(cc);
                }
            }
        }
        (dest, pos - start)
    }

    pub fn read_delimited_text(&self, start: usize) -> (String, usize) {
        let (bytes, consumed) = self.read_delimited_text_limited(start, usize::MAX);
        (from_utf8(&bytes), consumed)
    }
}

pub use crate::sch::legacy_lib::helpers::from_utf8;

pub fn str_purge(text: &[u8]) -> &[u8] {
    let ws = |c: &u8| matches!(*c, b' ' | b'\t' | b'\n' | b'\r' | 0x0c | 0x0b);
    let start = text.iter().position(|c| !ws(c)).unwrap_or(text.len());
    let end = text.iter().rposition(|c| !ws(c)).map_or(start, |i| i + 1);
    &text[start..end.max(start)]
}

pub fn replace_illegal_file_name_chars(name: &[u8]) -> Vec<u8> {
    let mut result = Vec::with_capacity(name.len());
    for &c in name {
        if b"\\/:\"<>|*?".contains(&c) {
            result.extend_from_slice(format!("%{c:02x}").as_bytes());
        } else {
            result.push(c);
        }
    }
    result
}

pub struct LineReader {
    lines: Vec<Vec<u8>>,
    next: usize,
}

impl LineReader {
    pub fn new(source: &[u8]) -> LineReader {
        LineReader { lines: source.split_inclusive(|&b| b == b'\n').map(<[u8]>::to_vec).collect(), next: 0 }
    }

    pub fn read_line(&mut self) -> Option<CLine> {
        let line = self.lines.get(self.next)?;
        self.next += 1;
        Some(CLine::new(line))
    }

    pub fn line_number(&self) -> usize {
        self.next
    }
}
