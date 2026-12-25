// Port of KiCad 10.0.8 eeschema/sch_io/kicad_legacy/sch_io_kicad_legacy.cpp (SaveSchematicFile, Format, saveSymbol, saveField, saveBitmap,
// saveSheet, saveJunction, saveNoConnect, saveBusEntry, saveLine and saveText), eeschema/sch_item.cpp (operator<),
// eeschema/sch_symbol.cpp (operator< and toUTFTildaText) and eeschema/sch_text.cpp (operator<).

use std::cmp::Ordering;
use std::fmt::Write;
use std::path::Path;

use crate::io_error::IoError;
use crate::drawing_sheet::PageInfo;
use crate::geom::eda_angle::EdaAngle;
use crate::libeval::units::format_g;
use crate::sch::bounding_box::symbol_body_bbox;
use crate::sch::common::{HAlign, Stroke, VAlign};
use crate::sch::field::{Field, FieldId};
use crate::sch::items::{Bitmap, BusEntry, Junction, Line, LineLayer, NoConnect};
use crate::sch::label::{Label, LabelKind, LabelShape, SpinStyle, spin_style};
use crate::sch::legacy_lib::{escaped_utf8, iu_to_mils};
use crate::sch::screen::{Screen, SchItem};
use crate::sch::sheet::{Sheet, SheetSide};
use crate::sch::symbol::Symbol;
use crate::sch::text::Text;
use crate::settings::color4d::Color4d;


const EESCHEMA_VERSION: i32 = 5;
const SCH_LAYER_ID_COUNT: i32 = 52;
const MAX_ERROR: i32 = 200;

fn to_utf_tilda_text(text: &str) -> String {
    text.chars().map(|c| if (c as u32) <= u32::from(b' ') { '~' } else { c }).collect()
}

fn legacy_timestamp_string(uuid: &crate::kiid::Kiid) -> String {
    format!("{:08X}", uuid.as_legacy_timestamp())
}

fn type_rank(item: &SchItem) -> Option<u8> {
    Some(match item {
        SchItem::Text(_) => 0,
        SchItem::Junction(_) => 1,
        SchItem::NoConnect(_) => 2,
        SchItem::BusEntry(_) => 3,
        SchItem::Line(_) => 5,
        SchItem::Bitmap(_) => 6,
        SchItem::Label(label) => match label.kind {
            LabelKind::Local => 7,
            LabelKind::Global => 8,
            LabelKind::Hierarchical => 9,
            LabelKind::Directive => return None,
        },
        SchItem::Symbol(_) => 11,
        SchItem::Sheet(_) => 13,
        _ => return None,
    })
}

fn position_of(item: &SchItem) -> (i32, i32) {
    let position = match item {
        SchItem::Text(text) => text.text.pos,
        SchItem::Label(label) => label.text.pos,
        SchItem::Junction(junction) => junction.position,
        SchItem::NoConnect(no_connect) => no_connect.position,
        SchItem::BusEntry(entry) => entry.position,
        SchItem::Line(line) => line.start,
        SchItem::Bitmap(bitmap) => bitmap.position,
        SchItem::Symbol(symbol) => symbol.position,
        SchItem::Sheet(sheet) => sheet.position,
        _ => return (0, 0),
    };
    (position.x, position.y)
}

fn text_of(item: &SchItem) -> &str {
    match item {
        SchItem::Text(text) => &text.text.text,
        SchItem::Label(label) => &label.text.text,
        _ => "",
    }
}

fn compare_items(screen: &Screen, a: &SchItem, b: &SchItem) -> Ordering {
    let rank = type_rank(a).cmp(&type_rank(b));
    if rank != Ordering::Equal {
        return rank;
    }
    if let (SchItem::Symbol(first), SchItem::Symbol(second)) = (a, b) {
        let area = |symbol: &Symbol| symbol_body_bbox(symbol, screen.lib_symbols.get(&symbol.sch_symbol_library_name()), true, MAX_ERROR).area();
        return area(first).cmp(&area(second)).then(position_of(a).cmp(&position_of(b))).then(first.uuid.cmp(&second.uuid));
    }
    let by_position = position_of(a).cmp(&position_of(b));
    if matches!(a, SchItem::Text(_) | SchItem::Label(_)) {
        return by_position.then_with(|| text_of(a).cmp(text_of(b)));
    }
    by_position.then_with(|| a.uuid().cmp(&b.uuid()))
}

