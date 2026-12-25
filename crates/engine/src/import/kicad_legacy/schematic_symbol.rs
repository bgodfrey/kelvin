// Port of KiCad 10.0.8 eeschema/sch_io/kicad_legacy/sch_io_kicad_legacy.cpp (loadSymbol) and common/lib_id.cpp
// (Parse with aFix, FixIllegalChars).

use crate::geom::V2;
use crate::sch::common::{HAlign, KiidPath, LibId, VAlign, kiid_from_string};
use crate::sch::connectivity::items::transform_coordinate;
use crate::sch::field::{Field, FieldId};
use crate::sch::legacy_lib::helpers::{R, parse_char, parse_int, parse_quoted_string, parse_unquoted_string, str_compare};
use crate::sch::symbol::{Symbol, SymbolInstance, Transform};

use super::schematic::{SchReader, mils, parse_hex};

const MAX_UNIT_COUNT_PER_PACKAGE: i64 = 676;

fn parse_lib_id_fixed(text: &str) -> LibId {
    let (nickname, item) = match text.find(':') {
        Some(at) => (&text[..at], &text[at + 1..]),
        None => ("", text),
    };
    let item = item.chars().map(|c| if matches!(c, ':' | '\t' | '\n' | '\r' | '\\' | '<' | '>' | '"') { '_' } else { c }).collect();
    LibId { lib_nickname: nickname.to_string(), item_name: item }
}

fn set_position(symbol: &mut Symbol, position: V2) {
    let delta = V2::new(position.x - symbol.position.x, position.y - symbol.position.y);
    for field in &mut symbol.fields {
        field.text.pos = V2::new(field.text.pos.x + delta.x, field.text.pos.y + delta.y);
    }
    symbol.position = position;
}

fn to_long(text: &str) -> Option<i64> {
    let trimmed = text.trim_start_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c']);
    let digits = trimmed.strip_prefix(['+', '-']).unwrap_or(trimmed);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    trimmed.parse::<i32>().ok().map(i64::from)
}

pub(super) fn load_symbol(r: &mut SchReader) -> R<Symbol> {
    let mut symbol = Symbol::new();
    while let Some(line) = r.reader.read_line() {
        if let Some(rest) = str_compare("L", line) {
            let text = String::from_utf8(rest.to_vec()).unwrap_or_default();
            let tokens: Vec<&str> = text.split([' ', '\t', '\r', '\n']).filter(|t| !t.is_empty()).collect();
            if tokens.len() < 2 {
                return Err(r.reader.error_at("invalid symbol library definition", 2));
            }
            let lib_name = tokens[0].replace('~', " ");
            symbol.lib_id =
                if r.version > 3 { parse_lib_id_fixed(&lib_name) } else { LibId { lib_nickname: String::new(), item_name: lib_name } };
            let reference = tokens[1].replace('~', " ");
            let prefix = reference.trim_end_matches(|c: char| c.is_ascii_digit() || c == '?');
            let prefix = prefix.trim_matches([' ', '\t', '\r', '\n']);
            symbol.prefix = if prefix.is_empty() { "U".to_string() } else { prefix.to_string() };
        } else if let Some(rest) = str_compare("U", line) {
            let (unit, rest) = parse_int(&r.reader, rest)?;
            symbol.unit = if unit == 0 { 1 } else { unit };
            let (body_style, rest) = parse_int(&r.reader, rest)?;
            symbol.body_style = if body_style == 0 { 1 } else { body_style };
            let (text, _) = parse_unquoted_string(&r.reader, rest, false)?;
            if text != "00000000" {
                symbol.uuid = kiid_from_string(&text);
            }
        } else if let Some(rest) = str_compare("P", line) {
            let (x, rest) = parse_int(&r.reader, rest)?;
            let (y, _) = parse_int(&r.reader, rest)?;
            set_position(&mut symbol, V2::new(mils(x), mils(y)));
        } else if let Some(rest) = str_compare("AR", line) {
            load_alternate_reference(r, &mut symbol, rest)?;
        } else if let Some(rest) = str_compare("F", line) {
            load_field(r, &mut symbol, rest)?;
        } else if str_compare("$EndComp", line).is_some() {
            for field in &mut symbol.fields {
                field.text.pos = transform_coordinate(&symbol.transform, field.text.pos - symbol.position) + symbol.position;
            }
            if r.is_root {
                let reference = symbol.field_mut(FieldId::Reference).text.text.clone();
                let mut instance = SymbolInstance::new(KiidPath(vec![r.root_uuid]));
                instance.reference = reference;
                instance.unit = symbol.unit;
                symbol.add_hierarchical_reference(instance);
            } else {
                for index in 0..symbol.instances.len() {
                    let instance = symbol.instances[index].clone();
                    symbol.add_hierarchical_reference(instance);
                }
            }
            return Ok(symbol);
        } else {
            let (_, rest) = parse_int(&r.reader, line)?;
            let (_, rest) = parse_int(&r.reader, rest)?;
            parse_int(&r.reader, rest)?;
            let line = r.reader.read_line().unwrap_or(&[]);
            let mut values = [0; 4];
            let mut rest = line;
            for (index, (value, name)) in values.iter_mut().zip(["X1", "Y1", "X2", "Y2"]).enumerate() {
                let (parsed, next) = parse_int(&r.reader, rest)?;
                rest = next;
                *value = if index % 2 == 1 { -parsed } else { parsed };
                if !(-1..=1).contains(value) {
                    return r.reader.error(&format!("invalid symbol {name} transform value"), rest);
                }
            }
            symbol.transform = Transform::new(values[0], values[1], values[2], values[3]);
        }
    }
    r.reader.error("invalid symbol line", &[])
}

