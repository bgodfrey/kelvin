// Port of KiCad 10.0.8 common/dsnlexer.cpp.

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tok {
    Left,
    Right,
    Bar,
    Eof,
    Number,
    Symbol,
    String,
    Comment,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PcbError {
    pub line: usize,
    pub offset: usize,
    pub message: String,
}

impl fmt::Display for PcbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}, offset {}: {}", self.line, self.offset, self.message)
    }
}

impl std::error::Error for PcbError {}

pub type Result<T> = std::result::Result<T, PcbError>;

#[derive(Clone)]
pub struct Lexer<'a> {
    src: &'a [u8],
    src_str: &'a str,
    next: usize,
    line: usize,
    uncounted: (usize, usize),
    line_start: usize,
    at_line_start: bool,
    cur_tok: Tok,
    prev_tok: Tok,
    cur_start: usize,
    cur_end: usize,
    decoded: Option<String>,
    knows_bar: bool,
    comments_are_tokens: bool,
}

fn has_separator_word(word: u64) -> bool {
    const LOW: u64 = 0x0101_0101_0101_0101;
    const HIGH: u64 = 0x8080_8080_8080_8080;
    let less = word.wrapping_sub(LOW * 42) & !word & HIGH;
    let bar = word ^ (LOW * 124);
    let zero = bar.wrapping_sub(LOW) & !bar & HIGH;
    (less | zero) != 0
}

fn find_bar(src: &[u8], mut cur: usize) -> usize {
    const LOW: u64 = 0x0101_0101_0101_0101;
    const HIGH: u64 = 0x8080_8080_8080_8080;
    while cur + 8 <= src.len() {
        let word = u64::from_le_bytes(src[cur..cur + 8].try_into().expect("eight bytes"));
        let bar = word ^ (LOW * 124);
        if bar.wrapping_sub(LOW) & !bar & HIGH != 0 {
            break;
        }
        cur += 8;
    }
    while cur < src.len() && src[cur] != b'|' {
        cur += 1;
    }
    cur
}

fn hex_digit(byte: u8) -> u8 {
    match byte {
        b'0'..=b'9' => byte - b'0',
        b'a'..=b'f' => byte - b'a' + 10,
        b'A'..=b'F' => byte - b'A' + 10,
        _ => 0,
    }
}

fn is_number(text: &[u8]) -> bool {
    let Some(&first) = text.first() else { return false };
    if !(first.is_ascii_digit() || matches!(first, b'-' | b'+' | b'.')) {
        return false;
    }
    let mut cp = 0;
    let mut saw_number = false;
    if matches!(first, b'-' | b'+') {
        cp += 1;
    }
    while cp < text.len() && text[cp].is_ascii_digit() {
        cp += 1;
        saw_number = true;
    }
    if cp < text.len() && text[cp] == b'.' {
        cp += 1;
        while cp < text.len() && text[cp].is_ascii_digit() {
            cp += 1;
            saw_number = true;
        }
    }
    if saw_number && cp < text.len() && matches!(text[cp], b'E' | b'e') {
        cp += 1;
        saw_number = false;
        if cp < text.len() && matches!(text[cp], b'-' | b'+') {
            cp += 1;
        }
        while cp < text.len() && text[cp].is_ascii_digit() {
            cp += 1;
            saw_number = true;
        }
    }
    saw_number && cp == text.len()
}

pub fn parse_nm_fast(text: &[u8]) -> Option<i32> {
    const POW10: [i32; 7] = [1, 10, 100, 1_000, 10_000, 100_000, 1_000_000];
    let (negative, digits) = match text.first()? {
        b'-' => (true, &text[1..]),
        _ => (false, text),
    };
    let mut value = 0i32;
    let mut i = 0;
    while i < digits.len() && digits[i].is_ascii_digit() {
        if i == 4 {
            return None;
        }
        value = value * 10 + i32::from(digits[i] - b'0');
        i += 1;
    }
    if i == 0 || value > 2146 {
        return None;
    }
    value *= 1_000_000;
    if i < digits.len() {
        if digits[i] != b'.' {
            return None;
        }
        i += 1;
        let start = i;
        let mut scaled = 0i32;
        while i < digits.len() && digits[i].is_ascii_digit() {
            if i - start == 6 {
                return None;
            }
            scaled = scaled * 10 + i32::from(digits[i] - b'0');
            i += 1;
        }
        let len = i - start;
        if len == 0 || i != digits.len() {
            return None;
        }
        value += scaled * POW10[6 - len];
    }
    Some(if negative { -value } else { value })
}

