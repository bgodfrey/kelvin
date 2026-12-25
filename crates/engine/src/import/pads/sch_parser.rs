// Port of KiCad 10.0.8 eeschema/sch_io/pads/pads_sch_parser.cpp: the file framework and the sections *SCH*, *FIELDS*,
// *SHT*, *CAE*, *TEXT*, *LINES* and *CAEDECAL*.

use std::collections::BTreeMap;

use super::common::{bytes_to_text, parse_double, parse_int};
use super::sch_types::*;
use super::stream::Iss;

#[derive(Default)]
pub struct PadsSchParser {
    pub header: FileHeader,
    pub parameters: Parameters,
    pub symbol_defs: Vec<SymbolDef>,
    pub part_placements: Vec<PartPlacement>,
    pub signals: Vec<SchSignal>,
    pub off_page_connectors: Vec<OffPageConnector>,
    pub part_types: BTreeMap<String, ParttypeDef>,
    pub tied_dots: Vec<TiedDot>,
    pub sheet_headers: Vec<SheetHeader>,
    pub text_items: Vec<TextItem>,
    pub lines_items: Vec<LinesItem>,
    pub net_name_labels: Vec<NetnameLabel>,
    pub(super) current_sheet: i32,
}

pub(super) fn quoted_name(text: &str) -> Option<String> {
    let start = text.find('"')?;
    let end = text[start + 1..].find('"')? + start + 1;
    Some(text[start + 1..end].to_string())
}

pub(super) fn trim_start_blank(text: &str) -> &str {
    text.trim_start_matches([' ', '\t'])
}

pub(super) fn first_byte(text: &str) -> Option<u8> {
    text.as_bytes().first().copied()
}

pub fn check_file_header(path: &std::path::Path) -> bool {
    let Ok(bytes) = std::fs::read(path) else { return false };
    let first_line = bytes.split(|byte| *byte == b'\n').next().unwrap_or(&[]);
    let first_line = first_line.strip_suffix(b"\r").unwrap_or(first_line);
    first_line.starts_with(b"*PADS-LOGIC") || first_line.starts_with(b"*PADS-POWERLOGIC")
}

pub fn parse_pin_type_char(type_char: u8) -> PinType {
    match type_char.to_ascii_uppercase() {
        b'L' => PinType::Input,
        b'S' => PinType::Output,
        b'B' => PinType::Bidirectional,
        b'P' | b'G' => PinType::Power,
        _ => PinType::Unspecified,
    }
}

pub(super) fn parse_pin_type(type_text: &str) -> PinType {
    match type_text.to_ascii_uppercase().as_str() {
        "I" | "IN" | "INPUT" | "L" => PinType::Input,
        "O" | "OUT" | "OUTPUT" | "S" => PinType::Output,
        "B" | "BI" | "BIDIR" | "BIDIRECTIONAL" => PinType::Bidirectional,
        "T" | "TRI" | "TRISTATE" => PinType::Tristate,
        "OC" | "OPENCOLLECTOR" => PinType::OpenCollector,
        "OE" | "OPENEMITTER" => PinType::OpenEmitter,
        "P" | "PWR" | "POWER" | "G" => PinType::Power,
        "PAS" | "PASSIVE" => PinType::Passive,
        _ => PinType::Unspecified,
    }
}

pub(super) fn is_section_marker(line: &str) -> bool {
    line.len() >= 3 && line.starts_with('*') && line[1..].find('*').is_some_and(|end| end + 1 > 1)
}

pub(super) fn extract_section_name(line: &str) -> String {
    if line.len() < 3 || !line.starts_with('*') {
        return String::new();
    }
    match line[1..].find('*') {
        Some(end) if end + 1 > 1 => line[1..end + 1].to_string(),
        _ => String::new(),
    }
}

