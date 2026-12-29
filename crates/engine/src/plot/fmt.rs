// Port of the number formatting of KiCad 10.0.8's plotters: `fmt::format` and C `printf` give the correctly rounded decimal of
// the binary value, which is what Rust's formatter gives.

use std::fmt::Write;

pub fn push_i32(out: &mut Vec<u8>, value: i32) {
    let mut digits = [0u8; 10];
    let mut start = digits.len();
    let mut rest = value.unsigned_abs();
    loop {
        start -= 1;
        digits[start] = b'0' + (rest % 10) as u8;
        rest /= 10;
        if rest == 0 {
            break;
        }
    }
    if value < 0 {
        out.push(b'-');
    }
    out.extend_from_slice(&digits[start..]);
}

pub fn fixed(value: f64, precision: usize) -> String {
    let mut text = String::with_capacity(24 + precision);
    write_fixed(&mut text, value, precision);
    text
}

pub fn write_fixed(out: &mut String, value: f64, precision: usize) {
    if !write_exact_fixed(out, value, precision) {
        let _ = write!(out, "{value:.precision$}");
    }
}

pub fn f6(value: f64) -> String {
    fixed(value, 6)
}

const POWERS: [u64; 18] = [
    1,
    10,
    100,
    1_000,
    10_000,
    100_000,
    1_000_000,
    10_000_000,
    100_000_000,
    1_000_000_000,
    10_000_000_000,
    100_000_000_000,
    1_000_000_000_000,
    10_000_000_000_000,
    100_000_000_000_000,
    1_000_000_000_000_000,
    10_000_000_000_000_000,
    100_000_000_000_000_000,
];

