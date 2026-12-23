pub fn step(text: &str, up: bool, tens: bool, base: f64) -> Option<String> {
    let trimmed = text.trim();
    let number: String = trimmed.chars().take_while(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '+')).collect();
    let suffix = &trimmed[number.len()..];
    if !suffix.trim().chars().all(|c| c.is_alphabetic() || matches!(c, '%' | '\u{b0}')) {
        return None;
    }
    let value: f64 = number.parse().ok()?;
    let delta = base * if tens { 10.0 } else { 1.0 };
    let next = value + if up { delta } else { -delta };
    let decimals = number.split_once('.').map_or(0, |(_, fraction)| fraction.len());
    let places = decimals.max(places_of(delta));
    let next = if next.abs() < 1e-12 { 0.0 } else { next };
    Some(format!("{next:.places$}{suffix}"))
}

fn places_of(delta: f64) -> usize {
    (0..6).find(|&n| (delta * 10f64.powi(n) - (delta * 10f64.powi(n)).round()).abs() < 1e-9).unwrap_or(6) as usize
}

fn base_for(unit: &str, text: &str) -> f64 {
    match unit.trim() {
        "mm" => 0.1,
        "in" => 0.01,
        "" if text.contains('.') => 0.1,
        _ => 1.0,
    }
}

pub fn step_field(text: &str, unit: Option<&str>, up: bool, tens: bool) -> Option<String> {
    let trimmed = text.trim();
    let suffix = trimmed.trim_start_matches(|c: char| c.is_ascii_digit() || matches!(c, '.' | '-' | '+'));
    step(trimmed, up, tens, base_for(unit.unwrap_or(suffix), trimmed))
}
