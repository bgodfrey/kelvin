use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use crate::sexpr::{self, FormatMode, List, Node, ParseError};

use super::view::{self, Kind};

pub(super) fn merge(original: &str, base: &str, new: &str, kind: Kind, mode: FormatMode) -> Result<String, ParseError> {
    if base == new {
        return Ok(original.to_owned());
    }
    let (o, b, n) = (view::tree(original)?, sexpr::parse(base)?, sexpr::parse(new)?);
    let mut hidden_ids = HashSet::new();
    collect_hidden_ids(&o, kind, false, &mut hidden_ids);
    let merger = Merger { o: original, n: new, kind, hidden_ids };
    let mut out = String::with_capacity(original.len().max(new.len()));
    merger.list(&o, &b, &n, &mut out);
    out.push('\n');
    Ok(sexpr::prettify(&out, mode))
}

struct Merger<'a> {
    o: &'a str,
    n: &'a str,
    kind: Kind,
    hidden_ids: HashSet<&'a str>,
}

#[derive(Debug, PartialEq, Eq, Hash, Clone)]
struct Key<'a> {
    name: &'a str,
    identity: Cow<'a, str>,
    occurrence: usize,
}

impl<'a> Merger<'a> {
    fn list(&self, o: &List<'a>, b: &List<'a>, n: &List<'a>, out: &mut String) {
        if same_list(b, n) {
            out.push_str(&self.o[o.span.clone()]);
            return;
        }
        if same_list(o, b) {
            out.push_str(&self.n[n.span.clone()]);
            return;
        }
        let hides_lists = o.children().any(|child| view::is_hidden(self.kind, o.name(), child));
        if o.children().next().is_none() || !hides_lists && n.children().next().is_none() && b.children().next().is_some() {
            out.push_str(&self.n[n.span.clone()]);
            self.keep_hidden_atoms(o, n, out);
            return;
        }
        out.push('(');
        let atoms = if same_atoms(b, n) { (o, self.o) } else { (n, self.n) };
        for (index, item) in atoms.0.items.iter().enumerate() {
            if let Node::Atom(_) = item {
                if index > 0 {
                    out.push(' ');
                }
                out.push_str(&atoms.1[item.span()]);
            }
        }
        if !same_atoms(b, n) {
            out.push(')');
            self.keep_hidden_atoms(o, n, out);
            out.pop();
        }
        for piece in self.children(o, b, n) {
            out.push(' ');
            out.push_str(&piece);
        }
        out.push(')');
    }

    fn keep_hidden_atoms(&self, o: &List<'a>, n: &List<'a>, out: &mut String) {
        if o.name() == "pad" && o.items.iter().filter_map(Node::as_atom).any(|atom| atom.raw == "non_component") {
            *out = out.replacen(" connect ", " non_component ", 1);
        }
        for atom in o.items.iter().filter_map(Node::as_atom) {
            let hidden = match o.name() {
                "attr" => atom.raw == "exclude_from_sim",
                "members" => self.hidden_ids.contains(atom.raw),
                _ => false,
            };
            if hidden && !n.items.iter().filter_map(Node::as_atom).any(|kept| kept.raw == atom.raw) {
                out.pop();
                out.push(' ');
                out.push_str(&self.o[atom.span()]);
                out.push(')');
            }
        }
    }

