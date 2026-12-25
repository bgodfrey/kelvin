// Port of KiCad 10.0.8 common/eda_units.cpp: ToUserUnit, StringFromValue, MessageTextFromValue, GetText and ValueFromString.

use crate::libeval::units::{EdaDataType, EdaUnits, IuScale, SCH_IU_SCALE, double_value_from_string_units, from_user_unit};

pub fn to_user_unit(scale: &IuScale, unit: EdaUnits, value: f64) -> f64 {
    match unit {
        EdaUnits::Um => value / scale.iu_per_mm * 1000.0,
        EdaUnits::Mm => value / scale.iu_per_mm,
        EdaUnits::Cm => value / scale.iu_per_mm / 10.0,
        EdaUnits::Mils => value / scale.iu_per_mils,
        EdaUnits::Inch => value / scale.iu_per_mils / 1000.0,
        EdaUnits::Fs => value / scale.iu_per_ps * 1000.0,
        EdaUnits::Ps => value / scale.iu_per_ps,
        EdaUnits::PsPerInch => value / scale.iu_per_ps_per_mm * 25.4,
        EdaUnits::PsPerCm => value / scale.iu_per_ps_per_mm * 10.0,
        EdaUnits::PsPerMm => value / scale.iu_per_ps_per_mm,
        EdaUnits::Degrees | EdaUnits::Unscaled | EdaUnits::Percent => value,
    }
}

fn to_user(scale: &IuScale, units: EdaUnits, value: f64, data_type: EdaDataType) -> f64 {
    let passes = match data_type {
        EdaDataType::Volume => 3,
        EdaDataType::Area => 2,
        EdaDataType::Unitless => 0,
        EdaDataType::Distance | EdaDataType::Time | EdaDataType::LengthDelay => 1,
    };
    (0..passes).fold(value, |v, _| to_user_unit(scale, units, v))
}

fn remove_trailing_zeros(text: &mut String) {
    let bytes = text.as_bytes();
    let mut len = bytes.len();
    let mut remove_last = 0;
    while len > 1 {
        len -= 1;
        if bytes[len] == b'0' {
            remove_last += 1;
        } else {
            break;
        }
    }
    if len < bytes.len() && (bytes[len] == b'.' || bytes[len] == b',') {
        remove_last += 1;
    }
    text.truncate(text.len() - remove_last);
}

pub fn get_text(units: EdaUnits, data_type: EdaDataType) -> String {
    let mut label = match units {
        EdaUnits::Um => " \u{b5}m",
        EdaUnits::Mm => " mm",
        EdaUnits::Cm => " cm",
        EdaUnits::Degrees => "\u{b0}",
        EdaUnits::Mils => " mils",
        EdaUnits::Inch => " in",
        EdaUnits::Percent => "%",
        EdaUnits::Fs => " fs",
        EdaUnits::Ps => " ps",
        EdaUnits::PsPerInch => " ps/in",
        EdaUnits::PsPerCm => " ps/cm",
        EdaUnits::PsPerMm => " ps/mm",
        EdaUnits::Unscaled => "",
    }
    .to_string();
    match data_type {
        EdaDataType::Volume => label.push('\u{b3}'),
        EdaDataType::Area => label.push('\u{b2}'),
        _ => {}
    }
    label
}

pub fn string_from_value(scale: &IuScale, units: EdaUnits, value: f64, add_units_text: bool, data_type: EdaDataType) -> String {
    let value_to_print = to_user(scale, units, value, data_type);
    let is_eeschema = scale.iu_per_mm == SCH_IU_SCALE.iu_per_mm;
    let digits = match units {
        EdaUnits::Mils => if is_eeschema { 3 } else { 5 },
        EdaUnits::Inch => if is_eeschema { 6 } else { 8 },
        EdaUnits::Degrees | EdaUnits::PsPerInch => 4,
        EdaUnits::PsPerCm | EdaUnits::PsPerMm => 3,
        _ => 10,
    };
    let mut text = format!("{value_to_print:.digits$}");
    remove_trailing_zeros(&mut text);
    if value_to_print != 0.0 && (text == "0" || text == "-0") {
        text = format!("{value_to_print:.10}");
        remove_trailing_zeros(&mut text);
    }
    if add_units_text {
        text.push_str(&get_text(units, data_type));
    }
    text
}

fn format_exponent3(value: f64) -> String {
    crate::plot::fmt::exponent(value, 3)
}

pub fn message_text_from_value(scale: &IuScale, units: EdaUnits, value: f64, add_units_text: bool, data_type: EdaDataType) -> String {
    let short_form = scale.iu_per_mm == SCH_IU_SCALE.iu_per_mm || matches!(data_type, EdaDataType::Volume | EdaDataType::Area);
    let value = to_user(scale, units, value, data_type);
    let digits = match units {
        EdaUnits::Um => if short_form { 0 } else { 1 },
        EdaUnits::Mm => if short_form { 3 } else { 4 },
        EdaUnits::Cm => if short_form { 3 } else { 5 },
        EdaUnits::Mils => if short_form { 0 } else { 2 },
        EdaUnits::Inch => if short_form { 3 } else { 4 },
        EdaUnits::Degrees => 3,
        EdaUnits::Unscaled => 0,
        EdaUnits::Fs => 4,
        EdaUnits::Ps | EdaUnits::PsPerInch | EdaUnits::PsPerCm | EdaUnits::PsPerMm => 2,
        EdaUnits::Percent => if short_form { 0 } else { 1 },
    };
    let mut text = format!("{value:.digits$}");
    if value != 0.0 && !text.chars().any(|c| ('1'..='9').contains(&c)) {
        text = format_exponent3(value);
    }
    if short_form && units == EdaUnits::Mm {
        let length = text.chars().count();
        let chars: Vec<char> = text.chars().collect();
        if length > 4 && chars[length - 4] == '.' && chars[length - 1] == '0' {
            text.pop();
        }
    }
    if add_units_text {
        text.push_str(&get_text(units, data_type));
    }
    text
}

