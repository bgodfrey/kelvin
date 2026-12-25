use std::collections::{BTreeMap, BTreeSet};

use super::discovery::{Intents, Structure, intents};
use super::{Access, Asked, Doc, NOUNS, Need, READ_VERBS, SAME, WRITE_VERBS, access, canonical, clauses, distance, known_word, ranked, stem};

#[derive(Debug, Default)]
pub struct SearchIndex {
    terms: Vec<DocTerms>,
    vocabulary: Vocabulary,
    structure: Option<Structure>,
}

#[derive(Debug)]
pub(super) struct DocTerms {
    pub(super) at: usize,
    name: String,
    about: String,
    arguments: Vec<(String, String)>,
    pub(super) lower: String,
    pub(super) access: Option<Access>,
}

pub(super) type Indexed<'d, 't> = (&'d Doc, &'t DocTerms);

impl DocTerms {
    fn of(at: usize, doc: &Doc) -> Self {
        let lower = doc.name.to_lowercase();
        let arguments = doc.args.iter().map(|a| (a.name.clone(), a.kind.clone())).collect();
        DocTerms { at, name: doc.name.clone(), about: doc.about.clone(), arguments, access: access(&doc.name), lower }
    }

    fn matches(&self, doc: &Doc) -> bool {
        self.name == doc.name && self.about == doc.about && self.arguments.len() == doc.args.len()
            && self.arguments.iter().zip(&doc.args).all(|((name, kind), a)| *name == a.name && *kind == a.kind)
    }
}

