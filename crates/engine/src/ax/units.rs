use serde_json::Value;

use crate::core::{ArgDef, ArgKind};

use super::error::AxError;
use super::nm_of;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Measure {
    Nm,
    Sch,
    Mm,
    Raw,
}

pub const SCH_NM: i64 = 100;
const LARGEST_MM: f64 = 10_000.0;
const LARGEST_RADIUS_MM: f64 = 1_000.0;

const LENGTH_WORDS: [&str; 30] = [
    "error", "width", "thickness", "size", "clearance", "gap", "pitch", "radius", "margin", "expansion", "diameter", "drill", "length", "offset", "annular", "hole", "spacing", "grid", "dx", "dy", "distance", "height", "min", "skew", "tolerance", "amplitude", "depth", "setback", "outset", "cost",
];

const COUNT_WORDS: [&str; 15] = ["percentage", "choice", "index", "steps", "count", "ratio", "precision", "units", "delay", "spokes", "level", "mode", "style", "exponent", "notation"];

fn length_named(name: &str) -> bool {
    let words: Vec<&str> = name.split('_').collect();
    words.iter().any(|word| LENGTH_WORDS.contains(word)) && !words.iter().any(|word| COUNT_WORDS.contains(word)) || matches!(name, "x" | "y")
}

fn stored_in_schematic_units(operation: &str, name: &str) -> bool {
    matches!(
        (operation, name),
        ("table.edit", "border_width" | "separators_width")
            | ("schematic.connection_at", "at" | "slop")
            | ("schematic_formatting.set", "default_text_size" | "default_line_thickness" | "pin_symbol_size" | "connection_grid_size")
    )
}

fn stored_in_millimetres(operation: &str, name: &str) -> bool {
    matches!(
        (operation, name),
        ("board.set_page_settings" | "schematic.set_page_settings", "width" | "height")
            | ("board.import_graphics" | "graphics.import" | "lib_graphics.import", "line_width")
            | ("ds_item.add", "x" | "y" | "end_x" | "end_y")
            | ("ds_item.move", "dx" | "dy")
            | ("ds_item.set_point", "x" | "y")
            | ("ds_settings.set", "value")
    )
}

fn integer_length(operation: &str, name: &str) -> bool {
    match (operation, name) {
        ("component.search" | "footprint.candidates" | "items" | "library.items" | "library.search", "offset") => false,
        ("board.rule_preset" | "board.apply_rule_preset", "width" | "clearance" | "gap" | "first_bend" | "interlayer") => true,
        ("board.set_net_rule", "min" | "opt" | "max") => true,
        ("board.set_pad_properties" | "footprint.set_pad_properties", "trapezoid_delta") | ("lib_symbol.create", "pin_text_position") | ("lib_pin.repeat", "step") => true,
        _ => length_named(name),
    }
}

pub fn measure(operation: &str, arg: &ArgDef) -> Measure {
    match arg.kind {
        ArgKind::Json | ArgKind::Number if stored_in_millimetres(operation, arg.name) => Measure::Mm,
        ArgKind::Integer | ArgKind::Length | ArgKind::Point | ArgKind::Points | ArgKind::Box | ArgKind::Anchor | ArgKind::Anchors if stored_in_schematic_units(operation, arg.name) => Measure::Sch,
        ArgKind::Length | ArgKind::Point | ArgKind::Points | ArgKind::Box | ArgKind::Anchor | ArgKind::Anchors => Measure::Nm,
        ArgKind::Integer if integer_length(operation, arg.name) => Measure::Nm,
        _ => Measure::Raw,
    }
}

pub fn doc_kind(measure: Measure, kind: ArgKind) -> Option<&'static str> {
    Some(match (measure, kind) {
        (Measure::Raw, _) => return None,
        (Measure::Mm, _) => "nm",
        (_, ArgKind::Integer | ArgKind::Length) => "nm",
        (_, ArgKind::Point) => "[x,y] nm",
        (_, ArgKind::Points) => "[x,y][] nm",
        (_, ArgKind::Box) => "[x1,y1,x2,y2] nm",
        (_, ArgKind::Anchor) => "[x,y] nm or \"REF:PIN\"",
        (_, ArgKind::Anchors) => "anchor[]",
        _ => return None,
    })
}

pub fn length(measure: Measure, name: &str, value: &Value) -> Result<Option<Value>, AxError> {
    match value {
        Value::String(text) => {
            let nm = nm_of(text).ok_or_else(|| AxError::argument(name, format!("{text:?} is not a length"), "write a whole number of nanometres, or a length with its unit such as \"2.54mm\", \"10mil\" or \"0.1in\""))?;
            if nm.unsigned_abs() as f64 > LARGEST_MM * 1e6 {
                return Err(AxError::argument(name, format!("{text} is larger than any board"), "write a length with its unit, such as \"0.25mm\""));
            }
            match measure {
                Measure::Sch if nm % SCH_NM != 0 => Err(AxError::argument(
                    name,
                    format!("{text} is not a whole number of schematic units: a schematic stores lengths in steps of 100 nm"),
                    format!("write a multiple of 100 nm, such as \"{}mm\"", (nm as f64 / SCH_NM as f64).round() * SCH_NM as f64 / 1e6),
                )),
                Measure::Sch => Ok(Some(Value::from(nm / SCH_NM))),
                Measure::Mm => Ok(Some(Value::from(nm as f64 / 1e6))),
                _ => Ok(Some(Value::from(nm))),
            }
        }
        Value::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(length(measure, name, item)?.unwrap_or_else(|| item.clone()));
            }
            Ok(Some(Value::Array(out)))
        }
        _ => Ok(None),
    }
}

