// Port of KiCad 10.0.8 common/properties/pg_editors.cpp (PG_UNIT_EDITOR, PG_RATIO_EDITOR), common/properties/pg_properties.cpp (PGPROPERTY_STRING, PGPROPERTY_ANGLE), common/widgets/unit_binder.cpp (GetValue, GetDoubleValue, ChangeValue) and include/properties/property_validators.h (VALIDATION_ERROR::Format).

use kelvin_engine::font::strings::{EscapeContext, escape_string};
use kelvin_engine::libeval::numeric::NumericEvaluator;
use kelvin_engine::libeval::units::{EdaDataType, EdaUnits, IuScale, PCB_IU_SCALE, SCH_IU_SCALE, double_value_from_string_units, format_g};
use kelvin_engine::properties::units::{string_from_value, value_from_string};
use kelvin_engine::sch::common::Color as Rgba;
use kelvin_engine::properties::{Display, PropError, Property as Prop, Value, ValueKind};
use kelvin_engine::sch::common::unescape_string;
use serde_json::{Value as Json, json};

use super::super::origin::OriginTransforms;
use super::super::props::trimmed;

pub const NOT_A_VALUE: &str = "You have entered invalid value. Press ESC to cancel editing.";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Doc {
    pub schematic: bool,
    pub units: EdaUnits,
    pub origin: Option<OriginTransforms>,
}

impl Doc {
    fn scale(self) -> &'static IuScale {
        if self.schematic { &SCH_IU_SCALE } else { &PCB_IU_SCALE }
    }

    fn nm(self) -> i64 {
        if self.schematic { 100 } else { 1 }
    }
}

fn number(value: &Value) -> Option<f64> {
    match *value {
        Value::Int(v) | Value::Enum(v) | Value::OptInt(Some(v)) => Some(f64::from(v)),
        Value::Long(v) => Some(v as f64),
        Value::Uint(v) => Some(f64::from(v)),
        Value::Double(v) | Value::Angle(v) | Value::OptDouble(Some(v)) => Some(v),
        _ => None,
    }
}

fn data_type(display: Display) -> EdaDataType {
    if display == Display::Area { EdaDataType::Area } else { EdaDataType::Distance }
}

fn decidegrees(display: Display) -> f64 {
    if display == Display::Decidegree { 10.0 } else { 1.0 }
}

pub fn field_text(prop: &Prop, value: &Value, doc: Doc) -> String {
    let Some(n) = number(value) else {
        return match value {
            Value::Str(s) => unescape_string(s),
            _ => String::new(),
        };
    };
    match prop.display {
        Display::Size | Display::Coord | Display::Area => {
            let data = data_type(prop.display);
            let shown = doc.origin.filter(|_| prop.display == Display::Coord).map_or(n, |origin| origin.to_display(n, prop.coord));
            string_from_value(doc.scale(), doc.units, shown, false, data)
        }
        Display::Degree | Display::Decidegree => {
            let degrees = if matches!(value, Value::Angle(_)) { n } else { n / decidegrees(prop.display) };
            super::super::model::field_angle(degrees)
        }
        Display::Time => string_from_value(doc.scale(), EdaUnits::Ps, n, false, EdaDataType::Time),
        Display::Ratio => format_g(n, 6),
        Display::Net | Display::Default => match value {
            Value::Double(v) | Value::OptDouble(Some(v)) => trimmed(*v),
            _ => format!("{n}"),
        },
    }
}

fn evaluated(text: &str, units: EdaUnits) -> String {
    let mut eval = NumericEvaluator::new(units);
    if !text.is_empty() && eval.process(text) { eval.result().to_owned() } else { text.to_owned() }
}

fn optional(kind: ValueKind) -> bool {
    matches!(kind, ValueKind::OptInt | ValueKind::OptDouble)
}

