// Port of KiCad 10.0.8 eeschema/sch_io/kicad_legacy/sch_io_kicad_legacy.cpp (loadFile, LoadContent, loadHeader,
// loadPageSettings, loadSheet, loadBitmap, loadJunction, loadNoConnect, loadWire, loadBusEntry, loadText, loadBusAlias),
// sch_io_kicad_legacy_helpers.cpp (parseHex, parseDouble) and eeschema/sch_sheet.cpp (AutoplaceFields).

use crate::drawing_sheet::{PageInfo, PageSizeType, TitleBlock};
use crate::font::text::pen_size_for_bold;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::overbar::convert_to_new_overbar_notation;
use crate::sch::common::{Color, HAlign, LineStyle, Stroke, VAlign, kiid_from_string};
use crate::sch::field::FieldId;
use crate::sch::format::{ki_round, mils_to_iu};
use crate::sch::items::{Bitmap, BusAlias, BusEntry, Junction, Line, LineLayer, NoConnect, png_ppi};
use crate::sch::label::{Label, LabelKind, LabelShape, SpinStyle, set_spin_style};
use crate::sch::legacy_lib::helpers::{
    LegacyLibError, LineReader, R, first, from_utf8, is_eol, is_space, parse_char, parse_int, parse_quoted_string, parse_unquoted_string,
    skip_space, str_compare,
};
use crate::sch::screen::{SchItem, Screen};
use crate::sch::sheet::{Sheet, SheetSide};
use crate::sch::text::Text;

use super::schematic_symbol::load_symbol;

const DEFAULT_LINE_WIDTH_MILS: f64 = 6.0;

pub(super) struct SchReader<'a> {
    pub reader: LineReader<'a>,
    pub version: i32,
    pub root_uuid: Kiid,
    pub is_root: bool,
}

pub(super) use crate::ctext::mils;

pub fn load_screen(source: &[u8], root_uuid: Option<Kiid>) -> R<Screen> {
    let mut screen = Screen::new();
    load_screen_into(&mut screen, source, root_uuid)?;
    Ok(screen)
}

pub fn load_screen_into(screen: &mut Screen, source: &[u8], root_uuid: Option<Kiid>) -> R<()> {
    let mut r = SchReader {
        reader: LineReader::new(source),
        version: 0,
        root_uuid: root_uuid.unwrap_or(screen.uuid),
        is_root: root_uuid.is_none(),
    };
    r.load_header()?;
    let ended = r.load_content(screen)?;
    if r.version > 1 {
        let line = if ended { r.reader.line() } else { &[][..] };
        let line = &line[line.iter().take_while(|&&c| c == b' ').count()..];
        if str_compare("$EndSCHEMATC", line).is_none() {
            return Err(io_error("'$EndSCHEMATC' not found"));
        }
    }
    Ok(())
}

pub(super) fn io_error(message: &str) -> LegacyLibError {
    LegacyLibError { message: message.to_string(), line_number: 0, offset: 0 }
}

pub(super) fn parse_hex<'a>(reader: &LineReader, line: &'a [u8]) -> R<(u32, &'a [u8])> {
    if line.is_empty() {
        return reader.error("unexpected end of line", line);
    }
    let start = line.len() - skip_space(line).len();
    let mut end = start;
    if matches!(line.get(end), Some(b'+' | b'-')) {
        end += 1;
    }
    let negative = line.get(start) == Some(&b'-');
    if line.get(end) == Some(&b'0') && matches!(line.get(end + 1), Some(b'x' | b'X')) && line.get(end + 2).is_some_and(u8::is_ascii_hexdigit) {
        end += 2;
    }
    let digits_start = end;
    let mut value: u64 = 0;
    let mut overflow = false;
    while let Some(digit) = line.get(end).and_then(|&c| (c as char).to_digit(16)) {
        match value.checked_mul(16).and_then(|v| v.checked_add(u64::from(digit))) {
            Some(next) => value = next,
            None => overflow = true,
        }
        end += 1;
    }
    if end == digits_start {
        return Ok((0, skip_space(line)));
    }
    if overflow {
        return reader.error("invalid hexadecimal number", line);
    }
    let value = if negative { value.wrapping_neg() } else { value };
    Ok((value as u32, skip_space(&line[end..])))
}