pub fn from_chars(text: &str) -> Option<f64> {
    let bytes = text.as_bytes();
    let mut i = bytes.iter().position(|b| !matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)).unwrap_or(bytes.len());
    let start = i;
    if bytes.get(i) == Some(&b'-') {
        i += 1;
    }
    let rest = &text[i..];
    for word in ["infinity", "inf", "nan"] {
        if rest.as_bytes().get(..word.len()).is_some_and(|head| head.eq_ignore_ascii_case(word.as_bytes())) {
            let value = if word == "nan" { f64::NAN } else { f64::INFINITY };
            return Some(if bytes[start] == b'-' { -value } else { value });
        }
    }
    let digits_start = i;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    let mut digits = i - digits_start;
    if i < bytes.len() && bytes[i] == b'.' {
        let fraction = i + 1;
        let mut j = fraction;
        while j < bytes.len() && bytes[j].is_ascii_digit() {
            j += 1;
        }
        digits += j - fraction;
        i = j;
    }
    if digits == 0 {
        return None;
    }
    if i < bytes.len() && matches!(bytes[i], b'e' | b'E') {
        let mut j = i + 1;
        if j < bytes.len() && matches!(bytes[j], b'-' | b'+') {
            j += 1;
        }
        let exponent = j;
        while j < bytes.len() && bytes[j].is_ascii_digit() {
            j += 1;
        }
        if j > exponent {
            i = j;
        }
    }
    text[start..i].parse().ok()
}

impl<'a> Lexer<'a> {
    pub fn new(src: &'a str) -> Lexer<'a> {
        Lexer {
            src: src.as_bytes(),
            src_str: src,
            next: 0,
            line: 1,
            uncounted: (0, 0),
            line_start: 0,
            at_line_start: true,
            cur_tok: Tok::Left,
            prev_tok: Tok::Left,
            cur_start: 0,
            cur_end: 0,
            decoded: None,
            knows_bar: false,
            comments_are_tokens: false,
        }
    }

    pub fn source(&self) -> &'a [u8] {
        self.src
    }

    pub fn cur_start(&self) -> usize {
        self.cur_start
    }

    pub fn line(&self) -> usize {
        let (from, to) = self.uncounted;
        self.line + self.src[from..to].iter().filter(|byte| **byte == b'\n').count()
    }

    pub fn resume_after_right(&mut self, at: usize, line: usize, uncounted: (usize, usize), line_start: usize) {
        self.next = at;
        self.line = line;
        self.uncounted = uncounted;
        self.line_start = line_start;
        self.at_line_start = false;
        self.cur_tok = Tok::Right;
        self.prev_tok = Tok::Right;
        self.cur_start = at;
        self.cur_end = at;
        self.decoded = None;
    }

    pub fn knows_bar(&self) -> bool {
        self.knows_bar
    }

    pub fn set_knows_bar(&mut self, knows_bar: bool) {
        self.knows_bar = knows_bar;
    }

    pub fn cur_tok(&self) -> Tok {
        self.cur_tok
    }

    pub fn prev_tok(&self) -> Tok {
        self.prev_tok
    }

    pub fn text(&self) -> &str {
        match &self.decoded {
            Some(text) => text,
            None => self.src_str.get(self.cur_start..self.cur_end).unwrap_or(""),
        }
    }

    pub fn is(&self, keyword: &str) -> bool {
        self.cur_tok == Tok::Symbol && self.decoded.is_none() && self.src_str.get(self.cur_start..self.cur_end) == Some(keyword)
    }

    pub fn error(&self, message: impl Into<String>) -> PcbError {
        PcbError { line: self.line(), offset: self.cur_start.saturating_sub(self.line_start), message: message.into() }
    }