    fn children(&self, o: &List<'a>, b: &List<'a>, n: &List<'a>) -> Vec<String> {
        let hidden = |child: &List| view::is_hidden(self.kind, o.name(), child);
        let (o_keys, b_keys, n_keys) = (keys(o, hidden), keys(b, |_| false), keys(n, |_| false));
        let base: HashMap<&Key, &List> = b_keys.iter().zip(b.children()).collect();
        let next: HashMap<&Key, &List> = n_keys.iter().zip(n.children()).collect();
        let mut kept: Vec<(Option<&Key>, String)> = Vec::new();
        for (key, child) in o_keys.iter().zip(o.children()) {
            let text = match base.get(key) {
                None => self.o[child.span.clone()].to_owned(),
                Some(was) => match next.get(key) {
                    None => {
                        if !child.items.iter().any(|node| node.as_atom().is_some_and(|atom| child.name() == "attr" && atom.raw == "exclude_from_sim")) {
                            continue;
                        }
                        "(attr exclude_from_sim)".to_owned()
                    }
                    Some(now) => {
                        let mut text = String::new();
                        self.list(child, was, now, &mut text);
                        text
                    }
                },
            };
            kept.push((Some(key), text));
        }
        let in_original: HashSet<&Key> = o_keys.iter().collect();
        let mut at = 0;
        for (key, child) in n_keys.iter().zip(n.children()) {
            if let Some(position) = kept.iter().position(|(kept_key, _)| *kept_key == Some(key)) {
                at = position + 1;
                continue;
            }
            let changed = base.get(key).is_none_or(|was| !same_list(was, child));
            if changed && !in_original.contains(key) {
                kept.insert(at, (None, self.n[child.span.clone()].to_owned()));
                at += 1;
            }
        }
        kept.into_iter().map(|(_, text)| text).collect()
    }
}

fn collect_hidden_ids<'a>(list: &List<'a>, kind: Kind, inside: bool, ids: &mut HashSet<&'a str>) {
    for child in list.children() {
        let hidden = inside || view::is_hidden(kind, list.name(), child);
        if hidden && child.name() == "uuid" {
            ids.extend(child.atom(0).map(|atom| atom.raw));
        }
        collect_hidden_ids(child, kind, hidden, ids);
    }
}

fn identity<'a>(list: &List<'a>) -> Cow<'a, str> {
    if let Some(id) = list.child("uuid").or_else(|| list.child("tstamp")).and_then(|id| id.atom(0)) {
        return id.raw.into();
    }
    if list.name() == "zone" {
        return outline(list).into();
    }
    match list.atom(0) {
        Some(atom) if atom.quoted => atom.raw.into(),
        _ => "".into(),
    }
}

// Forced by KiCad: a teardrop zone has no uuid, and the file may list teardrops in any order.
fn outline(zone: &List) -> String {
    fn atoms(list: &List, text: &mut String) {
        for node in &list.items {
            match node {
                Node::Atom(atom) => {
                    text.push_str(atom.raw);
                    text.push(' ');
                }
                Node::List(child) => atoms(child, text),
            }
        }
    }
    let mut text = String::new();
    for child in zone.children().filter(|child| matches!(child.name(), "net" | "layer" | "layers" | "polygon")) {
        atoms(child, &mut text);
    }
    text
}

fn keys<'a>(list: &List<'a>, hidden: impl Fn(&List) -> bool) -> Vec<Key<'a>> {
    let mut seen: HashMap<(&str, Cow<'a, str>), usize> = HashMap::new();
    list.children()
        .map(|child| {
            let name = if hidden(child) { "" } else { child.name() };
            let identity = if name.is_empty() { Cow::Borrowed(child.name()) } else { identity(child) };
            let count = seen.entry((name, identity.clone())).or_insert(0);
            let occurrence = *count;
            *count += 1;
            Key { name, identity, occurrence }
        })
        .collect()
}

fn same_atoms(a: &List, b: &List) -> bool {
    let atoms = |list: &List| list.items.iter().filter_map(Node::as_atom).map(|atom| (atom.raw.to_owned(), atom.quoted)).collect::<Vec<_>>();
    atoms(a) == atoms(b)
}

fn same_list(a: &List, b: &List) -> bool {
    a.items.len() == b.items.len()
        && a.items.iter().zip(&b.items).all(|pair| match pair {
            (Node::Atom(x), Node::Atom(y)) => x.raw == y.raw && x.quoted == y.quoted,
            (Node::List(x), Node::List(y)) => same_list(x, y),
            _ => false,
        })
}