fn load_alternate_reference(r: &SchReader, symbol: &mut Symbol, line: &[u8]) -> R<()> {
    let token = |line: &'_ [u8], key: &str| -> R<()> {
        if line.len() < key.len() || !line[..key.len()].eq_ignore_ascii_case(key.as_bytes()) {
            return r.reader.error(&format!("missing '{key}' token"), line);
        }
        Ok(())
    };
    token(line, "Path=")?;
    let (path, line) = parse_quoted_string(&r.reader, &line[5..], false)?;
    let mut path = KiidPath::parse(&path);
    path.0.pop();
    path.0.insert(0, r.root_uuid);
    token(line, "Ref=")?;
    let (reference, line) = parse_quoted_string(&r.reader, &line[4..], false)?;
    token(line, "Part=")?;
    let (unit, line) = parse_quoted_string(&r.reader, &line[5..], false)?;
    let Some(unit) = to_long(&unit) else { return r.reader.error("expected integer value", line) };
    if !(0..=MAX_UNIT_COUNT_PER_PACKAGE).contains(&unit) {
        return r.reader.error("unit value out of range", line);
    }
    let mut instance = SymbolInstance::new(path);
    instance.reference = reference.clone();
    instance.unit = unit as i32;
    symbol.add_hierarchical_reference(instance);
    symbol.field_mut(FieldId::Reference).set_text(&reference);
    Ok(())
}

fn load_field(r: &SchReader, symbol: &mut Symbol, line: &[u8]) -> R<()> {
    let (legacy_field_id, line) = parse_int(&r.reader, line)?;
    let (text, line) = parse_quoted_string(&r.reader, line, true)?;
    let (orientation, line) = parse_char(&r.reader, line)?;
    let (x, line) = parse_int(&r.reader, line)?;
    let (y, line) = parse_int(&r.reader, line)?;
    let y = -(mils(y) - symbol.position.y) + symbol.position.y;
    let position = V2::new(mils(x), y);
    let (size, line) = parse_int(&r.reader, line)?;
    let (attributes, mut line) = parse_hex(&r.reader, line)?;
    let id = match legacy_field_id {
        0 => Some(FieldId::Reference),
        1 => Some(FieldId::Value),
        2 => Some(FieldId::Footprint),
        3 => Some(FieldId::Datasheet),
        _ => None,
    };
    let index = match id {
        Some(id) => {
            symbol.field_mut(id);
            symbol.fields.iter().position(|field| field.id == id).expect("field_mut adds a missing field")
        }
        None => {
            let ordinal = symbol.next_field_ordinal();
            symbol.fields.push(Field::new(FieldId::User, "", ordinal));
            symbol.fields.len() - 1
        }
    };
    let mut name = String::new();
    let field = &mut symbol.fields[index];
    if r.version > 1 {
        let (h_justify, rest) = parse_char(&r.reader, line)?;
        let (attrs, rest) = parse_unquoted_string(&r.reader, rest, false)?;
        let (field_name, rest) = parse_quoted_string(&r.reader, rest, true)?;
        line = rest;
        name = field_name;
        match h_justify {
            b'L' => field.text.h_align = HAlign::Left,
            b'R' => field.text.h_align = HAlign::Right,
            b'C' => {}
            _ => return r.reader.error("symbol field text horizontal justification must be L, R, or C", line),
        }
        let attrs: Vec<char> = attrs.chars().collect();
        match attrs[0] {
            'T' => field.text.v_align = VAlign::Top,
            'B' => field.text.v_align = VAlign::Bottom,
            'C' => {}
            _ => return r.reader.error("symbol field text vertical justification must be B, T, or C", line),
        }
        if attrs.len() > 1 {
            if attrs.len() != 3 {
                return r.reader.error("symbol field text attributes must be 3 characters wide", line);
            }
            match attrs[1] {
                'I' => field.text.italic = true,
                'N' => {}
                _ => return r.reader.error("symbol field text italics indicator must be I or N", line),
            }
            match attrs[2] {
                'B' => field.text.bold = true,
                'N' => {}
                _ => return r.reader.error("symbol field text bold indicator must be B or N", line),
            }
        }
    }
    field.set_text(&text);
    field.text.pos = position;
    field.text.visible = attributes == 0;
    field.text.set_text_size(V2::new(mils(size), mils(size)), true);
    match orientation {
        b'H' => field.text.angle = 0.0,
        b'V' => field.text.angle = 90.0,
        _ => return r.reader.error("symbol field orientation must be H or V", line),
    }
    if name.is_empty() {
        name = if field.id.is_mandatory() { field.id.canonical_name().to_owned() } else { format!("Field{legacy_field_id}") };
    }
    field.set_name(&name);
    Ok(())
}
