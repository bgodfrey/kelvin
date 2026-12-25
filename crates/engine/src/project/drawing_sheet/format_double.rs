// Port of KiCad 10.0.8 FormatDouble2Str in common/string_utils.cpp.

pub fn format_double(value: f64) -> String {
    if value != 0.0 && value.abs() <= 0.0001 {
        let mut text = format!("{value:.16}");
        while text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
        return text;
    }
    general_format(value, 10)
}

fn general_format(value: f64, precision: usize) -> String {
    crate::plot::fmt::general(value, precision)
}