fn parse_double<'a>(reader: &LineReader, line: &'a [u8]) -> R<(f64, &'a [u8])> {
    if line.is_empty() {
        return reader.error("unexpected end of line", line);
    }
    let text = skip_space(line);
    let mut end = 0;
    if matches!(text.first(), Some(b'-' | b'+')) {
        end += 1;
    }
    let mantissa = end;
    end += text[end..].iter().take_while(|c| c.is_ascii_digit()).count();
    if text.get(end) == Some(&b'.') {
        end += 1;
        end += text[end..].iter().take_while(|c| c.is_ascii_digit()).count();
    }
    if end == mantissa || (end == mantissa + 1 && text[mantissa] == b'.') {
        return reader.error("invalid floating point number", line);
    }
    if matches!(text.get(end), Some(b'e' | b'E')) {
        let mut exponent = end + 1;
        if matches!(text.get(exponent), Some(b'-' | b'+')) {
            exponent += 1;
        }
        let digits = text[exponent.min(text.len())..].iter().take_while(|c| c.is_ascii_digit()).count();
        if digits > 0 {
            end = exponent + digits;
        }
    }
    let value: f64 = std::str::from_utf8(&text[..end]).ok().and_then(|s| s.trim_start_matches('+').parse().ok()).unwrap_or(0.0);
    Ok((value, skip_space(&text[end..])))
}

pub(super) fn autoplace_sheet_fields(sheet: &mut Sheet) {
    let pen_width = if sheet.border_width > 0 { sheet.border_width } else { mils_to_iu(DEFAULT_LINE_WIDTH_MILS) };
    let border_margin = ki_round(f64::from(pen_width) / 2.0) + 4;
    let vertical = sheet.is_vertical_orientation();
    let (position, size) = (sheet.position, sheet.size);
    for field in &mut sheet.fields {
        let text_size = field.text.size.x.max(field.text.size.y);
        let (offset, v_align) = match field.id {
            FieldId::SheetName => {
                let margin = border_margin + ki_round(f64::from(text_size) * 0.5);
                (if vertical { V2::new(-margin, size.y) } else { V2::new(0, -margin) }, VAlign::Bottom)
            }
            FieldId::SheetFilename => {
                let margin = border_margin + ki_round(f64::from(text_size) * 0.4);
                (if vertical { V2::new(size.x + margin, size.y) } else { V2::new(0, size.y + margin) }, VAlign::Top)
            }
            _ => continue,
        };
        field.text.pos = V2::new(position.x + offset.x, position.y + offset.y);
        field.text.h_align = HAlign::Left;
        field.text.v_align = v_align;
        field.text.angle = if vertical { 90.0 } else { 0.0 };
    }
    sheet.fields_autoplaced = true;
}

impl<'a> SchReader<'a> {
    fn load_header(&mut self) -> R<()> {
        let line = self.reader.read_line().unwrap_or(&[]);
        let Some(rest) = str_compare("Eeschema Schematic File Version", line) else {
            return Err(io_error("The file does not appear to be an Eeschema file."));
        };
        self.version = parse_int(&self.reader, rest)?.0;
        while let Some(line) = self.reader.read_line() {
            let line = &line[line.iter().take_while(|&&c| c == b' ').count()..];
            if str_compare("EELAYER END", line).is_some() {
                return Ok(());
            }
        }
        Err(io_error("Missing 'EELAYER END'"))
    }

    fn load_content(&mut self, screen: &mut Screen) -> R<bool> {
        while let Some(line) = self.reader.read_line() {
            let line = &line[line.iter().take_while(|&&c| c == b' ').count()..];
            let starts = |token: &str| str_compare(token, line).is_some();
            if starts("$Descr") {
                self.load_page_settings(screen, line)?;
            } else if starts("$Comp") {
                let symbol = load_symbol(self)?;
                screen.items.push(SchItem::Symbol(symbol));
            } else if starts("$Sheet") {
                let sheet = self.load_sheet()?;
                screen.items.push(SchItem::Sheet(sheet));
            } else if starts("$Bitmap") {
                let bitmap = self.load_bitmap()?;
                screen.items.push(SchItem::Bitmap(bitmap));
            } else if let Some(rest) = str_compare("Connection", line) {
                let position = self.load_point_after_name(rest)?;
                screen.items.push(SchItem::Junction(Junction { position, diameter: 0, color: Color::UNSPECIFIED, uuid: Kiid::random() }));
            } else if let Some(rest) = str_compare("NoConn", line) {
                let position = self.load_point_after_name(rest)?;
                screen.items.push(SchItem::NoConnect(NoConnect { position, uuid: Kiid::random() }));
            } else if let Some(rest) = str_compare("Wire", line) {
                let wire = self.load_wire(rest)?;
                screen.items.push(SchItem::Line(wire));
            } else if let Some(rest) = str_compare("Entry", line) {
                let entry = self.load_bus_entry(rest)?;
                screen.items.push(SchItem::BusEntry(entry));
            } else if let Some(rest) = str_compare("Text", line) {
                let text = self.load_text(rest)?;
                screen.items.push(text);
            } else if let Some(rest) = str_compare("BusAlias", line) {
                let alias = self.load_bus_alias(rest)?;
                screen.bus_aliases.push(alias);
            } else if starts("Kmarq") {
                continue;
            } else if starts("$EndSCHEMATC") {
                return Ok(true);
            } else {
                return self.reader.error("unrecognized token", line);
            }
        }
        Ok(false)
    }