pub fn write_schematic(screen: &Screen, virtual_page_number: i32, page_count: i32) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "EESchema Schematic File Version {EESCHEMA_VERSION}");
    let _ = writeln!(out, "EELAYER {SCH_LAYER_ID_COUNT} 0");
    out.push_str("EELAYER END\n");
    let page = PageInfo::from_stored(&screen.page);
    let _ = writeln!(
        out,
        "$Descr {} {} {}{}",
        page.type_as_string(),
        page.width_mils as i32,
        page.height_mils as i32,
        if !page.is_custom() && page.portrait { " portrait" } else { "" }
    );
    out.push_str("encoding utf-8\n");
    let _ = writeln!(out, "Sheet {virtual_page_number} {page_count}");
    let block = &screen.title_block;
    let _ = writeln!(out, "Title {}", escaped_utf8(&block.title));
    let _ = writeln!(out, "Date {}", escaped_utf8(&block.date));
    let _ = writeln!(out, "Rev {}", escaped_utf8(&block.revision));
    let _ = writeln!(out, "Comp {}", escaped_utf8(&block.company));
    for (index, comment) in block.comments.iter().enumerate() {
        let _ = writeln!(out, "Comment{} {}", index + 1, escaped_utf8(comment));
    }
    out.push_str("$EndDescr\n");
    let mut items: Vec<&SchItem> = screen.items.iter().filter(|item| type_rank(item).is_some()).collect();
    items.sort_by(|a, b| compare_items(screen, a, b));
    for item in items {
        match item {
            SchItem::Symbol(symbol) => save_symbol(&mut out, symbol),
            SchItem::Bitmap(bitmap) => save_bitmap(&mut out, bitmap),
            SchItem::Sheet(sheet) => save_sheet(&mut out, sheet),
            SchItem::Junction(junction) => save_junction(&mut out, junction),
            SchItem::NoConnect(no_connect) => save_no_connect(&mut out, no_connect),
            SchItem::BusEntry(entry) => save_bus_entry(&mut out, entry),
            SchItem::Line(line) => save_line(&mut out, line),
            SchItem::Text(text) => save_note(&mut out, text),
            SchItem::Label(label) => save_label(&mut out, label),
            _ => {}
        }
    }
    out.push_str("$EndSCHEMATC\n");
    out
}

pub fn save_schematic_file(path: &Path, screen: &Screen) -> Result<(), IoError> {
    crate::atomic_file::write_text(path, &write_schematic(screen, 1, 1)).map_err(|error| IoError::new(format!("{}: {error}", path.display())))
}

fn save_symbol(out: &mut String, symbol: &Symbol) {
    let reference_text = symbol.fields.iter().find(|field| field.id == FieldId::Reference).map_or("", |field| field.text.text.as_str());
    let name1 = match symbol.instances.first() {
        Some(instance) => to_utf_tilda_text(&instance.reference),
        None if reference_text.is_empty() => to_utf_tilda_text(&symbol.prefix),
        None => to_utf_tilda_text(reference_text),
    };
    let symbol_name = symbol.lib_id.format();
    let name2 = if symbol_name.is_empty() { "_NONAME_".to_string() } else { to_utf_tilda_text(&symbol_name) };
    out.push_str("$Comp\n");
    let _ = writeln!(out, "L {name2} {name1}");
    let _ = writeln!(out, "U {} {} {:08X}", symbol.unit, symbol.body_style, symbol.uuid.as_legacy_timestamp());
    let _ = writeln!(out, "P {} {}", iu_to_mils(symbol.position.x), iu_to_mils(symbol.position.y));
    if symbol.instances.len() > 1 {
        for instance in &symbol.instances {
            let mut path = String::from("/");
            for element in instance.path.0.iter().skip(1) {
                path.push_str(&legacy_timestamp_string(element));
                path.push('/');
            }
            let _ = writeln!(
                out,
                "AR Path=\"{}\" Ref=\"{}\"  Part=\"{}\" ",
                path + &legacy_timestamp_string(&symbol.uuid),
                instance.reference,
                instance.unit
            );
        }
    }
    for (legacy_field_id, field) in symbol.fields.iter().enumerate() {
        save_field(out, field, legacy_field_id as i32);
    }
    let _ = writeln!(out, "\t{:<4} {:<4} {:<4}", symbol.unit, iu_to_mils(symbol.position.x), iu_to_mils(symbol.position.y));
    let transform = symbol.transform;
    let _ = writeln!(out, "\t{:<4} {:<4} {:<4} {:<4}", transform.x1, transform.y1, transform.x2, transform.y2);
    out.push_str("$EndComp\n");
}