fn match_header_tag(tag: &str) -> Option<(bool, String, Option<String>)> {
    let rest = tag.strip_prefix("PADS-")?;
    let (power, rest) = match rest.strip_prefix("POWER") {
        Some(rest) => (true, rest),
        None => (false, rest),
    };
    let rest = rest.strip_prefix("LOGIC-V")?;
    let int_end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
    if int_end == 0 || !rest[int_end..].starts_with('.') {
        return None;
    }
    let frac = &rest[int_end + 1..];
    let frac_end = frac.find(|c: char| !c.is_ascii_digit()).unwrap_or(frac.len());
    if frac_end == 0 {
        return None;
    }
    let version = rest[..int_end + 1 + frac_end].to_string();
    let tail = &frac[frac_end..];
    if tail.is_empty() {
        return Some((power, version, None));
    }
    let suffix = tail.strip_prefix('-')?;
    if suffix.is_empty() || !suffix.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    Some((power, version, Some(suffix.to_string())))
}

impl PadsSchParser {
    pub fn new() -> PadsSchParser {
        PadsSchParser::default()
    }

    pub fn parse(&mut self, path: &std::path::Path) -> bool {
        *self = PadsSchParser::default();

        let Ok(bytes) = std::fs::read(path) else { return false };
        let mut lines: Vec<String> = bytes.split(|byte| *byte == b'\n').map(bytes_to_text).collect();
        if lines.last().is_some_and(String::is_empty) {
            lines.pop();
        }
        for line in &mut lines {
            if line.ends_with('\r') {
                line.pop();
            }
        }

        if lines.is_empty() {
            return false;
        }
        if !self.parse_header(&lines[0]) {
            return false;
        }
        self.header.valid = true;

        let mut i = 1;
        while i < lines.len() {
            let current_line = lines[i].as_str();
            if current_line.is_empty() || current_line.starts_with("*REMARK*") || !is_section_marker(current_line) {
                i += 1;
                continue;
            }
            match extract_section_name(current_line).as_str() {
                "SCH" => i = self.parse_section_sch(&lines, i),
                "CAM" | "MISC" => i = skip_brace_delimited_section(&lines, i),
                "FIELDS" => i = self.parse_section_fields(&lines, i),
                "SHT" => i = self.parse_section_sht(&lines, i),
                "CAE" => i = section_end(&lines, i),
                "TEXT" => i = self.parse_section_text(&lines, i),
                "LINES" => i = self.parse_section_lines(&lines, i),
                "CAEDECAL" => i = self.parse_section_caedecal(&lines, i),
                "PARTTYPE" => i = self.parse_section_parttype(&lines, i),
                "PART" => i = self.parse_section_part(&lines, i),
                "BUSSES" => {}
                "OFFPAGE REFS" => i = self.parse_section_offpagerefs(&lines, i),
                "TIEDOTS" => i = self.parse_section_tiedots(&lines, i),
                "CONNECTION" => i = self.parse_section_connection(&lines, i),
                "NETNAMES" => i = self.parse_section_netnames(&lines, i),
                "END" => break,
                _ => {}
            }
            i += 1;
        }

        self.merge_part_type_data();
        true
    }

    fn merge_part_type_data(&mut self) {
        for part in &mut self.part_placements {
            for attr in &mut part.attributes {
                if attr.name == "Ref.Des." && attr.value.is_empty() {
                    attr.value = part.reference.clone();
                }
                if let Some(value) = part.attr_overrides.get(&attr.name) && attr.value.is_empty() {
                    attr.value = value.clone();
                }
            }
        }
    }

    fn parse_header(&mut self, line: &str) -> bool {
        if !line.starts_with('*') {
            return false;
        }
        let Some(end_pos) = line[1..].find('*').map(|p| p + 1) else { return false };
        let header_tag = &line[1..end_pos];
        let Some((power, version, codepage)) = match_header_tag(header_tag) else { return false };

        self.header.product = if power { "PADS-POWERLOGIC" } else { "PADS-LOGIC" }.to_string();
        self.header.version = format!("V{version}");
        if let Some(codepage) = codepage {
            self.header.codepage = codepage;
        }
        if end_pos + 1 < line.len() {
            let desc = &line[end_pos + 1..];
            if let Some(start) = desc.find(|c| c != ' ') {
                self.header.description = desc[start..].to_string();
            }
        }
        true
    }

