// Port of KiCad 10.0.8 common/properties/pg_editors.cpp (PG_UNIT_EDITOR, PG_RATIO_EDITOR), common/properties/pg_properties.cpp (PGPROPERTY_STRING, PGPROPERTY_ANGLE), common/widgets/unit_binder.cpp (GetValue, GetDoubleValue, ChangeValue) and include/properties/property_validators.h (VALIDATION_ERROR::Format).

use kelvin_engine::font::strings::{EscapeContext, escape_string};
use kelvin_engine::libeval::units::{EdaDataType, EdaUnits, IuScale, PCB_IU_SCALE, SCH_IU_SCALE, format_g};
use kelvin_engine::properties::units::string_from_value;
use kelvin_engine::sch::common::Color as Rgba;
use kelvin_engine::properties::{Display, PropError, Property as Prop, Value, ValueKind};
use kelvin_engine::sch::common::unescape_string;
use serde_json::{Value as Json, json};

use crate::measurement;
use super::super::origin::OriginTransforms;
use super::super::props::trimmed;

pub const NOT_A_VALUE: &str = "Enter a number or expression. Esc cancels.";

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

fn optional(kind: ValueKind) -> bool {
    matches!(kind, ValueKind::OptInt | ValueKind::OptDouble)
}

fn integer(kind: ValueKind, iu: i64) -> Result<Value, String> {
    let bad = || NOT_A_VALUE;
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
            let input = if prop.display == Display::Size && text.is_empty() { "0" } else { text };
            let entered = measurement::integer(doc.scale(), doc.units, input, data_type(prop.display)).ok_or(NOT_A_VALUE)?;
            let internal = doc.origin.filter(|_| prop.display == Display::Coord).map_or(entered, |origin| origin.from_display(entered as f64, prop.coord).round() as i64);
            if kind == ValueKind::Long {
                internal.checked_mul(json_scale(prop, doc)).ok_or(NOT_A_VALUE)?;
            }
            integer(kind, internal)
        }
        Display::Time => integer(kind, measurement::integer(doc.scale(), EdaUnits::Ps, text, EdaDataType::Time).ok_or(NOT_A_VALUE)?),
        Display::Degree | Display::Decidegree => {
            let degrees = measurement::value(doc.scale(), EdaUnits::Degrees, text, EdaDataType::Distance).ok_or(NOT_A_VALUE)?;
            let scaled = degrees * decidegrees(prop.display);
            if !scaled.is_finite() { return Err(NOT_A_VALUE.to_owned()); }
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
    let finite = || t.parse::<f64>().ok().filter(|n| n.is_finite()).ok_or_else(|| NOT_A_VALUE.to_owned());
    match kind {
        ValueKind::Str => Ok(Value::Str(escape_string(text, EscapeContext::QuotedStr))),
        ValueKind::Int => t.parse::<i64>().map_err(bad).and_then(|v| i32::try_from(v).map(Value::Int).map_err(bad)),
        ValueKind::OptInt => t.parse::<i64>().map_err(bad).and_then(|v| i32::try_from(v).map(|v| Value::OptInt(Some(v))).map_err(bad)),
        ValueKind::Long => t.parse::<i64>().map(Value::Long).map_err(bad),
        ValueKind::Uint => t.parse::<u64>().map_err(bad).and_then(|v| u32::try_from(v).map(Value::Uint).map_err(bad)),
        ValueKind::Double => finite().map(Value::Double),
        ValueKind::OptDouble => finite().map(|v| Value::OptDouble(Some(v))),
        ValueKind::Angle => finite().map(Value::Angle),
        ValueKind::Bool | ValueKind::Enum(_) | ValueKind::Color => Err(NOT_A_VALUE.to_owned()),
    }
}

fn json_scale(prop: &Prop, doc: Doc) -> i64 {
    match prop.display {
        Display::Size | Display::Coord => doc.nm(),
        Display::Area => doc.nm() * doc.nm(),
        _ => 1,
    }
}

