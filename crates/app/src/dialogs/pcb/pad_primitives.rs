// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_pad_properties.cpp (the custom shape primitives of a pad, as one line of text).

use kelvin_engine::geom::V2;
use kelvin_engine::pcb::padstack::Primitive;
use kelvin_engine::pcb::shape::{FillType, ShapeType};
use serde_json::{Value, json};
use crate::shell::model::{Units, field_length};

pub const HELP: &str = "One entry per primitive, separated by ;. Values in the Units setting, from the pad position. segment x1 y1 x2 y2 width; rect x1 y1 x2 y2 width filled|outline; circle cx cy ex ey width filled|outline; arc sx sy mx my ex ey width; poly width filled|outline x y x y x y.";

fn nm(text: &str, units: Units) -> Result<i64, String> {
    text.parse::<f64>().map(|value| units.to_nm(value)).map_err(|_| format!("{text} is not a number"))
}

fn dimension(value: i32, units: Units) -> String {
    field_length(i64::from(value), units)
}

fn numbers(words: &[&str], units: Units) -> Result<Vec<i64>, String> {
    words.iter().map(|word| nm(word, units)).collect()
}

fn fill(word: &str) -> Result<bool, String> {
    match word {
        "filled" => Ok(true),
        "outline" => Ok(false),
        other => Err(format!("{other} is not filled or outline")),
    }
}

fn point(values: &[i64]) -> Value {
    json!([values[0], values[1]])
}

fn entry(text: &str, units: Units) -> Result<Value, String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let (kind, rest) = words.split_first().ok_or("an entry is empty")?;
    let wrong = |count: usize| format!("{kind} takes {count} values");
    match *kind {
        "segment" if rest.len() == 5 => {
            let v = numbers(rest, units)?;
            Ok(json!({ "type": "segment", "start": point(&v[0..2]), "end": point(&v[2..4]), "width": v[4] }))
        }
        "segment" => Err(wrong(5)),
        "rect" | "circle" if rest.len() == 6 => {
            let v = numbers(&rest[..5], units)?;
            let (first, second) = if *kind == "rect" { ("start", "end") } else { ("center", "end") };
            let kind = if *kind == "rect" { "rectangle" } else { "circle" };
            Ok(json!({ "type": kind, first: point(&v[0..2]), second: point(&v[2..4]), "width": v[4], "filled": fill(rest[5])? }))
        }
        "rect" | "circle" => Err(wrong(6)),
        "arc" if rest.len() == 7 => {
            let v = numbers(rest, units)?;
            Ok(json!({ "type": "arc", "start": point(&v[0..2]), "mid": point(&v[2..4]), "end": point(&v[4..6]), "width": v[6] }))
        }
        "arc" => Err(wrong(7)),
        "poly" if rest.len() >= 8 && rest.len() % 2 == 0 => {
            let v = numbers(&rest[2..], units)?;
            let corners: Vec<Value> = v.chunks(2).map(point).collect();
            Ok(json!({ "type": "polygon", "points": corners, "width": nm(rest[0], units)?, "filled": fill(rest[1])? }))
        }
        "poly" => Err("poly takes a width, filled or outline, and at least three points".to_owned()),
        other => Err(format!("{other} is not segment, rect, circle, arc or poly")),
    }
}

pub fn parse(text: &str, units: Units) -> Result<Vec<Value>, String> {
    text.split(';').filter(|part| !part.trim().is_empty()).map(|part| entry(part, units)).collect()
}

fn pair(point: V2, units: Units) -> String {
    format!("{} {}", dimension(point.x, units), dimension(point.y, units))
}

pub fn format(primitives: &[Primitive], units: Units) -> String {
    let fill = |filled: bool| if filled { "filled" } else { "outline" };
    primitives
        .iter()
        .filter_map(|primitive| {
            let base = &primitive.shape.base;
            let width = dimension(base.stroke.width, units);
            let filled = fill(base.fill == FillType::FilledShape);
            Some(match base.shape {
                ShapeType::Segment => format!("segment {} {} {width}", pair(base.start, units), pair(base.end, units)),
                ShapeType::Rectangle => format!("rect {} {} {width} {filled}", pair(base.start, units), pair(base.end, units)),
                ShapeType::Circle => format!("circle {} {} {width} {filled}", pair(base.start, units), pair(base.end, units)),
                ShapeType::Arc => format!("arc {} {} {} {width}", pair(base.start, units), pair(base.arc_mid(), units), pair(base.end, units)),
                ShapeType::Poly => {
                    let corners: Vec<String> = base.poly.first()?.first()?.points.iter().map(|corner| pair(*corner, units)).collect();
                    format!("poly {width} {filled} {}", corners.join(" "))
                }
                ShapeType::Bezier | ShapeType::Ellipse | ShapeType::EllipseArc => return None,
            })
        })
        .collect::<Vec<_>>()
        .join("; ")
}
