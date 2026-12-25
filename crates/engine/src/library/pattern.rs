// Port of KiCad 10.0.8 common/eda_pattern_match.cpp (the matchers, EDA_COMBINED_MATCHER, ScoreTerms) and the term type of include/lib_tree_item.h.

use std::sync::LazyLock;

use regex::Regex;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchTerm {
    pub text: String,
    pub score: i32,
    pub is_name: bool,
}

const MAX_TERM_LENGTH: usize = 1000;

impl SearchTerm {
    pub fn new(text: &str, score: i32, is_name: bool) -> SearchTerm {
        let lowered = text.to_lowercase();
        let trimmed = lowered.trim_matches(|c: char| c.is_whitespace());
        SearchTerm { text: trimmed.chars().take(MAX_TERM_LENGTH).collect(), score, is_name }
    }
}

type Found = Option<usize>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Relation {
    Lt,
    Le,
    Eq,
    Ge,
    Gt,
    Any,
}

#[derive(Debug, Clone)]
pub enum PatternMatch {
    Substring(String),
    Regex(Regex),
    Relational { key: String, relation: Relation, value: f64 },
}

static RELATIONAL_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(\w+)(<=|>=|<|=|>)([-+]?[\d.]*)(\w*)$").expect("the relational pattern is valid"));

static RELATIONAL_CANDIDATE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(\w+)[=:]([-+]?[\d.]+)(\w*)").expect("the relational candidate pattern is valid"));

const UNITS: [(&str, f64); 13] = [
    ("p", 1e-12),
    ("n", 1e-9),
    ("u", 1e-6),
    ("m", 1e-3),
    ("", 1.0),
    ("k", 1e3),
    ("meg", 1e6),
    ("g", 1e9),
    ("t", 1e12),
    ("ki", 1024.0),
    ("mi", 1048576.0),
    ("gi", 1073741824.0),
    ("ti", 1099511627776.0),
];

fn unit_factor(unit: &str) -> Option<f64> {
    UNITS.iter().find(|(name, _)| *name == unit.to_lowercase()).map(|(_, factor)| *factor)
}

impl PatternMatch {
    pub fn regex(pattern: &str) -> Option<PatternMatch> {
        let expression = if pattern.starts_with('^') && pattern.ends_with('$') {
            pattern
        } else if let Some(rest) = pattern.strip_prefix('/') {
            rest.strip_suffix('/').unwrap_or(rest)
        } else {
            return None;
        };
        Regex::new(&format!("(?s){expression}")).ok().map(PatternMatch::Regex)
    }

    pub fn wildcard(pattern: &str) -> PatternMatch {
        PatternMatch::wildcard_expression(pattern, false)
    }

    pub fn wildcard_anchored(pattern: &str) -> PatternMatch {
        PatternMatch::wildcard_expression(pattern, true)
    }

    fn wildcard_expression(pattern: &str, anchored: bool) -> PatternMatch {
        if !anchored && !pattern.contains(['?', '*']) {
            return PatternMatch::Substring(pattern.to_string());
        }
        let mut expression = String::from(if anchored { "(?s)^" } else { "(?s)" });
        let mut literal = String::new();
        for c in pattern.chars() {
            match c {
                '?' | '*' => {
                    expression.push_str(&regex::escape(&literal));
                    literal.clear();
                    expression.push_str(if c == '?' { "." } else { ".*" });
                }
                other => literal.push(other),
            }
        }
        expression.push_str(&regex::escape(&literal));
        if anchored {
            expression.push('$');
        }
        PatternMatch::Regex(Regex::new(&expression).expect("an escaped wildcard pattern is a valid expression"))
    }