    fn load_page_settings(&mut self, screen: &mut Screen, line: &'a [u8]) -> R<()> {
        let line = str_compare("$Descr", line).expect("the caller matched $Descr");
        let (name, line) = parse_unquoted_string(&self.reader, line, false)?;
        let Some(kind) = PageSizeType::from_name(&name) else { return self.reader.error("invalid page size", line) };
        let mut page = PageInfo::with_user_size(kind);
        let (width, line) = parse_int(&self.reader, line)?;
        let (height, line) = parse_int(&self.reader, line)?;
        if kind == PageSizeType::User {
            for (value, is_width) in [(width, true), (height, false)] {
                let value = f64::from(value).max(10.0);
                if is_width { page.width_mils = value } else { page.height_mils = value }
                page.portrait = page.height_mils > page.width_mils;
            }
        } else {
            let (orientation, _) = parse_unquoted_string(&self.reader, line, true)?;
            if orientation == "portrait" {
                page.set_portrait(true);
            }
        }
        screen.page = page;
        let mut title_block = TitleBlock::default();
        loop {
            let Some(line) = self.reader.read_line() else { return self.reader.error("unexpected end of file", &[]) };
            let quoted = |rest: &[u8]| parse_quoted_string(&self.reader, rest, true).map(|(text, _)| text);
            if let Some(rest) = str_compare("Sheet", line) {
                let (_, rest) = parse_int(&self.reader, rest)?;
                parse_int(&self.reader, rest)?;
            } else if let Some(rest) = str_compare("Title", line) {
                title_block.title = quoted(rest)?;
            } else if let Some(rest) = str_compare("Date", line) {
                title_block.date = quoted(rest)?;
            } else if let Some(rest) = str_compare("Rev", line) {
                title_block.revision = quoted(rest)?;
            } else if let Some(rest) = str_compare("Comp", line) {
                title_block.company = quoted(rest)?;
            } else if let Some((index, rest)) = (1..=9).find_map(|n| str_compare(&format!("Comment{n}"), line).map(|rest| (n - 1, rest))) {
                title_block.comments[index] = quoted(rest)?;
            } else if str_compare("$EndDescr", line).is_some() {
                screen.title_block = title_block;
                return Ok(());
            }
        }
    }

    fn load_sheet(&mut self) -> R<Sheet> {
        let mut sheet = Sheet::new();
        while let Some(line) = self.reader.read_line() {
            if let Some(rest) = str_compare("S", line) {
                let (x, rest) = parse_int(&self.reader, rest)?;
                let (y, rest) = parse_int(&self.reader, rest)?;
                let (w, rest) = parse_int(&self.reader, rest)?;
                let (h, _) = parse_int(&self.reader, rest)?;
                sheet.position = V2::new(mils(x), mils(y));
                sheet.size = V2::new(mils(w), mils(h));
            } else if let Some(rest) = str_compare("U", line) {
                let (text, _) = parse_unquoted_string(&self.reader, rest, false)?;
                if text != "00000000" {
                    sheet.uuid = kiid_from_string(&text);
                }
            } else if first(line) == b'F' {
                self.load_sheet_field(&mut sheet, &line[1..])?;
            } else if str_compare("$EndSheet", line).is_some() {
                autoplace_sheet_fields(&mut sheet);
                return Ok(sheet);
            }
        }
        self.reader.error("missing '$EndSheet`", &[])
    }