fn integer(kind: ValueKind, iu: i64) -> Result<Value, String> {
    let bad = || NOT_A_VALUE.to_owned();
    Ok(match kind {
        ValueKind::Long => Value::Long(iu),
        ValueKind::Uint => Value::Uint(u32::try_from(iu).map_err(|_| bad())?),
        ValueKind::OptInt => Value::OptInt(Some(i32::try_from(iu).map_err(|_| bad())?)),
        ValueKind::Double => Value::Double(iu as f64),
        ValueKind::OptDouble => Value::OptDouble(Some(iu as f64)),
        _ => Value::Int(i32::try_from(iu).map_err(|_| bad())?),
    })
}

fn empty(kind: ValueKind) -> Value {
    if kind == ValueKind::OptDouble { Value::OptDouble(None) } else { Value::OptInt(None) }
}

pub fn parse(prop: &Prop, text: &str, doc: Doc) -> Result<Value, String> {
    let kind = prop.kind;
    if optional(kind) && text.trim().is_empty() {
        return Ok(empty(kind));
    }
    match prop.display {
        Display::Size | Display::Coord | Display::Area => {
            let entered = value_from_string(doc.scale(), doc.units, &evaluated(text, doc.units), data_type(prop.display));
            let internal = doc.origin.filter(|_| prop.display == Display::Coord).map_or(entered, |origin| origin.from_display(entered as f64, prop.coord).round() as i64);
            integer(kind, internal)
        }
        Display::Time => integer(kind, value_from_string(doc.scale(), EdaUnits::Ps, &evaluated(text, EdaUnits::Ps), EdaDataType::Distance)),
        Display::Degree | Display::Decidegree => {
            let degrees = double_value_from_string_units(doc.scale(), EdaUnits::Degrees, &evaluated(text, EdaUnits::Degrees), EdaDataType::Distance);
            let scaled = degrees * decidegrees(prop.display);
            let value = match kind {
                ValueKind::Angle => Value::Angle(degrees),
                ValueKind::Double => Value::Double(scaled),
                ValueKind::OptDouble => Value::OptDouble(Some(scaled)),
                _ => integer(kind, scaled.round() as i64)?,
            };
            Ok(value)
        }
        Display::Ratio | Display::Net | Display::Default => plain(kind, text),
    }
}

fn plain(kind: ValueKind, text: &str) -> Result<Value, String> {
    fn bad<E>(_: E) -> String {
        NOT_A_VALUE.to_owned()
    }
    let t = text.trim();
    match kind {
        ValueKind::Str => Ok(Value::Str(escape_string(text, EscapeContext::QuotedStr))),
        ValueKind::Int => t.parse::<i64>().map_err(bad).and_then(|v| i32::try_from(v).map(Value::Int).map_err(bad)),
        ValueKind::OptInt => t.parse::<i64>().map_err(bad).and_then(|v| i32::try_from(v).map(|v| Value::OptInt(Some(v))).map_err(bad)),
        ValueKind::Long => t.parse::<i64>().map(Value::Long).map_err(bad),
        ValueKind::Uint => t.parse::<u64>().map_err(bad).and_then(|v| u32::try_from(v).map(Value::Uint).map_err(bad)),
        ValueKind::Double => t.parse::<f64>().map(Value::Double).map_err(bad),
        ValueKind::OptDouble => t.parse::<f64>().map(|v| Value::OptDouble(Some(v))).map_err(bad),
        ValueKind::Angle => t.parse::<f64>().map(Value::Angle).map_err(bad),
        ValueKind::Bool | ValueKind::Enum(_) | ValueKind::Color => Err(NOT_A_VALUE.to_owned()),
    }
}

