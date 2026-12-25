use std::sync::OnceLock;

use regex::Regex;

const TABLE: &str = include_str!("jlc_rotations.csv");

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Correction {
    pub rotation: f64,
    pub offset: (f64, f64),
}

struct Entry {
    matcher: Matcher,
    correction: Correction,
}

enum Matcher {
    Plain(Regex),
    NotFollowedBy { before: Regex, refused: Regex, after: Regex },
}

fn closing(pattern: &str, open: usize) -> Option<usize> {
    let (mut depth, mut escaped, mut class) = (0usize, false, false);
    for (at, c) in pattern.char_indices().skip_while(|(at, _)| *at < open) {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            ']' if class => class = false,
            _ if class => {}
            '[' => class = true,
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(at);
                }
            }
            _ => {}
        }
    }
    None
}

impl Matcher {
    fn new(pattern: &str) -> Option<Matcher> {
        let Some(start) = pattern.find("(?!") else { return Some(Matcher::Plain(Regex::new(pattern).ok()?)) };
        let end = closing(pattern, start)?;
        let anchored = |part: &str| Regex::new(&format!("^(?:{part})")).ok();
        Some(Matcher::NotFollowedBy { before: Regex::new(&format!("(?:{})$", &pattern[..start])).ok()?, refused: anchored(&pattern[start + 3..end])?, after: anchored(&pattern[end + 1..])? })
    }

    fn matches(&self, text: &str) -> bool {
        match self {
            Matcher::Plain(regex) => regex.is_match(text),
            Matcher::NotFollowedBy { before, refused, after } => text.char_indices().map(|(at, _)| at).chain([text.len()]).any(|at| {
                let rest = &text[at..];
                before.is_match(&text[..at]) && !refused.is_match(rest) && after.is_match(rest)
            }),
        }
    }
}

fn entries() -> &'static [Entry] {
    static ENTRIES: OnceLock<Vec<Entry>> = OnceLock::new();
    ENTRIES.get_or_init(|| {
        TABLE
            .lines()
            .filter(|line| !line.starts_with('#'))
            .skip(1)
            .map(|line| {
                let (pattern, numbers) = line.trim().strip_prefix('"').and_then(|rest| rest.split_once('"')).expect("each row of the table starts with a quoted pattern");
                let mut numbers = numbers.split(',').skip(1).map(|cell| cell.trim().parse::<f64>().unwrap_or(0.0));
                let mut next = || numbers.next().unwrap_or(0.0);
                let correction = Correction { rotation: next(), offset: (next(), next()) };
                Entry { matcher: Matcher::new(pattern).expect("each pattern of the table compiles"), correction }
            })
            .collect()
    })
}

pub fn matched(footprint: &str, library: &str) -> bool {
    let find = |text: &str| entries().iter().any(|entry| entry.matcher.matches(text));
    find(footprint) || (!library.is_empty() && find(library))
}

pub fn lookup(footprint: &str, library: &str) -> Option<Correction> {
    let find = |text: &str| entries().iter().find(|entry| entry.matcher.matches(text)).map(|entry| entry.correction);
    find(footprint).or_else(|| (!library.is_empty()).then(|| find(library)).flatten())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_community_table_corrects_common_packages() {
        let rotation = |name: &str| lookup(name, "").map(|c| c.rotation);
        assert_eq!(rotation("SOT-23"), Some(180.0));
        assert_eq!(rotation("SOIC-8_3.9x4.9mm_P1.27mm"), Some(270.0));
        assert_eq!(rotation("QFN-32-1EP_5x5mm_P0.5mm"), Some(90.0));
        assert_eq!(rotation("CP_Elec_6.3x7.7"), Some(180.0));
        assert_eq!(rotation("SOP-18_7.5x11.6mm"), Some(0.0));
        assert_eq!(rotation("SOP-8_3.9x4.9mm"), Some(270.0));
        assert_eq!(rotation("R_0402_1005Metric"), None);
    }
}