    fn load_sheet_field(&mut self, sheet: &mut Sheet, line: &'a [u8]) -> R<()> {
        let (legacy_field_id, line) = parse_int(&self.reader, line)?;
        if legacy_field_id == 0 || legacy_field_id == 1 {
            let (text, line) = parse_quoted_string(&self.reader, line, false)?;
            let (size, _) = parse_int(&self.reader, line)?;
            let id = if legacy_field_id == 0 { FieldId::SheetName } else { FieldId::SheetFilename };
            let field = sheet.fields.iter_mut().find(|field| field.id == id).expect("a sheet has its mandatory fields");
            field.set_text(&text);
            field.text.set_text_size(V2::new(mils(size), mils(size)), true);
            return Ok(());
        }
        let (text, line) = parse_quoted_string(&self.reader, line, true)?;
        let mut pin = sheet.new_pin(&convert_to_new_overbar_notation(&text));
        let (shape, line) = parse_char(&self.reader, line)?;
        pin.shape = match shape {
            b'I' => LabelShape::Input,
            b'O' => LabelShape::Output,
            b'B' => LabelShape::Bidi,
            b'T' => LabelShape::TriState,
            b'U' => LabelShape::Unspecified,
            _ => return self.reader.error("invalid sheet pin type", line),
        };
        let (side, line) = parse_char(&self.reader, line)?;
        let side = match side {
            b'R' => SheetSide::Right,
            b'T' => SheetSide::Top,
            b'B' => SheetSide::Bottom,
            b'L' => SheetSide::Left,
            _ => return self.reader.error("invalid sheet pin side", line),
        };
        sheet.set_side(&mut pin, side);
        let (x, line) = parse_int(&self.reader, line)?;
        let (y, line) = parse_int(&self.reader, line)?;
        sheet.constrain_on_edge(&mut pin, V2::new(mils(x), mils(y)));
        let (size, _) = parse_int(&self.reader, line)?;
        pin.text.set_text_size(V2::new(mils(size), mils(size)), true);
        sheet.pins.push(pin);
        Ok(())
    }

    fn load_bitmap(&mut self) -> R<Bitmap> {
        let mut bitmap =
            Bitmap { position: V2::ZERO, scale: 1.0, uuid: Kiid::random(), data: Vec::new(), ppi: 300, transform_origin_offset: V2::ZERO, rotation: 0.0, opacity: 1.0 };
        while let Some(line) = self.reader.read_line() {
            if let Some(rest) = str_compare("Pos", line) {
                let (x, rest) = parse_int(&self.reader, rest)?;
                let (y, _) = parse_int(&self.reader, rest)?;
                bitmap.position = V2::new(mils(x), mils(y));
            } else if let Some(rest) = str_compare("Scale", line) {
                let (scale, _) = parse_double(&self.reader, rest)?;
                bitmap.set_image_scale(if scale.is_normal() { scale } else { 1.0 });
            } else if str_compare("Data", line).is_some() {
                let mut data = Vec::new();
                loop {
                    let Some(line) = self.reader.read_line() else {
                        return self.reader.error("Unexpected end of file", &[]);
                    };
                    if str_compare("EndData", line).is_some() {
                        bitmap.data = data;
                        bitmap.ppi = png_ppi(&bitmap.data);
                        let scale = bitmap.scale * f64::from(bitmap.ppi) / 300.0;
                        bitmap.set_image_scale(scale);
                        break;
                    }
                    let mut at = 0;
                    while at < line.len() && !is_space(line[at]) && line[at] != b'$' {
                        let digits = line[at..].iter().take_while(|c| c.is_ascii_hexdigit()).count();
                        if digits == 0 {
                            return Err(io_error("invalid PNG data"));
                        }
                        let value = line[at..at + digits].iter().fold(0u32, |v, &c| v.wrapping_mul(16) + (c as char).to_digit(16).unwrap_or(0));
                        data.push(value as u8);
                        at += 3;
                    }
                }
            } else if str_compare("$EndBitmap", line).is_some() {
                return Ok(bitmap);
            }
        }
        Err(io_error("unexpected end of file"))
    }

    fn load_point_after_name(&self, line: &'a [u8]) -> R<V2> {
        let (_, line) = parse_unquoted_string(&self.reader, line, false)?;
        let (x, line) = parse_int(&self.reader, line)?;
        let (y, _) = parse_int(&self.reader, line)?;
        Ok(V2::new(mils(x), mils(y)))
    }

    fn read_points(&mut self) -> R<(V2, V2)> {
        let line = self.reader.read_line().unwrap_or(&[]);
        let (x1, line) = parse_int(&self.reader, line)?;
        let (y1, line) = parse_int(&self.reader, line)?;
        let (x2, line) = parse_int(&self.reader, line)?;
        let (y2, _) = parse_int(&self.reader, line)?;
        Ok((V2::new(mils(x1), mils(y1)), V2::new(mils(x2), mils(y2))))
    }