    pub fn relational(pattern: &str) -> Option<PatternMatch> {
        let captures = RELATIONAL_PATTERN.captures(pattern)?;
        let key = captures[1].to_lowercase();
        let (value_text, unit) = (&captures[3], &captures[4]);
        let (relation, value) = if value_text.is_empty() {
            (Relation::Any, 0.0)
        } else {
            let relation = match &captures[2] {
                "<" => Relation::Lt,
                "<=" => Relation::Le,
                "=" => Relation::Eq,
                ">=" => Relation::Ge,
                _ => Relation::Gt,
            };
            (relation, value_text.parse::<f64>().ok()?)
        };
        Some(PatternMatch::Relational { key, relation, value: value * unit_factor(unit)? })
    }

    pub fn find(&self, candidate: &str) -> Found {
        match self {
            PatternMatch::Substring(pattern) => candidate.find(pattern.as_str()),
            PatternMatch::Regex(regex) => regex.find(candidate).map(|found| found.start()),
            PatternMatch::Relational { key, relation, value } => {
                let mut offset = 0;
                for token in candidate.split([' ', '\t', '\r', '\n']).filter(|token| !token.is_empty()) {
                    let start = candidate[offset..].find(token).map_or(offset, |at| offset + at);
                    if let Some(found) = find_one(key, *relation, *value, token) {
                        return Some(start + found);
                    }
                    offset = start + token.len();
                }
                None
            }
        }
    }
}

fn find_one(key: &str, relation: Relation, value: f64, token: &str) -> Found {
    let captures = RELATIONAL_CANDIDATE.captures(token)?;
    let start = captures.get(0).map(|whole| whole.start())?;
    if captures[1].to_lowercase() != key {
        return None;
    }
    let mut parsed: f64 = captures[2].parse().ok()?;
    if let Some(factor) = unit_factor(&captures[3]) {
        parsed *= factor;
    }
    let matches = match relation {
        Relation::Lt => parsed < value,
        Relation::Le => parsed <= value,
        Relation::Eq => parsed == value,
        Relation::Ge => parsed >= value,
        Relation::Gt => parsed > value,
        Relation::Any => true,
    };
    matches.then_some(start)
}

#[derive(Debug, Clone)]
pub struct CombinedMatcher {
    pattern: String,
    matchers: Vec<PatternMatch>,
}

impl CombinedMatcher {
    pub fn of(pattern: &str, matchers: Vec<PatternMatch>) -> CombinedMatcher {
        CombinedMatcher { pattern: pattern.to_string(), matchers }
    }

    pub fn new(pattern: &str) -> CombinedMatcher {
        let mut matchers = Vec::new();
        matchers.extend(PatternMatch::regex(pattern));
        let wildcard = PatternMatch::wildcard(pattern);
        let wildcard_is_substring = matches!(wildcard, PatternMatch::Substring(_));
        matchers.push(wildcard);
        matchers.extend(PatternMatch::relational(pattern));
        if !wildcard_is_substring {
            matchers.push(PatternMatch::Substring(pattern.to_string()));
        }
        CombinedMatcher::of(pattern, matchers)
    }

    pub fn for_signal(pattern: &str) -> CombinedMatcher {
        let mut matchers = Vec::new();
        matchers.extend(PatternMatch::regex(pattern));
        matchers.push(PatternMatch::wildcard(pattern));
        matchers.push(PatternMatch::Substring(pattern.to_string()));
        CombinedMatcher::of(pattern, matchers)
    }

    pub fn pattern(&self) -> &str {
        &self.pattern
    }

    pub fn find(&self, candidate: &str) -> Found {
        self.matchers.iter().filter_map(|matcher| matcher.find(candidate)).min()
    }

