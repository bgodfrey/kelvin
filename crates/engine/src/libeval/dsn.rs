// Port of KiCad 10.0.8 common/dsnlexer.cpp (NextTok in KiCad mode, with a string source) and common/drc_rules.keywords (DRC_RULES_LEXER).

use std::fmt;

macro_rules! keywords {
    ($($variant:ident = $text:literal),* $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum Kw { $($variant),* }

        impl Kw {
            pub fn from_text(text: &str) -> Option<Kw> {
                match text { $($text => Some(Kw::$variant),)* _ => None }
            }

            pub fn text(self) -> &'static str {
                match self { $(Kw::$variant => $text),* }
            }
        }
    };
}

keywords! {
    AnnularWidth = "annular_width",
    Assertion = "assertion",
    AssignComponentClass = "assign_component_class",
    BoardEdge = "board_edge",
    BridgedMask = "bridged_mask",
    BlindVia = "blind_via",
    BuriedVia = "buried_via",
    Clearance = "clearance",
    Condition = "condition",
    ConnectionWidth = "connection_width",
    Constraint = "constraint",
    CourtyardClearance = "courtyard_clearance",
    Creepage = "creepage",
    DiffPairGap = "diff_pair_gap",
    DiffPairUncoupled = "diff_pair_uncoupled",
    Disallow = "disallow",
    EdgeClearance = "edge_clearance",
    Error = "error",
    Exclusion = "exclusion",
    Footprint = "footprint",
    Graphic = "graphic",
    Hole = "hole",
    HoleAspectRatio = "hole_aspect_ratio",
    HoleClearance = "hole_clearance",
    HoleSize = "hole_size",
    HoleToHole = "hole_to_hole",
    Ignore = "ignore",
    Inner = "inner",
    Layer = "layer",
    Length = "length",
    Max = "max",
    MechanicalClearance = "mechanical_clearance",
    MechanicalHoleClearance = "mechanical_hole_clearance",
    MicroVia = "micro_via",
    MicroviaStackDepth = "microvia_stack_depth",
    Min = "min",
    Net = "net",
    MinResolvedSpokes = "min_resolved_spokes",
    None = "none",
    Npth = "npth",
    Opt = "opt",
    Outer = "outer",
    Pad = "pad",
    Pth = "pth",
    PhysicalClearance = "physical_clearance",
    PhysicalHoleClearance = "physical_hole_clearance",
    ReturnPath = "return_path",
    Rule = "rule",
    StubLength = "stub_length",
    Severity = "severity",
    SilkClearance = "silk_clearance",
    Skew = "skew",
    SolderMaskExpansion = "solder_mask_expansion",
    SolderPasteAbsMargin = "solder_paste_abs_margin",
    SolderPasteRelMargin = "solder_paste_rel_margin",
    SolderMaskSliver = "solder_mask_sliver",
    Solid = "solid",
    Text = "text",
    TextHeight = "text_height",
    TextThickness = "text_thickness",
    ThermalReliefs = "thermal_reliefs",
    ThermalReliefGap = "thermal_relief_gap",
    ThermalSpokeWidth = "thermal_spoke_width",
    ThroughVia = "through_via",
    Track = "track",
    TrackAngle = "track_angle",
    TrackWidth = "track_width",
    TrackSegmentLength = "track_segment_length",
    Version = "version",
    Via = "via",
    ViaCount = "via_count",
    ViaDangling = "via_dangling",
    ViaDiameter = "via_diameter",
    Warning = "warning",
    WithinDiffPairs = "within_diff_pairs",
    Zone = "zone",
    ZoneConnection = "zone_connection",
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tok {
    None,
    Eof,
    Left,
    Right,
    Str,
    Number,
    Symbol,
    Bar,
    Keyword(Kw),
}

impl Tok {
    pub fn is_symbol(self) -> bool {
        matches!(self, Tok::Symbol | Tok::Str | Tok::Keyword(_))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DsnParseError {
    pub message: String,
    pub source: String,
    pub line: String,
    pub line_number: i32,
    pub offset: i32,
}

impl fmt::Display for DsnParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} (line {}, offset {})", self.message, self.line_number, self.offset)
    }
}

impl std::error::Error for DsnParseError {}

use crate::ctext::is_dsn_space as is_space;

fn is_sep(c: u8) -> bool {
    is_space(c) || c == b'(' || c == b')' || c == b'|'
}

fn is_number(text: &[u8]) -> bool {
    let digit = |c: &u8| c.is_ascii_digit();
    let mut i = 0;
    let mut saw_number = false;

    if i < text.len() && (text[i] == b'-' || text[i] == b'+') {
        i += 1;
    }
    while i < text.len() && digit(&text[i]) {
        i += 1;
        saw_number = true;
    }
    if i < text.len() && text[i] == b'.' {
        i += 1;
        while i < text.len() && digit(&text[i]) {
            i += 1;
            saw_number = true;
        }
    }
    if saw_number && i < text.len() && (text[i] == b'E' || text[i] == b'e') {
        i += 1;
        saw_number = false;
        if i < text.len() && (text[i] == b'-' || text[i] == b'+') {
            i += 1;
        }
        while i < text.len() && digit(&text[i]) {
            i += 1;
            saw_number = true;
        }
    }
    saw_number && i == text.len()
}

pub struct DsnLexer {
    source: String,
    remaining: Vec<u8>,
    remaining_pos: usize,
    line: Vec<u8>,
    line_number: i32,
    next: usize,
    cur_tok: Tok,
    cur_text: Vec<u8>,
    cur_separator: Vec<u8>,
    cur_offset: i32,
}

