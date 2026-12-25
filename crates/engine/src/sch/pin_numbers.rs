// Port of KiCad 10.0.8 common/pin_numbers.cpp (PIN_NUMBERS::getNextSymbol, Compare, GetSummary, GetDuplicates) and common/pin_numbers.h (insert).

fn next_symbol(chars: &[char], cursor: &mut usize) -> String {
    let Some(&first) = chars.get(*cursor) else { return String::new() };
    let begin = *cursor;
    let signed_number = (first == '+' || first == '-') && chars.get(*cursor + 1).is_some_and(char::is_ascii_digit);
    if first.is_ascii_digit() || signed_number {
        *cursor += 1;
        while chars.get(*cursor).is_some_and(|c| c.is_ascii_digit() || matches!(c, 'v' | 'V' | '.')) {
            *cursor += 1;
        }
    } else {
        *cursor += 1;
        while chars.get(*cursor).is_some_and(|c| !c.is_ascii_digit()) {
            *cursor += 1;
        }
    }
    chars[begin..*cursor].iter().collect()
}

fn value(symbol: &str) -> f64 {
    symbol.replacen(['v', 'V'], ".", 1).parse().unwrap_or(0.0)
}

pub fn compare(lhs: &str, rhs: &str) -> i32 {
    let (lhs, rhs): (Vec<char>, Vec<char>) = (lhs.chars().collect(), rhs.chars().collect());
    let (mut cursor1, mut cursor2) = (0, 0);
    loop {
        let symbol1 = next_symbol(&lhs, &mut cursor1);
        let symbol2 = next_symbol(&rhs, &mut cursor2);
        match (symbol1.is_empty(), symbol2.is_empty()) {
            (true, true) => return 0,
            (true, false) => return -2,
            (false, true) => return 2,
            _ => {}
        }
        let numeric1 = symbol1.contains(|c: char| c.is_ascii_digit());
        let numeric2 = symbol2.contains(|c: char| c.is_ascii_digit());
        match (numeric1, numeric2) {
            (true, true) => {
                let (val1, val2) = (value(&symbol1), value(&symbol2));
                if val1 < val2 {
                    return if val1 == val2 - 1.0 { -1 } else { -2 };
                }
                if val1 > val2 {
                    return if val1 == val2 + 1.0 { 1 } else { 2 };
                }
            }
            (true, false) => return -2,
            (false, true) => return 2,
            (false, false) => match symbol1.cmp(&symbol2) {
                std::cmp::Ordering::Less => return -1,
                std::cmp::Ordering::Greater => return 1,
                std::cmp::Ordering::Equal => {}
            },
        }
    }
}

#[derive(Debug, Default)]
pub struct PinNumbers {
    pins: Vec<String>,
    duplicate_pins: std::collections::BTreeSet<String>,
}

impl PinNumbers {
    pub fn insert(&mut self, number: &str) {
        match self.pins.binary_search_by(|known| compare(known, number).cmp(&0)) {
            Ok(_) => {
                self.duplicate_pins.insert(number.to_string());
            }
            Err(at) => self.pins.insert(at, number.to_string()),
        }
    }

    pub fn get_summary(&self) -> String {
        let mut summary = String::new();
        let mut at = 0;
        while at < self.pins.len() {
            let begin_of_range = at;
            while at + 1 < self.pins.len() && compare(&self.pins[at], &self.pins[at + 1]) == -1 {
                at += 1;
            }
            summary.push_str(&self.pins[begin_of_range]);
            if begin_of_range != at {
                summary.push('-');
                summary.push_str(&self.pins[at]);
            }
            at += 1;
            if at < self.pins.len() {
                summary.push(',');
            }
        }
        summary
    }

    pub fn get_duplicates(&self) -> String {
        if self.duplicate_pins.is_empty() { "none".to_string() } else { self.duplicate_pins.iter().cloned().collect::<Vec<_>>().join(",") }
    }
}

#[cfg(test)]
mod tests {
    use super::PinNumbers;

    #[test]
    fn the_summary_joins_adjacent_numbers_into_ranges_and_the_duplicates_list_repeats() {
        let mut numbers = PinNumbers::default();
        for number in ["5", "1", "A2", "3", "2", "A1", "3", "10", "1v8", "1v8"] {
            numbers.insert(number);
        }
        assert_eq!(numbers.get_summary(), "1,1v8,2-3,5,10,A1-A2");
        assert_eq!(numbers.get_duplicates(), "1v8,3");
        assert_eq!(PinNumbers::default().get_duplicates(), "none");
    }

}
