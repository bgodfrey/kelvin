// Port of KiCad 10.0.8 common/eda_units.cpp (FormatInternalUnits, FormatAngle) and common/string_utils.cpp (FormatDouble2Str).

pub const IU_PER_MM: f64 = 10_000.0;
pub const IU_PER_MILS: f64 = IU_PER_MM * 0.0254;

pub fn ki_round(value: f64) -> i32 {
    if value.is_nan() {
        return 0;
    }
    value.round().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
}

pub fn mils_to_iu(mils: f64) -> i32 {
    ki_round(mils * IU_PER_MILS)
}

pub fn format_iu(value: i32) -> String {
    let eng_units = f64::from(value) / IU_PER_MM;
    if eng_units != 0.0 && eng_units.abs() <= 0.0001 {
        return strip_fraction_zeros(format!("{eng_units:.10}"));
    }
    format_g(eng_units, 10)
}

pub fn format_angle(degrees: f64) -> String {
    format_g(degrees, 10)
}

pub fn format_double(value: f64) -> String {
    if value != 0.0 && value.abs() <= 0.0001 {
        return strip_fraction_zeros(format!("{value:.16}"));
    }
    format_g(value, 10)
}

fn strip_fraction_zeros(mut text: String) -> String {
    while text.ends_with('0') {
        text.pop();
    }
    if text.ends_with('.') {
        text.pop();
    }
    text
}

pub fn format_g(value: f64, precision: usize) -> String {
    crate::plot::fmt::general(value, precision)
}
