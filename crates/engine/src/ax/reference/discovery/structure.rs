use std::collections::{BTreeSet, HashMap};

use super::{INDEX, Index, phrases};
use crate::ax::reference::Doc;

const NAMESPACES: &[(&str, &str)] = &[
    ("board", "pcb layout"),
    ("calc.", "calculator value"),
    ("design_block.", "reusable block circuit"),
    ("drc", "design rules check pcb"),
    ("ds_", "drawing sheet page border frame title block worksheet"),
    ("erc", "electrical rules check schematic"),
    ("footprint.", "library footprint editor"),
    ("footprint_item.", "library footprint editor"),
    ("footprint_library.", "library table"),
    ("lib_", "library symbol editor"),
    ("pcm.", "plugin addon package manager content"),
    ("project.", "project folder"),
    ("route.", "routing interactive trace drawing"),
    ("sch.", "schematic"),
    ("sheet", "schematic hierarchy child page port"),
    ("sim.", "simulation simulator spice model"),
    ("symbol_library.", "library table"),
    ("table.", "schematic"),
    ("variant", "assembly variant build configuration"),
    ("vcs.", "git version control repository"),
    ("zone", "copper pour area"),
];

const IN_NAME: f64 = 3.0;
const IN_ABOUT: f64 = 0.2;
const IN_OPENING: f64 = 1.0;
const IN_ARGUMENTS: f64 = 0.2;
const IN_NAMESPACE: f64 = 2.0;
const PRECISE_NAME: f64 = 0.6;
const SCALE: f64 = 100_000.0;

#[derive(Debug)]
struct Hit {
    row: usize,
    named: bool,
    weight: f64,
}

#[derive(Debug, Default)]
struct Word {
    seen: usize,
    hits: Vec<Hit>,
}

#[derive(Debug, Default)]
pub(crate) struct Structure {
    name_lengths: Vec<usize>,
    words: HashMap<String, Word>,
}

struct Keys<'i> {
    index: &'i Index,
    known: HashMap<String, BTreeSet<String>>,
}

impl Keys<'_> {
    fn of(&mut self, text: &str) -> BTreeSet<String> {
        let mut found = BTreeSet::new();
        for word in phrases(text).split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()) {
            if !self.known.contains_key(word) {
                self.known.insert(word.to_owned(), self.index.keys(word));
            }
            found.extend(self.known[word].iter().cloned());
        }
        found
    }
}

impl Structure {
    pub(crate) fn of<'d>(docs: impl Iterator<Item = &'d Doc>) -> Structure {
        let mut keys = Keys { index: &INDEX, known: HashMap::new() };
        let namespaces: Vec<(&str, BTreeSet<String>)> = NAMESPACES.iter().map(|&(prefix, words)| (prefix, keys.of(words))).collect();
        let mut index = Structure::default();
        for (row, doc) in docs.enumerate() {
            let name = keys.of(&doc.name);
            index.name_lengths.push(name.len().max(1));
            let about = keys.of(&doc.about);
            let opening = keys.of(doc.about.split(". ").next().unwrap_or_default());
            let arguments = doc.args.iter().flat_map(|arg| keys.of(&format!("{} {}", arg.name, arg.kind))).collect();
            let namespace = namespaces.iter().filter(|(prefix, _)| doc.name.starts_with(prefix)).flat_map(|(_, words)| words.iter().cloned()).collect();
            let fields = [(&name, IN_NAME), (&about, IN_ABOUT), (&opening, IN_OPENING), (&arguments, IN_ARGUMENTS), (&namespace, IN_NAMESPACE)];
            for (field, weight) in fields {
                for word in field {
                    let term = index.words.entry(word.clone()).or_default();
                    if term.hits.last().is_none_or(|hit| hit.row != row) {
                        term.seen += usize::from(name.contains(word) || about.contains(word) || arguments.contains(word));
                        term.hits.push(Hit { row, named: name.contains(word), weight: 0.0 });
                    }
                    term.hits.last_mut().expect("each word has a row").weight += weight;
                }
            }
        }
        index
    }

    pub(crate) fn scores(&self, asked: &BTreeSet<String>) -> Vec<u32> {
        let docs = self.name_lengths.len();
        let mut matches = vec![(0.0, 0.0, 0usize); docs];
        let mut total = 0.0;
        for word in asked {
            let term = self.words.get(word);
            let seen = term.map_or(0, |word| word.seen);
            let rarity = ((docs + 1) as f64 / (seen + 1) as f64).ln();
            total += rarity;
            if let Some(term) = term {
                for hit in &term.hits {
                    let (sum, explained, named) = &mut matches[hit.row];
                    *sum += rarity * hit.weight / (1.0 + hit.weight);
                    *explained += rarity;
                    *named += usize::from(hit.named);
                }
            }
        }
        if total <= 0.0 {
            return vec![0; docs];
        }
        matches.into_iter().zip(&self.name_lengths).map(|((sum, explained, named), length)| {
            let precise = named as f64 / *length as f64;
            (sum * (explained / total) * (1.0 + PRECISE_NAME * precise) * SCALE) as u32
        }).collect()
    }
}