    pub fn next_tok(&mut self) -> Result<Tok> {
        self.prev_tok = self.cur_tok;
        self.decoded = None;
        if self.cur_tok == Tok::Eof {
            return Ok(Tok::Eof);
        }
        let src = self.src;
        let mut cur = self.next;
        loop {
            while cur < src.len() {
                let byte = src[cur];
                if !matches!(byte, b' ' | b'\n' | b'\r' | b'\t' | 0) {
                    break;
                }
                if byte == b'\n' {
                    self.line += 1;
                    self.line_start = cur + 1;
                    self.at_line_start = true;
                }
                cur += 1;
            }
            if cur >= src.len() {
                self.cur_start = cur;
                self.cur_end = cur;
                self.next = cur;
                self.cur_tok = Tok::Eof;
                return Ok(Tok::Eof);
            }
            if self.at_line_start && src[cur] == b'#' {
                let end = src[cur..].iter().position(|b| *b == b'\n').map_or(src.len(), |n| cur + n);
                if self.comments_are_tokens {
                    let mut limit = end;
                    while limit > self.line_start && matches!(src[limit - 1], b'\n' | b'\r') {
                        limit -= 1;
                    }
                    self.at_line_start = false;
                    self.cur_start = self.line_start;
                    self.cur_end = limit;
                    self.next = end;
                    self.cur_tok = Tok::Comment;
                    return Ok(Tok::Comment);
                }
                cur = end;
                continue;
            }
            break;
        }
        self.at_line_start = false;
        self.cur_start = cur;
        let byte = src[cur];
        let tok = if byte == b'(' {
            self.next = cur + 1;
            Tok::Left
        } else if byte == b')' {
            self.next = cur + 1;
            Tok::Right
        } else if self.knows_bar && byte == b'|' {
            self.next = cur + 1;
            Tok::Bar
        } else if byte == b'"' {
            self.read_string(cur + 1)?;
            Tok::String
        } else {
            let mut head = cur;
            let knows_bar = self.knows_bar;
            while head < src.len() {
                let b = src[head];
                if matches!(b, b' ' | b'\n' | b'\r' | b'\t' | 0 | b'(' | b')') || (knows_bar && b == b'|') {
                    break;
                }
                head += 1;
            }
            self.next = head;
            self.cur_end = head;
            if is_number(&src[cur..head]) { Tok::Number } else { Tok::Symbol }
        };
        if matches!(tok, Tok::Left | Tok::Right | Tok::Bar) {
            self.cur_end = cur + 1;
        }
        self.cur_tok = tok;
        Ok(tok)
    }

    pub fn read_bar_data(&mut self) -> Option<String> {
        let saved = self.clone();
        let src = self.src;
        let end = find_bar(src, self.next);
        let mut data = String::with_capacity((end - self.next).min(32 << 20));
        let mut cur = self.next;
        let mut prev = self.cur_tok;
        self.decoded = None;
        loop {
            while cur < src.len() {
                let byte = src[cur];
                if !matches!(byte, b' ' | b'\n' | b'\r' | b'\t' | 0) {
                    break;
                }
                if byte == b'\n' {
                    self.line += 1;
                    self.line_start = cur + 1;
                }
                cur += 1;
            }
            if cur >= src.len() {
                *self = saved;
                return None;
            }
            let byte = src[cur];
            if byte == b'|' {
                self.prev_tok = prev;
                self.cur_tok = Tok::Bar;
                self.cur_start = cur;
                self.cur_end = cur + 1;
                self.next = cur + 1;
                self.at_line_start = false;
                return Some(data);
            }
            if matches!(byte, b'#' | b'"' | b'(' | b')') {
                *self = saved;
                return None;
            }
            let mut head = cur;
            while head + 8 <= src.len() {
                let word = u64::from_le_bytes(src[head..head + 8].try_into().expect("eight bytes"));
                if has_separator_word(word) {
                    break;
                }
                head += 8;
            }
            while head < src.len() {
                let b = src[head];
                if matches!(b, b' ' | b'\n' | b'\r' | b'\t' | 0 | b'(' | b')' | b'|') {
                    break;
                }
                head += 1;
            }
            if is_number(&src[cur..head]) {
                *self = saved;
                return None;
            }
            data.push_str(self.src_str.get(cur..head).unwrap_or(""));
            self.prev_tok = prev;
            prev = Tok::Symbol;
            self.cur_tok = Tok::Symbol;
            self.cur_start = cur;
            self.cur_end = head;
            self.next = head;
            self.at_line_start = false;
            cur = head;
        }
    }

