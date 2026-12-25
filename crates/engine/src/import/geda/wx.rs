// Port of the wxWidgets 3.2 behaviour that eeschema/sch_io/geda/sch_io_geda.cpp reaches through wxTextFile,
// wxStringTokenizer and wxString::ToLong.

use std::path::{Component, Path, PathBuf};

pub struct TextFile {
    pub lines: Vec<String>,
}

impl TextFile {
    pub fn open(path: &Path) -> Option<TextFile> {
        let bytes = std::fs::read(path).ok()?;
        Some(TextFile::from_bytes(&bytes))
    }

    pub fn from_bytes(bytes: &[u8]) -> TextFile {
        let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
        let text = match std::str::from_utf8(bytes) {
            Ok(text) => text.to_string(),
            Err(_) => bytes.iter().map(|&byte| char::from(byte)).collect(),
        };
        TextFile::from_text(&text)
    }

    pub fn from_text(text: &str) -> TextFile {
        let mut lines = Vec::new();
        let mut current = String::new();
        let mut chars = text.chars().peekable();
        let mut pending = false;
        while let Some(c) = chars.next() {
            match c {
                '\n' => {
                    lines.push(std::mem::take(&mut current));
                    pending = false;
                }
                '\r' => {
                    if chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    lines.push(std::mem::take(&mut current));
                    pending = false;
                }
                _ => {
                    current.push(c);
                    pending = true;
                }
            }
        }
        if pending {
            lines.push(current);
        }
        TextFile { lines }
    }

    pub fn len(&self) -> usize {
        self.lines.len()
    }

    pub fn line(&self, index: usize) -> &str {
        &self.lines[index]
    }
}

pub fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{0B}' | '\u{0C}')
}

pub fn next_lines<'a>(file: &'a TextFile, line_idx: &mut usize, num_lines: i64) -> Vec<&'a str> {
    let start = *line_idx;
    *line_idx += usize::try_from(num_lines).unwrap_or(0).min(file.len().saturating_sub(start));
    (start..*line_idx).map(|index| file.line(index)).collect()
}

pub fn skip_block(file: &TextFile, line_idx: &mut usize) {
    while *line_idx < file.len() {
        *line_idx += 1;
        if trim_right(file.line(*line_idx - 1)) == "}" {
            break;
        }
    }
}

pub fn trim_right(text: &str) -> &str {
    text.trim_end_matches(is_space)
}

pub fn trim_left(text: &str) -> &str {
    text.trim_start_matches(is_space)
}

pub fn trim_both(text: &str) -> &str {
    trim_left(trim_right(text))
}

pub fn to_long(text: &str) -> Option<i64> {
    let trimmed = trim_left(text);
    let (negative, digits) = match trimmed.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, trimmed.strip_prefix('+').unwrap_or(trimmed)),
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let value: i64 = digits.parse().ok()?;
    Some(if negative { -value } else { value })
}

pub struct Tokenizer<'a> {
    text: &'a str,
    delimiters: &'a str,
    position: usize,
    skip_empty: bool,
}

const DEFAULT_DELIMITERS: &str = " \t\r\n";

impl<'a> Tokenizer<'a> {
    pub fn new(text: &'a str) -> Tokenizer<'a> {
        Tokenizer { text, delimiters: DEFAULT_DELIMITERS, position: 0, skip_empty: true }
    }

    pub fn with_delimiters(text: &'a str, delimiters: &'a str) -> Tokenizer<'a> {
        let skip_empty = delimiters.chars().all(is_space);
        Tokenizer { text, delimiters, position: 0, skip_empty }
    }

    pub fn has_more_tokens(&self) -> bool {
        if self.skip_empty {
            self.text[self.position..].chars().any(|c| !self.delimiters.contains(c))
        } else {
            self.position < self.text.len()
        }
    }

    pub fn next_token(&mut self) -> String {
        loop {
            if self.position >= self.text.len() {
                return String::new();
            }
            let rest = &self.text[self.position..];
            let (token, advance) = match rest.find(|c| self.delimiters.contains(c)) {
                Some(index) => {
                    let delimiter_length = rest[index..].chars().next().map_or(1, char::len_utf8);
                    (&rest[..index], index + delimiter_length)
                }
                None => (rest, rest.len()),
            };
            self.position += advance;
            if self.skip_empty && token.is_empty() {
                continue;
            }
            return token.to_string();
        }
    }

    pub fn next_long(&mut self, value: &mut i64) {
        if self.has_more_tokens() && let Some(parsed) = to_long(&self.next_token()) {
            *value = parsed;
        }
    }

    pub fn skip(&mut self) {
        if self.has_more_tokens() {
            self.next_token();
        }
    }
}

pub fn normalize(path: &Path) -> PathBuf {
    let mut result = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !result.pop() {
                    result.push("..");
                }
            }
            other => result.push(other.as_os_str()),
        }
    }
    result
}

pub fn make_absolute(path: &Path, base: &Path) -> PathBuf {
    if path.is_absolute() { normalize(path) } else { normalize(&base.join(path)) }
}