fn save_field(out: &mut String, field: &Field, legacy_id: i32) {
    let text = &field.text;
    let h_justify = match text.h_align {
        HAlign::Left => 'L',
        HAlign::Right => 'R',
        _ => 'C',
    };
    let v_justify = match text.v_align {
        VAlign::Bottom => 'B',
        VAlign::Top => 'T',
        _ => 'C',
    };
    let _ = write!(
        out,
        "F {} {} {} {:<3} {:<3} {:<3} {:04X} {} {}{}{}",
        legacy_id,
        escaped_utf8(&text.text),
        if EdaAngle::degrees(text.angle).is_horizontal() { 'H' } else { 'V' },
        iu_to_mils(text.pos.x),
        iu_to_mils(text.pos.y),
        iu_to_mils(text.size.x),
        u32::from(!text.visible),
        h_justify,
        v_justify,
        if text.italic { 'I' } else { 'N' },
        if text.bold { 'B' } else { 'N' }
    );
    if !field.id.is_mandatory() {
        let _ = write!(out, " {}", escaped_utf8(&field.display_name()));
    }
    out.push('\n');
}

fn save_bitmap(out: &mut String, bitmap: &Bitmap) {
    out.push_str("$Bitmap\n");
    let _ = writeln!(out, "Pos {:<4} {:<4}", iu_to_mils(bitmap.position.x), iu_to_mils(bitmap.position.y));
    let _ = writeln!(out, "Scale {}", format_g(bitmap.scale, 6));
    out.push_str("Data\n");
    for (index, byte) in bitmap.data.iter().enumerate() {
        if index > 0 && index % 32 == 0 {
            out.push('\n');
        }
        let _ = write!(out, "{byte:02X} ");
    }
    out.push_str("\nEndData\n");
    out.push_str("$EndBitmap\n");
}

fn save_sheet(out: &mut String, sheet: &Sheet) {
    out.push_str("$Sheet\n");
    let _ = writeln!(
        out,
        "S {:<4} {:<4} {:<4} {:<4}",
        iu_to_mils(sheet.position.x),
        iu_to_mils(sheet.position.y),
        iu_to_mils(sheet.size.x),
        iu_to_mils(sheet.size.y)
    );
    let _ = writeln!(out, "U {:08X}", sheet.uuid.as_legacy_timestamp());
    for (id, prefix) in [(FieldId::SheetName, "F0"), (FieldId::SheetFilename, "F1")] {
        if let Some(field) = sheet.fields.iter().find(|field| field.id == id).filter(|field| !field.text.text.is_empty()) {
            let _ = writeln!(out, "{prefix} {} {}", escaped_utf8(&field.text.text), iu_to_mils(field.text.size.x));
        }
    }
    for (index, pin) in sheet.pins.iter().enumerate() {
        let side = match pin.side {
            SheetSide::Left => 'L',
            SheetSide::Right => 'R',
            SheetSide::Top => 'T',
            SheetSide::Bottom => 'B',
        };
        let kind = match pin.shape {
            LabelShape::Input => 'I',
            LabelShape::Output => 'O',
            LabelShape::Bidi => 'B',
            LabelShape::TriState => 'T',
            _ => 'U',
        };
        let _ = writeln!(
            out,
            "F{} {} {} {} {:<3} {:<3} {:<3}",
            index + 2,
            escaped_utf8(&pin.text.text),
            kind,
            side,
            iu_to_mils(pin.text.pos.x),
            iu_to_mils(pin.text.pos.y),
            iu_to_mils(pin.text.size.x)
        );
    }
    out.push_str("$EndSheet\n");
}

fn save_junction(out: &mut String, junction: &Junction) {
    let _ = writeln!(out, "Connection ~ {:<4} {:<4}", iu_to_mils(junction.position.x), iu_to_mils(junction.position.y));
}