    fn parse_section_sch(&mut self, lines: &[String], start_line: usize) -> usize {
        let end = section_end(lines, start_line);
        for line in lines[start_line + 1..=end].iter().filter(|line| !line.is_empty()) {
            let mut iss = Iss::new(line);
            let keyword = iss.next_word();
            let p = &mut self.parameters;
            match keyword.as_str() {
                "UNITS" => {
                    let mut units = 0;
                    iss.i32(&mut units);
                    p.units = match units {
                        1 => UnitType::Metric,
                        2 => UnitType::Inches,
                        _ => UnitType::Mils,
                    };
                }
                "CUR" => {
                    if iss.next_word() == "SHEET" {
                        iss.i32(&mut p.cur_sheet);
                    }
                }
                "SHEET" => {
                    if iss.next_word() == "SIZE" {
                        let size_code = iss.next_word();
                        p.sheet_size.name = size_code.clone();
                        let dims = match size_code.as_str() {
                            "A" => Some((11000.0, 8500.0)),
                            "B" => Some((17000.0, 11000.0)),
                            "C" => Some((22000.0, 17000.0)),
                            "D" => Some((34000.0, 22000.0)),
                            "E" => Some((44000.0, 34000.0)),
                            _ => None,
                        };
                        if let Some((width, height)) = dims {
                            p.sheet_size.width = width;
                            p.sheet_size.height = height;
                        }
                    }
                }
                "USERGRID" => {
                    iss.f64(&mut p.grid_x);
                    iss.f64(&mut p.grid_y);
                }
                "LINEWIDTH" => iss.f64(&mut p.line_width),
                "CONNWIDTH" => iss.i32(&mut p.conn_width),
                "BUSWIDTH" => iss.i32(&mut p.bus_width),
                "BUSANGLE" => iss.i32(&mut p.bus_angle),
                "TEXTSIZE" => {
                    iss.i32(&mut p.text_h);
                    iss.i32(&mut p.text_w);
                    p.text_size = p.text_h as f64;
                }
                "PINNAMESIZE" => {
                    iss.i32(&mut p.pin_name_h);
                    iss.i32(&mut p.pin_name_w);
                }
                "REFNAMESIZE" => {
                    iss.i32(&mut p.ref_name_h);
                    iss.i32(&mut p.ref_name_w);
                }
                "PARTNAMESIZE" => {
                    iss.i32(&mut p.part_name_h);
                    iss.i32(&mut p.part_name_w);
                }
                "PINNOSIZE" => {
                    iss.i32(&mut p.pin_no_h);
                    iss.i32(&mut p.pin_no_w);
                }
                "NETNAMESIZE" => {
                    iss.i32(&mut p.net_name_h);
                    iss.i32(&mut p.net_name_w);
                }
                "DOTGRID" => iss.i32(&mut p.dot_grid),
                "TIEDOTSIZE" => iss.i32(&mut p.tied_dot_size),
                "REAL" => {
                    if iss.next_word() == "WIDTH" {
                        iss.i32(&mut p.real_width);
                    }
                }
                "FONT" => {
                    if iss.next_word() == "MODE" {
                        iss.word(&mut p.font_mode);
                    }
                }
                "DEFAULT" => {
                    if iss.next_word() == "FONT" && let Some(name) = quoted_name(&iss.rest()) {
                        p.default_font = name;
                    }
                }
                "BORDER" => {
                    let second = iss.next_word();
                    if second == "NAME" {
                        p.border_template = iss.next_word();
                    } else {
                        p.border_template = second;
                    }
                }
                "JOBNAME" => {
                    let rest = iss.rest();
                    let rest = trim_start_blank(&rest);
                    if !rest.is_empty() {
                        let mut rest = rest;
                        if rest.len() >= 2 && rest.starts_with('"') && rest.ends_with('"') {
                            rest = &rest[1..rest.len() - 1];
                        }
                        p.job_name = rest.to_string();
                    }
                }
                _ => {}
            }
        }
        end
    }

    fn parse_section_fields(&mut self, lines: &[String], start_line: usize) -> usize {
        let end = section_end(lines, start_line);
        for line in lines[start_line + 1..=end].iter().filter(|line| line.starts_with('"')) {
            if let Some(close_quote) = line[1..].find('"').map(|p| p + 1) {
                let field_name = line[1..close_quote].to_string();
                let field_value = if close_quote + 1 < line.len() { trim_start_blank(&line[close_quote + 1..]).to_string() } else { String::new() };
                self.parameters.fields.insert(field_name, field_value);
            }
        }
        end
    }

