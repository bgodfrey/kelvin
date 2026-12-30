// Port of KiCad 10.0.8 common/io/kicad/kicad_io_utils.cpp (Prettify) and common/richio.cpp (Quotes).

use std::borrow::Cow;
use std::fmt;
use std::ops::Range;

#[derive(Debug, Clone, PartialEq)]
pub enum Node<'a> {
    List(List<'a>),
    Atom(Atom<'a>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct List<'a> {
    pub items: Vec<Node<'a>>,
    pub span: Range<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Atom<'a> {
    pub raw: &'a str,
    pub quoted: bool,
    pub start: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParseError {
    pub offset: usize,
    pub kind: ParseErrorKind,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ParseErrorKind {
    UnexpectedEnd,
    UnexpectedClose,
    UnterminatedString,
    NoRootList,
    TrailingContent,
    TooDeep,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?} at byte {}", self.kind, self.offset)
    }
}

impl std::error::Error for ParseError {}

const MAX_OPEN_LISTS: usize = 1_000;

pub struct Partial<'a> {
    pub root: List<'a>,
    pub unfinished: Option<List<'a>>,
    pub error: Option<ParseError>,
}

pub fn parse(src: &str) -> Result<List<'_>, ParseError> {
    parse_with(src, true)
}

pub fn parse_without_comments(src: &str) -> Result<List<'_>, ParseError> {
    parse_with(src, false)
}

#[derive(Default)]
struct Unclosed<'a> {
    lists: Vec<(usize, usize)>,
    items: Vec<Node<'a>>,
}

fn parse_with(src: &str, comments: bool) -> Result<List<'_>, ParseError> {
    let (list, end) = read(src, &mut Unclosed::default(), comments)?;
    match trailing_content(src, end, comments) {
        Some(error) => Err(error),
        None => Ok(list),
    }
}

pub fn parse_partial(src: &str) -> Result<Partial<'_>, ParseError> {
    let mut open = Unclosed::default();
    match read(src, &mut open, true) {
        Ok((root, end)) => Ok(Partial { root, unfinished: None, error: trailing_content(src, end, true) }),
        Err(error) => {
            let Unclosed { lists, mut items } = open;
            if let Some(&(_, deeper)) = lists.get(2) {
                items.truncate(deeper);
            }
            let unfinished = lists.get(1).map(|&(start, first)| List { items: items.split_off(first), span: start..src.len() });
            match lists.first() {
                Some(&(start, _)) => Ok(Partial { root: List { items, span: start..src.len() }, unfinished, error: Some(error) }),
                None => Err(error),
            }
        }
    }
}

fn trailing_content(src: &str, end: usize, comments: bool) -> Option<ParseError> {
    let rest = skip_blank(src.as_bytes(), end, comments);
    (rest != src.len()).then_some(ParseError { offset: rest, kind: ParseErrorKind::TrailingContent })
}

fn read<'a>(src: &'a str, open: &mut Unclosed<'a>, comments: bool) -> Result<(List<'a>, usize), ParseError> {
    let bytes = src.as_bytes();
    let mut pos = skip_blank(bytes, 0, comments);
    if bytes.get(pos) != Some(&b'(') {
        return Err(ParseError { offset: pos, kind: ParseErrorKind::NoRootList });
    }
    loop {
        pos = skip_blank(bytes, pos, comments);
        let Some(&byte) = bytes.get(pos) else {
            return Err(ParseError { offset: pos, kind: ParseErrorKind::UnexpectedEnd });
        };
        match byte {
            b'(' => {
                if open.lists.len() == MAX_OPEN_LISTS {
                    return Err(ParseError { offset: pos, kind: ParseErrorKind::TooDeep });
                }
                open.lists.push((pos, open.items.len()));
                pos += 1;
            }
            b')' => {
                let (start, first) = open.lists.pop().ok_or(ParseError { offset: pos, kind: ParseErrorKind::UnexpectedClose })?;
                pos += 1;
                let list = List { items: open.items.drain(first..).collect(), span: start..pos };
                if open.lists.is_empty() {
                    return Ok((list, pos));
                }
                open.items.push(Node::List(list));
            }
            b'"' => {
                let end = string_end(bytes, pos + 1).ok_or(ParseError { offset: pos, kind: ParseErrorKind::UnterminatedString })?;
                let atom = Atom { raw: &src[pos + 1..end], quoted: true, start: pos };
                open.items.push(Node::Atom(atom));
                pos = end + 1;
            }
            _ => {
                let end = atom_end(bytes, pos);
                let atom = Atom { raw: &src[pos..end], quoted: false, start: pos };
                open.items.push(Node::Atom(atom));
                pos = end;
            }
        }
    }
}