    fn read_string(&mut self, start: usize) -> Result<()> {
        let src = self.src;
        let mut head = start;
        let mut text: Option<Vec<u8>> = None;
        loop {
            if head >= src.len() {
                return Err(self.error("Unterminated delimited string"));
            }
            let byte = src[head];
            if byte == b'"' {
                self.next = head + 1;
                match text {
                    Some(buf) => {
                        self.decoded = Some(String::from_utf8_lossy(&buf).into_owned());
                        self.cur_end = head;
                    }
                    None => {
                        self.cur_start = start;
                        self.cur_end = head;
                    }
                }
                return Ok(());
            }
            if byte == b'\n' {
                return Err(self.error("Unterminated delimited string"));
            }
            if byte == b'\\' {
                let buf = text.get_or_insert_with(|| src[start..head].to_vec());
                head += 1;
                if head >= src.len() || src[head] == b'\n' {
                    return Err(self.error("Unterminated delimited string"));
                }
                let escaped = src[head];
                head += 1;
                let c = match escaped {
                    b'"' | b'\\' => escaped,
                    b'a' => 0x07,
                    b'b' => 0x08,
                    b'f' => 0x0c,
                    b'n' => b'\n',
                    b'r' => b'\r',
                    b't' => b'\t',
                    b'v' => 0x0b,
                    b'x' => {
                        let mut digits = 0;
                        while digits < 2 && head + digits < src.len() && src[head + digits].is_ascii_hexdigit() {
                            digits += 1;
                        }
                        if digits > 0 {
                            let value = (0..digits).fold(0u8, |value, i| value * 16 + hex_digit(src[head + i]));
                            head += digits;
                            value
                        } else {
                            b'x'
                        }
                    }
                    _ => {
                        head -= 1;
                        let mut digits = 0;
                        while digits < 3 && head + digits < src.len() && (b'0'..=b'7').contains(&src[head + digits]) {
                            digits += 1;
                        }
                        if digits > 0 {
                            let value = (0..digits).fold(0u32, |value, i| value * 8 + u32::from(src[head + i] - b'0'));
                            head += digits;
                            (value & 0xff) as u8
                        } else {
                            b'\\'
                        }
                    }
                };
                buf.push(c);
                continue;
            }
            if let Some(buf) = text.as_mut() {
                buf.push(byte);
            }
            head += 1;
        }
    }

    pub fn read_comment_lines(&mut self) -> Result<Option<Vec<String>>> {
        self.comments_are_tokens = true;
        let mut lines = None;
        let mut tok = self.next_tok()?;
        while tok == Tok::Comment {
            lines.get_or_insert_with(Vec::new).push(self.text().to_string());
            tok = self.next_tok()?;
        }
        self.comments_are_tokens = false;
        Ok(lines)
    }

    pub fn is_symbol(tok: Tok) -> bool {
        matches!(tok, Tok::Symbol | Tok::String)
    }

    pub fn need_left(&mut self) -> Result<()> {
        if self.next_tok()? != Tok::Left {
            return Err(self.expecting("("));
        }
        Ok(())
    }

    pub fn need_right(&mut self) -> Result<()> {
        if self.next_tok()? != Tok::Right {
            return Err(self.expecting(")"));
        }
        Ok(())
    }

    pub fn need_symbol(&mut self) -> Result<Tok> {
        let tok = self.next_tok()?;
        if !Self::is_symbol(tok) {
            return Err(self.expecting("a symbol"));
        }
        Ok(tok)
    }

    pub fn need_symbol_or_number(&mut self) -> Result<Tok> {
        let tok = self.next_tok()?;
        if !Self::is_symbol(tok) && tok != Tok::Number {
            return Err(self.expecting("a symbol or number"));
        }
        Ok(tok)
    }

    pub fn need_number(&mut self, expectation: &str) -> Result<Tok> {
        let tok = self.next_tok()?;
        if tok != Tok::Number {
            return Err(self.error(format!("need a number for '{expectation}'")));
        }
        Ok(tok)
    }

    pub fn expecting(&self, what: &str) -> PcbError {
        self.error(format!("Expecting '{what}'"))
    }

    pub fn unexpected(&self) -> PcbError {
        self.error(format!("Unexpected '{}'", self.text()))
    }