    fn parse_section_sht(&mut self, lines: &[String], start_line: usize) -> usize {
        let line = lines[start_line].as_str();
        let after_marker = &line[line[1..].find('*').map_or(0, |p| p + 1) + 1..];
        let mut iss = Iss::new(after_marker);
        let mut header = SheetHeader::default();
        iss.i32(&mut header.sheet_num);
        iss.word(&mut header.sheet_name);
        iss.i32(&mut header.parent_num);
        iss.word(&mut header.parent_name);
        self.current_sheet = header.sheet_num;
        self.sheet_headers.push(header);
        start_line
    }

    fn parse_section_text(&mut self, lines: &[String], start_line: usize) -> usize {
        let mut i = start_line + 1;
        while i < lines.len() {
            let line = lines[i].as_str();
            if line.is_empty() {
                i += 1;
                continue;
            }
            if is_section_marker(line) {
                return i - 1;
            }
            let mut item = TextItem { sheet_number: self.current_sheet, ..TextItem::default() };
            let mut iss = Iss::new(line);
            let (mut x, mut y) = (0, 0);
            iss.i32(&mut x);
            iss.i32(&mut y);
            iss.i32(&mut item.rotation);
            iss.i32(&mut item.justification);
            iss.i32(&mut item.height);
            iss.i32(&mut item.width_factor);
            iss.i32(&mut item.attr_flag);
            item.position = Point { x: x as f64, y: y as f64 };
            if let Some(name) = quoted_name(&iss.rest()) {
                item.font_name = name;
            }
            i += 1;
            if i < lines.len() {
                item.content = lines[i].clone();
            }
            self.text_items.push(item);
            i += 1;
        }
        lines.len() - 1
    }

    fn parse_section_lines(&mut self, lines: &[String], start_line: usize) -> usize {
        let mut i = start_line + 1;
        while i < lines.len() {
            let line = lines[i].as_str();
            if line.is_empty() {
                i += 1;
                continue;
            }
            if is_section_marker(line) {
                return i - 1;
            }
            if line.contains("LINES") {
                let mut item = LinesItem::default();
                let mut iss = Iss::new(line);
                let mut name = String::new();
                let mut keyword = String::new();
                let (mut x, mut y) = (0, 0);
                iss.word(&mut name);
                iss.word(&mut keyword);
                iss.i32(&mut x);
                iss.i32(&mut y);
                iss.i32(&mut item.param1);
                iss.i32(&mut item.param2);
                if keyword == "LINES" {
                    item.name = name;
                    item.origin = Point { x: x as f64, y: y as f64 };
                    item.sheet_number = self.current_sheet;
                    i += 1;

                    while i < lines.len() {
                        let pline = lines[i].as_str();
                        if pline.is_empty() {
                            i += 1;
                            continue;
                        }
                        if is_section_marker(pline) {
                            break;
                        }
                        if pline.contains("LINES") {
                            let mut tiss = Iss::new(pline);
                            let mut tname = String::new();
                            let mut tkw = String::new();
                            tiss.word(&mut tname);
                            tiss.word(&mut tkw);
                            if tkw == "LINES" {
                                break;
                            }
                        }
                        let mut piss = Iss::new(pline);
                        let first_token = piss.next_word();
                        if matches!(first_token.as_str(), "OPEN" | "CLOSED" | "CIRCLE" | "COPCLS") {
                            let mut graphic = SymbolGraphic::default();
                            i = parse_graphic_primitive(lines, i, &mut graphic);
                            item.primitives.push(graphic);
                            i += 1;
                            continue;
                        }
                        let is_number = first_byte(&first_token).is_some_and(|b| b.is_ascii_digit() || b == b'-' || b == b'+');
                        if is_number && pline.contains('"') {
                            let mut text = TextItem { sheet_number: self.current_sheet, ..TextItem::default() };
                            let mut tiss = Iss::new(pline);
                            let (mut tx, mut ty) = (0, 0);
                            tiss.i32(&mut tx);
                            tiss.i32(&mut ty);
                            tiss.i32(&mut text.rotation);
                            tiss.i32(&mut text.justification);
                            tiss.i32(&mut text.height);
                            tiss.i32(&mut text.width_factor);
                            text.position = Point { x: tx as f64, y: ty as f64 };
                            if let Some(name) = quoted_name(&tiss.rest()) {
                                text.font_name = name;
                            }
                            i += 1;
                            if i < lines.len() {
                                text.content = lines[i].clone();
                            }
                            item.texts.push(text);
                        }
                        i += 1;
                    }
                    self.lines_items.push(item);
                    continue;
                }
            }
            i += 1;
        }
        lines.len() - 1
    }

