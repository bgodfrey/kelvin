use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::report::Report;

#[derive(Default)]
pub(super) struct Graph {
    parent: HashMap<String, String>,
    order: Vec<String>,
}

impl Graph {
    fn find(&mut self, key: &str) -> String {
        if !self.parent.contains_key(key) {
            self.parent.insert(key.to_owned(), key.to_owned());
            self.order.push(key.to_owned());
        }
        let mut root = key.to_owned();
        while self.parent[&root] != root {
            root = self.parent[&root].clone();
        }
        let mut walk = key.to_owned();
        while walk != root {
            walk = self.parent.insert(walk, root.clone()).expect("every key on the path has a parent");
        }
        root
    }

    pub fn join(&mut self, a: &str, b: &str) {
        let (a, b) = (self.find(a), self.find(b));
        if a != b {
            self.parent.insert(b, a);
        }
    }

    pub fn add(&mut self, key: &str) {
        self.find(key);
    }

    pub fn nets(mut self, net_names: &HashMap<String, String>, pin_names: &HashMap<String, String>, report: &mut Report) -> Nets {
        let mut groups: BTreeMap<usize, Vec<String>> = BTreeMap::new();
        let mut first: HashMap<String, usize> = HashMap::new();
        for (index, key) in self.order.clone().iter().enumerate() {
            let root = self.find(key);
            let at = *first.entry(root).or_insert(index);
            groups.entry(at).or_default().push(key.clone());
        }
        let mut nets = Nets { names: vec![String::new()], codes: HashMap::new() };
        let mut used = BTreeSet::new();
        for keys in groups.into_values() {
            let mut named: Vec<&str> = keys.iter().filter_map(|key| net_names.get(key)).map(String::as_str).collect();
            named.dedup();
            let pins: Vec<&str> = keys.iter().filter_map(|key| pin_names.get(key)).map(String::as_str).collect();
            let traced = keys.iter().any(|key| key.starts_with("t:"));
            let name = match named.first() {
                Some(name) => (*name).to_owned(),
                None if pins.len() > 1 || (traced && !pins.is_empty()) => format!("Net-({})", pins.iter().min().expect("there is a pin")),
                None => continue,
            };
            for other in named.iter().skip(1) {
                report.changed(format!("source_net {other} merged into {name}: a trace joins them"), "");
            }
            let mut unique = name.clone();
            let mut next = 2;
            while !used.insert(unique.clone()) {
                unique = format!("{name}_{next}");
                next += 1;
            }
            if unique != name {
                report.changed(format!("two separate nets are named {name}; one became {unique}"), "");
            }
            let code = nets.names.len() as i32;
            nets.names.push(unique);
            nets.codes.extend(keys.into_iter().map(|key| (key, code)));
        }
        nets
    }
}

pub(super) struct Nets {
    pub names: Vec<String>,
    codes: HashMap<String, i32>,
}

impl Nets {
    pub fn code(&self, prefix: &str, id: Option<&str>) -> Option<i32> {
        self.codes.get(&format!("{prefix}:{}", id?)).copied()
    }
}
