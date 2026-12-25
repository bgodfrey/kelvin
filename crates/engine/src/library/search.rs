// Port of KiCad 10.0.8 common/lib_tree_model.cpp (LIB_TREE_NODE_ITEM::UpdateScore, LIB_TREE_NODE::Compare),
// common/lib_tree_model_adapter.cpp (UpdateSearchString) and common/footprint_filter.cpp with the footprint filter of pcbnew/pcbnew.cpp.

use std::cmp::Ordering;

use serde::Serialize;

use crate::sch::lib_symbol::str_num_cmp_ignore_case;

use super::pattern::{CombinedMatcher, PatternMatch, SearchTerm};
use super::tables::LibraryRow;
use super::{LibraryError, LibraryKind, LibraryManager};

const MAX_TERMS: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SearchHit {
    pub lib_id: String,
    pub library: String,
    pub name: String,
    pub description: String,
    pub keywords: String,
    pub score: i32,
    pub exact: bool,
    #[serde(skip)]
    pub unit: i32,
    pub pins: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SearchResult {
    pub total: usize,
    pub hits: Vec<SearchHit>,
    pub problems: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FootprintFilter {
    pub patterns: Vec<String>,
    pub pin_count: usize,
}

impl FootprintFilter {
    pub fn for_symbol(manager: &LibraryManager, lib_id: &str) -> Result<FootprintFilter, LibraryError> {
        let (nickname, name) = super::split_lib_id(lib_id)?;
        let library = manager.symbol_library(nickname)?;
        let info = library
            .infos
            .iter()
            .find(|info| info.name == name)
            .ok_or_else(|| LibraryError::NoSuchItem { library: nickname.to_string(), name: name.to_string() })?;
        Ok(FootprintFilter { patterns: info.footprint_filters.clone(), pin_count: info.pins })
    }

    fn accepts(&self, nickname: &str, name: &str, unique_pad_count: usize, matchers: &[PatternMatch]) -> bool {
        if matchers.is_empty() && self.pin_count == 0 {
            return false;
        }
        if self.pin_count > 0 && unique_pad_count != self.pin_count {
            return false;
        }
        if matchers.is_empty() {
            return true;
        }
        let name = name.to_lowercase();
        let qualified = format!("{}:{name}", nickname.to_lowercase());
        matchers.iter().zip(&self.patterns).any(|(matcher, pattern)| {
            let candidate = if pattern.contains(':') { &qualified } else { &name };
            matcher.find(candidate).is_some()
        })
    }

    fn matchers(&self) -> Vec<PatternMatch> {
        self.patterns.iter().map(|pattern| PatternMatch::wildcard_anchored(&pattern.to_lowercase())).collect()
    }
}

struct Scored {
    hit: SearchHit,
    library_order: usize,
}

fn compare(a: &Scored, b: &Scored) -> Ordering {
    b.hit
        .exact
        .cmp(&a.hit.exact)
        .then(b.hit.score.cmp(&a.hit.score))
        .then_with(|| str_num_cmp_ignore_case(&a.hit.name, &b.hit.name))
        .then(a.library_order.cmp(&b.library_order))
}

pub fn search(
    manager: &LibraryManager,
    kind: LibraryKind,
    text: &str,
    limit: usize,
    filter: Option<&FootprintFilter>,
) -> SearchResult {
    search_in(manager, kind, text, 0, limit, filter, None)
}

pub(crate) fn search_in(
    manager: &LibraryManager,
    kind: LibraryKind,
    text: &str,
    offset: usize,
    limit: usize,
    filter: Option<&FootprintFilter>,
    library: Option<&str>,
) -> SearchResult {
    if let Some(nickname) = library
        && !manager.chooser_rows(kind).any(|row| row.nickname == nickname)
    {
        let problems = vec![format!("No visible {} library named {nickname:?}. Check the library nickname and kind.", kind.name())];
        return SearchResult { total: 0, hits: Vec::new(), problems };
    }
    let words: Vec<String> = text.split_whitespace().take(MAX_TERMS).map(str::to_lowercase).collect();
    let matchers: Vec<CombinedMatcher> = words.iter().map(|word| CombinedMatcher::new(word)).collect();
    let filter_matchers = filter.map(FootprintFilter::matchers).unwrap_or_default();
    let mut scored: Vec<Scored> = Vec::new();
    let mut problems = Vec::new();
    let rows: Vec<(usize, &LibraryRow)> = manager.chooser_rows(kind).enumerate().filter(|(_, row)| library.is_none_or(|name| row.nickname == name)).collect();
    let listings = manager.listings(kind, &rows.iter().map(|(_, row)| *row).collect::<Vec<_>>());
    for ((library_order, row), listing) in rows.into_iter().zip(listings) {
        match listing {
            Ok(listing) => listing.each(|name, description, keywords, terms, pad_count| {
                if let Some(filter) = filter
                    && !filter.accepts(&row.nickname, name, pad_count, &filter_matchers)
                {
                    return;
                }
                if let Some((score, exact)) = score_item(&matchers, terms) {
                    scored.push(Scored { hit: SearchHit { score, exact, ..hit(row, name, description, keywords, pad_count) }, library_order });
                }
            }),
            Err(error) => problems.push(format!("{}: {error}", row.nickname)),
        }
    }
    scored.sort_by(compare);
    let total = scored.len();
    SearchResult { total, hits: scored.into_iter().skip(offset).take(limit).map(|item| item.hit).collect(), problems }
}

struct Ranked {
    level: (u8, u8),
    name_len: usize,
    score: i32,
    exact: bool,
    library_order: usize,
    item: usize,
}

fn whole_word(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(at, found)| {
        let before = text[..at].chars().next_back().is_none_or(|c| !c.is_alphanumeric());
        let after = text[at + found.len()..].chars().next().is_none_or(|c| !c.is_alphanumeric());
        before && after
    })
}

fn word_level(word: &str, name: &str, keywords: &str, description: &str) -> u8 {
    if name == word {
        0
    } else if whole_word(name, word) {
        1
    } else if whole_word(keywords, word) {
        2
    } else if name.starts_with(word) {
        3
    } else if name.contains(word) {
        4
    } else if whole_word(description, word) {
        5
    } else {
        6
    }
}

fn level(words: &[String], terms: &[SearchTerm], keyword_count: usize) -> (u8, u8) {
    let text = |at: usize| terms.get(at).map_or("", |term| term.text.as_str());
    let (name, keywords, description) = (text(1), text(3 + keyword_count), text(4 + keyword_count));
    if words.join(" ") == name {
        return (0, 0);
    }
    words.iter().map(|word| word_level(word, name, keywords, description)).fold((0, 0), |(worst, sum), level| (worst.max(level), sum.saturating_add(level)))
}

pub fn chooser_search(manager: &LibraryManager, kind: LibraryKind, text: &str, limit: usize) -> SearchResult {
    let words: Vec<String> = text.split_whitespace().take(MAX_TERMS).map(str::to_lowercase).collect();
    let matchers: Vec<CombinedMatcher> = words.iter().map(|word| CombinedMatcher::new(word)).collect();
    let rows: Vec<&LibraryRow> = manager.chooser_rows(kind).collect();
    let symbols: Vec<Option<std::sync::Arc<super::symbol::SymbolLibrary>>> =
        if kind == LibraryKind::Symbol { rows.iter().map(|row| manager.loaded_symbol_library(&row.nickname)).collect() } else { Vec::new() };
    let footprints: Vec<Option<std::sync::Arc<super::footprint::FootprintLibrary>>> =
        if kind == LibraryKind::Footprint { rows.iter().map(|row| manager.loaded_footprint_library(&row.nickname)).collect() } else { Vec::new() };
    let mut found: Vec<Ranked> = Vec::new();
    let mut rank = |library_order: usize, item: usize, name: &str, keywords: &str, terms: &[SearchTerm]| {
        if let Some((score, exact)) = score_item(&matchers, terms) {
            let level = level(&words, terms, keywords.split_whitespace().count());
            found.push(Ranked { level, name_len: name.chars().count(), score, exact, library_order, item });
        }
    };
    for (library_order, library) in symbols.iter().enumerate() {
        for (item, (info, terms)) in library.iter().flat_map(|library| library.infos.iter().zip(&library.terms)).enumerate() {
            rank(library_order, item, &info.name, &info.keywords, terms);
        }
    }
    for (library_order, library) in footprints.iter().enumerate() {
        for (item, (info, terms)) in library.iter().flat_map(|library| library.infos.iter().zip(&library.terms)).enumerate() {
            rank(library_order, item, &info.name, &info.keywords, terms);
        }
    }
    let name_of = |ranked: &Ranked| match kind {
        LibraryKind::Symbol => symbols[ranked.library_order].as_ref().map_or("", |library| library.infos[ranked.item].name.as_str()),
        LibraryKind::Footprint => footprints[ranked.library_order].as_ref().map_or("", |library| library.infos[ranked.item].name.as_str()),
    };
    let order = |a: &Ranked, b: &Ranked| {
        a.level
            .cmp(&b.level)
            .then(a.name_len.cmp(&b.name_len))
            .then(b.exact.cmp(&a.exact))
            .then(b.score.cmp(&a.score))
            .then_with(|| str_num_cmp_ignore_case(name_of(a), name_of(b)))
            .then(a.library_order.cmp(&b.library_order))
            .then(a.item.cmp(&b.item))
    };
    let total = found.len();
    if found.len() > limit {
        found.select_nth_unstable_by(limit, &order);
        found.truncate(limit);
    }
    found.sort_by(&order);
    let hits = found
        .iter()
        .map(|ranked| {
            let row = rows[ranked.library_order];
            let made = match kind {
                LibraryKind::Symbol => symbols[ranked.library_order].as_ref().map(|library| {
                    let info = &library.infos[ranked.item];
                    hit(row, &info.name, &info.description, &info.keywords, info.pins)
                }),
                LibraryKind::Footprint => footprints[ranked.library_order].as_ref().map(|library| {
                    let info = &library.infos[ranked.item];
                    hit(row, &info.name, &info.description, &info.keywords, info.unique_pad_count)
                }),
            };
            made.map(|made| SearchHit { score: ranked.score, exact: ranked.exact, ..made })
        })
        .collect::<Option<Vec<_>>>()
        .unwrap_or_default();
    SearchResult { total, hits, problems: Vec::new() }
}

fn hit(row: &LibraryRow, name: &str, description: &str, keywords: &str, pins: usize) -> SearchHit {
    SearchHit {
        lib_id: format!("{}:{name}", row.nickname),
        library: row.nickname.clone(),
        name: name.to_string(),
        description: description.to_string(),
        keywords: keywords.to_string(),
        score: 0,
        exact: false, unit: 0,
        pins,
    }
}

fn score_item(matchers: &[CombinedMatcher], terms: &[SearchTerm]) -> Option<(i32, bool)> {
    let (mut total, mut exact) = (1, false);
    for matcher in matchers {
        let (score, word_exact) = matcher.score_terms(terms);
        if score == 0 {
            return None;
        }
        total += score;
        exact |= word_exact;
    }
    Some((total, exact))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_letter_search_matches_device_name_over_keyword_collision() {
        let items = [
            ("Device", "R", "R res resistor", "Resistor"),
            ("Device", "L", "inductor choke coil reactor magnetic", "Inductor"),
            ("Device", "C", "cap capacitor", "Unpolarized capacitor"),
            ("Device", "D", "diode", "Diode"),
            ("Potentiometer_Digital", "AD5293", "R POT", "Digital potentiometer 1024 pos (SPI), TSSOP-14"),
            (
                "Interface_USB",
                "AP33771",
                "USB Type C PD Sink Converter Controller CMOS Clock capacitor charger coupled",
                "USB Type-C PD Sink Controller, QFN-24",
            ),
            ("74xGxx", "74AUC1G74", "Single D Flip-Flop D CMOS", "Single D Flip-Flop, Low-Voltage CMOS"),
        ];
        for letter in ["r", "l", "c", "d"] {
            let matchers = [CombinedMatcher::new(letter)];
            let mut scored: Vec<Scored> = Vec::new();
            for (order, (library, name, keywords, description)) in items.iter().enumerate() {
                let mut terms = vec![
                    SearchTerm::new(library, 4, false),
                    SearchTerm::new(name, 8, true),
                    SearchTerm::new(&format!("{library}:{name}"), 16, true),
                ];
                terms.extend(keywords.split_whitespace().map(|word| SearchTerm::new(word, 4, false)));
                terms.push(SearchTerm::new(keywords, 1, false));
                terms.push(SearchTerm::new(description, 1, false));
                if let Some((score, exact)) = score_item(&matchers, &terms) {
                    let hit = SearchHit {
                        lib_id: format!("{library}:{name}"),
                        library: library.to_string(),
                        name: name.to_string(),
                        description: String::new(),
                        keywords: String::new(),
                        score,
                        exact,
                        unit: 0,
                        pins: 0,
                    };
                    scored.push(Scored { hit, library_order: order });
                }
            }
            scored.sort_by(compare);
            let top = &scored[0].hit;
            assert_eq!(top.lib_id, format!("Device:{}", letter.to_uppercase()), "search letter {letter:?}");
            assert!(top.exact);
        }
    }

    #[test]
    fn footprint_filters_use_the_name_and_the_pin_count() {
        let filter = FootprintFilter { patterns: vec!["R_*".to_string(), "Resistor_SMD:C_*".to_string()], pin_count: 2 };
        let matchers = filter.matchers();
        assert!(filter.accepts("Resistor_SMD", "R_0603_1608Metric", 2, &matchers));
        assert!(!filter.accepts("Resistor_SMD", "R_0603_1608Metric", 3, &matchers));
        assert!(filter.accepts("Resistor_SMD", "C_0603", 2, &matchers));
        assert!(!filter.accepts("Capacitor_SMD", "C_0603", 2, &matchers));
        assert!(!FootprintFilter { patterns: vec![], pin_count: 0 }.accepts("L", "n", 2, &[]));
        assert!(FootprintFilter { patterns: vec![], pin_count: 2 }.accepts("L", "n", 2, &[]));
    }
}
