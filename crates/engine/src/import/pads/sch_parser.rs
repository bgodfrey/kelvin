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

pub(super) struct Lines<'a>(&'a [String]);

impl<'a> Iterator for Lines<'a> {
    type Item = &'a str;

    fn next(&mut self) -> Option<&'a str> {
        let (first, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(first)
    }
}

impl<'a> Lines<'a> {
    pub(super) fn peek(&self) -> Option<&'a str> {
        self.0.first().map(String::as_str)
    }

    pub(super) fn next_if(&mut self, wanted: impl FnOnce(&str) -> bool) -> Option<&'a str> {
        let line = self.peek().filter(|line| wanted(line))?;
        self.next();
        Some(line)
    }

    pub(super) fn pair(&mut self) -> Option<(&'a str, &'a str)> {
        let [first, second, rest @ ..] = self.0 else { return None };
        self.0 = rest;
        Some((first, second))
    }

    pub(super) fn adjacent(&mut self) -> Option<&'a str> {
        self.next_if(|line| !line.is_empty() && !is_section_marker(line))
    }

    pub(super) fn skip_blank(&mut self) {
        while self.next_if(str::is_empty).is_some() {}
    }

    pub(super) fn in_section(&mut self) -> Option<&'a str> {
        self.skip_blank();
        self.adjacent()
    }

    pub(super) fn section(&mut self) -> impl Iterator<Item = &'a str> {
        std::iter::from_fn(|| self.in_section())
    }

    pub(super) fn timestamp(&mut self, stamp: &mut String) {
        if let Some(line) = self.next_if(|line| line.starts_with("TIMESTAMP")) {
            let mut iss = Iss::new(line);
            iss.next_word();
            iss.word(stamp);
        }
    }

    pub(super) fn font(&mut self, font: &mut String) {
        if let Some(line) = self.next_if(|line| line.len() >= 2 && line.starts_with('"'))
            && let Some(name) = quoted_name(line)
        {
            name.clone_into(font);
        }
    }

    fn skip_braces(&mut self) {
        let mut depth = 0;
        let mut opened = false;
        while let Some(line) = self.next_if(|line| opened || !is_section_marker(line) || line.contains('{')) {
            for c in line.chars() {
                match c {
                    '{' => {
                        depth += 1;
                        opened = true;
                    }
                    '}' => depth -= 1,
                    _ => {}
                }
            }
            if opened && depth <= 0 {
                return;
            }
        }
    }
}

pub(super) fn read_point(iss: &mut Iss) -> Point {
    let [x, y] = iss.i32s();
    Point { x: f64::from(x), y: f64::from(y) }
}

pub(super) fn read_font(iss: &mut Iss, font: &mut String) {
    if let Some(name) = quoted_name(iss.rest()) {
        name.clone_into(font);
    }
}

fn quoted_name(text: &str) -> Option<&str> {
    let (_, quoted) = text.split_once('"')?;
    Some(quoted.split_once('"')?.0)
}

