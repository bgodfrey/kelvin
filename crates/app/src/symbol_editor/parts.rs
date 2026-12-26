use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};

use kelvin_engine::geom::V2;
use kelvin_engine::geom::point_types::{PT_CENTER, PT_CORNER, PT_END};
use kelvin_engine::kiid::Kiid;
use kelvin_engine::sch::lib_symbol::{LibItem, LibSymbol};
use kelvin_engine::sch::shape::ShapeKind;
use kelvin_render::{Emphasis, Handle, Scene};
use kelvin_render::sch::PartHandles;

use crate::shell::tools::Anchor;

#[derive(Debug)]
pub struct Part {
    pub id: Kiid,
    pub label: String,
    pub field: Option<String>,
    pub shape: bool,
    pub handles: Vec<Handle>,
    pub anchors: Vec<Anchor>,
}

pub fn field_id(name: &str) -> Kiid {
    let half = |salt: u8| {
        let mut hasher = DefaultHasher::new();
        ("lib-field", name, salt).hash(&mut hasher);
        hasher.finish().to_be_bytes()
    };
    let mut bytes = [0u8; 16];
    bytes[..8].copy_from_slice(&half(0));
    bytes[8..].copy_from_slice(&half(1));
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    Kiid(bytes)
}

fn anchor(pos: V2, types: i32) -> Anchor {
    Anchor { pos, types }
}

fn quoted(text: &str) -> String {
    let first = text.lines().next().unwrap_or_default();
    let cut: String = first.chars().take(24).collect();
    format!("\u{201c}{cut}{}\u{201d}", if cut.len() < first.len() || text.lines().count() > 1 { "\u{2026}" } else { "" })
}

fn item_part(item: &LibItem) -> (String, Vec<Anchor>) {
    match item {
        LibItem::Pin(pin) => {
            let label = if pin.name.is_empty() || pin.name == "~" { format!("Pin {}", pin.number) } else { format!("Pin {} \u{b7} {}", pin.number, pin.name) };
            (label, vec![anchor(pin.position, PT_END)])
        }
        LibItem::Shape(shape) => match shape.kind {
            ShapeKind::Rectangle => {
                let (a, b) = (shape.start, shape.end);
                let corners = [a, V2::new(b.x, a.y), b, V2::new(a.x, b.y)];
                let mut anchors: Vec<Anchor> = corners.iter().map(|&c| anchor(c, PT_CORNER)).collect();
                anchors.push(anchor(V2::new((a.x + b.x) / 2, (a.y + b.y) / 2), PT_CENTER));
                ("Rectangle".to_owned(), anchors)
            }
            ShapeKind::Circle => ("Circle".to_owned(), vec![anchor(shape.start, PT_CENTER)]),
            ShapeKind::Arc => ("Arc".to_owned(), vec![anchor(shape.start, PT_END), anchor(shape.end, PT_END), anchor(shape.arc_center, PT_CENTER)]),
            ShapeKind::Poly => (format!("Polyline, {} points", shape.points.len()), shape.points.iter().map(|&p| anchor(p, PT_CORNER)).collect()),
            ShapeKind::Bezier => ("Bezier curve".to_owned(), vec![anchor(shape.start, PT_END), anchor(shape.end, PT_END)]),
            ShapeKind::Ellipse => ("Ellipse".to_owned(), vec![anchor(shape.ellipse.center, PT_CENTER)]),
            ShapeKind::EllipseArc => ("Elliptical arc".to_owned(), vec![anchor(shape.start, PT_END), anchor(shape.end, PT_END), anchor(shape.ellipse.center, PT_CENTER)]),
        },
        LibItem::Text(text) => (format!("Text {}", quoted(&text.text.text)), vec![anchor(text.text.pos, PT_END)]),
        LibItem::TextBox(text) => (format!("Text box {}", quoted(&text.text.text)), vec![anchor(text.start, PT_CORNER), anchor(text.end, PT_CORNER)]),
    }
}

pub fn parts(symbol: &LibSymbol, drawn: &[PartHandles]) -> Vec<Part> {
    let count = symbol.items.len();
    drawn
        .iter()
        .filter(|d| !d.handles.is_empty())
        .filter_map(|d| {
            let part = d.part as usize;
            if let Some(item) = symbol.items.get(part) {
                let (label, anchors) = item_part(item);
                return Some(Part { id: item.uuid(), label, field: None, shape: matches!(item, LibItem::Shape(_)), handles: d.handles.clone(), anchors });
            }
            let field = symbol.fields.get(part.checked_sub(count)?)?;
            let name = field.display_name().into_owned();
            Some(Part { id: field_id(&name), label: format!("Field {name}"), anchors: vec![anchor(field.text.pos, PT_END)], field: Some(name), shape: false, handles: d.handles.clone() })
        })
        .collect()
}

pub fn emphasize(parts: &[Part], backgrounds: &HashSet<Handle>, scene: &mut Scene, selected: &HashSet<Kiid>) {
    scene.dim_normal = parts.iter().any(|part| selected.contains(&part.id));
    for part in parts {
        let emphasis = if selected.contains(&part.id) { Emphasis::Highlight } else { Emphasis::Normal };
        for &h in &part.handles {
            scene.set_emphasis(h, if backgrounds.contains(&h) { Emphasis::Normal } else { emphasis });
        }
    }
}
