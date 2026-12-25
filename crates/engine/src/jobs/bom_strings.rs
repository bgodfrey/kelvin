// Port of KiCad 10.0.8 common/string_utils.cpp (ValueStringCompare, SplitString, ApplyModifier, convertSeparators).

use std::cmp::Ordering;

use crate::font::strings::unescape_string;

pub fn cmp_no_case(a: &str, b: &str) -> Ordering {
    crate::ctext::cmp_no_case(a, b)
}

fn old_school_scaler(c: char) -> bool {
    matches!(c, 'p' | 'n' | 'µ' | 'μ' | 'u' | 'm' | 'L' | 'R' | 'F' | 'k' | 'K' | 'M' | 'G' | 'T')
}

fn is_digit(c: char) -> bool {
    c.is_ascii_digit()
}

pub fn split_string(to_split: &str) -> (String, String, String) {
    let chars: Vec<char> = to_split.chars().collect();
    let (mut beginning, mut digits, mut end) = (String::new(), String::new(), String::new());
    if chars.is_empty() {
        return (beginning, digits, end);
    }
    let Some(last_digit) = chars.iter().rposition(|&c| is_digit(c)) else {
        return (to_split.to_string(), digits, end);
    };
    end = chars[last_digit + 1..].iter().collect();
    let position = last_digit + 1;
    let mut infix: Option<char> = None;
    let mut ii = last_digit as isize;
    while ii >= 0 {
        let c = chars[ii as usize];
        if is_digit(c) {
        } else if infix.is_none() && old_school_scaler(c) {
            infix = Some(c);
        } else if c == '.' || c == ',' {
        } else {
            break;
        }
        ii -= 1;
    }
    if ii < 0 {
        digits = chars[..position].iter().collect();
    } else {
        let at = ii as usize + 1;
        digits = chars[at..position].iter().collect();
        beginning = chars[..at].iter().collect();
    }
    if let Some(infix) = infix {
        digits = digits.replace(infix, ".");
        end.insert(0, infix);
    }
    (beginning, digits, end)
}

pub fn apply_modifier(value: &mut f64, text: &str) -> bool {
    const MODIFIERS: &str = "afpnuµμmLRFkKMGTPE";
    let Some(first) = text.chars().next() else { return false };
    let (modifier, units) = if MODIFIERS.contains(first) { (first, &text[first.len_utf8()..]) } else { (' ', text) };
    let units = units.trim_end_matches([' ', '\t', '\n', '\r']);
    if !units.is_empty() && !["f", "hz", "w", "v", "a", "h"].iter().any(|unit| units.to_lowercase() == *unit) {
        return false;
    }
    match modifier {
        'a' => *value *= 1.0e-18,
        'f' => *value *= 1.0e-15,
        'p' => *value *= 1.0e-12,
        'n' => *value *= 1.0e-9,
        'u' | 'µ' | 'μ' => *value *= 1.0e-6,
        'm' | 'L' => *value *= 1.0e-3,
        'k' | 'K' => *value *= 1.0e3,
        'M' => *value *= 1.0e6,
        'G' => *value *= 1.0e9,
        'T' => *value *= 1.0e12,
        'P' => *value *= 1.0e15,
        'E' => *value *= 1.0e18,
        _ => {}
    }
    true
}

pub fn convert_separators(value: &mut String) -> bool {
    let chars: Vec<char> = value.chars().filter(|&c| c != ' ').collect();
    let mut ambiguous = '?';
    let mut thousands = '?';
    let mut thousands_found = false;
    let mut decimal = '?';
    let mut decimal_found = false;
    let mut digits = 0;
    for ii in (0..chars.len()).rev() {
        let c = chars[ii];
        if c.is_ascii_digit() {
            digits += 1;
        } else if c == '.' || c == ',' {
            if decimal != '?' || thousands != '?' {
                if c == decimal {
                    if thousands_found || decimal_found {
                        return false;
                    }
                    decimal_found = true;
                } else if c == thousands {
                    if digits != 3 {
                        return false;
                    }
                    thousands_found = true;
                }
            } else if ambiguous != '?' {
                if c == ambiguous {
                    thousands = ambiguous;
                    thousands_found = true;
                    decimal = if c == '.' { ',' } else { '.' };
                } else {
                    decimal = ambiguous;
                    decimal_found = true;
                    thousands = c;
                    thousands_found = true;
                }
            } else if (ii == 1 && chars[0] == '0') || digits != 3 {
                decimal = c;
                decimal_found = true;
                thousands = if c == '.' { ',' } else { '.' };
            } else {
                ambiguous = c;
            }
            digits = 0;
        } else {
            digits = 0;
        }
    }
    if decimal == '?' && thousands == '?' {
        decimal = '.';
        thousands = ',';
    }
    *value = chars.iter().filter(|&&c| c != thousands).map(|&c| if c == decimal { '.' } else { c }).collect();
    true
}

fn to_c_double(text: &str) -> f64 {
    text.parse().unwrap_or(0.0)
}

pub fn value_string_compare(first: &str, second: &str) -> i32 {
    let (first_beginning, mut first_middle, first_end) = split_string(&unescape_string(first));
    let (second_beginning, mut second_middle, second_end) = split_string(&unescape_string(second));
    match cmp_no_case(&first_beginning, &second_beginning) {
        Ordering::Greater => return 1,
        Ordering::Less => return -1,
        Ordering::Equal => {}
    }
    convert_separators(&mut first_middle);
    convert_separators(&mut second_middle);
    let mut first_number = to_c_double(&first_middle);
    let mut second_number = to_c_double(&second_middle);
    let mut ending_is_modifier = false;
    ending_is_modifier |= apply_modifier(&mut first_number, &first_end);
    ending_is_modifier |= apply_modifier(&mut second_number, &second_end);
    if first_number > second_number {
        1
    } else if first_number < second_number {
        -1
    } else if !ending_is_modifier {
        cmp_no_case(&first_end, &second_end) as i32
    } else {
        0
    }
}