fn save_no_connect(out: &mut String, no_connect: &NoConnect) {
    let _ = writeln!(out, "NoConn ~ {:<4} {:<4}", iu_to_mils(no_connect.position.x), iu_to_mils(no_connect.position.y));
}

fn save_bus_entry(out: &mut String, entry: &BusEntry) {
    let _ = writeln!(
        out,
        "Entry Wire Line\n\t{:<4} {:<4} {:<4} {:<4}",
        iu_to_mils(entry.position.x),
        iu_to_mils(entry.position.y),
        iu_to_mils(entry.position.x + entry.size.x),
        iu_to_mils(entry.position.y + entry.size.y)
    );
}

fn stroke_suffix(stroke: &Stroke) -> String {
    let mut suffix = String::new();
    if stroke.width != 0 {
        let _ = write!(suffix, " width {}", iu_to_mils(stroke.width));
    }
    let _ = write!(suffix, " style {}", stroke.style.token());
    let color = stroke.color;
    if (color.r, color.g, color.b, color.a) != (0.0, 0.0, 0.0, 0.0) {
        let _ = write!(suffix, " {}", Color4d::new(color.r, color.g, color.b, color.a).to_css_string());
    }
    suffix
}

fn save_line(out: &mut String, line: &Line) {
    let layer = match line.layer {
        LineLayer::Wire => "Wire",
        LineLayer::Bus => "Bus",
        LineLayer::Notes => "Notes",
    };
    let _ = write!(out, "Wire {layer} Line");
    if line.layer == LineLayer::Notes {
        out.push_str(&stroke_suffix(&line.stroke));
    }
    out.push('\n');
    let _ = writeln!(
        out,
        "\t{:<4} {:<4} {:<4} {:<4}",
        iu_to_mils(line.start.x),
        iu_to_mils(line.start.y),
        iu_to_mils(line.end.x),
        iu_to_mils(line.end.y)
    );
}

fn spin_number(text: &crate::sch::common::EdaText) -> i32 {
    match spin_style(text) {
        SpinStyle::Left => 0,
        SpinStyle::Up => 1,
        SpinStyle::Right => 2,
        SpinStyle::Bottom => 3,
    }
}

fn save_note(out: &mut String, note: &Text) {
    let text = &note.text;
    let mut shown = text.text.replace('\n', "\\n");
    shown.retain(|c| c != '\n' && c != '\r');
    let _ = write!(
        out,
        "Text Notes {:<4} {:<4} {:<4} {:<4} {} {}\n{}\n",
        iu_to_mils(text.pos.x),
        iu_to_mils(text.pos.y),
        0,
        iu_to_mils(text.size.x),
        if text.italic { "Italic" } else { "~" },
        iu_to_mils(text.thickness),
        shown
    );
}

fn save_label(out: &mut String, label: &Label) {
    let text = &label.text;
    let italics = if text.italic { "Italic" } else { "~" };
    match label.kind {
        LabelKind::Local => {
            let spin = match spin_number(text) {
                0 => 2,
                2 => 0,
                other => other,
            };
            let _ = write!(
                out,
                "Text Label {:<4} {:<4} {:<4} {:<4} {} {}\n{}\n",
                iu_to_mils(text.pos.x),
                iu_to_mils(text.pos.y),
                spin,
                iu_to_mils(text.size.x),
                italics,
                iu_to_mils(text.thickness),
                text.text
            );
        }
        LabelKind::Global | LabelKind::Hierarchical => {
            let shape = match label.shape {
                LabelShape::Input => "Input",
                LabelShape::Output => "Output",
                LabelShape::Bidi => "BiDi",
                LabelShape::TriState => "3State",
                LabelShape::Unspecified => "UnSpc",
                _ => return,
            };
            let _ = write!(
                out,
                "Text {} {:<4} {:<4} {:<4} {:<4} {} {} {}\n{}\n",
                if label.kind == LabelKind::Global { "GLabel" } else { "HLabel" },
                iu_to_mils(text.pos.x),
                iu_to_mils(text.pos.y),
                spin_number(text),
                iu_to_mils(text.size.x),
                shape,
                italics,
                iu_to_mils(text.thickness),
                text.text
            );
        }
        LabelKind::Directive => {}
    }
}