impl DsnLexer {
    pub fn new(text: &str, source: &str) -> DsnLexer {
        DsnLexer {
            source: source.to_string(),
            remaining: text.as_bytes().to_vec(),
            remaining_pos: 0,
            line: Vec::new(),
            line_number: 0,
            next: 0,
            cur_tok: Tok::None,
            cur_text: Vec::new(),
            cur_separator: Vec::new(),
            cur_offset: 0,
        }
    }

    pub fn cur_tok(&self) -> Tok {
        self.cur_tok
    }

    pub fn cur_text(&self) -> &[u8] {
        &self.cur_text
    }

    pub fn cur_str(&self) -> String {
        String::from_utf8(self.cur_text.clone()).unwrap_or_default()
    }

    pub fn cur_separator(&self) -> String {
        String::from_utf8_lossy(&self.cur_separator).into_owned()
    }

    pub fn cur_line_number(&self) -> i32 {
        self.line_number
    }

    pub fn cur_line(&self) -> String {
        String::from_utf8_lossy(&self.line).into_owned()
    }

    pub fn cur_offset(&self) -> i32 {
        self.cur_offset + 1
    }

    pub fn cur_str_as_token(&self) -> Tok {
        self.find_token(&self.cur_text)
    }

    pub fn parse_error(&self, message: &str, offset: i32) -> DsnParseError {
        DsnParseError {
            message: message.to_string(),
            source: self.source.clone(),
            line: self.cur_line(),
            line_number: self.line_number,
            offset,
        }
    }

    fn find_token(&self, text: &[u8]) -> Tok {
        match std::str::from_utf8(text).ok().and_then(Kw::from_text) {
            Some(kw) => Tok::Keyword(kw),
            None => Tok::Symbol,
        }
    }

    fn read_line(&mut self) -> usize {
        let rest = &self.remaining[self.remaining_pos..];
        let length = match rest.iter().position(|&b| b == b'\n') {
            Some(newline) => newline + 1,
            None => rest.len(),
        };
        self.line = rest[..length].to_vec();
        self.remaining_pos += length;
        self.line_number += 1;
        length
    }

    pub fn next_tok(&mut self) -> Result<Tok, DsnParseError> {
        let mut cur = self.next;
        let mut head = cur;

        self.cur_separator.clear();

        if self.cur_tok == Tok::Eof {
            return Ok(self.finish(cur, head, Tok::Eof));
        }

        let mut need_read = cur >= self.line.len();
        loop {
            if need_read {
                if self.read_line() == 0 {
                    return Ok(self.finish(0, head, Tok::Eof));
                }
                cur = 0;
                while cur < self.line.len() && is_space(self.line[cur]) {
                    self.cur_separator.push(self.line[cur]);
                    cur += 1;
                }
                if cur < self.line.len() && self.line[cur] == b'#' {
                    continue;
                }
            } else {
                while cur < self.line.len() && is_space(self.line[cur]) {
                    self.cur_separator.push(self.line[cur]);
                    cur += 1;
                }
            }
            if cur >= self.line.len() {
                need_read = true;
                continue;
            }
            break;
        }

        let limit = self.line.len();

        match self.line[cur] {
            b'(' => {
                self.cur_text = vec![b'('];
                return Ok(self.finish(cur, cur + 1, Tok::Left));
            }
            b')' => {
                self.cur_text = vec![b')'];
                return Ok(self.finish(cur, cur + 1, Tok::Right));
            }
            b'|' => {
                self.cur_text = vec![b'|'];
                return Ok(self.finish(cur, cur + 1, Tok::Bar));
            }
            b'"' => {
                self.cur_text.clear();
                cur += 1;
                head = cur;
                while head < limit {
                    match self.line[head] {
                        b'\\' => {
                            head += 1;
                            if head >= limit {
                                break;
                            }
                            let escape = self.line[head];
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
                                    let digits = self.line[head..].iter().take(2).take_while(|b| b.is_ascii_hexdigit()).count();
                                    let c = if digits > 0 {
                                        u8::from_str_radix(std::str::from_utf8(&self.line[head..head + digits]).expect("hex digits"), 16).expect("hex digits")
                                    } else {
                                        b'x'
                                    };
                                    head += digits;
                                    c
                                }
                                _ => {
                                    head -= 1;
                                    let digits = self.line[head..].iter().take(3).take_while(|b| (b'0'..=b'7').contains(b)).count();
                                    let c = if digits > 0 {
                                        u32::from_str_radix(std::str::from_utf8(&self.line[head..head + digits]).expect("octal digits"), 8).expect("octal digits") as u8
                                    } else {
                                        b'\\'
                                    };
                                    head += digits;
                                    c
                                }
                            };
                            self.cur_text.push(c);
                        }
                        b'"' => {
                            head += 1;
                            return Ok(self.finish(cur, head, Tok::Str));
                        }
                        c => {
                            self.cur_text.push(c);
                            head += 1;
                        }
                    }
                }
                return Err(self.parse_error("Unterminated delimited string", (cur + self.cur_text.len()) as i32));
            }
            _ => {}
        }

        head = cur;
        self.cur_text.clear();
        while head < limit && !is_sep(self.line[head]) {
            self.cur_text.push(self.line[head]);
            head += 1;
        }

        let tok = if is_number(&self.cur_text) { Tok::Number } else { self.find_token(&self.cur_text) };
        Ok(self.finish(cur, head, tok))
    }

    fn finish(&mut self, cur: usize, head: usize, tok: Tok) -> Tok {
        self.cur_tok = tok;
        self.cur_offset = cur as i32;
        self.next = head;
        tok
    }
}