    pub fn parse_nm_cur(&self) -> Option<i32> {
        match self.decoded {
            None => parse_nm_fast(&self.src[self.cur_start..self.cur_end]),
            Some(_) => None,
        }
    }

    pub fn parse_double_cur(&self) -> Result<f64> {
        from_chars(self.text()).ok_or_else(|| self.error("Invalid floating point number"))
    }

    pub fn parse_double(&mut self, expectation: &str) -> Result<f64> {
        self.need_number(expectation)?;
        self.parse_double_cur()
    }

    pub fn parse_int_cur(&self) -> i32 {
        strtol(self.text(), 10) as i32
    }

    pub fn parse_int(&mut self, expectation: &str) -> Result<i32> {
        self.need_number(expectation)?;
        Ok(self.parse_int_cur())
    }

    pub fn parse_hex(&mut self) -> Result<i32> {
        self.next_tok()?;
        // Forced by MSVC: KiCad's parseHex returns strtol's long, which has 32 bits there, so a mask above LONG_MAX saturates.
        Ok(strtol(self.text(), 16).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32)
    }
}

pub fn strtol(text: &str, radix: u32) -> i64 {
    let text = text.trim_start();
    let (negative, digits) = match text.as_bytes().first() {
        Some(b'-') => (true, &text[1..]),
        Some(b'+') => (false, &text[1..]),
        _ => (false, text),
    };
    let digits = if radix == 16 { digits.strip_prefix("0x").or_else(|| digits.strip_prefix("0X")).unwrap_or(digits) } else { digits };
    let mut value: i64 = 0;
    for c in digits.chars() {
        let Some(d) = c.to_digit(radix) else { break };
        value = value.saturating_mul(i64::from(radix)).saturating_add(i64::from(d));
    }
    if negative { -value } else { value }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lexes_tokens_like_dsnlexer() {
        let mut lex = Lexer::new("# comment\n(kicad_pcb (version 20241229) \"a\\\"b\" 1.5e3 -x |bar|)");
        assert_eq!(lex.next_tok().unwrap(), Tok::Left);
        assert_eq!(lex.next_tok().unwrap(), Tok::Symbol);
        assert!(lex.is("kicad_pcb"));
        assert_eq!(lex.next_tok().unwrap(), Tok::Left);
        lex.next_tok().unwrap();
        assert_eq!(lex.next_tok().unwrap(), Tok::Number);
        assert_eq!(lex.parse_int_cur(), 20241229);
        assert_eq!(lex.next_tok().unwrap(), Tok::Right);
        assert_eq!(lex.next_tok().unwrap(), Tok::String);
        assert_eq!(lex.text(), "a\"b");
        assert_eq!(lex.next_tok().unwrap(), Tok::Number);
        assert_eq!(lex.parse_double_cur().unwrap(), 1500.0);
        assert_eq!(lex.next_tok().unwrap(), Tok::Symbol);
        assert_eq!(lex.next_tok().unwrap(), Tok::Symbol);
        assert_eq!(lex.text(), "|bar|");
        lex.set_knows_bar(true);
        assert_eq!(lex.next_tok().unwrap(), Tok::Right);
        assert_eq!(lex.next_tok().unwrap(), Tok::Eof);
        assert!(Lexer::new("\"abc\ndef\"").next_tok().is_err());
        assert_eq!(from_chars("12mm"), Some(12.0));
        assert_eq!(from_chars("+1"), None);
        assert_eq!(from_chars(".5"), Some(0.5));
    }

    #[test]
    fn a_number_read_from_non_ascii_text_fails_without_a_panic() {
        for text in ["\u{e9}\u{e9}", "-\u{e9}\u{e9}", "\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}", "in\u{e9}"] {
            assert_eq!(from_chars(text), None, "{text}");
        }
        assert_eq!(from_chars("-INFINITY"), Some(f64::NEG_INFINITY));
    }

    #[test]
    fn legacy_visible_elements_above_long_max_saturate_like_msvc_strtol() {
        let mut lex = Lexer::new("FFFCFF7F 7FFDFE7F");
        assert_eq!(lex.parse_hex().unwrap(), 0x7FFF_FFFF);
        assert_eq!(lex.parse_hex().unwrap(), 0x7FFD_FE7F);
    }
}