fn is_whitespace(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r')
}

fn skip_whitespace(bytes: &[u8], mut pos: usize) -> usize {
    while bytes.get(pos).is_some_and(|b| is_whitespace(*b)) {
        pos += 1;
    }
    pos
}

fn skip_blank(bytes: &[u8], mut pos: usize, comments: bool) -> usize {
    loop {
        pos = skip_whitespace(bytes, pos);
        if !comments || bytes.get(pos) != Some(&b'#') || !first_on_its_line(bytes, pos) {
            return pos;
        }
        while bytes.get(pos).is_some_and(|b| *b != b'\n') {
            pos += 1;
        }
    }
}

fn first_on_its_line(bytes: &[u8], pos: usize) -> bool {
    bytes[..pos].iter().rev().find(|b| !matches!(b, b' ' | b'\t' | b'\r' | 0)).is_none_or(|b| *b == b'\n')
}

const BYTE_ONES: u64 = 0x0101_0101_0101_0101;
const BYTE_HIGHS: u64 = 0x8080_8080_8080_8080;

fn byte_hits(word: u64, byte: u8) -> u64 {
    let diff = word ^ (BYTE_ONES * u64::from(byte));
    diff.wrapping_sub(BYTE_ONES) & !diff & BYTE_HIGHS
}

fn atom_end(bytes: &[u8], mut pos: usize) -> usize {
    while pos + 8 <= bytes.len() {
        let word = u64::from_le_bytes(bytes[pos..pos + 8].try_into().expect("eight bytes"));
        let mask = word.wrapping_sub(BYTE_ONES * 0x2a) & !word & BYTE_HIGHS;
        if mask != 0 {
            pos += (mask.trailing_zeros() / 8) as usize;
            break;
        }
        pos += 8;
    }
    while pos < bytes.len() {
        let byte = bytes[pos];
        if is_whitespace(byte) || byte == b'(' || byte == b')' {
            break;
        }
        pos += 1;
    }
    pos
}

fn string_end(bytes: &[u8], mut pos: usize) -> Option<usize> {
    while pos + 8 <= bytes.len() {
        let word = u64::from_le_bytes(bytes[pos..pos + 8].try_into().expect("eight bytes"));
        let mask = byte_hits(word, b'"') | byte_hits(word, b'\\') | byte_hits(word, b'\n');
        if mask == 0 {
            pos += 8;
            continue;
        }
        pos += (mask.trailing_zeros() / 8) as usize;
        match bytes[pos] {
            b'"' => return Some(pos),
            b'\n' => return None,
            _ => {
                if bytes.get(pos + 1) == Some(&b'\n') {
                    return None;
                }
                pos += 2;
            }
        }
    }
    loop {
        match *bytes.get(pos)? {
            b'"' => return Some(pos),
            b'\n' => return None,
            b'\\' if bytes.get(pos + 1) == Some(&b'\n') => return None,
            b'\\' => pos += 2,
            _ => pos += 1,
        }
    }
}

impl<'a> Node<'a> {
    pub fn as_list(&self) -> Option<&List<'a>> {
        match self {
            Node::List(list) => Some(list),
            Node::Atom(_) => None,
        }
    }

    pub fn as_atom(&self) -> Option<&Atom<'a>> {
        match self {
            Node::Atom(atom) => Some(atom),
            Node::List(_) => None,
        }
    }

    pub fn span(&self) -> Range<usize> {
        match self {
            Node::List(list) => list.span.clone(),
            Node::Atom(atom) => atom.span(),
        }
    }
}

