// Port of KiCad 10.0.8 the Move and GetPosition methods of eeschema/sch_*.h and eeschema/sch_*.cpp, with
// common/eda_shape.cpp (move, getPosition) and common/eda_text.cpp (Offset).

use std::collections::BTreeMap;

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::sch::common::{EdaText, KiidPath};
use crate::sch::field::FieldId;
use crate::sch::items::LineLayer;
use crate::sch::label::LabelKind;
use crate::sch::screen::{SchItem, Screen};
use crate::sch::shape::{Shape, ShapeKind};
use crate::sch::symbol::Symbol;
use crate::sch::text::TextBox;
use crate::sch::{self, LibSymbol, SchError};

use super::design::{Design, DocId};

pub const KINDS: &[&str] = &[
    "symbol",
    "sheet",
    "junction",
    "no_connect",
    "bus_entry",
    "wire",
    "bus",
    "polyline",
    "arc",
    "circle",
    "rectangle",
    "bezier",
    "rule_area",
    "text",
    "label",
    "global_label",
    "hierarchical_label",
    "netclass_flag",
    "text_box",
    "table",
    "image",
    "group",
];

const OTHER_LISTS: &[&str] = &["lib_symbols", "directive_label"];

pub fn kind(item: &SchItem) -> &'static str {
    match item {
        SchItem::Symbol(_) => "symbol",
        SchItem::Bitmap(_) => "image",
        SchItem::Sheet(_) => "sheet",
        SchItem::Junction(_) => "junction",
        SchItem::NoConnect(_) => "no_connect",
        SchItem::BusEntry(_) => "bus_entry",
        SchItem::Line(line) => match line.layer {
            LineLayer::Wire => "wire",
            LineLayer::Bus => "bus",
            LineLayer::Notes => "polyline",
        },
        SchItem::Shape(shape) => match shape.kind {
            ShapeKind::Rectangle => "rectangle",
            ShapeKind::Arc => "arc",
            ShapeKind::Circle => "circle",
            ShapeKind::Poly => "polyline",
            ShapeKind::Bezier => "bezier",
            ShapeKind::Ellipse => "ellipse",
            ShapeKind::EllipseArc => "ellipse_arc",
        },
        SchItem::RuleArea(_) => "rule_area",
        SchItem::Text(_) => "text",
        SchItem::Label(label) => match label.kind {
            LabelKind::Local => "label",
            LabelKind::Global => "global_label",
            LabelKind::Hierarchical => "hierarchical_label",
            LabelKind::Directive => "netclass_flag",
        },
        SchItem::TextBox(_) => "text_box",
        SchItem::Table(_) => "table",
        SchItem::Group(_) => "group",
    }
}

pub fn move_item(item: &mut SchItem, delta: V2) {
    match item {
        SchItem::Symbol(symbol) => symbol.move_by(delta),
        SchItem::Sheet(sheet) => {
            sheet.position += delta;
            for pin in &mut sheet.pins {
                offset(&mut pin.text, delta);
            }
            for field in &mut sheet.fields {
                offset(&mut field.text, delta);
            }
        }
        SchItem::Bitmap(bitmap) => bitmap.position += delta,
        SchItem::Junction(junction) => junction.position += delta,
        SchItem::NoConnect(no_connect) => no_connect.position += delta,
        SchItem::BusEntry(entry) => entry.position += delta,
        SchItem::Line(line) => {
            line.start += delta;
            line.end += delta;
        }
        SchItem::Shape(shape) => move_shape(shape, delta),
        SchItem::RuleArea(area) => move_shape(&mut area.polyline, delta),
        SchItem::Text(text) => offset(&mut text.text, delta),
        SchItem::Label(label) => {
            offset(&mut label.text, delta);
            for field in &mut label.fields {
                offset(&mut field.text, delta);
            }
        }
        SchItem::TextBox(text_box) => move_text_box(text_box, delta),
        SchItem::Table(table) => {
            for cell in &mut table.cells {
                move_text_box(cell, delta);
            }
        }
        SchItem::Group(_) => {}
    }
}

fn offset(text: &mut EdaText, delta: V2) {
    if delta == V2::ZERO {
        return;
    }
    text.pos += delta;
}

pub(crate) fn move_text_box(text_box: &mut TextBox, delta: V2) {
    text_box.start += delta;
    text_box.end += delta;
    offset(&mut text_box.text, delta);
}

fn move_shape(shape: &mut Shape, delta: V2) {
    match shape.kind {
        ShapeKind::Ellipse | ShapeKind::EllipseArc => {
            shape.ellipse.center += delta;
            shape.update_ellipse_ends();
        }
        ShapeKind::Arc => {
            shape.arc_center += delta;
            if let Some(cache) = &mut shape.arc_mid {
                cache.center += delta;
                cache.start += delta;
                cache.end += delta;
                cache.mid += delta;
            }
            shape.start += delta;
            shape.end += delta;
        }
        ShapeKind::Rectangle | ShapeKind::Circle => {
            shape.start += delta;
            shape.end += delta;
        }
        ShapeKind::Poly => {
            for point in &mut shape.points {
                *point += delta;
            }
        }
        ShapeKind::Bezier => {
            shape.start += delta;
            shape.end += delta;
            shape.bezier_c1 += delta;
            shape.bezier_c2 += delta;
        }
    }
}