    fn parse_section_caedecal(&mut self, lines: &[String], start_line: usize) -> usize {
        let mut i = start_line + 1;
        while i < lines.len() {
            let line = lines[i].as_str();
            if line.is_empty() {
                i += 1;
                continue;
            }
            if is_section_marker(line) {
                break;
            }
            let mut symbol = SymbolDef::default();
            i = parse_symbol_def(lines, i, &mut symbol);
            if !symbol.name.is_empty() {
                self.symbol_defs.push(symbol);
            }
            i += 1;
        }

        let mut pin_decal_lengths: BTreeMap<String, f64> = BTreeMap::new();
        for sym in &self.symbol_defs {
            if sym.is_pin_decal == 0 {
                continue;
            }
            for graphic in &sym.graphics {
                if graphic.graphic_type != GraphicType::Line && graphic.graphic_type != GraphicType::Polyline {
                    continue;
                }
                if graphic.points.len() < 2 {
                    continue;
                }
                let first = graphic.points.first().expect("two points").coord;
                let last = graphic.points.last().expect("two points").coord;
                let (dx, dy) = (last.x - first.x, last.y - first.y);
                pin_decal_lengths.insert(sym.name.clone(), (dx * dx + dy * dy).sqrt());
                break;
            }
        }
        for sym in &mut self.symbol_defs {
            if sym.is_pin_decal != 0 {
                continue;
            }
            for pin in &mut sym.pins {
                if pin.pin_decal_name.is_empty() {
                    continue;
                }
                if let Some(length) = pin_decal_lengths.get(&pin.pin_decal_name) {
                    pin.length = *length;
                }
            }
        }

        if i > 0 {
            i - 1
        } else {
            lines.len() - 1
        }
    }
}

pub(super) fn section_end(lines: &[String], start_line: usize) -> usize {
    (start_line + 1..lines.len()).find(|&i| is_section_marker(&lines[i])).unwrap_or(lines.len()) - 1
}

fn skip_brace_delimited_section(lines: &[String], start_line: usize) -> usize {
    let mut i = start_line + 1;
    let mut brace_depth = 0;
    let mut found_first_brace = false;
    while i < lines.len() {
        let line = lines[i].as_str();
        for c in line.chars() {
            if c == '{' {
                brace_depth += 1;
                found_first_brace = true;
            } else if c == '}' {
                brace_depth -= 1;
            }
        }
        if found_first_brace && brace_depth <= 0 {
            return i;
        }
        if !found_first_brace && is_section_marker(line) {
            return i - 1;
        }
        i += 1;
    }
    lines.len() - 1
}

pub(super) fn font_line(line: &str) -> Option<String> {
    if line.len() >= 2 && line.starts_with('"') {
        return line[1..].find('"').map(|end| line[1..end + 1].to_string());
    }
    None
}

