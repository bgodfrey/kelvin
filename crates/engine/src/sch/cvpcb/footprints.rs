// Port of KiCad 10.0.8 common/footprint_info.cpp (FOOTPRINT_LIST, FOOTPRINT_INFO::GetSearchTerms),
// pcbnew/footprint_info_impl.cpp (ReadFootprintFiles over the library adapter) and common/footprint_filter.cpp.

use crate::io_error::IoError;
use crate::library::footprint::FootprintLibrary;
use crate::sch::lib_symbol::str_num_cmp;
use crate::sch::std_sort;

use super::LibId;
use super::pattern_match::{WildcardAnchored, library_item_matcher};
use crate::library::pattern::{CombinedMatcher, SearchTerm};

#[derive(Clone)]
pub struct FootprintInfo {
    pub nickname: String,
    pub name: String,
    pad_count: u32,
    unique_pad_count: u32,
    keywords: String,
    description: String,
}

impl FootprintInfo {
    pub fn lib_id(&self) -> String {
        format!("{}:{}", self.nickname, self.name)
    }

    pub fn pad_count(&self) -> u32 {
        self.pad_count
    }

    pub fn unique_pad_count(&self) -> u32 {
        self.unique_pad_count
    }

    pub fn keywords(&self) -> &str {
        &self.keywords
    }

    pub fn description(&self) -> &str {
        &self.description
    }

    pub fn in_library(&self, library: &str) -> bool {
        library == self.nickname
    }

    fn search_terms(&self) -> Vec<SearchTerm> {
        let mut terms = vec![SearchTerm::new(&self.nickname, 4, false), SearchTerm::new(&self.name, 8, true), SearchTerm::new(&self.lib_id(), 16, true)];
        terms.extend(self.keywords().split([' ', '\t', '\r', '\n']).filter(|word| !word.is_empty()).map(|word| SearchTerm::new(word, 4, false)));
        terms.push(SearchTerm::new(self.keywords(), 1, false));
        terms.push(SearchTerm::new(self.description(), 1, false));
        terms
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Guess {
    Found(String),
    NotFound,
    Multiple,
}

#[derive(Default, Clone)]
pub struct FootprintList {
    items: Vec<FootprintInfo>,
    pub errors: Vec<String>,
}

impl FootprintList {
    pub fn read(libraries: &[Result<std::sync::Arc<FootprintLibrary>, IoError>]) -> FootprintList {
        let mut items = Vec::new();
        let mut errors = Vec::new();
        for library in libraries {
            match library {
                Ok(library) => {
                    items.extend(library.infos.iter().map(|info| FootprintInfo {
                        nickname: library.nickname.clone(),
                        name: info.name.clone(),
                        pad_count: info.pad_count as u32,
                        unique_pad_count: info.unique_pad_count as u32,
                        keywords: info.keywords.clone(),
                        description: info.description.clone(),
                    }));
                    errors.extend(library.errors.iter().map(|error| format!("{}:{}: {}", library.nickname, error.name, error.message)));
                }
                Err(error) => errors.push(error.to_string()),
            }
        }
        std_sort::sort_by(&mut items, |a, b| match str_num_cmp(&a.nickname, &b.nickname) {
            std::cmp::Ordering::Equal => str_num_cmp(&a.name, &b.name).is_lt(),
            order => order.is_lt(),
        });
        FootprintList { items, errors }
    }

    pub fn items(&self) -> &[FootprintInfo] {
        &self.items
    }

    pub fn guess_nickname(&self, name: &str) -> Guess {
        let mut nicknames = self.items.iter().filter(|info| info.name == name).map(|info| info.nickname.as_str());
        match (nicknames.next(), nicknames.next()) {
            (None, _) => Guess::NotFound,
            (Some(nickname), None) => Guess::Found(nickname.to_string()),
            (Some(_), Some(_)) => Guess::Multiple,
        }
    }

    pub fn footprint_info_in(&self, nickname: &str, name: &str) -> Option<&FootprintInfo> {
        if name.is_empty() {
            return None;
        }
        self.items.iter().find(|info| info.nickname == nickname && info.name == name)
    }

    pub fn footprint_info(&self, id: &str) -> Option<&FootprintInfo> {
        let id = LibId::parse(id, false).ok()?;
        self.footprint_info_in(&id.library, &id.item)
    }
}

#[derive(Default)]
pub struct FootprintFilter {
    footprint_filters: Option<Vec<WildcardAnchored>>,
    pin_count: Option<i32>,
    library: Option<String>,
    text: Option<Vec<CombinedMatcher>>,
}

impl FootprintFilter {
    pub fn new() -> FootprintFilter {
        FootprintFilter::default()
    }

    pub fn filter_by_footprint_filters(&mut self, filters: &[String]) {
        self.footprint_filters = Some(filters.iter().map(|filter| WildcardAnchored::new(&filter.to_lowercase())).collect());
    }

    pub fn filter_by_pin_count(&mut self, pin_count: i32) {
        self.pin_count = Some(pin_count);
    }

    pub fn filter_by_library(&mut self, library: &str) {
        self.library = Some(library.to_string());
    }

    pub fn filter_by_text_pattern(&mut self, pattern: &str) {
        let terms = pattern.to_lowercase();
        self.text = Some(terms.split([' ', '\t', '\r', '\n']).filter(|term| !term.is_empty()).map(library_item_matcher).collect());
    }

    fn footprint_filter_match(&self, info: &FootprintInfo) -> bool {
        let Some(filters) = self.footprint_filters.as_ref().filter(|filters| !filters.is_empty()) else { return true };
        filters.iter().any(|filter| {
            let mut name = String::new();
            if filter.pattern().contains(':') {
                name = info.nickname.to_lowercase() + ":";
            }
            name += &info.name.to_lowercase();
            filter.find(&name)
        })
    }

    pub fn apply<'a>(&self, list: &'a FootprintList) -> Vec<&'a FootprintInfo> {
        list.items()
            .iter()
            .filter(|candidate| {
                if let Some(pin_count) = self.pin_count
                    && !(pin_count >= 0 && pin_count as u32 == candidate.unique_pad_count())
                {
                    return false;
                }
                if let Some(library) = &self.library
                    && !library.is_empty()
                    && !candidate.in_library(library)
                {
                    return false;
                }
                if self.footprint_filters.is_some() && !self.footprint_filter_match(candidate) {
                    return false;
                }
                if let Some(matchers) = &self.text {
                    let terms = candidate.search_terms();
                    if matchers.iter().any(|matcher| matcher.score_terms(&terms).0 == 0) {
                        return false;
                    }
                }
                true
            })
            .collect()
    }
}