pub fn facade_lengths(mut args: Value) -> Result<Value, AxError> {
    let Some(fields) = args.as_object_mut() else { return Ok(args) };
    for (name, value) in fields.iter_mut().filter(|(name, _)| matches!(name.as_str(), "near" | "place" | "radius" | "box" | "a" | "b")) {
        match value {
            Value::Array(items) => {
                for item in items {
                    *item = facade_mm(name, item)?;
                }
            }
            Value::String(_) if name != "radius" => {}
            other => *other = facade_mm(name, other)?,
        }
    }
    Ok(args)
}

fn facade_mm(name: &str, value: &Value) -> Result<Value, AxError> {
    let (largest, what) = match name {
        "radius" => (LARGEST_RADIUS_MM, "search radius"),
        _ => (LARGEST_MM, "board"),
    };
    let mm = match value {
        Value::Number(number) => number.as_f64().unwrap_or(f64::INFINITY),
        Value::String(text) => nm_of(text).ok_or_else(|| AxError::argument(name, format!("{text:?} is not a length"), "write millimetres, or a length with its unit such as \"87.63mm\""))? as f64 / 1e6,
        _ => return Ok(value.clone()),
    };
    match value {
        Value::Number(number) if mm.abs() > largest => Err(AxError::argument(
            name,
            format!("{number} mm is larger than any {what}: a number here is millimetres, and this one looks like nanometres from a read"),
            format!("write {} (millimetres) or \"{number}nm\"; in a script, toMm(x) turns a read into millimetres", mm / 1e6),
        )),
        _ if mm.abs() > largest => Err(AxError::argument(name, format!("{value} is larger than any {what}"), "write a length with its unit, such as \"87.63mm\"")),
        _ => Ok(Value::from(mm)),
    }
}

pub fn raw_integer(name: &str, value: &Value) -> Result<Option<Value>, AxError> {
    let Value::String(text) = value else { return Ok(None) };
    match text.trim().parse::<i64>() {
        Ok(number) => Ok(Some(Value::from(number))),
        Err(_) if nm_of(text).is_some() => Err(AxError::argument(name, format!("`{name}` is a number, not a length"), format!("pass a whole number such as 12, not a length such as {text:?}"))),
        Err(_) => Err(AxError::argument(name, format!("{text:?} is not a whole number"), format!("pass a whole number such as 12, not {text:?}"))),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    
    use crate::core::{COMMANDS, PROJECT_OPS, QUERIES, ROUTE_STEPS, VCS_COMMANDS, VCS_QUERIES};

    fn registered() -> impl Iterator<Item = (&'static str, &'static [ArgDef])> {
        let queries = QUERIES.iter().chain(VCS_QUERIES).map(|op| (op.name, op.args));
        let commands = COMMANDS.iter().map(|op| (op.name, op.args));
        let vcs = VCS_COMMANDS.iter().map(|op| (op.name, op.args));
        let projects = PROJECT_OPS.iter().map(|op| (op.name, op.args));
        let steps = ROUTE_STEPS.iter().map(|op| (op.name, op.args));
        queries.chain(commands).chain(vcs).chain(projects).chain(steps)
    }

    #[test]
    fn every_registered_argument_keeps_its_unit_whatever_its_help_says() {
        let mut seen = BTreeSet::new();
        for (operation, args) in registered() {
            for arg in args {
                let unit = measure(operation, arg);
                assert_eq!(measure(operation, &ArgDef { description: "", ..*arg }), unit, "{operation}.{}", arg.name);
                if unit != Measure::Raw {
                    seen.insert(format!("{operation} {} {unit:?}", arg.name));
                }
            }
        }
        let expected: BTreeSet<String> = include_str!("unit_baseline.txt")
            .lines()
            .flat_map(|line| {
                let mut words = line.split(' ');
                let (unit, operation) = (words.next().unwrap(), words.next().unwrap());
                words.map(move |name| format!("{operation} {name} {unit}"))
            })
            .collect();
        let drift: Vec<&String> = seen.symmetric_difference(&expected).collect();
        assert!(drift.is_empty(), "arguments whose unit differs from unit_baseline.txt: {drift:#?}");
    }

    #[test]
    fn a_length_is_a_string_with_its_unit() {
        assert_eq!(length(Measure::Nm, "dx", &Value::from(1)).unwrap(), None);
        assert_eq!(length(Measure::Nm, "dx", &Value::from("250000nm")).unwrap(), Some(Value::from(250_000)));
        assert!(length(Measure::Nm, "dx", &Value::from("2.54")).is_err());
        assert!(length(Measure::Nm, "dx", &Value::from("20000mm")).is_err());
        assert_eq!(length(Measure::Nm, "dx", &Value::from("10mil")).unwrap(), Some(Value::from(254_000)));
        assert_eq!(length(Measure::Sch, "size", &Value::from("1.27mm")).unwrap(), Some(Value::from(12_700)));
        assert_eq!(length(Measure::Nm, "dx", &Value::from("1e-3mm")).unwrap(), Some(Value::from(1_000)));
        assert_eq!(raw_integer("count", &Value::from("3")).unwrap(), Some(Value::from(3)));
        assert!(raw_integer("count", &Value::from("3mm")).is_err());
    }
}