pub(super) fn parse_symbol_def(lines: &[String], start_line: usize, symbol: &mut SymbolDef) -> usize {
    if start_line >= lines.len() {
        return start_line;
    }
    let header_line = lines[start_line].as_str();
    let mut iss = Iss::new(header_line);
    let name = iss.next_word();
    if name.is_empty() {
        return start_line;
    }
    symbol.name = name;

    let mut tokens: Vec<String> = Vec::new();
    loop {
        let mut token = String::new();
        iss.word(&mut token);
        if iss.fail() {
            break;
        }
        tokens.push(token);
    }

    if tokens.len() >= 12 {
        let int = |index: usize| parse_int(&tokens[index], 0);
        symbol.f1 = int(0);
        symbol.f2 = int(1);
        symbol.height = int(2);
        symbol.width = int(3);
        symbol.h2 = int(4);
        symbol.w2 = int(5);
        symbol.num_attrs = int(6);
        symbol.num_pieces = int(7);
        symbol.has_polarity = int(8);
        symbol.num_pins = int(9);
        symbol.pin_origin_code = int(10);
        symbol.is_pin_decal = int(11);
    } else {
        if tokens.len() >= 3 {
            symbol.num_pieces = parse_int(&tokens[0], 0);
            symbol.num_pins = parse_int(&tokens[1], 0);
            symbol.gate_count = parse_int(&tokens[2], 0);
        } else {
            return start_line;
        }
        return parse_simplified_symbol(lines, start_line, symbol);
    }

    let mut idx = start_line + 1;

    if idx < lines.len() && lines[idx].starts_with("TIMESTAMP") {
        let mut tiss = Iss::new(&lines[idx]);
        tiss.next_word();
        tiss.word(&mut symbol.timestamp);
        idx += 1;
    }

    if idx < lines.len() && lines[idx].len() >= 2 && lines[idx].starts_with('"') {
        if let Some(name) = font_line(&lines[idx]) {
            symbol.font1 = name;
        }
        idx += 1;
    }
    if idx < lines.len() && lines[idx].len() >= 2 && lines[idx].starts_with('"') {
        if let Some(name) = font_line(&lines[idx]) {
            symbol.font2 = name;
        }
        idx += 1;
    }

    let mut a = 0;
    while a < symbol.num_attrs && idx + 1 < lines.len() {
        let mut attr = CaedecalAttr::default();
        let mut aiss = Iss::new(&lines[idx]);
        let (mut x, mut y) = (0, 0);
        aiss.i32(&mut x);
        aiss.i32(&mut y);
        aiss.i32(&mut attr.angle);
        aiss.i32(&mut attr.justification);
        aiss.i32(&mut attr.height);
        aiss.i32(&mut attr.width);
        attr.position = Point { x: x as f64, y: y as f64 };
        if let Some(name) = quoted_name(&aiss.rest()) {
            attr.font_name = name;
        }
        idx += 1;
        if idx < lines.len() {
            attr.attr_name = lines[idx].clone();
        }
        symbol.attrs.push(attr);
        idx += 1;
        a += 1;
    }

    let mut p = 0;
    while p < symbol.num_pieces && idx < lines.len() {
        if lines[idx].is_empty() {
            idx += 1;
            continue;
        }
        let mut graphic = SymbolGraphic::default();
        idx = parse_graphic_primitive(lines, idx, &mut graphic);
        symbol.graphics.push(graphic);
        idx += 1;
        p += 1;
    }

    while idx < lines.len() {
        let tline = lines[idx].as_str();
        if tline.is_empty() || is_section_marker(tline) {
            break;
        }
        let bytes = tline.as_bytes();
        if bytes.len() > 1 && bytes[0] == b'T' && (bytes[1].is_ascii_digit() || bytes[1] == b'-') {
            break;
        }
        let mut text = SymbolText::default();
        let mut tiss = Iss::new(tline);
        let (mut tx, mut ty) = (0, 0);
        tiss.i32(&mut tx);
        tiss.i32(&mut ty);
        tiss.f64(&mut text.rotation);
        tiss.i32(&mut text.justification);
        let (mut height, mut width) = (0, 0);
        tiss.i32(&mut height);
        tiss.i32(&mut width);
        text.size = height as f64;
        text.width_factor = width;
        text.position = Point { x: tx as f64, y: ty as f64 };
        idx += 1;
        if idx < lines.len() {
            text.content = lines[idx].clone();
            idx += 1;
        }
        symbol.texts.push(text);
    }

    let mut p = 0;
    while p < symbol.num_pins && idx < lines.len() {
        let t_line = lines[idx].as_str();
        if t_line.is_empty() {
            idx += 1;
            continue;
        }
        if is_section_marker(t_line) {
            break;
        }
        let mut pin = SymbolPin::default();

        if t_line.len() > 1 && t_line.starts_with('T') {
            let mut tiss = Iss::new(&t_line[1..]);
            let (mut tx, mut ty, mut angle) = (0, 0, 0);
            tiss.i32(&mut tx);
            tiss.i32(&mut ty);
            tiss.i32(&mut angle);
            tiss.i32(&mut pin.side);
            tiss.i32(&mut pin.pn_h);
            tiss.i32(&mut pin.pn_w);
            tiss.i32(&mut pin.pn_angle);
            tiss.i32(&mut pin.pn_just);
            tiss.i32(&mut pin.pl_h);
            tiss.i32(&mut pin.pl_w);
            tiss.i32(&mut pin.pl_angle);
            tiss.i32(&mut pin.pl_just);
            tiss.word(&mut pin.pin_decal_name);
            pin.position = Point { x: tx as f64, y: ty as f64 };
            pin.rotation = angle as f64;

            if matches!(pin.pin_decal_name.as_str(), "PINB" | "PINORB" | "PCLKB" | "PINIEB" | "PINCLKB") {
                pin.inverted = true;
            }
            if matches!(pin.pin_decal_name.as_str(), "PCLK" | "PCLKB" | "PINCLK" | "PINCLKB") {
                pin.clock = true;
            }
            if pin.pin_decal_name.is_empty() {
                pin.length = 0.0;
            } else if pin.pin_decal_name.contains("SHORT") {
                pin.length = 100.0;
            } else if pin.pin_decal_name.contains("LONG") {
                pin.length = 300.0;
            }
        }

        idx += 1;

        if idx < lines.len() {
            let p_line = lines[idx].as_str();
            if p_line.len() > 1 && p_line.starts_with('P') {
                let mut piss = Iss::new(&p_line[1..]);
                let (mut px1, mut py1, mut px2, mut py2) = (0, 0, 0, 0);
                piss.i32(&mut px1);
                piss.i32(&mut py1);
                piss.i32(&mut pin.pn_off_angle);
                piss.i32(&mut pin.pn_off_just);
                piss.i32(&mut px2);
                piss.i32(&mut py2);
                piss.i32(&mut pin.pl_off_angle);
                piss.i32(&mut pin.pl_off_just);
                piss.i32(&mut pin.p_flags);
                pin.pn_offset = Point { x: px1 as f64, y: py1 as f64 };
                pin.pl_offset = Point { x: px2 as f64, y: py2 as f64 };
                if pin.p_flags & 128 != 0 {
                    pin.name = String::new();
                }
            }
            idx += 1;
        }

        pin.number = (p + 1).to_string();
        symbol.pins.push(pin);
        p += 1;
    }

    idx.saturating_sub(1)
}

