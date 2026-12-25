// Port of KiCad 10.0.8 common/eda_pattern_match.cpp: the anchored wildcard matcher and EDA_COMBINED_MATCHER with CTX_LIBITEM.

use regex::Regex;

use crate::library::pattern::{CombinedMatcher, PatternMatch};

const TO_REPLACE: &str = ".*+?^${}()|[]/\\";

fn wildcard_regex(pattern: &str, anchored: bool) -> String {
    let mut regex = String::new();
    if anchored {
        regex.push('^');
    }
    for c in pattern.chars() {
        match c {
            '?' => regex.push('.'),
            '*' => regex.push_str(".*"),
            '/' => regex.push('/'),
            c if TO_REPLACE.contains(c) => {
                regex.push('\\');
                regex.push(c);
            }
            c => regex.push(c),
        }
    }
    if anchored {
        regex.push('$');
    }
    regex
}

pub struct WildcardAnchored {
    pattern: String,
    regex: Option<Regex>,
}

impl WildcardAnchored {
    pub fn new(pattern: &str) -> WildcardAnchored {
        WildcardAnchored { pattern: pattern.to_string(), regex: Regex::new(&wildcard_regex(pattern, true)).ok() }
    }

    pub fn pattern(&self) -> &str {
        &self.pattern
    }

    pub fn find(&self, candidate: &str) -> bool {
        match &self.regex {
            Some(regex) => regex.is_match(candidate),
            None => candidate.contains(&self.pattern),
        }
    }
}

fn regex(pattern: &str) -> Option<Regex> {
    let source = if pattern.starts_with('^') && pattern.ends_with('$') {
        pattern
    } else {
        let rest = pattern.strip_prefix('/')?;
        rest.strip_suffix('/').unwrap_or(rest)
    };
    Regex::new(source).ok()
}

pub fn library_item_matcher(pattern: &str) -> CombinedMatcher {
    let matchers = [
        regex(pattern).map(PatternMatch::Regex),
        Regex::new(&wildcard_regex(pattern, false)).ok().map(PatternMatch::Regex),
        PatternMatch::relational(pattern),
        Some(PatternMatch::Substring(pattern.to_string())),
    ];
    CombinedMatcher::of(pattern, matchers.into_iter().flatten().collect())
}
