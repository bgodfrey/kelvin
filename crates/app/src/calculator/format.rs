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
