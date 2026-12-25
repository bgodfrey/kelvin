// Port of KiCad 10.0.8 common/io/altium/altium_parser_utils.cpp.

use std::collections::BTreeMap;

use crate::font::strings::{escape_string, EscapeContext};
use crate::pcb::footprint::LibId;

use super::super::common::string_utils::fix_illegal_library_name_chars;

pub fn altium_to_kicad_lib_id(lib_name: &str, lib_reference: &str) -> LibId {
    let lib_name = fix_illegal_library_name_chars(lib_name);
    let lib_reference = escape_string(lib_reference, EscapeContext::LibId);
    let key = if !lib_name.is_empty() { format!("{lib_name}:{lib_reference}") } else { lib_reference };
    LibId::parse(&key)
}

pub fn altium_property_to_kicad_string(text: &str) -> String {
    let mut output = String::new();
    let mut temp = String::new();
    let mut prev: Option<char> = None;
    for c in text.chars() {
        if c == '\\' {
            if let Some(p) = prev.take() {
                temp.push(p);
            }
            continue;
        }
        if let Some(p) = prev {
            if !temp.is_empty() {
                output.push_str("~{");
                output.push_str(&temp);
                output.push('}');
                temp.clear();
            }
            output.push(p);
        }
        prev = Some(c);
    }
    if !temp.is_empty() {
        output.push_str("~{");
        output.push_str(&temp);
        output.push('}');
    }
    if let Some(p) = prev {
        output.push(p);
    }
    output
}

pub fn wx_trim(text: &str) -> &str {
    text.trim_matches(|c: char| matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0b' | '\x0c'))
}

pub fn wx_trim_end(text: &str) -> &str {
    text.trim_end_matches(|c: char| matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0b' | '\x0c'))
}

fn find_from(chars: &[char], needle: char, start: usize) -> Option<usize> {
    chars.get(start..)?.iter().position(|&c| c == needle).map(|at| at + start)
}

pub fn altium_sch_special_strings_to_kicad_variables(text: &str, overrides: &BTreeMap<String, String>) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.first() != Some(&'=') {
        return text.to_string();
    }
    let mut result = String::new();
    let mut start = 1;
    loop {
        let delimiter = find_from(&chars, '+', start);
        let escaping_start = find_from(&chars, '\'', start);
        if escaping_start.is_some() && escaping_start.unwrap_or(usize::MAX) < delimiter.unwrap_or(usize::MAX) {
            let text_start = escaping_start.expect("checked") + 1;
            let escaping_end = find_from(&chars, '\'', text_start).unwrap_or(chars.len());
            result.extend(&chars[text_start.min(chars.len())..escaping_end.max(text_start).min(chars.len())]);
            start = escaping_end + 1;
        } else {
            let end = delimiter.unwrap_or(chars.len()).min(chars.len());
            let piece: String = chars[start.min(end)..end].iter().collect();
            let mut special = wx_trim(&piece).to_string();
            if special.starts_with('"') && special.ends_with('"') {
                let inner: Vec<char> = special.chars().collect();
                special = inner[1.min(inner.len())..inner.len().saturating_sub(1).max(1.min(inner.len()))].iter().collect();
            }
            if !special.is_empty() {
                special = special.to_uppercase();
                if let Some(replacement) = overrides.get(&special) {
                    special = replacement.clone();
                }
                result.push_str(&format!("${{{special}}}"));
            }
            start = delimiter.map_or(usize::MAX, |d| d + 1);
        }
        if delimiter.is_none() {
            break;
        }
    }
    result
}

pub fn altium_pcb_special_strings_to_kicad_strings(text: &str, overrides: &BTreeMap<String, String>) -> String {
    if text.is_empty() {
        return String::new();
    }
    let get_variable = |special: &str| {
        let upper = special.to_uppercase();
        let name = overrides.get(&upper).cloned().unwrap_or(upper);
        format!("${{{name}}}")
    };
    if let Some(rest) = text.strip_prefix('.') {
        return get_variable(rest);
    }
    if !text.contains("'.") {
        return text.to_string();
    }
    let mut chars: Vec<char> = text.chars().collect();
    let mut pos = chars.len() - 1;
    while pos > 0 {
        if chars[pos] == '.' && chars[pos - 1] == '\'' && let Some(apostrophe) = find_from(&chars, '\'', pos + 1) {
            let special: String = chars[pos + 1..apostrophe].iter().collect();
            let replacement: Vec<char> = get_variable(&special).chars().collect();
            chars.splice(pos - 1..apostrophe + 1, replacement);
        }
        pos -= 1;
    }
    chars.into_iter().collect()
}

pub fn altium_pin_names_to_kicad(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    if let Some(rest) = text.strip_prefix('\\') && !rest.contains('\\') {
        return format!("~{{{rest}}}");
    }
    altium_property_to_kicad_string(text)
}

pub fn altium_pin_designator_to_kicad(designator: &str) -> String {
    let designator = wx_trim(designator);
    if !designator.contains(',') {
        return designator.to_string();
    }
    let cleaned: Vec<&str> = designator.split(',').map(wx_trim).filter(|token| !token.is_empty()).collect();
    match cleaned.len() {
        0 => designator.to_string(),
        1 => cleaned[0].to_string(),
        _ => format!("[{}]", cleaned.join(",")),
    }
}