impl<'a> List<'a> {
    pub fn name(&self) -> &'a str {
        match self.items.first() {
            Some(Node::Atom(atom)) if !atom.quoted => atom.raw,
            _ => "",
        }
    }

    pub fn args(&self) -> &[Node<'a>] {
        self.items.get(1..).unwrap_or(&[])
    }

    pub fn children(&self) -> impl Iterator<Item = &List<'a>> {
        self.items.iter().filter_map(Node::as_list)
    }

    pub fn child(&self, name: &str) -> Option<&List<'a>> {
        self.children().find(|list| list.name() == name)
    }

    pub fn atom(&self, index: usize) -> Option<&Atom<'a>> {
        self.args().get(index).and_then(Node::as_atom)
    }
}

impl<'a> Atom<'a> {
    pub fn span(&self) -> Range<usize> {
        let quotes = if self.quoted { 2 } else { 0 };
        self.start..self.start + self.raw.len() + quotes
    }

    pub fn text(&self) -> Cow<'a, str> {
        if !self.quoted || !self.raw.contains('\\') {
            return Cow::Borrowed(self.raw);
        }
        Cow::Owned(unescape(self.raw))
    }

    pub fn f64(&self) -> Option<f64> {
        self.raw.parse().ok()
    }

    pub fn i64(&self) -> Option<i64> {
        self.raw.parse().ok()
    }
}

fn unescape(raw: &str) -> String {
    let mut text = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            text.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => text.push('\n'),
            Some('r') => text.push('\r'),
            Some('t') => text.push('\t'),
            Some('a') => text.push('\x07'),
            Some('b') => text.push('\x08'),
            Some('f') => text.push('\x0c'),
            Some('v') => text.push('\x0b'),
            Some('x') => {
                let mut code = 0u32;
                let mut digits = 0;
                while digits < 2 && let Some(digit) = chars.peek().and_then(|c| c.to_digit(16)) {
                    code = code * 16 + digit;
                    digits += 1;
                    chars.next();
                }
                text.push(char::from_u32(code).unwrap_or('\u{fffd}'));
            }
            Some(first @ '0'..='7') => {
                let mut code = first.to_digit(8).expect("an octal digit");
                let mut digits = 1;
                while digits < 3 && let Some(digit) = chars.peek().and_then(|c| c.to_digit(8)) {
                    code = code * 8 + digit;
                    digits += 1;
                    chars.next();
                }
                text.push(char::from_u32(code).unwrap_or('\u{fffd}'));
            }
            Some(other) => text.push(other),
            None => {}
        }
    }
    text
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormatMode {
    Normal,
    CompactTextProperties,
    LibraryTable,
}

#[derive(Default)]
pub struct Writer {
    out: String,
}

impl Writer {
    pub fn new() -> Writer {
        Writer::default()
    }

    pub fn open(&mut self, name: &str) -> &mut Writer {
        self.separate();
        self.out.push('(');
        self.out.push_str(name);
        self
    }

    pub fn close(&mut self) -> &mut Writer {
        self.out.push(')');
        self
    }

    pub fn sym(&mut self, token: &str) -> &mut Writer {
        self.separate();
        self.out.push_str(token);
        self
    }

    pub fn string(&mut self, value: &str) -> &mut Writer {
        self.separate();
        self.out.push('"');
        for c in value.chars() {
            match c {
                '\n' => self.out.push_str("\\n"),
                '\r' => self.out.push_str("\\r"),
                '\\' => self.out.push_str("\\\\"),
                '"' => self.out.push_str("\\\""),
                other => self.out.push(other),
            }
        }
        self.out.push('"');
        self
    }

    pub fn raw(&mut self, source: &str) -> &mut Writer {
        self.separate();
        self.out.push_str(source);
        self
    }

    pub fn append(&mut self, part: Writer) -> &mut Writer {
        if !part.out.is_empty() {
            self.separate();
            self.out.push_str(&part.out);
        }
        self
    }