fn read_two_points(giss: &mut Iss, graphic: &mut SymbolGraphic) {
    let (mut p1, mut p2) = (Point::default(), Point::default());
    giss.f64(&mut p1.x);
    giss.f64(&mut p1.y);
    giss.f64(&mut p2.x);
    giss.f64(&mut p2.y);
    graphic.points.push(GraphicPoint { coord: p1, arc: None });
    graphic.points.push(GraphicPoint { coord: p2, arc: None });
    giss.f64(&mut graphic.line_width);
}

fn parse_simplified_symbol(lines: &[String], start_line: usize, symbol: &mut SymbolDef) -> usize {
    let mut idx = start_line + 1;

    let mut p = 0;
    while p < symbol.num_pieces && idx < lines.len() {
        let gline = lines[idx].as_str();
        if gline.is_empty() || is_section_marker(gline) {
            break;
        }
        let mut graphic = SymbolGraphic::default();
        let mut giss = Iss::new(gline);
        let type_str = giss.next_word();
        match type_str.as_str() {
            "OPEN" | "LINE" => {
                graphic.graphic_type = GraphicType::Line;
                read_two_points(&mut giss, &mut graphic);
            }
            "CLOSED" | "RECT" => {
                graphic.graphic_type = GraphicType::Rectangle;
                read_two_points(&mut giss, &mut graphic);
            }
            "CIRCLE" => {
                graphic.graphic_type = GraphicType::Circle;
                giss.f64(&mut graphic.center.x);
                giss.f64(&mut graphic.center.y);
                giss.f64(&mut graphic.radius);
                giss.f64(&mut graphic.line_width);
            }
            _ => {}
        }
        symbol.graphics.push(graphic);
        idx += 1;
        p += 1;
    }

    let mut p = 0;
    while p < symbol.num_pins && idx < lines.len() {
        let pline = lines[idx].as_str();
        if pline.is_empty() || is_section_marker(pline) {
            break;
        }
        let mut pin = SymbolPin::default();
        let mut piss = Iss::new(pline);
        let mut orientation = 0.0;
        piss.f64(&mut pin.position.x);
        piss.f64(&mut pin.position.y);
        piss.f64(&mut orientation);
        piss.f64(&mut pin.length);
        piss.word(&mut pin.number);
        piss.word(&mut pin.name);
        pin.rotation = orientation;
        let mut type_str = String::new();
        piss.word(&mut type_str);
        if !piss.fail() {
            pin.pin_type = parse_pin_type(&type_str);
        }
        symbol.pins.push(pin);
        idx += 1;
        p += 1;
    }

    idx - 1
}

