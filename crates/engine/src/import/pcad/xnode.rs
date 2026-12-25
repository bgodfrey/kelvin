// Port of KiCad 10.0.8 pcbnew/pcb_io/pcad/s_expr_loader.cpp (LoadInputFile), with the parts of common/dsnlexer.cpp
// (NextTok in KiCad mode, without the bar token) and of wxXmlNode that it uses.


const ACCEL_ASCII_KEYWORD: &[u8] = b"ACCEL_ASCII";
pub const ROOT_NAME: &str = "www.lura.sk";

pub struct XNode {
    pub name: String,
    pub text: Option<String>,
    attribute: Option<String>,
    parent: Option<usize>,
    first_child: Option<usize>,
    last_child: Option<usize>,
    next: Option<usize>,
}

pub struct XDoc {
    nodes: Vec<XNode>,
    pub root: usize,
}

#[derive(PartialEq)]
enum Tok {
    Eof,
    Left,
    Right,
    Str,
    Other,
}

struct Lexer<'a> {
    rest: &'a [u8],
    line: &'a [u8],
    next: usize,
    text: Vec<u8>,
    at_eof: bool,
}

use crate::io_error::IoError;
use crate::ctext::is_dsn_space as is_space;

fn is_sep(c: u8) -> bool {
    is_space(c) || c == b'(' || c == b')'
}

impl Lexer<'_> {
    fn read_line(&mut self) -> bool {
        if self.rest.is_empty() {
            return false;
        }
        let length = self.rest.iter().position(|&b| b == b'\n').map_or(self.rest.len(), |at| at + 1);
        self.line = &self.rest[..length];
        self.rest = &self.rest[length..];
        self.next = 0;
        true
    }

    fn next_tok(&mut self) -> Result<Tok, IoError> {
        if self.at_eof {
            return Ok(Tok::Eof);
        }
        let mut cur = self.next;
        let mut fresh_line = false;
        loop {
            if cur >= self.line.len() || fresh_line {
                if !fresh_line {
                    if !self.read_line() {
                        self.at_eof = true;
                        return Ok(Tok::Eof);
                    }
                    cur = 0;
                }
                fresh_line = false;
                while cur < self.line.len() && is_space(self.line[cur]) {
                    cur += 1;
                }
                if cur < self.line.len() && self.line[cur] == b'#' {
                    cur = self.line.len();
                    continue;
                }
            } else {
                while cur < self.line.len() && is_space(self.line[cur]) {
                    cur += 1;
                }
            }
            if cur < self.line.len() {
                break;
            }
        }
        let line = self.line;
        let limit = line.len();
        match line[cur] {
            b'(' => {
                self.text = vec![b'('];
                self.next = cur + 1;
                return Ok(Tok::Left);
            }
            b')' => {
                self.text = vec![b')'];
                self.next = cur + 1;
                return Ok(Tok::Right);
            }
            b'"' => {
                self.text.clear();
                let mut head = cur + 1;
                while head < limit {
                    match line[head] {
                        b'\\' => {
                            head += 1;
                            if head >= limit {
                                break;
                            }
                            let escape = line[head];
                            head += 1;
                            let c = match escape {
                                b'"' | b'\\' => escape,
                                b'a' => 0x07,
                                b'b' => 0x08,
                                b'f' => 0x0c,
                                b'n' => b'\n',
                                b'r' => b'\r',
                                b't' => 0x09,
                                b'v' => 0x0b,
                                b'x' => {
                                    let digits = line[head..].iter().take(2).take_while(|b| b.is_ascii_hexdigit()).count();
                                    let c = if digits > 0 { radix(&line[head..head + digits], 16) } else { b'x' };
                                    head += digits;
                                    c
                                }
                                _ => {
                                    head -= 1;
                                    let digits = line[head..].iter().take(3).take_while(|b| (b'0'..=b'7').contains(b)).count();
                                    let c = if digits > 0 { radix(&line[head..head + digits], 8) } else { b'\\' };
                                    head += digits;
                                    c
                                }
                            };
                            self.text.push(c);
                        }
                        b'"' => {
                            self.next = head + 1;
                            return Ok(Tok::Str);
                        }
                        c => {
                            self.text.push(c);
                            head += 1;
                        }
                    }
                }
                return Err(IoError::new("Unterminated delimited string"));
            }
            _ => {}
        }
        let mut head = cur;
        while head < limit && !is_sep(line[head]) {
            head += 1;
        }
        self.text = line[cur..head].to_vec();
        self.next = head;
        Ok(Tok::Other)
    }
}

fn radix(digits: &[u8], radix: u32) -> u8 {
    u32::from_str_radix(std::str::from_utf8(digits).expect("ASCII digits"), radix).expect("checked digits") as u8
}

