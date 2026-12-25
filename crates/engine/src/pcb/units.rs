// Port of KiCad 10.0.8 common/eda_units.cpp (FormatInternalUnits, FormatAngle) and common/string_utils.cpp (FormatDouble2Str).

pub const IU_PER_MM: f64 = 1e6;
pub const IU_PER_MILS: f64 = IU_PER_MM * 0.0254;

pub fn ki_round(value: f64) -> i32 {
    if value.is_nan() {
        return 0;
    }
    let rounded = value.round();
    rounded.clamp(i32::MIN as f64, i32::MAX as f64) as i32
}

pub fn mm_to_iu(mm: f64) -> i32 {
    ki_round(mm * IU_PER_MM)
}

pub fn mils_to_iu(mils: f64) -> i32 {
    ki_round(mils * IU_PER_MILS)
}

pub fn format_g(value: f64, precision: usize) -> String {
    crate::plot::fmt::general(value, precision)
}

fn format_fixed_trimmed(value: f64, digits: usize) -> String {
    let mut buf = format!("{value:.digits$}");
    while buf.ends_with('0') {
        buf.pop();
    }
    if buf.ends_with('.') {
        buf.pop();
    }
    buf
}

fn push_digits(out: &mut String, value: u32, mut place: u32) {
    let mut rest = value;
    while place > 0 {
        out.push(char::from(b'0' + (rest / place) as u8));
        rest %= place;
        place /= 10;
    }
}

fn push_internal_units(out: &mut String, value: i32) {
    if value < 0 {
        out.push('-');
    }
    let magnitude = value.unsigned_abs();
    let (whole, mut fraction) = (magnitude / 1_000_000, magnitude % 1_000_000);
    push_digits(out, whole, 10u32.pow(whole.checked_ilog10().unwrap_or(0)));
    if fraction != 0 {
        out.push('.');
        let mut place = 100_000;
        while fraction != 0 {
            out.push(char::from(b'0' + (fraction / place) as u8));
            fraction %= place;
            place /= 10;
        }
    }
}

pub fn push_internal_units_xy(out: &mut String, x: i32, y: i32) {
    push_internal_units(out, x);
    out.push(' ');
    push_internal_units(out, y);
}

pub fn format_internal_units(value: i32) -> String {
    let mut out = String::with_capacity(12);
    push_internal_units(&mut out, value);
    out
}

pub fn format_internal_units_xy(x: i32, y: i32) -> String {
    let mut out = String::with_capacity(24);
    push_internal_units_xy(&mut out, x, y);
    out
}

pub fn format_angle(degrees: f64) -> String {
    format_g(degrees, 10)
}

pub fn format_double2str(value: f64) -> String {
    if value != 0.0 && value.abs() <= 0.0001 {
        format_fixed_trimmed(value, 16)
    } else {
        format_g(value, 10)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_prints_as_two_numbers_in_millimetres() {
        for ((x, y), text) in [
            ((123_456, 52_525_252), "0.123456 52.525252"),
            ((0, 0), "0 0"),
            ((-123_456, -52_525_252), "-0.123456 -52.525252"),
            ((-350_000, 0), "-0.35 0"),
            ((i32::MIN, i32::MAX), "-2147.483648 2147.483647"),
        ] {
            assert_eq!(format_internal_units_xy(x, y), text);
        }
    }

    #[test]
    fn formats_like_kicad() {
        assert_eq!(format_internal_units(1_500_000), "1.5");
        assert_eq!(format_internal_units(-254_000), "-0.254");
        assert_eq!(format_internal_units(0), "0");
        assert_eq!(format_internal_units(50), "0.00005");
        assert_eq!(format_internal_units(123_456_789), "123.456789");
        assert_eq!(format_angle(90.0), "90");
        assert_eq!(format_angle(-0.0), "-0");
        assert_eq!(format_g(1e-5, 10), "1e-05");
        assert_eq!(format_g(12345678901.0, 10), "1.23456789e+10");
        assert_eq!(format_double2str(0.00005), "0.00005");
        assert_eq!(format_double2str(0.1), "0.1");
        assert_eq!(ki_round(-2.5), -3);
    }

    #[test]
    fn internal_units_match_the_float_formatting() {
        let float = |value: i32| {
            let eng_units = value as f64 / IU_PER_MM;
            if eng_units != 0.0 && eng_units.abs() <= 0.0001 { format_fixed_trimmed(eng_units, 10) } else { format_g(eng_units, 10) }
        };
        let edges = [i32::MIN, i32::MIN + 1, i32::MAX, -1, 1, 99, 100, 101, 999_999, 1_000_001];
        for value in edges.into_iter().chain((i32::MIN..i32::MAX).step_by(9_973_331)).chain(-200_000..200_000) {
            assert_eq!(format_internal_units(value), float(value), "{value}");
        }
    }
}