pub(super) fn quoted_start(line: &str) -> Option<(&str, &str)> {
    line.strip_prefix('"')?.split_once('"')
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

pub(super) fn section_marker(line: &str) -> Option<(&str, &str)> {
    line.strip_prefix('*')?.split_once('*').filter(|(name, _)| !name.is_empty())
}

fn is_section_marker(line: &str) -> bool {
    section_marker(line).is_some()
}

fn leading_digits(text: &str) -> Option<(&str, &str)> {
    let end = text.find(|c: char| !c.is_ascii_digit()).unwrap_or(text.len());
    (end > 0).then(|| text.split_at(end))
}

fn match_header_tag(tag: &str) -> Option<(bool, &str, Option<&str>)> {
    let rest = tag.strip_prefix("PADS-")?;
    let (power, rest) = match rest.strip_prefix("POWER") {
        Some(rest) => (true, rest),
        None => (false, rest),
    };
    let version = rest.strip_prefix("LOGIC-V")?;
    let (_, fraction) = leading_digits(version)?;
    let (_, tail) = leading_digits(fraction.strip_prefix('.')?)?;
    let version = version.strip_suffix(tail)?;
    if tail.is_empty() {
        return Some((power, version, None));
    }
    let suffix = tail.strip_prefix('-')?;
    let named = !suffix.is_empty() && suffix.chars().all(|c| c.is_ascii_alphanumeric());
    named.then_some((power, version, Some(suffix)))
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

        let mut lines = Lines(&lines);
        if !lines.next().is_some_and(|header| self.parse_header(header)) {
            return false;
        }
        self.header.valid = true;

        while let Some(line) = lines.next() {
            let Some((name, rest)) = section_marker(line) else { continue };
            match name {
                "SCH" => self.parse_section_sch(&mut lines),
                "CAM" | "MISC" => lines.skip_braces(),
                "FIELDS" => self.parse_section_fields(&mut lines),
                "SHT" => self.parse_section_sht(rest),
                "TEXT" => self.parse_section_text(&mut lines),
                "LINES" => self.parse_section_lines(&mut lines),
                "CAEDECAL" => self.parse_section_caedecal(&mut lines),
                "PARTTYPE" => self.parse_section_parttype(&mut lines),
                "PART" => self.parse_section_part(&mut lines),
                "OFFPAGE REFS" => self.parse_section_offpagerefs(&mut lines),
                "TIEDOTS" => self.parse_section_tiedots(&mut lines),
                "CONNECTION" => self.parse_section_connection(&mut lines),
                "NETNAMES" => self.parse_section_netnames(&mut lines),
                "END" => break,
                _ => {}
            }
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
        let Some((tag, description)) = line.strip_prefix('*').and_then(|line| line.split_once('*')) else { return false };
        let Some((power, version, codepage)) = match_header_tag(tag) else { return false };

        self.header.product = if power { "PADS-POWERLOGIC" } else { "PADS-LOGIC" };
        self.header.version = format!("V{version}");
        codepage.unwrap_or_default().clone_into(&mut self.header.codepage);
        description.trim_start_matches(' ').clone_into(&mut self.header.description);
        true
    }

    fn parse_section_sch(&mut self, lines: &mut Lines) {
        for line in lines.section() {
            let mut iss = Iss::new(line);
            let p = &mut self.parameters;
            match iss.next_word() {
                "UNITS" => {
                    p.units = match iss.i32s() {
                        [1] => UnitType::Metric,
                        [2] => UnitType::Inches,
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
                        size_code.clone_into(&mut p.sheet_size.name);
                        let dims = match size_code {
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
                "USERGRID" => iss.read_f64s([&mut p.grid_x, &mut p.grid_y]),
                "LINEWIDTH" => iss.f64(&mut p.line_width),
                "CONNWIDTH" => iss.i32(&mut p.conn_width),
                "BUSWIDTH" => iss.i32(&mut p.bus_width),
                "BUSANGLE" => iss.i32(&mut p.bus_angle),
                "TEXTSIZE" => {
                    iss.read_i32s([&mut p.text_h, &mut p.text_w]);
                    p.text_size = f64::from(p.text_h);
                }
                "PINNAMESIZE" => iss.read_i32s([&mut p.pin_name_h, &mut p.pin_name_w]),
                "REFNAMESIZE" => iss.read_i32s([&mut p.ref_name_h, &mut p.ref_name_w]),
                "PARTNAMESIZE" => iss.read_i32s([&mut p.part_name_h, &mut p.part_name_w]),
                "PINNOSIZE" => iss.read_i32s([&mut p.pin_no_h, &mut p.pin_no_w]),
                "NETNAMESIZE" => iss.read_i32s([&mut p.net_name_h, &mut p.net_name_w]),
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
                    if iss.next_word() == "FONT" {
                        read_font(&mut iss, &mut p.default_font);
                    }
                }
                "BORDER" => {
                    let second = iss.next_word();
                    let template = if second == "NAME" { iss.next_word() } else { second };
                    template.clone_into(&mut p.border_template);
                }
                "JOBNAME" => {
                    let name = trim_start_blank(iss.rest());
                    if !name.is_empty() {
                        let bare = name.strip_prefix('"').and_then(|name| name.strip_suffix('"'));
                        bare.unwrap_or(name).clone_into(&mut p.job_name);
                    }
                }
                _ => {}
            }
        }
    }

    fn parse_section_fields(&mut self, lines: &mut Lines) {
        self.parameters.fields.extend(lines.section().filter_map(quoted_start).map(|(name, value)| (name.to_owned(), trim_start_blank(value).to_owned())));
    }

    fn parse_section_sht(&mut self, fields: &str) {
        let mut iss = Iss::new(fields);
        let mut header = SheetHeader::default();
        iss.i32(&mut header.sheet_num);
        iss.word(&mut header.sheet_name);
        iss.i32(&mut header.parent_num);
        iss.word(&mut header.parent_name);
        self.current_sheet = header.sheet_num;
        self.sheet_headers.push(header);
    }

    fn read_text_item(&self, iss: &mut Iss) -> TextItem {
        let mut item = TextItem { sheet_number: self.current_sheet, position: read_point(iss), ..TextItem::default() };
        iss.read_i32s([&mut item.rotation, &mut item.justification, &mut item.height, &mut item.width_factor]);
        item
    }

    fn parse_section_text(&mut self, lines: &mut Lines) {
        while let Some(line) = lines.in_section() {
            let mut iss = Iss::new(line);
            let mut item = self.read_text_item(&mut iss);
            iss.i32(&mut item.attr_flag);
            read_font(&mut iss, &mut item.font_name);
            lines.next().unwrap_or_default().clone_into(&mut item.content);
            self.text_items.push(item);
        }
    }

    fn parse_section_lines(&mut self, lines: &mut Lines) {
        while let Some(line) = lines.in_section() {
            let mut iss = Iss::new(line);
            let name = iss.next_word();
            if iss.next_word() != "LINES" {
                continue;
            }
            let mut item = LinesItem { name: name.to_owned(), origin: read_point(&mut iss), sheet_number: self.current_sheet, ..LinesItem::default() };
            iss.read_i32s([&mut item.param1, &mut item.param2]);
            self.parse_lines_item(lines, &mut item);
            self.lines_items.push(item);
        }
    }

    fn parse_lines_item(&self, lines: &mut Lines, item: &mut LinesItem) {
        loop {
            lines.skip_blank();
            let Some(line) = lines.next_if(|line| !is_section_marker(line) && !starts_lines_item(line)) else { return };
            let first_token = Iss::new(line).next_word();
            if matches!(first_token, "OPEN" | "CLOSED" | "CIRCLE" | "COPCLS") {
                item.primitives.push(parse_graphic_primitive(line, lines));
                continue;
            }
            let is_number = first_byte(first_token).is_some_and(|b| b.is_ascii_digit() || b == b'-' || b == b'+');
            if is_number && line.contains('"') {
                let mut iss = Iss::new(line);
                let mut text = self.read_text_item(&mut iss);
                read_font(&mut iss, &mut text.font_name);
                lines.next().unwrap_or_default().clone_into(&mut text.content);
                item.texts.push(text);
            }
        }
    }

    fn parse_section_caedecal(&mut self, lines: &mut Lines) {
        while let Some(line) = lines.in_section() {
            let symbol = parse_symbol_def(line, lines);
            if !symbol.name.is_empty() {
                self.symbol_defs.push(symbol);
            }
        }

        let mut pin_decal_lengths: BTreeMap<String, f64> = BTreeMap::new();
        for sym in self.symbol_defs.iter().filter(|sym| sym.is_pin_decal != 0) {
            let length = sym.graphics.iter().find_map(|graphic| match &graphic.points[..] {
                [first, .., last] if matches!(graphic.graphic_type, GraphicType::Line | GraphicType::Polyline) => Some(distance(first.coord, last.coord)),
                _ => None,
            });
            if let Some(length) = length {
                pin_decal_lengths.insert(sym.name.clone(), length);
            }
        }
        for pin in self.symbol_defs.iter_mut().filter(|sym| sym.is_pin_decal == 0).flat_map(|sym| &mut sym.pins) {
            if !pin.pin_decal_name.is_empty()
                && let Some(&length) = pin_decal_lengths.get(&pin.pin_decal_name)
            {
                pin.length = length;
            }
        }
    }
}

fn distance(from: Point, to: Point) -> f64 {
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    (dx * dx + dy * dy).sqrt()
}

fn parse_symbol_def(header: &str, lines: &mut Lines) -> SymbolDef {
    let mut iss = Iss::new(header);
    let mut symbol = SymbolDef { name: iss.next_word().to_owned(), ..SymbolDef::default() };
    let counts: Vec<i32> = std::iter::from_fn(|| iss.try_word()).map(|token| parse_int(token, 0)).collect();
    match counts[..] {
        [f1, f2, height, width, h2, w2, num_attrs, num_pieces, has_polarity, num_pins, pin_origin_code, is_pin_decal, ..] => {
            symbol = SymbolDef { f1, f2, height, width, h2, w2, num_attrs, num_pieces, has_polarity, num_pins, pin_origin_code, is_pin_decal, ..symbol };
        }
        [num_pieces, num_pins, gate_count, ..] => {
            symbol = SymbolDef { num_pieces, num_pins, gate_count, ..symbol };
            parse_simplified_symbol(lines, &mut symbol);
            return symbol;
        }
        _ => return symbol,
    }

    lines.timestamp(&mut symbol.timestamp);
    lines.font(&mut symbol.font1);
    lines.font(&mut symbol.font2);

    for _ in 0..symbol.num_attrs {
        let Some((line, name)) = lines.pair() else { break };
        let mut iss = Iss::new(line);
        let mut attr = CaedecalAttr { position: read_point(&mut iss), attr_name: name.to_owned(), ..CaedecalAttr::default() };
        iss.read_i32s([&mut attr.angle, &mut attr.justification, &mut attr.height, &mut attr.width]);
        read_font(&mut iss, &mut attr.font_name);
        symbol.attrs.push(attr);
    }

    for _ in 0..symbol.num_pieces {
        lines.skip_blank();
        let Some(line) = lines.next() else { break };
        symbol.graphics.push(parse_graphic_primitive(line, lines));
    }

    while let Some(line) = lines.next_if(|line| !line.is_empty() && !is_section_marker(line) && !starts_pin(line)) {
        let mut iss = Iss::new(line);
        let mut text = SymbolText { position: read_point(&mut iss), ..SymbolText::default() };
        iss.f64(&mut text.rotation);
        iss.i32(&mut text.justification);
        let [height, width] = iss.i32s();
        text.size = f64::from(height);
        text.width_factor = width;
        lines.next().unwrap_or_default().clone_into(&mut text.content);
        symbol.texts.push(text);
    }

    for number in 1..=symbol.num_pins {
        let Some(line) = lines.in_section() else { break };
        symbol.pins.push(parse_pin(line, lines.next(), number));
    }
    symbol
}

fn starts_lines_item(line: &str) -> bool {
    let mut iss = Iss::new(line);
    iss.next_word();
    iss.next_word() == "LINES"
}

fn starts_pin(line: &str) -> bool {
    matches!(line.as_bytes(), [b'T', b'0'..=b'9' | b'-', ..])
}

fn parse_pin(place: &str, labels: Option<&str>, number: i32) -> SymbolPin {
    let mut pin = SymbolPin { number: number.to_string(), ..SymbolPin::default() };
    if let Some(fields) = place.strip_prefix('T').filter(|fields| !fields.is_empty()) {
        let mut iss = Iss::new(fields);
        pin.position = read_point(&mut iss);
        let [angle] = iss.i32s();
        pin.rotation = f64::from(angle);
        iss.read_i32s([&mut pin.side, &mut pin.pn_h, &mut pin.pn_w, &mut pin.pn_angle, &mut pin.pn_just, &mut pin.pl_h, &mut pin.pl_w, &mut pin.pl_angle, &mut pin.pl_just]);
        iss.word(&mut pin.pin_decal_name);

        let decal = pin.pin_decal_name.as_str();
        pin.inverted |= matches!(decal, "PINB" | "PINORB" | "PCLKB" | "PINIEB" | "PINCLKB");
        pin.clock |= matches!(decal, "PCLK" | "PCLKB" | "PINCLK" | "PINCLKB");
        if decal.is_empty() {
            pin.length = 0.0;
        } else if decal.contains("SHORT") {
            pin.length = 100.0;
        } else if decal.contains("LONG") {
            pin.length = 300.0;
        }
    }
    if let Some(fields) = labels.and_then(|line| line.strip_prefix('P')).filter(|fields| !fields.is_empty()) {
        let mut iss = Iss::new(fields);
        pin.pn_offset = read_point(&mut iss);
        iss.read_i32s([&mut pin.pn_off_angle, &mut pin.pn_off_just]);
        pin.pl_offset = read_point(&mut iss);
        iss.read_i32s([&mut pin.pl_off_angle, &mut pin.pl_off_just, &mut pin.p_flags]);
    }
    pin
}

fn read_two_points(iss: &mut Iss, graphic: &mut SymbolGraphic) {
    let (mut p1, mut p2) = (Point::default(), Point::default());
    iss.read_f64s([&mut p1.x, &mut p1.y, &mut p2.x, &mut p2.y, &mut graphic.line_width]);
    graphic.points.extend([p1, p2].map(|coord| GraphicPoint { coord, arc: None }));
}

fn parse_simplified_symbol(lines: &mut Lines, symbol: &mut SymbolDef) {
    for _ in 0..symbol.num_pieces {
        let Some(line) = lines.adjacent() else { break };
        let mut graphic = SymbolGraphic::default();
        let mut iss = Iss::new(line);
        match iss.next_word() {
            "OPEN" | "LINE" => {
                graphic.graphic_type = GraphicType::Line;
                read_two_points(&mut iss, &mut graphic);
            }
            "CLOSED" | "RECT" => {
                graphic.graphic_type = GraphicType::Rectangle;
                read_two_points(&mut iss, &mut graphic);
            }
            "CIRCLE" => {
                graphic.graphic_type = GraphicType::Circle;
                iss.read_f64s([&mut graphic.center.x, &mut graphic.center.y, &mut graphic.radius, &mut graphic.line_width]);
            }
            _ => {}
        }
        symbol.graphics.push(graphic);
    }

    for _ in 0..symbol.num_pins {
        let Some(line) = lines.adjacent() else { break };
        let mut pin = SymbolPin::default();
        let mut iss = Iss::new(line);
        iss.read_f64s([&mut pin.position.x, &mut pin.position.y, &mut pin.rotation, &mut pin.length]);
        iss.word(&mut pin.number);
        iss.word(&mut pin.name);
        if let Some(pin_type) = iss.try_word() {
            pin.pin_type = parse_pin_type(pin_type);
        }
        symbol.pins.push(pin);
    }
}

fn parse_graphic_primitive(header: &str, lines: &mut Lines) -> SymbolGraphic {
    let mut iss = Iss::new(header);
    let kind = iss.next_word();
    let [point_count, line_width] = iss.i32s();
    let mut graphic = SymbolGraphic { line_width: f64::from(line_width), line_style: 255, ..SymbolGraphic::default() };
    iss.i32(&mut graphic.line_style);

    match kind {
        "OPEN" => graphic.graphic_type = GraphicType::Polyline,
        "CLOSED" => graphic.graphic_type = GraphicType::Rectangle,
        "CIRCLE" => graphic.graphic_type = GraphicType::Circle,
        "COPCLS" => {
            graphic.graphic_type = GraphicType::Rectangle;
            graphic.filled = true;
        }
        _ => {}
    }

    for _ in 0..point_count {
        let Some(line) = lines.adjacent() else { break };
        let mut iss = Iss::new(line);
        let mut point = GraphicPoint::default();
        iss.read_f64s([&mut point.coord.x, &mut point.coord.y]);
        let arc: Vec<f64> = std::iter::from_fn(|| iss.try_word()).map(|token| parse_double(token, 0.0)).collect();
        if let [bulge, angle, bbox_x1, bbox_y1, bbox_x2, bbox_y2, ..] = arc[..] {
            point.arc = Some(ArcData { bulge, angle, bbox_x1, bbox_y1, bbox_x2, bbox_y2 });
        }
        graphic.points.push(point);
    }

    if graphic.graphic_type == GraphicType::Rectangle && graphic.points.len() >= 4 {
        let sides = |axis: fn(&GraphicPoint) -> f64| {
            let mut values: Vec<f64> = graphic.points.iter().map(axis).collect();
            values.sort_by(f64::total_cmp);
            values.dedup();
            values
        };
        if let (&[min_x, max_x], &[min_y, max_y]) = (&sides(|point| point.coord.x)[..], &sides(|point| point.coord.y)[..]) {
            graphic.points = [Point { x: min_x, y: min_y }, Point { x: max_x, y: max_y }].map(|coord| GraphicPoint { coord, arc: None }).into();
        } else {
            graphic.graphic_type = GraphicType::Polyline;
        }
    }

    if graphic.graphic_type == GraphicType::Circle
        && let [first, last] = graphic.points[..]
    {
        let (from, to) = (first.coord, last.coord);
        graphic.center = Point { x: (from.x + to.x) / 2.0, y: (from.y + to.y) / 2.0 };
        graphic.radius = distance(from, to) / 2.0;
    }
    graphic
}