    fn load_wire(&mut self, line: &'a [u8]) -> R<Line> {
        let (layer, line) = if let Some(rest) = str_compare("Wire", line) {
            (LineLayer::Wire, rest)
        } else if let Some(rest) = str_compare("Bus", line) {
            (LineLayer::Bus, rest)
        } else if let Some(rest) = str_compare("Notes", line) {
            (LineLayer::Notes, rest)
        } else {
            return self.reader.error("invalid line type", line);
        };
        let Some(mut line) = str_compare("Line", line) else { return self.reader.error("invalid wire definition", line) };
        let mut stroke = Stroke::new(0, if layer == LineLayer::Notes { LineStyle::Dash } else { LineStyle::Default });
        while !is_eol(first(line)) {
            let (token, rest) = parse_unquoted_string(&self.reader, line, false)?;
            line = rest;
            if token == ")" {
                continue;
            } else if token == "width" {
                let (size, rest) = parse_int(&self.reader, line)?;
                line = rest;
                stroke.width = mils(size);
            } else if token == "style" {
                let (style, rest) = parse_unquoted_string(&self.reader, line, false)?;
                line = rest;
                match style.as_str() {
                    "solid" => stroke.style = LineStyle::Solid,
                    "dashed" => stroke.style = LineStyle::Dash,
                    "dash_dot" => stroke.style = LineStyle::DashDot,
                    "dotted" => stroke.style = LineStyle::Dot,
                    _ => {}
                }
            } else {
                let (keyword, parameter) = match token.rfind('(') {
                    Some(at) => (&token[..at], &token[at + 1..]),
                    None => ("", token.as_str()),
                };
                if keyword == "rgb" || keyword == "rgba" {
                    let mut color = [0i64; 4];
                    let mut index = 0;
                    if !parameter.is_empty() {
                        color[0] = wx_to_long(parameter);
                        index = 1;
                    }
                    let count = if keyword == "rgba" { 4 } else { 3 };
                    color[3] = 255;
                    while index < count && !is_eol(first(line)) {
                        let (value, rest) = parse_int(&self.reader, line)?;
                        color[index] = i64::from(value);
                        line = rest;
                        if matches!(first(line), b',' | b' ') {
                            line = &line[1..];
                        }
                        index += 1;
                    }
                    let channel = |value: i64| value as f64 / 255.0;
                    let color = Color { r: channel(color[0]), g: channel(color[1]), b: channel(color[2]), a: channel(color[3]) };
                    stroke.color = if color == Color::UNSPECIFIED { Color::UNSPECIFIED } else { Color { a: 1.0, ..color } };
                }
            }
        }
        let (start, end) = self.read_points()?;
        Ok(Line { endings: Default::default(), layer, start, end, stroke, uuid: Kiid::random() })
    }

    fn load_bus_entry(&mut self, line: &'a [u8]) -> R<BusEntry> {
        if let Some(rest) = str_compare("Wire", line) {
            if str_compare("Line", rest).is_none() {
                return self.reader.error("invalid bus entry definition expected 'Line'", rest);
            }
        } else if let Some(rest) = str_compare("Bus", line) {
            if str_compare("Bus", rest).is_none() {
                return self.reader.error("invalid bus entry definition expected 'Bus'", rest);
            }
        } else {
            return self.reader.error("invalid bus entry type", line);
        }
        let (position, end) = self.read_points()?;
        let mut entry = BusEntry::new();
        entry.position = position;
        entry.size = V2::new(end.x - position.x, end.y - position.y);
        Ok(entry)
    }