    pub fn finish(self, mode: FormatMode) -> String {
        prettify(&self.out, mode)
    }

    fn separate(&mut self) {
        if !self.out.is_empty() {
            self.out.push(' ');
        }
    }
}

const XY_COLUMN_LIMIT: usize = 99;
const TOKEN_WRAP_COLUMN: usize = 72;

pub fn prettify(source: &str, mode: FormatMode) -> String {
    if mode == FormatMode::Normal && source.len() >= PARALLEL_PRETTIFY_BYTES {
        prettify_in_parallel(source).unwrap_or_else(|| prettify_serial(source, mode))
    } else {
        prettify_serial(source, mode)
    }
}

const PARALLEL_PRETTIFY_BYTES: usize = 1 << 20;
const PRETTIFY_PART_BYTES: usize = 1 << 18;

fn prettify_serial(src: &str, mode: FormatMode) -> String {
    let mut pretty = Pretty::new(src.len(), false);
    pretty.run(src, 0..src.len(), mode);
    let mut out = pretty.out;
    out.push('\n');
    out
}

fn top_level_item_starts(src: &[u8]) -> Vec<usize> {
    let mut starts = Vec::new();
    let mut depth = 0usize;
    let mut in_quote = false;
    let mut backslash_count = 0usize;
    let mut last_start = 0usize;
    let mut cursor = 0usize;
    while cursor < src.len() {
        if in_quote {
            if cursor + 8 <= src.len() {
                let word = u64::from_le_bytes(src[cursor..cursor + 8].try_into().expect("eight bytes"));
                let mask = byte_hits(word, b'"') | byte_hits(word, b'\\');
                let shift = if mask != 0 { (mask.trailing_zeros() / 8) as usize } else { 8 };
                if shift > 0 {
                    backslash_count = 0;
                }
                cursor += shift;
                if mask == 0 {
                    continue;
                }
            }
            let byte = src[cursor];
            if byte == b'\\' {
                backslash_count += 1;
            } else {
                if byte == b'"' && backslash_count & 1 == 0 {
                    in_quote = false;
                }
                backslash_count = 0;
            }
            cursor += 1;
            continue;
        }
        if cursor + 8 <= src.len() {
            let word = u64::from_le_bytes(src[cursor..cursor + 8].try_into().expect("eight bytes"));
            let mask = byte_hits(word, b'(') | byte_hits(word, b')') | byte_hits(word, b'"');
            if mask == 0 {
                cursor += 8;
                continue;
            }
            cursor += (mask.trailing_zeros() / 8) as usize;
        }
        let byte = src[cursor];
        match byte {
            b'(' => {
                if depth == 1 && cursor - last_start >= PRETTIFY_PART_BYTES && !src[cursor + 1..].starts_with(b"xy ") {
                    starts.push(cursor);
                    last_start = cursor;
                }
                depth += 1;
            }
            b')' => depth = depth.saturating_sub(1),
            b'"' => in_quote = true,
            _ => {}
        }
        cursor += 1;
    }
    starts
}

fn prettify_in_parallel(src: &str) -> Option<String> {
    use rayon::prelude::*;
    let starts = top_level_item_starts(src.as_bytes());
    if starts.is_empty() {
        return None;
    }
    let mut bounds = vec![0];
    bounds.extend(starts);
    bounds.push(src.len());
    let parts: Vec<Pretty> = bounds
        .par_windows(2)
        .enumerate()
        .map(|(index, range)| {
            let mut pretty = Pretty::new(range[1] - range[0], index > 0);
            pretty.run(src, range[0]..range[1], FormatMode::Normal);
            pretty
        })
        .collect();
    if !parts[..parts.len() - 1].iter().all(Pretty::ends_between_top_level_items) {
        return None;
    }
    let mut out = String::with_capacity(parts.iter().map(|part| part.out.len()).sum::<usize>() + 1);
    for part in parts {
        out.push_str(&part.out);
    }
    out.push('\n');
    Some(out)
}

