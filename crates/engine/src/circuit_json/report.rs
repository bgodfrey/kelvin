use std::collections::BTreeMap;

use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Category {
    Dropped,
    Field,
    Changed,
}

impl Category {
    fn name(self) -> &'static str {
        match self {
            Category::Dropped => "not converted",
            Category::Field => "field not carried",
            Category::Changed => "approximated or changed",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Report {
    entries: BTreeMap<(Category, String), Vec<String>>,
}

impl Report {
    pub fn add(&mut self, category: Category, what: impl Into<String>, id: impl Into<String>) {
        self.entries.entry((category, what.into())).or_default().push(id.into());
    }

    pub(super) fn dropped(&mut self, what: impl Into<String>, id: impl Into<String>) {
        self.add(Category::Dropped, what, id);
    }

    pub(super) fn changed(&mut self, what: impl Into<String>, id: impl Into<String>) {
        self.add(Category::Changed, what, id);
    }

    pub fn has(&self, category: Category, what: &str) -> bool {
        self.entries.contains_key(&(category, what.to_owned()))
    }

    pub fn to_json(&self) -> Value {
        Value::Array(self.entries.iter().map(|((category, what), ids)| json!({ "kind": category.name(), "what": what, "count": ids.len(), "ids": ids })).collect())
    }

    pub fn lines(&self) -> Vec<String> {
        self.entries
            .iter()
            .map(|((category, what), ids)| {
                let shown: Vec<&str> = ids.iter().map(String::as_str).filter(|id| !id.is_empty()).take(3).collect();
                let more = if ids.len() > shown.len() && !shown.is_empty() { ", ..." } else { "" };
                let examples = if shown.is_empty() { String::new() } else { format!(" ({}{more})", shown.join(", ")) };
                format!("{}: {what} x{}{examples}", category.name(), ids.len())
            })
            .collect()
    }
}
