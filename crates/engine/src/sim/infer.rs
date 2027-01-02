// Port of KiCad 10.0.8 eeschema/sim/sim_model.cpp (SIM_MODEL::InferSimModel).

use crate::jobs::bom_strings::convert_separators;
use std::sync::LazyLock;

use regex::Regex;

use super::model::{
    Resolve, SIM_DEVICE_FIELD, SIM_DEVICE_SUBTYPE_FIELD, SIM_LIBRARY_FIELD, SIM_NAME_FIELD, SIM_PARAMS_FIELD, SIM_PINS_FIELD,
    SIM_VALUE_FIELD, SimField, get_field_value,
};
use super::value::Notation;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Inferred {
    pub device_type: String,
    pub model_type: String,
    pub model_params: String,
    pub pin_map: String,
}

static IDEAL_VAL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^([0-9\\,. ]+)([fFpPnNuUmMkKgGtTμµ𝛍𝜇𝝁 ]|M(e|E)(g|G))?([fFhHΩΩ𝛀𝛺𝝮rR]|ohm)?([-1-9 ]*)([fFhHΩΩ𝛀𝛺𝝮rR]|ohm)?$")
        .expect("the ideal value pattern is valid")
});

static SOURCE_VAL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^([0-9\\,. ]+)([fFpPnNuUmMkKgGtTμµ𝛍𝜇𝝁 ]|M(e|E)(g|G))?([vVaA])?([-1-9 ]*)([vVaA])?$")
        .expect("the source value pattern is valid")
});

fn convert_notation(units: &str, notation: Notation) -> &str {
    if units == "µ" || units == "μ" {
        return "u";
    }
    match notation {
        Notation::Spice if units == "M" => "Meg",
        Notation::Si if capitalize(units) == "Meg" => "M",
        _ => units,
    }
}

fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars.flat_map(char::to_lowercase)).collect(),
        None => String::new(),
    }
}

fn group<'t>(captures: &regex::Captures<'t>, index: usize) -> &'t str {
    captures.get(index).map_or("", |m| m.as_str())
}

fn number_value(captures: &regex::Captures, notation: Notation) -> Option<String> {
    let mut mantissa = group(captures, 1).to_string();
    let exponent = group(captures, 2);
    let fraction = group(captures, 6);
    if !convert_separators(&mut mantissa) {
        return None;
    }
    Some(if mantissa.contains('.') || fraction.is_empty() {
        format!("{mantissa}{}", convert_notation(exponent, notation))
    } else {
        format!("{mantissa}.{fraction}{}", convert_notation(exponent, notation))
    })
}

fn first_char(text: &str) -> &str {
    text.char_indices().nth(1).map_or(text, |(end, _)| &text[..end])
}

pub fn infer_sim_model(
    prefix: &str,
    pin_numbers: &[String],
    fields: &[SimField],
    resolve: Resolve,
    depth: i32,
    notation: Notation,
) -> Option<Inferred> {
    let field = |name: &str| get_field_value(Some(fields), name, resolve, depth);
    let library = field(SIM_LIBRARY_FIELD);
    let model_name = field(SIM_NAME_FIELD);
    let mut value = field(SIM_VALUE_FIELD);
    let mut inferred = Inferred {
        device_type: field(SIM_DEVICE_FIELD),
        model_type: field(SIM_DEVICE_SUBTYPE_FIELD),
        model_params: field(SIM_PARAMS_FIELD),
        pin_map: field(SIM_PINS_FIELD),
    };
    if pin_numbers.len() != 2 {
        return None;
    }
    let prefix_letter = first_char(prefix);
    let default_pin_map = format!("{}=+ {}=-", pin_numbers[0], pin_numbers[1]);
    let device = inferred.device_type.as_str();
    if (matches!(device, "R" | "L" | "C") && inferred.model_type.is_empty())
        || (library.is_empty()
            && model_name.is_empty()
            && device.is_empty()
            && inferred.model_type.is_empty()
            && !value.is_empty()
            && (prefix.starts_with('R') || prefix.starts_with('L') || prefix.starts_with('C')))
    {
        if inferred.model_params.is_empty() {
            let param = prefix_letter.to_lowercase();
            match IDEAL_VAL.captures(&value) {
                Some(captures) => inferred.model_params = format!("{param}=\"{}\"", number_value(&captures, notation)?),
                None => {
                    inferred.model_type = "=".to_string();
                    inferred.model_params = format!("{param}=\"{value}\"");
                }
            }
        }
        if inferred.device_type.is_empty() {
            inferred.device_type = prefix_letter.to_string();
        }
        if inferred.pin_map.is_empty() {
            inferred.pin_map = default_pin_map;
        }
        return Some(inferred);
    }
    if (matches!(device, "V" | "I") && (inferred.model_type.is_empty() || inferred.model_type == "DC"))
        || (device.is_empty()
            && inferred.model_type.is_empty()
            && !value.is_empty()
            && (prefix.starts_with('V') || prefix.starts_with('I')))
    {
        if !value.is_empty() {
            let mut param = "dc";
            if let Some(rest) = value.strip_prefix("DC ") {
                value = rest.to_string();
            } else if let Some(rest) = value.strip_prefix("AC ") {
                value = rest.to_string();
                param = "ac";
            }
            let params = &inferred.model_params;
            inferred.model_params = match SOURCE_VAL.captures(&value) {
                Some(captures) => format!("{param}=\"{}\" {params}", number_value(&captures, notation)?),
                None => format!("{param}=\"{value}\" {params}"),
            };
        }
        if inferred.device_type.is_empty() {
            inferred.device_type = prefix_letter.to_string();
        }
        if inferred.model_type.is_empty() {
            inferred.model_type = "DC".to_string();
        }
        if inferred.pin_map.is_empty() {
            inferred.pin_map = default_pin_map;
        }
        return Some(inferred);
    }
    None
}

pub fn is_plain_amount(value: &str) -> bool {
    IDEAL_VAL.is_match(value) || SOURCE_VAL.is_match(value)
}

static LEADING_AMOUNT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\d+(?:[.,]\d+)?)\s?([pnuµμmkKMGR]?)(\d*)\s?([A-Za-zΩΩ]*)$").expect("the leading amount pattern is valid"));

pub fn leading_value(value: &str, units: &str) -> Option<String> {
    let value = value.trim();
    let mut words = value.split([' ', '/', ';', '_', '@']).filter(|word| !word.is_empty());
    let first = words.next()?;
    let joined = words.next().filter(|_| first.chars().all(|c| c.is_ascii_digit() || c == '.')).map(|second| format!("{first}{second}"));
    [Some(first.to_owned()), joined].into_iter().flatten().find_map(|text| {
        let found = LEADING_AMOUNT.captures(&text)?;
        let unit = &found[4];
        if !(unit.is_empty() || unit.eq_ignore_ascii_case("ohm") || unit.eq_ignore_ascii_case("ohms") || (unit.chars().count() == 1 && units.contains(unit))) {
            return None;
        }
        let whole = found[1].replace(',', ".");
        if !found[3].is_empty() && whole.contains('.') {
            return None;
        }
        let number = if found[3].is_empty() { whole } else { format!("{whole}.{}", &found[3]) };
        let scale = match &found[2] {
            "µ" | "μ" => "u",
            "R" => "",
            "K" => "k",
            scale => scale,
        };
        Some(format!("{number}{scale}"))
    })
}