fn plain_end(src: &[u8], mut cursor: usize, end: usize, in_quote: bool) -> usize {
    if in_quote {
        while cursor < end {
            let byte = src[cursor];
            if byte == b'"' || byte == b'\\' {
                break;
            }
            cursor += 1;
        }
    } else {
        while cursor < end {
            let byte = src[cursor];
            if is_whitespace(byte) || matches!(byte, b'(' | b')' | b'\\' | b'"') {
                break;
            }
            cursor += 1;
        }
    }
    cursor
}

struct Pretty {
    out: String,
    started: bool,
    list_depth: usize,
    lib_depth: usize,
    last_non_whitespace: u8,
    in_quote: bool,
    has_inserted_space: bool,
    in_multi_line_list: bool,
    in_xy: bool,
    in_short_form: bool,
    in_lib_row: bool,
    short_form_depth: usize,
    column: usize,
    backslash_count: usize,
}

impl Pretty {
    fn new(capacity: usize, between_top_level_items: bool) -> Pretty {
        Pretty {
            out: String::with_capacity(capacity),
            started: between_top_level_items,
            list_depth: usize::from(between_top_level_items),
            lib_depth: 0,
            last_non_whitespace: 0,
            in_quote: false,
            has_inserted_space: false,
            in_multi_line_list: false,
            in_xy: false,
            in_short_form: false,
            in_lib_row: false,
            short_form_depth: 0,
            column: 0,
            backslash_count: 0,
        }
    }

    fn ends_between_top_level_items(&self) -> bool {
        self.list_depth == 1
            && !self.in_quote
            && !self.in_multi_line_list
            && !self.in_short_form
            && !self.in_lib_row
            && self.short_form_depth == 0
            && self.backslash_count == 0
    }

    fn newline(&mut self, depth: usize) {
        self.out.push('\n');
        for _ in 0..depth {
            self.out.push('\t');
        }
    }