    pub fn score_terms(&self, terms: &[SearchTerm]) -> (i32, bool) {
        let mut score = 0;
        let mut exact = false;
        for term in terms {
            if self.pattern == term.text {
                score += 8 * term.score;
                exact |= term.is_name;
            } else if let Some(position) = self.find(&term.text) {
                score += if position == 0 { 2 * term.score } else { term.score };
            }
        }
        (score, exact)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn terms(nickname: &str, name: &str, keywords: &str, description: &str) -> Vec<SearchTerm> {
        let mut terms = vec![
            SearchTerm::new(nickname, 4, false),
            SearchTerm::new(name, 8, true),
            SearchTerm::new(&format!("{nickname}:{name}"), 16, true),
        ];
        terms.extend(keywords.split_whitespace().map(|word| SearchTerm::new(word, 4, false)));
        terms.push(SearchTerm::new(keywords, 1, false));
        terms.push(SearchTerm::new(description, 1, false));
        terms
    }

    #[test]
    fn the_signal_context_has_regex_wildcard_and_substring_and_no_relational_matcher() {
        assert_eq!(CombinedMatcher::for_signal("V(*").find("V(OUT)"), Some(0));
        assert_eq!(CombinedMatcher::for_signal("OUT").find("V(OUT)"), Some(2));
        assert_eq!(CombinedMatcher::for_signal("^V[(].*$").find("V(OUT)"), Some(0));
        assert_eq!(CombinedMatcher::for_signal("I(*").find("V(OUT)"), None);
        assert_eq!(CombinedMatcher::for_signal("R>5k").find("R=6k"), None, "a relational pattern is a plain substring");
        assert_eq!(CombinedMatcher::new("R>5k").find("R=6k"), Some(0));
    }

    #[test]
    fn wildcards_match_inside_and_anchored() {
        let inside = PatternMatch::wildcard("0?03*");
        assert_eq!(inside.find("c_0603_1608metric"), Some(2));
        assert_eq!(inside.find("c_0805"), None);
        let anchored = PatternMatch::wildcard_anchored("r_*");
        assert!(anchored.find("r_0603_1608metric").is_some());
        assert!(anchored.find("c_r_0603").is_none());
    }

    #[test]
    fn regular_expressions_must_be_explicit() {
        assert!(PatternMatch::regex(r"r_\d+").is_none());
        assert_eq!(PatternMatch::regex(r"/^r_\d+/").unwrap().find("r_0603"), Some(0));
        assert_eq!(PatternMatch::regex("^r_.*m$").unwrap().find("r_0603_1608m"), Some(0));
        assert!(PatternMatch::regex("/(/").is_none());
    }

    #[test]
    fn relations_compare_values_with_units() {
        let below = PatternMatch::relational("res<10k").unwrap();
        assert!(below.find("a resistor res=4.7k 0603").is_some());
        assert!(below.find("res=47k").is_none());
        assert!(below.find("cap=1n").is_none());
        let at_least = PatternMatch::relational("cap>=100n").unwrap();
        assert!(at_least.find("cap=1u").is_some());
        assert!(at_least.find("cap:10n").is_none());
        assert!(PatternMatch::relational("res<10x").is_none());
        assert!(PatternMatch::relational("resistor").is_none());
        assert!(PatternMatch::relational("res<").unwrap().find("res=5").is_some());
    }

    #[test]
    fn a_term_equal_to_the_pattern_scores_eight_times() {
        let matcher = CombinedMatcher::new("r");
        let (score, exact) = matcher.score_terms(&terms("Device", "R", "R res resistor", "Resistor"));
        assert_eq!((score, exact), (64 + 16 + 32 + 8 + 8 + 2 + 2, true));
    }

    #[test]
    fn a_match_at_the_start_counts_double() {
        let matcher = CombinedMatcher::new("usb");
        let (score, exact) = matcher.score_terms(&terms("Connector", "USB_C_Receptacle", "usb type-c", "USB 3.1"));
        assert!(!exact);
        assert_eq!(score, 2 * 8 + 16 + 8 * 4 + 2 + 2);
    }

    #[test]
    fn terms_are_lower_case_trimmed_and_cut() {
        let term = SearchTerm::new("  STM32F103  ", 4, false);
        assert_eq!(term.text, "stm32f103");
        assert_eq!(SearchTerm::new(&"a".repeat(1500), 1, false).text.len(), 1000);
    }
}
