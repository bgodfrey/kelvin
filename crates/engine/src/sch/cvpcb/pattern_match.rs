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
    } else if let Some(rest) = pattern.strip_prefix('/') {
        rest.strip_suffix('/').unwrap_or(rest)
    } else {
        return None;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::pattern::SearchTerm;

    #[test]
    fn anchored_wildcard_matches_the_whole_name() {
        assert!(WildcardAnchored::new("r_*").find("r_0805_2012metric"));
        assert!(!WildcardAnchored::new("r_").find("r_0805"));
        assert!(WildcardAnchored::new("c?").find("c1"));
    }

    #[test]
    fn combined_matcher_scores_like_the_library_search() {
        let terms = [SearchTerm::new("R_0805", 8, true), SearchTerm::new("Resistor_SMD:R_0805", 16, true), SearchTerm::new("chip resistor", 1, false)];
        assert_eq!(library_item_matcher("r_0805").score_terms(&terms).0, 8 * 8 + 16);
        assert_eq!(library_item_matcher("0805").score_terms(&terms).0, 8 + 16);
        assert_eq!(library_item_matcher("capacitor").score_terms(&terms).0, 0);
    }
}