    fn run(&mut self, src_text: &str, range: Range<usize>, mode: FormatMode) {
        let src = src_text.as_bytes();
        let text_special_case = mode == FormatMode::CompactTextProperties;
        let lib_special_case = mode == FormatMode::LibraryTable;
        let is_xy = |at: usize| src[at + 1..].starts_with(b"xy ");
        let list_name = |at: usize| {
            let rest = &src[at + 1..];
            &rest[..rest.iter().position(|b| !b.is_ascii_alphabetic()).unwrap_or(rest.len())]
        };
        let is_short_form =
            |at: usize| matches!(list_name(at), b"font" | b"stroke" | b"fill" | b"teardrop" | b"offset" | b"rotate" | b"scale");

        let end = range.end;
        let mut cursor = range.start;
        while cursor < end {
            let byte = src[cursor];
            if is_whitespace(byte) && !self.in_quote {
                let mut next = cursor + 1;
                while next < src.len() && is_whitespace(src[next]) {
                    next += 1;
                }
                let next_byte = src.get(next).copied().unwrap_or(0);
                if !self.has_inserted_space && self.list_depth > 0 && self.last_non_whitespace != b'(' && next_byte != b')' && next_byte != b'(' {
                    if self.in_xy || self.column < TOKEN_WRAP_COLUMN {
                        self.out.push(' ');
                        self.column += 1;
                    } else if self.in_short_form || self.in_lib_row {
                        self.out.push(' ');
                    } else {
                        let depth = self.list_depth;
                        self.newline(depth);
                        self.column = depth;
                        self.in_multi_line_list = true;
                    }
                    self.has_inserted_space = true;
                }
                cursor = next.min(end);
                continue;
            }

            self.has_inserted_space = false;
            if byte == b'(' && !self.in_quote {
                let current_is_xy = is_xy(cursor);
                let current_is_short_form = text_special_case && is_short_form(cursor);
                let current_is_lib = lib_special_case && list_name(cursor) == b"lib";

                if !self.started && self.out.is_empty() {
                    self.out.push('(');
                    self.column += 1;
                    self.started = true;
                } else if (self.in_xy && current_is_xy && self.column < XY_COLUMN_LIMIT) || self.in_short_form || self.in_lib_row {
                    self.out.push_str(" (");
                    self.column += 2;
                } else {
                    let depth = self.list_depth;
                    self.newline(depth);
                    self.out.push('(');
                    self.column = depth + 1;
                }

                self.in_xy = current_is_xy;
                if current_is_short_form {
                    self.in_short_form = true;
                    self.short_form_depth = self.list_depth;
                } else if current_is_lib {
                    self.in_lib_row = true;
                    self.lib_depth = self.list_depth;
                }
                self.list_depth += 1;
                self.last_non_whitespace = byte;
                cursor += 1;
                continue;
            }
            if byte == b')' && !self.in_quote {
                self.list_depth = self.list_depth.saturating_sub(1);

                if self.in_short_form {
                    self.out.push(')');
                    self.column += 1;
                } else if self.in_lib_row && self.list_depth == self.lib_depth {
                    self.out.push(')');
                    self.in_lib_row = false;
                } else if self.last_non_whitespace == b')' || self.in_multi_line_list {
                    let depth = self.list_depth;
                    self.newline(depth);
                    self.out.push(')');
                    self.column = depth + 1;
                    self.in_multi_line_list = false;
                } else {
                    self.out.push(')');
                    self.column += 1;
                }

                if self.short_form_depth == self.list_depth {
                    self.in_short_form = false;
                    self.short_form_depth = 0;
                }
                self.last_non_whitespace = byte;
                cursor += 1;
                continue;
            }

            let stop = plain_end(src, cursor, end, self.in_quote);
            if stop > cursor {
                self.out.push_str(&src_text[cursor..stop]);
                self.column += stop - cursor;
                self.backslash_count = 0;
                self.last_non_whitespace = src[stop - 1];
                cursor = stop;
                continue;
            }

            if byte == b'\\' {
                self.backslash_count += 1;
            } else {
                if byte == b'"' && self.backslash_count & 1 == 0 {
                    self.in_quote = !self.in_quote;
                }
                self.backslash_count = 0;
            }
            self.out.push(char::from(byte));
            self.column += 1;
            self.last_non_whitespace = byte;
            cursor += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_broken_input() {
        assert_eq!(parse("(a (b)").unwrap_err().kind, ParseErrorKind::UnexpectedEnd);
        assert_eq!(parse("(a \"b)").unwrap_err().kind, ParseErrorKind::UnterminatedString);
        assert_eq!(parse("(a) (b)").unwrap_err().kind, ParseErrorKind::TrailingContent);
        assert_eq!(parse("a").unwrap_err().kind, ParseErrorKind::NoRootList);
    }

    #[test]
    fn a_cut_file_keeps_the_complete_items_of_the_root_and_of_the_list_that_was_open_in_it() {
        let partial = parse_partial("(a (b 1) (c (d 2) (e (f 3) (g").unwrap();
        assert_eq!(partial.error.unwrap().kind, ParseErrorKind::UnexpectedEnd);
        assert_eq!((partial.root.items.len(), partial.root.child("b").is_some()), (2, true));
        let unfinished = partial.unfinished.unwrap();
        assert_eq!((unfinished.name(), unfinished.items.len(), unfinished.child("d").is_some()), ("c", 2, true));
        let shallow = parse_partial("(a (b 1) 2").unwrap();
        assert_eq!((shallow.root.items.len(), shallow.unfinished.is_none()), (3, true));
    }

    #[test]
    fn a_line_whose_first_non_blank_byte_is_a_hash_is_a_comment_as_in_dsnlexer() {
        let src = "# before the root\n(kicad_sch\n  # indented ) \" (\n\t#another\r\n  (version 7) (name #1)\n)\n# after\n";
        let root = parse(src).unwrap();
        assert_eq!(root.items.len(), 3);
        assert_eq!(root.child("name").unwrap().atom(0).unwrap().raw, "#1");
        assert!(parse_partial(src).unwrap().error.is_none());
    }
}
