pub fn g(value: f64) -> String {
    kelvin_engine::plot::fmt::general(value, 6)
}

pub fn f(value: f64) -> String {
    format!("{value:.6}")
}

pub fn double_from_string(text: &str) -> f64 {
    let text = text.trim().replace(',', ".");
    let end = text.find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E'))).unwrap_or(text.len());
    text[..end].parse().unwrap_or(0.0)
}

pub fn starts_with_number(text: &str) -> bool {
    let text = text.trim().replace(',', ".");
    let end = text.find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E'))).unwrap_or(text.len());
    text.is_empty() || text[..end].parse::<f64>().is_ok()
}

pub fn to_double(text: &str) -> Option<f64> {
    let text = text.trim();
    if text.is_empty() || text.contains(char::is_whitespace) {
        return None;
    }
    text.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_field_is_a_number_when_it_starts_with_one_and_an_empty_field_is_left_alone() {
        for good in ["", "  ", "4.7", "4,7 k", "-2.5e-3", "1e+3 Hz", "+5"] {
            assert!(starts_with_number(good), "{good:?}");
        }
        for bad in ["abc", "-", "e5", "..", "k4.7", "1e"] {
            assert!(!starts_with_number(bad), "{bad:?}");
        }
    }

    #[test]
    fn numbers_take_both_separators_and_drop_units() {
        assert_eq!(double_from_string(" 4,7 k"), 4.7);
        assert_eq!(double_from_string("1e+3 Hz"), 1000.0);
        assert_eq!(double_from_string("abc"), 0.0);
        assert_eq!(to_double("4.7"), Some(4.7));
        assert_eq!(to_double("4.7k"), None);
    }
}