pub fn value_from_string(scale: &IuScale, units: EdaUnits, text: &str, data_type: EdaDataType) -> i64 {
    let value = double_value_from_string_units(scale, units, text, data_type);
    (if value < 0.0 { value - 0.5 } else { value + 0.5 }) as i64
}

pub fn from_user(scale: &IuScale, units: EdaUnits, value: f64) -> f64 {
    from_user_unit(scale, units, value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::libeval::units::PCB_IU_SCALE;
    use crate::pcb::units::format_internal_units_xy;

    #[test]
    fn vector_format_in_internal_units() {
        assert_eq!(format_internal_units_xy(123456, 52525252), "0.123456 52.525252");
        assert_eq!(format_internal_units_xy(0, 0), "0 0");
        assert_eq!(format_internal_units_xy(-123456, -52525252), "-0.123456 -52.525252");
        assert_eq!(format_internal_units_xy(-350000, 0), "-0.35 0");
        assert_eq!(format_internal_units_xy(i32::MIN, i32::MAX), "-2147.483648 2147.483647");
    }

    #[test]
    fn string_from_value_unit_cases() {
        let cases: [(&str, fn()); 2] = [
            ("string_from_value_in_mm_mils_and_inches", || {
                let d = EdaDataType::Distance;
                assert_eq!(string_from_value(&PCB_IU_SCALE, EdaUnits::Mm, 1_000_000.0, false, d), "1");
                assert_eq!(string_from_value(&PCB_IU_SCALE, EdaUnits::Mm, 1_000_000.0, true, d), "1 mm");
                assert_eq!(string_from_value(&PCB_IU_SCALE, EdaUnits::Mm, 254_000.0, false, d), "0.254");
                assert_eq!(string_from_value(&PCB_IU_SCALE, EdaUnits::Mils, 1_000_000.0, false, d), "39.37008");
                assert_eq!(string_from_value(&PCB_IU_SCALE, EdaUnits::Mils, 254_000.0, true, d), "10 mils");
                assert_eq!(string_from_value(&PCB_IU_SCALE, EdaUnits::Inch, 25_400_000.0, true, d), "1 in");
                assert_eq!(string_from_value(&PCB_IU_SCALE, EdaUnits::Inch, 1_000_000.0, false, d), "0.03937008");
                assert_eq!(string_from_value(&PCB_IU_SCALE, EdaUnits::Mm, 0.0, false, d), "0");
                assert_eq!(string_from_value(&PCB_IU_SCALE, EdaUnits::Mm, -1_500_000.0, false, d), "-1.5");
                assert_eq!(string_from_value(&PCB_IU_SCALE, EdaUnits::Degrees, 90.0, true, EdaDataType::Unitless), "90\u{b0}");
            }),
            ("string_from_value_of_a_tiny_value_does_not_print_zero", || {
                assert_eq!(string_from_value(&PCB_IU_SCALE, EdaUnits::Mils, 1.0, false, EdaDataType::Distance), "0.00004");
                assert_eq!(string_from_value(&PCB_IU_SCALE, EdaUnits::Mils, 0.1, false, EdaDataType::Distance), "0.000003937");
                assert_eq!(string_from_value(&PCB_IU_SCALE, EdaUnits::Mm, 1.0, false, EdaDataType::Distance), "0.000001");
            }),
        ];
        crate::test_ref::run_cases(&cases);
    }

    #[test]
    fn value_from_string_reads_a_unit_suffix() {
        let d = EdaDataType::Distance;
        assert_eq!(value_from_string(&PCB_IU_SCALE, EdaUnits::Mm, "1.5", d), 1_500_000);
        assert_eq!(value_from_string(&PCB_IU_SCALE, EdaUnits::Mm, "1.5mm", d), 1_500_000);
        assert_eq!(value_from_string(&PCB_IU_SCALE, EdaUnits::Mm, "1 in", d), 25_400_000);
        assert_eq!(value_from_string(&PCB_IU_SCALE, EdaUnits::Mm, "10 mils", d), 254_000);
        assert_eq!(value_from_string(&PCB_IU_SCALE, EdaUnits::Mils, "10", d), 254_000);
        assert_eq!(value_from_string(&PCB_IU_SCALE, EdaUnits::Mm, "2,5 mm", d), 2_500_000);
        assert_eq!(value_from_string(&PCB_IU_SCALE, EdaUnits::Mm, "-0.5 um", d), -500);
        assert_eq!(value_from_string(&PCB_IU_SCALE, EdaUnits::Inch, "1 oz", d), 34_798);
        assert_eq!(value_from_string(&PCB_IU_SCALE, EdaUnits::Mm, "2", EdaDataType::Area), 2_000_000_000_000);
        assert_eq!(value_from_string(&PCB_IU_SCALE, EdaUnits::Mm, "nothing", d), 0);
    }
}