pub fn to_json(prop: &Prop, value: &Value, doc: Doc) -> Json {
    let per = match prop.display {
        Display::Size | Display::Coord => doc.nm(),
        Display::Area => doc.nm() * doc.nm(),
        _ => 1,
    };
    match *value {
        Value::Int(v) | Value::OptInt(Some(v)) => json!(i64::from(v) * per),
        Value::Long(v) => json!(v * per),
        Value::Uint(v) => json!(i64::from(v) * per),
        Value::Double(v) | Value::OptDouble(Some(v)) => json!(v * per as f64),
        Value::OptInt(None) | Value::OptDouble(None) => Json::Null,
        Value::Angle(v) => json!(v),
        Value::Bool(v) => json!(v),
        Value::Str(ref s) => json!(s),
        Value::Enum(v) => json!(v),
        Value::Color(Rgba { r, g, b, a }) => json!({ "r": r, "g": g, "b": b, "a": a }),
    }
}

pub fn refusal(prop: &Prop, value: &Value, error: &PropError, doc: Doc) -> String {
    let unit = !matches!(value, Value::Double(_) | Value::OptDouble(_));
    let limit = |text: &str| match text.parse::<f64>() {
        Ok(v) => string_from_value(doc.scale(), doc.units, v, unit, EdaDataType::Distance),
        Err(_) => text.to_owned(),
    };
    let message = match error {
        PropError::TooLarge { maximum, .. } => format!("Value must be less than or equal to {}", limit(maximum)),
        PropError::TooSmall { minimum, .. } => format!("Value must be greater than or equal to {}", limit(minimum)),
        other => other.to_string(),
    };
    format!("{}: {message}", prop.name)
}

#[cfg(test)]
mod tests {
    use super::*;

    const D: Prop = Prop::DEFAULT;

    const MM: Doc = Doc { schematic: false, units: EdaUnits::Mm, origin: None };
    const SCH_MILS: Doc = Doc { schematic: true, units: EdaUnits::Mils, origin: None };

    fn prop(kind: ValueKind, display: Display) -> Prop {
        Prop { name: "Width", kind, display, ..D }
    }

    #[test]
    fn a_coordinate_shows_and_takes_values_relative_to_the_display_origin_with_inverted_axes() {
        use crate::shell::origin::OriginTransforms;
        use kelvin_engine::geom::V2;
        use kelvin_engine::properties::CoordType;
        let origin = Some(OriginTransforms { origin: V2::new(10_000_000, 20_000_000), invert_x: true, invert_y: false });
        let shifted = Doc { origin, ..MM };
        let position_x = Prop { name: "Position X", kind: ValueKind::Int, display: Display::Coord, coord: CoordType::AbsX, ..D };
        let position_y = Prop { name: "Position Y", coord: CoordType::AbsY, ..position_x };
        assert_eq!(field_text(&position_x, &Value::Int(12_500_000), MM), "12.5");
        assert_eq!(field_text(&position_x, &Value::Int(12_500_000), shifted), "-2.5");
        assert_eq!(field_text(&position_y, &Value::Int(23_000_000), shifted), "3");
        assert_eq!(parse(&position_x, "-2.5", shifted), Ok(Value::Int(12_500_000)));
        assert_eq!(parse(&position_y, "3", shifted), Ok(Value::Int(23_000_000)));
        assert_eq!(parse(&position_x, "-2.5", MM), Ok(Value::Int(-2_500_000)));
        let size = prop(ValueKind::Int, Display::Size);
        assert_eq!(field_text(&size, &Value::Int(12_500_000), shifted), "12.5");
    }