fn push_decimal(out: &mut String, mut value: u64) {
    let mut digits = [0u8; 20];
    let mut at = digits.len();
    loop {
        at -= 1;
        digits[at] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    out.push_str(std::str::from_utf8(&digits[at..]).expect("ASCII digits"));
}

fn push_padded_decimal(out: &mut String, mut value: u64, width: usize) {
    let mut digits = [b'0'; 20];
    let mut at = width;
    while at > 0 {
        at -= 1;
        digits[at] = b'0' + (value % 10) as u8;
        value /= 10;
    }
    out.push_str(std::str::from_utf8(&digits[..width]).expect("ASCII digits"));
}

fn write_exact_fixed(out: &mut String, value: f64, precision: usize) -> bool {
    let Some(&scale) = POWERS.get(precision) else { return false };
    if !value.is_finite() {
        return false;
    }
    let bits = value.to_bits();
    let biased = ((bits >> 52) & 0x7ff) as i32;
    let fraction = bits & ((1 << 52) - 1);
    let (mantissa, shift) = if biased == 0 { (fraction, -1074) } else { (fraction | (1 << 52), biased - 1075) };
    let product = u128::from(mantissa) * u128::from(scale);
    let scaled = match shift {
        0..=9 => product << shift,
        10..=i32::MAX => return false,
        _ if mantissa == 0 => 0,
        -126..=-1 => {
            let down = -shift;
            let quotient = product >> down;
            let remainder = product - (quotient << down);
            let half = 1u128 << (down - 1);
            if remainder > half || (remainder == half && quotient & 1 == 1) { quotient + 1 } else { quotient }
        }
        _ => return false,
    };
    let (whole, part) = match u64::try_from(scaled) {
        Ok(small) => (small / scale, small % scale),
        Err(_) => match u64::try_from(scaled / u128::from(scale)) {
            Ok(whole) => (whole, (scaled % u128::from(scale)) as u64),
            Err(_) => return false,
        },
    };
    if value.is_sign_negative() {
        out.push('-');
    }
    push_decimal(out, whole);
    if precision > 0 {
        out.push('.');
        push_padded_decimal(out, part, precision);
    }
    true
}

pub fn general(value: f64, precision: usize) -> String {
    let precision = precision.max(1);
    if value == 0.0 {
        return if value.is_sign_negative() { "-0".to_string() } else { "0".to_string() };
    }
    if !value.is_finite() {
        return if value.is_nan() { "nan".to_string() } else if value > 0.0 { "inf".to_string() } else { "-inf".to_string() };
    }
    let scientific = format!("{:.*e}", precision - 1, value);
    let (mantissa, exponent) = scientific.split_once('e').expect("exponent form");
    let exponent: i32 = exponent.parse().expect("exponent digits");
    if exponent < -4 || exponent >= precision as i32 {
        let mantissa = trim_zeros(mantissa);
        let mut out = String::new();
        let _ = write!(out, "{}e{}{:02}", mantissa, if exponent < 0 { '-' } else { '+' }, exponent.abs());
        out
    } else {
        let decimals = (precision as i32 - 1 - exponent).max(0) as usize;
        trim_zeros(&fixed(value, decimals)).to_string()
    }
}

pub fn exponent(value: f64, precision: usize) -> String {
    let formatted = format!("{value:.precision$e}");
    let (mantissa, exponent) = formatted.split_once('e').expect("exponent form");
    let exponent: i32 = exponent.parse().expect("exponent digits");
    format!("{mantissa}e{}{:02}", if exponent < 0 { '-' } else { '+' }, exponent.abs())
}

pub fn shortest(value: f64) -> String {
    let scientific = format!("{value:e}");
    let (mantissa, exponent) = scientific.split_once('e').expect("exponent form");
    let exponent: i32 = exponent.parse().expect("exponent digits");
    if value != 0.0 && value.is_finite() && !(-4..16).contains(&exponent) {
        format!("{}e{}{:02}", mantissa, if exponent < 0 { '-' } else { '+' }, exponent.abs())
    } else {
        format!("{value}")
    }
}

fn trim_zeros(text: &str) -> &str {
    if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.') } else { text }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "release: 200k-value property vs std fixed formatter (sec-level loop)"]
    fn exact_fixed_equals_the_formatter() {
        let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for _ in 0..200_000 {
            let r = next();
            let value = match r % 7 {
                0 => (r >> 11) as f64 / (1u64 << 53) as f64 * 400.0 - 200.0,
                1 => ((r >> 20) % 1_000_000_000) as f64 / 1e6,
                2 => -(((r >> 20) % 100_000_000) as f64) * 0.0254 / 1000.0,
                3 => f64::from_bits(r),
                4 => ((r >> 30) % 100_000) as f64 * 0.5 - 25_000.0,
                5 => -(((r >> 20) % 1000) as f64) * 1e-17,
                _ => ((r >> 20) % 1_000_000) as f64 * 0.0000005,
            };
            for precision in [0, 1, 4, 6, 10, 16, 17] {
                assert_eq!(fixed(value, precision), format!("{value:.precision$}"), "{value:e} at {precision}");
            }
        }
        for value in [0.0, -0.0, 0.5, 1.5, 2.5, -2.5, 0.125, 1e-300, -1e-300, 5e-324, 1e15, 4503599627370495.5] {
            for precision in [0, 1, 2, 6, 16] {
                assert_eq!(fixed(value, precision), format!("{value:.precision$}"), "{value:e} at {precision}");
            }
        }
    }

    #[test]
    fn general_matches_printf() {
        assert_eq!(general(0.0, 6), "0");
        assert_eq!(general(1.5, 6), "1.5");
        assert_eq!(general(123456789.0, 6), "1.23457e+08");
        assert_eq!(general(0.0001234, 6), "0.0001234");
        assert_eq!(general(0.00001234, 6), "1.234e-05");
        assert_eq!(general(100.0, 6), "100");
        assert_eq!(general(-2.25, 3), "-2.25");
        assert_eq!(fixed(0.25, 1), "0.2");
        assert_eq!(fixed(-0.0, 4), "-0.0000");
        assert_eq!(general(2.5, 1), "2");
        assert_eq!(general(3.5, 1), "4");
        assert_eq!(general(9.9, 0), "1e+01");
        assert_eq!(general(999999.5, 6), "1e+06");
        assert_eq!(general(100000.4, 6), "100000");
        assert_eq!(general(0.0001, 6), "0.0001");
        assert_eq!(exponent(12345.678, 3), "1.235e+04");
        assert_eq!(exponent(0.00001234, 6), "1.234000e-05");
        assert_eq!(exponent(0.0, 3), "0.000e+00");
        assert_eq!(shortest(0.125), "0.125");
        assert_eq!(shortest(1.0), "1");
        assert_eq!(shortest(-0.0), "-0");
        assert_eq!(shortest(6.123233995736766e-17), "6.123233995736766e-17");
        assert_eq!(shortest(1e16), "1e+16");
    }

}