impl SearchIndex {
    pub fn needs<'d>(&mut self, docs: &[&'d Doc], query: &str, in_scope: impl Fn(&Doc, &str) -> bool) -> Vec<Need<'d>> {
        let common: Vec<&'d Doc> = docs.iter().copied().filter(|doc| !matches!(doc.via, "ipc" | "python")).collect();
        let docs = if common.is_empty() { docs } else { &common };
        self.refresh(docs);
        let pool: Vec<Indexed<'d, '_>> = docs.iter().copied().zip(&self.terms).collect();
        let mut before = None;
        clauses(query)
            .into_iter()
            .map(|(text, limit)| {
                if limit {
                    return Need { text, limit, wants_edit: false, guided: false, choices: Vec::new(), read_as: None, hits: Vec::new() };
                }
                let asked = Asked::of(&text, &self.vocabulary, before);
                before = asked.access;
                let Intents { matches: intents, sentence } = intents(&asked.whole);
                let suggestions = super::guide_scores(&asked);
                let scoped: Vec<Indexed> = pool.iter().copied().filter(|&(doc, terms)| {
                    asked.names(&terms.lower) || intents.contains_key(doc.name.as_str()) || suggestions.scores.contains_key(doc.name.as_str()) || in_scope(doc, &asked.whole)
                }).collect();
                let structured = sentence.map(|words| {
                    self.structure.get_or_insert_with(|| Structure::of(docs.iter().copied())).scores(&words)
                });
                let mut found = ranked(&scoped, &self.vocabulary, &asked, &intents, structured.as_deref(), &suggestions);
                if found.hits.is_empty() && scoped.len() < pool.len() {
                    found = ranked(&pool, &self.vocabulary, &asked, &intents, structured.as_deref(), &suggestions);
                }
                let choices = found.choices.iter().copied().filter(|(op, _)| found.hits.iter().any(|doc| doc.name == *op)).collect();
                Need { text, limit, wants_edit: asked.access == Some(Access::Changes), guided: found.guided, choices, read_as: asked.read_as, hits: found.hits }
            })
            .collect()
    }

    fn refresh(&mut self, docs: &[&Doc]) {
        let current = self.terms.len() == docs.len() && self.terms.iter().zip(docs).all(|(terms, doc)| terms.matches(doc));
        if !current {
            let terms: Vec<DocTerms> = docs.iter().enumerate().map(|(at, doc)| DocTerms::of(at, doc)).collect();
            self.vocabulary = Vocabulary::of(&terms);
            self.terms = terms;
            self.structure = None;
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct Vocabulary {
    parts: BTreeMap<String, Vec<usize>>,
    words: BTreeMap<String, Vec<usize>>,
    about: BTreeSet<String>,
    names: Vec<String>,
}

impl Vocabulary {
    fn of(docs: &[DocTerms]) -> Self {
        let mut vocabulary = Self::default();
        for doc in docs {
            vocabulary.names.push(doc.name.clone());
            for part in doc.lower.split(['.', '_', ' ']) {
                vocabulary.parts.entry(stem(part).to_owned()).or_default().push(doc.at);
            }
            for word in doc.about.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()) {
                vocabulary.about.insert(stem(word).to_owned());
                let rows = vocabulary.words.entry(word.to_owned()).or_default();
                if rows.last() != Some(&doc.at) {
                    rows.push(doc.at);
                }
            }
        }
        vocabulary
    }

    pub(super) fn lexical(&self, docs: &[Indexed], words: &[String]) -> Vec<(usize, u32)> {
        let mut scores = vec![(0, 0u32); docs.len()];
        let mut hits = vec![(0u32, false); self.names.len()];
        for word in words {
            let root = stem(word);
            hits.fill((0, false));
            for (_, rows) in self.words.range(root.to_owned()..).take_while(|(key, _)| key.starts_with(root)) {
                for &at in rows {
                    hits[at] = (2, true);
                }
            }
            for (key, rows) in self.parts.range(root.to_owned()..).take_while(|(key, _)| key.starts_with(root)) {
                for &at in rows {
                    let (strength, seen) = &mut hits[at];
                    if key == root {
                        *strength = 10;
                        *seen = true;
                    } else {
                        *strength = (*strength).max(6);
                    }
                }
            }
            if stem(root) != root && let Some(rows) = self.parts.get(stem(root)) {
                for &at in rows {
                    hits[at].0 = 10;
                }
            }
            let seen = docs.iter().filter(|(_, terms)| hits[terms.at].1).count();
            let weight = ((((docs.len() + 1) as f64).ln() - ((seen + 1) as f64).ln()) * 100.0) as u32;
            for ((_, terms), (matched, score)) in docs.iter().zip(&mut scores) {
                let hit = hits[terms.at].0;
                if hit > 0 {
                    *matched += 1;
                    *score = score.saturating_add(hit * 100_000 + weight);
                }
            }
        }
        scores
    }

    pub(super) fn named(&self, word: &str) -> bool {
        let stem = stem(word);
        known_word(&canonical(word)).is_some() || self.parts.contains_key(stem) || (stem.len() > 3 && self.parts.range(stem.to_owned()..).next().is_some_and(|(first, _)| first.starts_with(stem)))
    }

    pub(super) fn knows(&self, word: &str) -> bool {
        let stem = stem(word);
        self.named(word) || self.about.contains(stem) || (stem.len() > 4 && self.about.range(stem.to_owned()..).next().is_some_and(|first| first.starts_with(stem)))
    }

    pub(super) fn spelled(&self, word: &str) -> Option<String> {
        let allowed = match word.len() {
            0..4 => return None,
            4..7 => 1,
            _ => 2,
        };
        let listed = SAME.iter().copied().map(|(said, _)| said).chain(READ_VERBS).chain(WRITE_VERBS).chain(NOUNS);
        self.parts
            .iter()
            .map(|(part, rows)| (part.as_str(), rows.len()))
            .chain(listed.map(|word| (word, 1)))
            .filter(|(held, _)| held.len() > 2 && held.len().abs_diff(word.len()) <= allowed)
            .map(|(held, seen)| (distance(word, held), std::cmp::Reverse(seen), held))
            .filter(|(apart, _, _)| *apart <= allowed)
            .min()
            .map(|(_, _, held)| held.to_owned())
    }

    pub(super) fn spelled_name(&self, token: &str) -> Option<&str> {
        let dotted = |name: &str| name.contains(['.', '_']);
        if token.len() < 6 || !dotted(token) || self.names.iter().any(|name| name.to_lowercase() == token) {
            return None;
        }
        let near = self.names.iter().filter(|name| dotted(name)).map(|name| (distance(token, &name.to_lowercase()), name.as_str()));
        near.filter(|(apart, _)| *apart <= 2).min().map(|(_, name)| name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn custom(rows: &[(&str, &str)]) -> Vec<Doc> {
        rows.iter().map(|(name, about)| Doc { name: (*name).to_owned(), via: "execute", about: (*about).to_owned(), args: Vec::new() }).collect()
    }

    fn found<'d>(index: &mut SearchIndex, docs: &'d [Doc], query: &str) -> Vec<&'d str> {
        let pool: Vec<&Doc> = docs.iter().collect();
        index.needs(&pool, query, |_, _| true).into_iter().flat_map(|need| need.hits).map(|doc| doc.name.as_str()).collect()
    }

    #[test]
    fn a_warmed_index_ranks_custom_docs_by_their_present_names_and_text() {
        let mut index = SearchIndex::default();
        let first = custom(&[("custom.alpha", "Grinds the widget"), ("custom.beta", "Paints the gadget")]);
        assert_eq!(found(&mut index, &first, "widget"), ["custom.alpha"]);

        let retold = custom(&[("custom.alpha", "Paints the gadget"), ("custom.beta", "Grinds the widget")]);
        assert_eq!(found(&mut index, &retold, "widget"), ["custom.beta"]);

        let renamed = custom(&[("custom.alpha", "Paints the gadget"), ("custom.sprocket", "Grinds the widget")]);
        assert_eq!(found(&mut index, &renamed, "sprocket"), ["custom.sprocket"]);

        let grown = custom(&[("custom.alpha", "Paints the gadget"), ("custom.sprocket", "Grinds the widget"), ("custom.gamma", "Folds the doohickey")]);
        assert_eq!(found(&mut index, &grown, "doohickey"), ["custom.gamma"]);

        assert_eq!(found(&mut index, &first, "widget"), ["custom.alpha"]);
    }

    #[test]
    fn a_shortlist_scores_prefix_and_exact_matches_in_its_own_order() {
        let docs = custom(&[("custom.blue", "Blue lettering"), ("custom.green", "Blue or blue"), ("custom.blueprint", "Plan"), ("custom.grey", "Ink")]);
        let mut index = SearchIndex::default();
        index.refresh(&docs.iter().collect::<Vec<_>>());
        let subset: Vec<Indexed> = [3, 2, 0, 1].map(|i| (&docs[i], &index.terms[i])).into();
        let scores = index.vocabulary.lexical(&subset, &["blue".to_owned()]);
        assert_eq!(scores, [(0, 0), (1, 600_051), (1, 1_000_051), (1, 200_051)]);
        let scores = index.vocabulary.lexical(&subset[..2], &["blue".to_owned()]);
        assert_eq!(scores, [(0, 0), (1, 600_109)]);
    }

    #[test]
    fn moving_an_argument_between_tools_invalidates_the_ranked_fields() {
        use super::super::DocArg;

        let mut index = SearchIndex::default();
        let mut docs = custom(&[("custom.alpha", "Reports fixture bounds"), ("custom.beta", "Reports fixture bounds")]);
        docs[0].args.push(DocArg { name: "shielding".into(), kind: "number".into(), need: "optional", about: String::new() });
        assert_eq!(found(&mut index, &docs, "fixture bounds shielding")[0], "custom.alpha");
        docs[1].args = std::mem::take(&mut docs[0].args);
        assert_eq!(found(&mut index, &docs, "fixture bounds shielding")[0], "custom.beta");
    }

}