const CP1251_HIGH: [u16; 64] = [
    0x0402, 0x0403, 0x201A, 0x0453, 0x201E, 0x2026, 0x2020, 0x2021, 0x20AC, 0x2030, 0x0409, 0x2039, 0x040A, 0x040C, 0x040B,
    0x040F, 0x0452, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x0098, 0x2122, 0x0459, 0x203A, 0x045A, 0x045C,
    0x045B, 0x045F, 0x00A0, 0x040E, 0x045E, 0x0408, 0x00A4, 0x0490, 0x00A6, 0x00A7, 0x0401, 0x00A9, 0x0404, 0x00AB, 0x00AC,
    0x00AD, 0x00AE, 0x0407, 0x00B0, 0x00B1, 0x0406, 0x0456, 0x0491, 0x00B5, 0x00B6, 0x00B7, 0x0451, 0x2116, 0x0454, 0x00BB,
    0x0458, 0x0405, 0x0455, 0x0457,
];

fn from_cp1251(text: &[u8]) -> String {
    text.iter()
        .take_while(|&&b| b != 0)
        .map(|&b| match b {
            0..=0x7f => b as char,
            0x80..=0xbf => char::from_u32(u32::from(CP1251_HIGH[b as usize - 0x80])).expect("a code point"),
            _ => char::from_u32(0x0410 + (u32::from(b) - 0xc0)).expect("a Cyrillic letter"),
        })
        .collect()
}

impl XDoc {
    fn add(&mut self, parent: Option<usize>, name: String, text: Option<String>) -> usize {
        let index = self.nodes.len();
        self.nodes.push(XNode { name, text, attribute: None, parent, first_child: None, last_child: None, next: None });
        if let Some(parent) = parent {
            match self.nodes[parent].last_child {
                Some(last) => self.nodes[last].next = Some(index),
                None => self.nodes[parent].first_child = Some(index),
            }
            self.nodes[parent].last_child = Some(index);
        }
        index
    }

    pub fn name(&self, node: usize) -> &str {
        &self.nodes[node].name
    }

    pub fn parent(&self, node: usize) -> Option<usize> {
        self.nodes[node].parent
    }

    pub fn children(&self, node: usize) -> Option<usize> {
        self.nodes[node].first_child
    }

    pub fn next(&self, node: usize) -> Option<usize> {
        self.nodes[node].next
    }

    pub fn attribute(&self, node: usize, value: &mut String) -> bool {
        match &self.nodes[node].attribute {
            Some(name) => {
                *value = name.clone();
                true
            }
            None => false,
        }
    }

    pub fn content(&self, node: usize) -> String {
        let mut child = self.children(node);
        while let Some(at) = child {
            if let Some(text) = &self.nodes[at].text {
                return text.clone();
            }
            child = self.next(at);
        }
        String::new()
    }

    pub fn find(&self, node: usize, tag: &str) -> Option<usize> {
        let mut child = self.children(node);
        while let Some(at) = child {
            if self.nodes[at].text.is_none() && self.nodes[at].name.eq_ignore_ascii_case(tag) {
                return Some(at);
            }
            child = self.next(at);
        }
        None
    }

    pub fn top(&self, node: usize) -> Option<usize> {
        let mut at = Some(node);
        while let Some(index) = at {
            if self.nodes[index].name == ROOT_NAME {
                return Some(index);
            }
            at = self.parent(index);
        }
        None
    }

    pub fn load(bytes: &[u8]) -> Result<XDoc, IoError> {
        if !bytes.starts_with(ACCEL_ASCII_KEYWORD) {
            return Err(IoError::new("Unknown file type"));
        }
        let mut doc = XDoc { nodes: Vec::new(), root: 0 };
        let mut lexer = Lexer { rest: bytes, line: &[], next: 0, text: Vec::new(), at_eof: false };
        let mut open = doc.add(None, ROOT_NAME.to_string(), None);
        let mut last: Option<usize> = None;
        loop {
            match lexer.next_tok()? {
                Tok::Eof => break,
                Tok::Right => open = doc.parent(open).ok_or_else(|| IoError::new("Unexpected right paren"))?,
                Tok::Left => {
                    lexer.next_tok()?;
                    let node = doc.add(Some(open), from_cp1251(&lexer.text), None);
                    open = node;
                    last = Some(node);
                }
                tok => {
                    let Some(last) = last else { continue };
                    let text = from_cp1251(&lexer.text);
                    if tok == Tok::Str {
                        let attribute = &mut doc.nodes[open].attribute;
                        *attribute = Some(match attribute.take() {
                            Some(name) => format!("{name} {text}"),
                            None => text,
                        });
                    } else if !text.is_empty() {
                        let content = format!("{} {text}", doc.content(last));
                        match doc.children(last) {
                            Some(child) => doc.nodes[child].text = Some(content),
                            None => {
                                doc.add(Some(last), String::new(), Some(content));
                            }
                        }
                    }
                }
            }
        }
        doc.root = open;
        Ok(doc)
    }
}
