// Port of KiCad 10.0.8 pcbnew/drc/rule_editor/drc_re_validator_numeric_ctrl.cpp and the validators of drc_rule_editor_utils.cpp. A control is given as its text, its check states, or its selection.

use super::constraint_data::wx_is_space;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NumericCtrlState {
    Valid,
    Empty,
    NotNumeric,
    NotInteger,
    NotGreaterThanZero,
}

fn c_strtod(text: &str) -> Option<(f64, usize, bool)> {
    let bytes = text.as_bytes();
    let mut pos = bytes.iter().take_while(|b| wx_is_space(**b as char)).count();
    let start = pos;
    if matches!(bytes.get(pos), Some(b'+' | b'-')) {
        pos += 1;
    }

    let rest = text[pos..].to_ascii_lowercase();
    for word in ["infinity", "inf", "nan"] {
        if rest.starts_with(word) {
            let end = pos + word.len();
            let value: f64 = text[start..end].to_ascii_lowercase().parse().ok()?;
            return Some((value, end, false));
        }
    }

    let digits = |from: usize| bytes[from..].iter().take_while(|b| b.is_ascii_digit()).count();
    let int_digits = digits(pos);
    pos += int_digits;
    let mut frac_digits = 0;
    if bytes.get(pos) == Some(&b'.') {
        frac_digits = digits(pos + 1);
        if int_digits + frac_digits > 0 {
            pos += 1 + frac_digits;
        }
    }
    if int_digits + frac_digits == 0 {
        return None;
    }
    if matches!(bytes.get(pos), Some(b'e' | b'E')) {
        let mut exp = pos + 1;
        if matches!(bytes.get(exp), Some(b'+' | b'-')) {
            exp += 1;
        }
        let exp_digits = digits(exp);
        if exp_digits > 0 {
            pos = exp + exp_digits;
        }
    }

    let literal = &text[start..pos];
    let value: f64 = literal.parse().ok()?;
    let has_nonzero_digit = literal.split(['e', 'E']).next().is_some_and(|mantissa| mantissa.bytes().any(|b| (b'1'..=b'9').contains(&b)));
    let out_of_range = value.is_infinite() || (value == 0.0 && has_nonzero_digit);
    Some((value, pos, out_of_range))
}

fn c_strtol(text: &str) -> Option<(i64, usize, bool)> {
    let bytes = text.as_bytes();
    let mut pos = bytes.iter().take_while(|b| wx_is_space(**b as char)).count();
    let start = pos;
    if matches!(bytes.get(pos), Some(b'+' | b'-')) {
        pos += 1;
    }
    let count = bytes[pos..].iter().take_while(|b| b.is_ascii_digit()).count();
    if count == 0 {
        return None;
    }
    pos += count;
    let value: i128 = text[start..pos].parse().unwrap_or(i128::MAX);
    let out_of_range = value > i128::from(i32::MAX) || value < i128::from(i32::MIN);
    Some((value.clamp(i128::from(i32::MIN), i128::from(i32::MAX)) as i64, pos, out_of_range))
}

pub fn wx_to_double(text: &str) -> (f64, bool) {
    match c_strtod(text) {
        Some((value, end, out_of_range)) => (value, end == text.len() && !out_of_range),
        None => (0.0, false),
    }
}

pub fn wx_to_long(text: &str) -> Option<i64> {
    match c_strtol(text) {
        Some((value, end, false)) if end == text.len() => Some(value),
        _ => None,
    }
}

pub fn validate_numeric_text(text: &str, can_be_zero: bool, integer_only: bool) -> NumericCtrlState {
    let value = text.trim_matches(wx_is_space);
    if value.is_empty() {
        return NumericCtrlState::Empty;
    }

    let buf = value.replace(',', ".");

    if integer_only {
        let Some(int_val) = wx_to_long(&buf) else {
            return NumericCtrlState::NotInteger;
        };
        if !can_be_zero && int_val <= 0 {
            return NumericCtrlState::NotGreaterThanZero;
        }
    } else {
        let (float_val, ok) = wx_to_double(&buf);
        if !ok {
            return NumericCtrlState::NotNumeric;
        }
        if !can_be_zero && float_val <= 0.0 {
            return NumericCtrlState::NotGreaterThanZero;
        }
    }

    NumericCtrlState::Valid
}