pub fn to_json(prop: &Prop, value: &Value, doc: Doc) -> Json {
    let per = json_scale(prop, doc);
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
    use super::super::typed_place_tests;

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
        for text in ["4x#", "4mm?", "1+", "35ps", "35°", "5 + 1fs", "2.5.2", ".", "2+.", " ", "1/0", "0/0", "1e309", "1e32"] {
            assert!(parse(&position_x, text, shifted).is_err(), "{text:?}");
        }
        assert_eq!(parse(&position_x, "2,5 mm", shifted), Ok(Value::Int(7_500_000)));
        assert_eq!(parse(&position_x, "100mils", shifted), Ok(Value::Int(7_460_000)));
        assert_eq!(parse(&position_y, "2500µm", shifted), Ok(Value::Int(22_500_000)));
        assert_eq!(parse(&position_y, "2.5e-3", shifted), Ok(Value::Int(20_002_500)));
        let angle = prop(ValueKind::Angle, Display::Degree);
        assert!(parse(&angle, "25mm", MM).is_err());
        assert_eq!(parse(&angle, "25°", MM), Ok(Value::Angle(25.0)));
        assert_eq!(parse(&angle, "1.5707963267948966 rad", MM), Ok(Value::Angle(90.0)));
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
            ("clicking_datasheet_then_footprint_keeps_datasheet_text_and_row", clicking_datasheet_then_footprint_keeps_datasheet_text_and_row),
            ("a_typed_track_end_redraws_the_track_until_escape_or_enter", typed_place_tests::a_typed_track_end_redraws_the_track_until_escape_or_enter),
            ("each_key_typed_into_a_position_shows_in_the_frame_that_takes_it", typed_place_tests::each_key_typed_into_a_position_shows_in_the_frame_that_takes_it),
            ("a_typed_position_moves_the_drawn_item_to_where_enter_puts_it", typed_place_tests::a_typed_position_moves_the_drawn_item_to_where_enter_puts_it),
            ("a_typed_shape_point_draws_the_shape_that_enter_writes", typed_place_tests::a_typed_shape_point_draws_the_shape_that_enter_writes),
            ("a_typed_sheet_position_moves_the_drawn_item_and_escape_puts_it_back", typed_place_tests::a_typed_sheet_position_moves_the_drawn_item_and_escape_puts_it_back),
            ("a_board_edit_while_a_position_is_typed_keeps_the_preview_and_escape_still_restores_the_item", typed_place_tests::a_board_edit_while_a_position_is_typed_keeps_the_preview_and_escape_still_restores_the_item),
            ("a_look_change_while_a_position_is_typed_draws_what_the_same_change_before_typing_draws", typed_place_tests::a_look_change_while_a_position_is_typed_draws_what_the_same_change_before_typing_draws),
            ("a_typed_position_that_cannot_be_shown_leaves_the_picture_alone", typed_place_tests::a_typed_position_that_cannot_be_shown_leaves_the_picture_alone),
            ("a_typed_pad_position_moves_the_pad_in_the_footprint_editor", typed_place_tests::a_typed_pad_position_moves_the_pad_in_the_footprint_editor),
        ];
        crate::test_cases::run_cases(cases);
    }

    fn clicking_datasheet_then_footprint_keeps_datasheet_text_and_row() {
        use kelvin_engine::kiid::Kiid;
        use rune::{Cx, El, Env, Key, KeyEvent, Mods, Runtime, TextEdit, col};

        use super::super::super::model::PropValue;
        use super::super::super::{State, View, open};
        use super::super::{WIDTH, cell_key, empty, view};

        const ROOT: &str = "dddddddd-0000-4000-8000-0000000000ff";
        const SYMBOL: &str = "dddddddd-0000-4000-8000-000000000001";
        const FONT: &str = "(effects (font (size 1.27 1.27)))";
        const DATASHEET: &str = "https://example.com/r.pdf";
        const FOOTPRINT: &str = "Resistor_SMD:R_0603_1608Metric";
        const DESCRIPTION: &str = "Thick film resistor";

        let dir = crate::test_ref::scratch("inspector-symbol-fields");
        std::fs::write(dir.join("t.kicad_pro"), "{}").unwrap();
        std::fs::create_dir_all(dir.join("R.pretty")).unwrap();
        std::fs::write(dir.join("fp-lib-table"), r#"(fp_lib_table (version 7) (lib (name "Resistor_SMD") (type "KiCad") (uri "${KIPRJMOD}/R.pretty") (options "") (descr "")))"#).unwrap();
        std::fs::write(dir.join("R.pretty/R_0603_1608Metric.kicad_mod"), r#"(footprint "R_0603_1608Metric" (version 20260101) (generator "pcbnew") (layer "F.Cu"))"#).unwrap();
        let lib = format!(
            "(symbol \"Device:R\" (exclude_from_sim no) (in_bom yes) (on_board yes) \
             (property \"Reference\" \"R\" (at 2.032 0 90) {FONT}) \
             (property \"Value\" \"R\" (at 0 0 90) {FONT}) \
             (property \"Footprint\" \"\" (at 0 0 0) {FONT}) \
             (property \"Datasheet\" \"~\" (at 0 0 0) {FONT}) \
             (property \"Description\" \"\" (at 0 0 0) {FONT}) \
             (symbol \"R_1_1\" (rectangle (start -1.016 -2.54) (end 1.016 2.54) (stroke (width 0.254) (type default)) (fill (type none)))))"
        );
        let symbol = format!(
            "(symbol (lib_id \"Device:R\") (at 50.8 50.8 0) (unit 1) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no) (uuid \"{SYMBOL}\") \
             (property \"Reference\" \"R1\" (at 50.8 50.8 0) {FONT}) \
             (property \"Value\" \"10k\" (at 50.8 50.8 0) {FONT}) \
             (property \"Footprint\" \"{FOOTPRINT}\" (at 50.8 50.8 0) {FONT}) \
             (property \"Datasheet\" \"{DATASHEET}\" (at 50.8 50.8 0) {FONT}) \
             (property \"Description\" \"{DESCRIPTION}\" (at 50.8 50.8 0) {FONT}) \
             (instances (project \"t\" (path \"/{ROOT}\" (reference \"R1\") (unit 1)))))"
        );
        std::fs::write(
            dir.join("t.kicad_sch"),
            format!("(kicad_sch (version 20260306) (generator \"eeschema\") (generator_version \"10.0\") (uuid \"{ROOT}\") (paper \"A4\") (lib_symbols {lib}) {symbol} (embedded_fonts no))\n"),
        )
        .unwrap();

        let mut s = State::blank();
        s.install(open::open(&dir.join("t.kicad_pro"), s.look(), None).unwrap());
        s.set_view(View::Schematic);
        s.set_selection(Kiid::parse(SYMBOL).into_iter().collect());
        assert!(!s.ui.show_empty_fields);
        let depth = s.engine.as_ref().unwrap().undo_depth();

        fn host_view(s: &State, _: &mut Cx<State>) -> El {
            let body = match &s.doc.selection {
                Some(sel) => view(s, sel),
                None => empty(s),
            };
            col().size(WIDTH, 600.0).child(body)
        }

        let find_el = |rt: &Runtime<State>, key: &str| rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key));
        let step = |rt: &mut Runtime<State>| {
            rt.frame(1.0 / 60.0);
            rt.update(|s, tx| {
                s.commit_blurred(tx);
            });
            rt.frame(1.0 / 60.0);
        };
        let click = |rt: &mut Runtime<State>, key: &str| {
            let info = find_el(rt, key).unwrap_or_else(|| panic!("{key} is on screen"));
            let (x, y) = (info.rect[0] + info.rect[2] / 2.0, info.rect[1] + info.rect[3] / 2.0);
            rt.pointer_move(x, y);
            rt.pointer_down(x, y);
            step(rt);
            rt.pointer_up(x, y);
            step(rt);
        };

        let mut rt = Runtime::new(s, host_view, (WIDTH, 600.0), Env::new(true, 1.0));
        step(&mut rt);

        click(&mut rt, &cell_key("Datasheet"));
        assert_eq!(rt.state.ui.inspect.row.as_deref(), Some("Datasheet"));
        assert_eq!(rt.state.ui.inspect.field.text, DATASHEET);
        assert!(rt.state.ui.inspect.field.focused);

        click(&mut rt, &cell_key("Footprint"));
        assert_eq!(rt.state.ui.inspect.row.as_deref(), Some("Footprint"));
        assert_eq!(rt.state.ui.inspect.field.text, FOOTPRINT);
        assert!(rt.state.ui.inspect.field.focused);
        assert_eq!(rt.state.engine.as_ref().unwrap().undo_depth(), depth);
        assert_eq!(rt.state.inspected("Datasheet").map(|p| &p.value), Some(&PropValue::Text(DATASHEET.into())));
        assert!(find_el(&rt, &cell_key("Datasheet")).is_some());

        click(&mut rt, &cell_key("Datasheet"));
        rt.update(|s, _| {
            s.ui.inspect.field = TextEdit::new("https://example.com/r-rev2.pdf");
            s.ui.inspect.field.focused = true;
        });
        step(&mut rt);
        rt.key(KeyEvent { key: Key::Enter, mods: Mods::default() });
        step(&mut rt);
        assert!(rt.state.ui.inspect.row.is_none());
        assert_eq!(rt.state.engine.as_ref().unwrap().undo_depth(), depth + 1);
        assert_eq!(rt.state.inspected("Datasheet").map(|p| &p.value), Some(&PropValue::Text("https://example.com/r-rev2.pdf".into())));
        assert!(find_el(&rt, &cell_key("Datasheet")).is_some());

        click(&mut rt, "inspector-open-Footprint");
        assert_eq!(rt.state.ui.view, View::Footprint);
        assert_eq!(rt.state.footprint_editor.open.as_deref(), Some(FOOTPRINT));
        rt.update(|s, _| {
            s.set_view(View::Schematic);
            s.set_selection(Kiid::parse(SYMBOL).into_iter().collect());
        });
        step(&mut rt);
        click(&mut rt, "inspector-open-Library Link");
        assert_eq!(rt.state.ui.view, View::Symbol);
        assert_eq!(rt.state.symbol_editor.schematic_symbol, Kiid::parse(SYMBOL));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
