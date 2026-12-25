// Port of KiCad 10.0.8 common/increment.cpp (STRING_INCREMENTER without SetSkipIOSQXZ, as the drawing sheet and the schematic editor use it).

#[derive(Clone, Copy, PartialEq)]
enum Part {
    Integer,
    Alphabetic,
    Skip,
}

fn trailing_run(text: &[u8]) -> (usize, Part) {
    let last = *text.last().expect("callers pass a non-empty string");
    let run = |matches: fn(u8) -> bool| text.iter().rev().take_while(|byte| matches(**byte)).count();
    if last.is_ascii_digit() {
        (run(|b| b.is_ascii_digit()), Part::Integer)
    } else if last.is_ascii_lowercase() {
        (run(|b| b.is_ascii_lowercase()), Part::Alphabetic)
    } else if last.is_ascii_uppercase() {
        (run(|b| b.is_ascii_uppercase()), Part::Alphabetic)
    } else {
        (run(|b| !b.is_ascii_alphanumeric()), Part::Skip)
    }
}

const ALPHABET: &[u8; 26] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ";

fn index_from_alphabetic(text: &str) -> i64 {
    let last = text.len() - 1;
    text.bytes()
        .enumerate()
        .map(|(i, byte)| {
            let digit = i64::from(byte - b'A') + i64::from(i != last);
            digit * 26_i64.pow((last - i) as u32)
        })
        .sum()
}

fn alphabetic_from_index(mut n: i64) -> Option<String> {
    let mut digits = Vec::new();
    let mut first_round = true;
    loop {
        let mut digit = n % 26;
        if !first_round {
            digit -= 1;
        }
        digits.push(*ALPHABET.get(usize::try_from(digit).ok()?)?);
        n /= 26;
        first_round = false;
        if n == 0 {
            break;
        }
    }
    digits.reverse();
    String::from_utf8(digits).ok()
}

fn increment_part(part: &str, kind: Part, delta: i32) -> Option<String> {
    match kind {
        Part::Integer => {
            let number = part.parse::<i64>().ok()?.checked_add(i64::from(delta))?;
            if number < 0 {
                return None;
            }
            let digits = number.to_string();
            let padded = part.starts_with('0') && digits.len() < part.len();
            Some(if padded { format!("{digits:0>width$}", width = part.len()) } else { digits })
        }
        Part::Alphabetic => {
            let upper = part.to_ascii_uppercase();
            let next = alphabetic_from_index(index_from_alphabetic(&upper) + i64::from(delta))?;
            Some(if part == upper { next } else { next.to_ascii_lowercase() })
        }
        Part::Skip => None,
    }
}

pub fn increment_string(text: &str, delta: i32, right_index: usize) -> Option<String> {
    let bytes = text.as_bytes();
    let mut end = bytes.len();
    let mut parts = Vec::new();
    let mut good_parts = 0;
    while good_parts <= right_index && end > 0 {
        let (length, kind) = trailing_run(&bytes[..end]);
        let start = end - length;
        parts.push((start..end, kind));
        if kind != Part::Skip {
            good_parts += 1;
        }
        end = start;
    }
    if good_parts <= right_index {
        return None;
    }
    let (range, kind) = parts.pop().expect("the last part is a good part");
    let part = std::str::from_utf8(&bytes[range]).expect("digits and letters are ASCII");
    let stepped = increment_part(part, kind, delta)?;
    let mut result = bytes[..end].to_vec();
    result.extend_from_slice(stepped.as_bytes());
    for (range, _) in parts.iter().rev() {
        result.extend_from_slice(&bytes[range.clone()]);
    }
    String::from_utf8(result).ok()
}

#[cfg(test)]
mod tests {
    use super::increment_string;

        #[test]
    fn drawing_increment() {
        let cases: &[(&str, fn())] = &[
            ("matches_the_kicad_cases_that_use_the_drawing_sheet_settings", || {
        let cases = [
            ("", 1, None),
            ("1", 1, Some("2")),
            ("1", 9, Some("10")),
            ("2", -1, Some("1")),
            ("10", -1, Some("9")),
            ("0", -1, None),
            ("01", 1, Some("02")),
            ("A", 1, Some("B")),
            ("E", -1, Some("D")),
            ("H", 1, Some("I")),
            ("I", 1, Some("J")),
            ("I", -1, Some("H")),
            ("Z", 1, Some("AA")),
            ("A-1", 1, Some("A-2")),
            ("A12", 1, Some("A13")),
            ("A12", -1, Some("A11")),
            ("010", -1, Some("009")),
            ("01", 1000, Some("1001")),
            ("z", 2, Some("ab")),
            ("AZ", 1, Some("BA")),
            ("Row C-", 1, Some("Row D-")),
            ("---", 1, None),
            ("1\u{3042}", 1, Some("2\u{3042}")),
            ("\u{3042}1", 1, Some("\u{3042}2")),
            ("\u{ff11}", 1, None),
            ("A-\u{ff11}", 1, Some("B-\u{ff11}")),
        ];
        for (input, delta, expected) in cases {
            assert_eq!(increment_string(input, delta, 0).as_deref(), expected, "{input:?} {delta}");
        }
    }),
            ("steps_the_part_that_the_index_names", || {
        let cases = [
            ("", 1, 1, None),
            ("", -1, 1, None),
            ("1", 1, 1, None),
            ("A-1", 1, 1, Some("B-1")),
            ("A12", 1, 1, Some("B12")),
            ("A12", -1, 1, None),
            ("1", 1, usize::MAX, None),
        ];
        for (input, delta, index, expected) in cases {
            assert_eq!(increment_string(input, delta, index).as_deref(), expected, "{input:?} {delta} {index}");
        }
    }),
        ];
        crate::test_ref::run_cases(&cases);
    }

}