    #[test]
    fn inspector_value_cases() {
        let cases: &[(&str, fn())] = &[
            ("unit_binder_takes_units_and_arithmetic", || {
        let width = prop(ValueKind::Int, Display::Size);
        assert_eq!(parse(&width, "0.25", MM), Ok(Value::Int(250_000)));
        assert_eq!(parse(&width, "0.25 mm", MM), Ok(Value::Int(250_000)));
        assert_eq!(parse(&width, "10mil", MM), Ok(Value::Int(254_000)));
        assert_eq!(parse(&width, "0.2+0.05", MM), Ok(Value::Int(250_000)));
        assert_eq!(parse(&width, "1in/100", MM), Ok(Value::Int(254_000)));
        assert_eq!(parse(&width, "", MM), Ok(Value::Int(0)));
        assert_eq!(parse(&prop(ValueKind::OptInt, Display::Size), " ", MM), Ok(Value::OptInt(None)));
        assert_eq!(parse(&width, "50", SCH_MILS), Ok(Value::Int(12_700)));
    }),
            ("editor_text_leaves_the_unit_to_the_trailing_label", || {
        let width = prop(ValueKind::Int, Display::Size);
        assert_eq!(field_text(&width, &Value::Int(250_000), MM), "0.25");
        assert_eq!(field_text(&width, &Value::Int(12_700), SCH_MILS), "50");
        assert_eq!(field_text(&prop(ValueKind::Double, Display::Degree), &Value::Double(90.0), MM), "90");
        assert_eq!(field_text(&prop(ValueKind::Int, Display::Decidegree), &Value::Int(900), MM), "90");
        assert_eq!(field_text(&prop(ValueKind::OptInt, Display::Size), &Value::OptInt(None), MM), "");
    }),
            ("angles_scale_to_the_property", || {
        assert_eq!(parse(&prop(ValueKind::Int, Display::Decidegree), "45", MM), Ok(Value::Int(450)));
        assert_eq!(parse(&prop(ValueKind::Double, Display::Degree), "30+15", MM), Ok(Value::Double(45.0)));
        assert_eq!(parse(&prop(ValueKind::Angle, Display::Decidegree), "12.5\u{b0}", MM), Ok(Value::Angle(12.5)));
    }),
            ("plain_values_and_strings", || {
        assert_eq!(parse(&prop(ValueKind::Uint, Display::Default), "3", MM), Ok(Value::Uint(3)));
        assert_eq!(parse(&prop(ValueKind::Uint, Display::Default), "-3", MM), Err(NOT_A_VALUE.to_owned()));
        assert_eq!(parse(&prop(ValueKind::OptDouble, Display::Ratio), "", MM), Ok(Value::OptDouble(None)));
        assert_eq!(parse(&prop(ValueKind::Str, Display::Default), "say \"hi\"", MM), Ok(Value::Str("say {dblquote}hi{dblquote}".into())));
    }),
            ("plain_integers_refuse_overflow", || {
        assert_eq!(plain(ValueKind::Int, "4294967297"), Err(NOT_A_VALUE.to_owned()));
        assert_eq!(plain(ValueKind::OptInt, "4294967297"), Err(NOT_A_VALUE.to_owned()));
        assert_eq!(plain(ValueKind::Uint, "-1"), Err(NOT_A_VALUE.to_owned()));
        assert_eq!(plain(ValueKind::Uint, "4294967297"), Err(NOT_A_VALUE.to_owned()));
        assert_eq!(plain(ValueKind::Int, "2147483647"), Ok(Value::Int(i32::MAX)));
        assert_eq!(plain(ValueKind::Uint, "4294967295"), Ok(Value::Uint(u32::MAX)));
    }),
            ("json_is_in_nanometres", || {
        assert_eq!(to_json(&prop(ValueKind::Int, Display::Size), &Value::Int(12_700), SCH_MILS), json!(1_270_000));
        assert_eq!(to_json(&prop(ValueKind::OptInt, Display::Size), &Value::OptInt(None), MM), Json::Null);
    }),
            ("a_limit_reads_in_user_units", || {
        let radius = prop(ValueKind::Int, Display::Size);
        let error = PropError::TooLarge { actual: "2000000".into(), maximum: "1270000".into() };
        assert_eq!(refusal(&radius, &Value::Int(2_000_000), &error, MM), "Width: Value must be less than or equal to 1.27 mm");
    }),
        ];
        crate::test_cases::run_cases(cases);
    }




}
