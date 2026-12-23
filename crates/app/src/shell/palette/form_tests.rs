use kelvin_engine::core::ArgKind;
use serde_json::json;

use super::*;

#[test]
fn lengths_take_the_users_units_and_kicads_expressions() {
    assert_eq!(length_nm("2.54", Units::Mm), Some(2_540_000));
    assert_eq!(length_nm("100mil", Units::Mm), Some(2_540_000));
    assert_eq!(length_nm("1 + 1", Units::Mil), Some(50_800));
    assert_eq!(length_nm("abc", Units::Mm), None);
}

#[test]
fn a_prefilled_length_field_run_unchanged_sends_the_same_value_in_every_unit() {
    static WIDTH: ArgDef = ArgDef::new("width", ArgKind::Integer, "A width in nanometres.");
    let properties = schema(&[WIDTH])["properties"].clone();
    for nm in [78_867_123_i64, 110_490_001, 1, 25_399, 123_456_789, -3_333_333, 0] {
        for units in [Units::Mm, Units::Mil, Units::Inch] {
            let mut field = Field::new(&WIDTH, properties["width"].clone());
            field.input = Input::Text(TextEdit::new(&field_length(nm, units)));
            assert_eq!(field.value(units), Some(json!(nm)), "{nm} nm in {units:?} reads {:?}", field_length(nm, units));
        }
    }
    assert_eq!(field_length(78_867_123, Units::Mm), "78.867123");
}