pub fn position(item: &SchItem) -> Option<V2> {
    match item {
        SchItem::Symbol(symbol) => Some(symbol.position),
        SchItem::Sheet(sheet) => Some(sheet.position),
        SchItem::Bitmap(bitmap) => Some(bitmap.position),
        SchItem::Junction(junction) => Some(junction.position),
        SchItem::NoConnect(no_connect) => Some(no_connect.position),
        SchItem::BusEntry(entry) => Some(entry.position),
        SchItem::Line(line) => Some(line.start),
        SchItem::Shape(shape) => shape_position(shape),
        SchItem::RuleArea(area) => shape_position(&area.polyline),
        SchItem::Text(text) => Some(text.text.pos),
        SchItem::Label(label) => Some(label.text.pos),
        SchItem::TextBox(text_box) => Some(text_box.start),
        SchItem::Table(table) => Some(table.cells.first().map_or(V2::ZERO, |cell| cell.start)),
        SchItem::Group(_) => None,
    }
}

pub fn set_uuid(item: &mut SchItem, id: Kiid) {
    match item {
        SchItem::Symbol(item) => item.uuid = id,
        SchItem::Bitmap(item) => item.uuid = id,
        SchItem::Sheet(item) => item.uuid = id,
        SchItem::Junction(item) => item.uuid = id,
        SchItem::NoConnect(item) => item.uuid = id,
        SchItem::BusEntry(item) => item.uuid = id,
        SchItem::Line(item) => item.uuid = id,
        SchItem::Shape(item) => item.uuid = id,
        SchItem::RuleArea(item) => item.polyline.uuid = id,
        SchItem::Text(item) => item.uuid = id,
        SchItem::Label(item) => item.uuid = id,
        SchItem::TextBox(item) => item.uuid = id,
        SchItem::Table(item) => item.uuid = id,
        SchItem::Group(item) => item.uuid = id,
    }
}

fn shape_position(shape: &Shape) -> Option<V2> {
    match shape.kind {
        ShapeKind::Arc => Some(shape.arc_center),
        ShapeKind::Poly => shape.points.first().copied(),
        _ => Some(shape.start),
    }
}

pub fn label(item: &SchItem, ordinal_path: Option<&KiidPath>) -> String {
    let text = match item {
        SchItem::Symbol(symbol) => {
            let field = |id| symbol.fields.iter().find(|field| field.id == id).map_or("", |field| field.text.text.as_str());
            let instance = ordinal_path.and_then(|path| symbol.instance(path)).or(symbol.instances.first());
            let reference = instance.map_or(field(FieldId::Reference), |instance| instance.reference.as_str());
            format!("{reference} {}", field(FieldId::Value))
        }
        SchItem::Sheet(sheet) => sheet.name().to_string(),
        SchItem::Text(text) => text.text.text.clone(),
        SchItem::Label(label) => label.text.text.clone(),
        SchItem::TextBox(text_box) => text_box.text.text.clone(),
        SchItem::Group(group) => group.name.clone(),
        _ => String::new(),
    };
    match text.char_indices().nth(80) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text,
    }
}

pub fn reader_ids(item: &SchItem) -> Vec<Kiid> {
    let mut ids = vec![item.uuid()];
    match item {
        SchItem::Symbol(symbol) => ids.extend(symbol.pins.iter().map(|pin| pin.uuid)),
        SchItem::Sheet(sheet) => ids.extend(sheet.pins.iter().map(|pin| pin.uuid)),
        SchItem::Table(table) => ids.extend(table.cells.iter().map(|cell| cell.uuid)),
        _ => {}
    }
    ids
}

pub fn parse_text(text: &str) -> Result<(Vec<SchItem>, BTreeMap<String, LibSymbol>), String> {
    let (schematic_file_version, generator_version) = (crate::backplane::schematic_file_version(), crate::backplane::generator_version());
    let header =
        format!("(kicad_sch (version {schematic_file_version}) (generator \"eeschema\") (generator_version \"{generator_version}\")\n");
    let source = format!("{header}{text}\n)");
    let tree = crate::sexpr::parse(&source).map_err(|error| error.to_string())?;
    for node in &tree.args()[3..] {
        let Some(list) = node.as_list() else {
            return Err("the text holds an atom outside an item".to_string());
        };
        let name = list.name();
        if !KINDS.contains(&name) && !OTHER_LISTS.contains(&name) {
            return Err(format!("`{name}` is not a schematic item"));
        }
    }
    let screen = sch::parse_schematic(&source).map_err(|error| match error {
        SchError::Parse { offset, message } => format!("{message} at byte {}", offset.saturating_sub(header.len())),
        other => other.to_string(),
    })?;
    Ok((screen.items, screen.lib_symbols))
}

pub(super) fn placed_symbol(screen: &Screen, id: Kiid) -> Option<&Symbol> {
    screen.items.iter().find_map(|item| match item {
        SchItem::Symbol(symbol) if symbol.uuid == id => Some(symbol),
        _ => None,
    })
}

impl Design {
    pub(super) fn sch_item(&self, doc: DocId, id: Kiid) -> Option<&SchItem> {
        let DocId::Screen(_) = doc else { return None };
        self.screen(doc).items.iter().find(|item| item.uuid() == id)
    }

    pub(super) fn sch_symbol(&self, doc: DocId, id: Kiid) -> Option<&Symbol> {
        let DocId::Screen(_) = doc else { return None };
        placed_symbol(self.screen(doc), id)
    }
}