pub(super) fn parse_graphic_primitive(lines: &[String], start_line: usize, graphic: &mut SymbolGraphic) -> usize {
    if start_line >= lines.len() {
        return start_line;
    }
    let mut iss = Iss::new(&lines[start_line]);
    let type_str = iss.next_word();
    let (mut point_count, mut line_width, mut line_style) = (0, 0, 255);
    iss.i32(&mut point_count);
    iss.i32(&mut line_width);
    iss.i32(&mut line_style);

    graphic.line_width = line_width as f64;
    graphic.line_style = line_style;

    match type_str.as_str() {
        "OPEN" => {
            graphic.graphic_type = GraphicType::Polyline;
            graphic.filled = false;
        }
        "CLOSED" => {
            graphic.graphic_type = GraphicType::Rectangle;
            graphic.filled = false;
        }
        "CIRCLE" => {
            graphic.graphic_type = GraphicType::Circle;
            graphic.filled = false;
        }
        "COPCLS" => {
            graphic.graphic_type = GraphicType::Rectangle;
            graphic.filled = true;
        }
        _ => {}
    }

    let mut idx = start_line + 1;
    let mut p = 0;
    while p < point_count && idx < lines.len() {
        let pt_line = lines[idx].as_str();
        if pt_line.is_empty() || is_section_marker(pt_line) {
            break;
        }
        let mut piss = Iss::new(pt_line);
        let mut gpt = GraphicPoint::default();
        piss.f64(&mut gpt.coord.x);
        piss.f64(&mut gpt.coord.y);

        let mut extra_tokens: Vec<String> = Vec::new();
        loop {
            let mut tok = String::new();
            piss.word(&mut tok);
            if piss.fail() {
                break;
            }
            extra_tokens.push(tok);
        }
        if extra_tokens.len() >= 6 {
            let value = |index: usize| parse_double(&extra_tokens[index], 0.0);
            gpt.arc = Some(ArcData {
                bulge: value(0),
                angle: value(1),
                bbox_x1: value(2),
                bbox_y1: value(3),
                bbox_x2: value(4),
                bbox_y2: value(5),
            });
        }
        graphic.points.push(gpt);
        idx += 1;
        p += 1;
    }

    if graphic.graphic_type == GraphicType::Rectangle && graphic.points.len() >= 4 {
        let mut unique_x: Vec<f64> = graphic.points.iter().map(|pt| pt.coord.x).collect();
        let mut unique_y: Vec<f64> = graphic.points.iter().map(|pt| pt.coord.y).collect();
        for values in [&mut unique_x, &mut unique_y] {
            values.sort_by(f64::total_cmp);
            values.dedup();
        }
        if unique_x.len() == 2 && unique_y.len() == 2 {
            let (min_x, max_x) = (unique_x[0], unique_x[1]);
            let (min_y, max_y) = (unique_y[0], unique_y[1]);
            graphic.points.clear();
            graphic.points.push(GraphicPoint { coord: Point { x: min_x, y: min_y }, arc: None });
            graphic.points.push(GraphicPoint { coord: Point { x: max_x, y: max_y }, arc: None });
        } else {
            graphic.graphic_type = GraphicType::Polyline;
        }
    }

    if graphic.graphic_type == GraphicType::Circle && graphic.points.len() == 2 {
        let (p0, p1) = (graphic.points[0].coord, graphic.points[1].coord);
        graphic.center.x = (p0.x + p1.x) / 2.0;
        graphic.center.y = (p0.y + p1.y) / 2.0;
        let (dx, dy) = (p1.x - p0.x, p1.y - p0.y);
        graphic.radius = (dx * dx + dy * dy).sqrt() / 2.0;
    }

    if idx > 0 {
        idx - 1
    } else {
        start_line
    }
}