    fn load_text(&mut self, line: &'a [u8]) -> R<SchItem> {
        let (kind, line) = if let Some(rest) = str_compare("Notes", line) {
            (None, rest)
        } else if let Some(rest) = str_compare("Label", line) {
            (Some(LabelKind::Local), rest)
        } else if let Some(rest) = str_compare("HLabel", line) {
            (Some(LabelKind::Hierarchical), rest)
        } else if let Some(rest) = str_compare("GLabel", line) {
            (Some(if self.version == 1 { LabelKind::Hierarchical } else { LabelKind::Global }), rest)
        } else {
            return self.reader.error("unknown Text type", line);
        };
        let (x, line) = parse_int(&self.reader, line)?;
        let (y, line) = parse_int(&self.reader, line)?;
        let position = V2::new(mils(x), mils(y));
        let (mut spin, line) = parse_int(&self.reader, line)?;
        let sheet_label = matches!(kind, Some(LabelKind::Global | LabelKind::Hierarchical));
        if !sheet_label {
            spin = match spin {
                0 => 2,
                2 => 0,
                other => other,
            };
        }
        let spin = match spin {
            0 => Some(SpinStyle::Left),
            1 => Some(SpinStyle::Up),
            2 => Some(SpinStyle::Right),
            3 => Some(SpinStyle::Bottom),
            _ => None,
        };
        let (size, mut line) = parse_int(&self.reader, line)?;
        let size = mils(size);
        let mut item = match kind {
            Some(kind) => SchItem::Label(Label::new(kind)),
            None => SchItem::Text(Text::new(Kiid::random())),
        };
        let text = match &mut item {
            SchItem::Label(label) => {
                label.text.pos = position;
                for field in &mut label.fields {
                    field.text.pos = position;
                }
                let center = label.centers_vertically();
                set_spin_style(&mut label.text, spin.unwrap_or(SpinStyle::Right), center);
                if sheet_label {
                    const SHAPES: [(&str, LabelShape); 5] = [
                        ("Input", LabelShape::Input),
                        ("Output", LabelShape::Output),
                        ("BiDi", LabelShape::Bidi),
                        ("3State", LabelShape::TriState),
                        ("UnSpc", LabelShape::Unspecified),
                    ];
                    let Some((shape, rest)) = SHAPES.iter().find_map(|(name, shape)| str_compare(name, line).map(|rest| (*shape, rest)))
                    else {
                        return self.reader.error("invalid label type", line);
                    };
                    label.shape = shape;
                    line = rest;
                }
                &mut label.text
            }
            SchItem::Text(note) => {
                note.text.pos = position;
                let text = &mut note.text;
                match spin {
                    Some(SpinStyle::Right) => (text.angle, text.h_align) = (0.0, HAlign::Left),
                    Some(SpinStyle::Up) => (text.angle, text.h_align) = (90.0, HAlign::Left),
                    Some(SpinStyle::Left) => (text.angle, text.h_align) = (0.0, HAlign::Right),
                    Some(SpinStyle::Bottom) => (text.angle, text.h_align) = (90.0, HAlign::Right),
                    None => {}
                }
                text.v_align = VAlign::Bottom;
                text
            }
            _ => unreachable!("a text line makes a label or a text"),
        };
        text.set_text_size(V2::new(size, size), true);
        let mut pen_width = 0;
        let printable = |c: u8| (b' '..0x80).contains(&c);
        if self.version > 1 {
            if self.version > 2 || printable(first(line)) {
                if let Some(rest) = str_compare("Italic", line) {
                    text.italic = true;
                    line = rest;
                } else if let Some(rest) = str_compare("~", line) {
                    line = rest;
                } else {
                    return self.reader.error("expected 'Italics' or '~'", line);
                }
            }
            if printable(first(line)) {
                pen_width = parse_int(&self.reader, line)?.0;
            }
        }
        text.bold = pen_width != 0;
        text.thickness = if pen_width != 0 { pen_size_for_bold(size) } else { 0 };
        let value = self.reader.read_line().unwrap_or(&[]);
        let value = &value[value.iter().take_while(|&&c| c == b'\r' || c == b'\n').count()..];
        let value = &value[..value.iter().position(|&c| c == b'\r' || c == b'\n').unwrap_or(value.len())];
        let value = from_utf8(value).replace("\\n", "\n");
        text.text = convert_to_new_overbar_notation(&value);
        Ok(item)
    }

    fn load_bus_alias(&mut self, line: &'a [u8]) -> R<BusAlias> {
        let (name, mut line) = parse_unquoted_string(&self.reader, line, false)?;
        let mut members = Vec::new();
        while !line.is_empty() {
            let (member, rest) = parse_unquoted_string(&self.reader, line, true)?;
            line = rest;
            if !member.is_empty() {
                members.push(member);
            }
        }
        Ok(BusAlias { name, members })
    }
}

fn wx_to_long(text: &str) -> i64 {
    let trimmed = text.trim_start();
    let (negative, digits) = match trimmed.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, trimmed.strip_prefix('+').unwrap_or(trimmed)),
    };
    let value = digits.bytes().take_while(u8::is_ascii_digit).fold(0i64, |v, c| v.saturating_mul(10).saturating_add(i64::from(c - b'0')));
    let value = value.min(i64::from(i32::MAX) + i64::from(negative));
    if negative { -value } else { value }
}
