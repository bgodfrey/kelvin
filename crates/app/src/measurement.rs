use kelvin_engine::libeval::numeric::NumericEvaluator;
use kelvin_engine::libeval::units::{EdaDataType, EdaUnits, IuScale, double_value_from_string_units, get_type_from_units};

fn fractional_inches(number: &str) -> Option<f64> {
    let magnitude = number.strip_prefix(['-', '+']).unwrap_or(number);
    let (left, denominator) = magnitude.split_once('/')?;
    let mut parts = left.split_whitespace();
    let first = parts.next()?;
    let (whole, numerator) = parts.next().map_or(("0", first), |n| (first, n));
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit()).then(|| s.parse::<u32>().ok()).flatten();
    let whole = digits(whole)?;
    let numerator = digits(numerator)?;
    let denominator = digits(denominator.trim())?;
    if parts.next().is_some() || denominator == 0 || (whole > 0 && numerator >= denominator) { return None; }
    let value = f64::from(whole) + f64::from(numerator) / f64::from(denominator);
    Some(if number.starts_with('-') { -value } else { value })
}

fn literal(input: &str, units: EdaUnits, data: EdaDataType) -> Option<String> {
    let text = input.trim();
    let text = if data == EdaDataType::Area { text.strip_suffix('²').unwrap_or(text) } else { text };
    let number = text.trim_end_matches(|c: char| c.is_alphabetic() || matches!(c, '°' | '"'));
    let suffix = text[number.len()..].to_lowercase();
    let valid = match suffix.as_str() {
        "" => true,
        "mm" | "cm" | "um" | "µm" | "μm" | "in" | "inch" | "inches" | "\"" | "mil" | "mils" | "thou" | "oz" => get_type_from_units(units) == EdaDataType::Distance,
        "rad" | "radian" | "radians" | "°" | "deg" | "degrees" => units == EdaUnits::Degrees,
        "ps" | "fs" => get_type_from_units(units) == EdaDataType::Time,
        _ => false,
    };
    if !valid { return None; }
    if data == EdaDataType::Distance && number.contains('/')
        && (matches!(suffix.as_str(), "in" | "inch" | "inches" | "\"") || (suffix.is_empty() && units == EdaUnits::Inch))
    {
        return fractional_inches(number).map(|value| format!("{value}in"));
    }
    let value = number.trim_end().replace(',', ".").parse::<f64>().ok()?;
    value.is_finite().then(|| format!("{value}{suffix}"))
}

pub fn value(scale: &IuScale, units: EdaUnits, input: &str, data: EdaDataType) -> Option<f64> {
    let checked = NumericEvaluator::checked_value(units, input)
        .map(|value| value.to_string())
        .or_else(|| literal(input, units, data))?;
    let value = double_value_from_string_units(scale, units, &checked, data);
    value.is_finite().then_some(value)
}

pub fn integer(scale: &IuScale, units: EdaUnits, input: &str, data: EdaDataType) -> Option<i64> {
    let value = value(scale, units, input, data)?;
    (i64::MIN as f64..i64::MAX as f64).contains(&value).then(|| value.round() as i64)
}
