use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;

use crate::sexpr::{self, List, Node, ParseError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Ours,
    Theirs,
}

#[derive(Debug, Clone, Default)]
pub struct Take {
    pub all: Option<Side>,
    pub each: BTreeMap<String, Side>,
}

impl Take {
    pub fn all(side: Side) -> Take {
        Take { all: Some(side), ..Take::default() }
    }

    pub(super) fn within(&self, file: &str) -> Take {
        let each = self.each.iter().filter_map(|(id, side)| Some((id.strip_prefix(file)?.strip_prefix(':')?.to_owned(), *side)));
        Take { all: self.all, each: each.collect() }
    }

    fn of(&self, id: &str) -> Option<Side> {
        self.each.get(id).copied().or(self.all)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Version {
    pub text: Option<String>,
    pub at: Option<(f64, f64)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Clash {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub fields: Vec<String>,
    pub ours: Version,
    pub theirs: Version,
    pub taken: Option<Side>,
}

impl Clash {
    pub fn excerpts(&self) -> [String; 2] {
        let words = |version: &Version| version.text.as_deref().map(|text| text.split_whitespace().collect::<Vec<_>>().join(" ").replace(" )", ")"));
        let [ours, theirs] = [words(&self.ours), words(&self.theirs)];
        let shared = match (&ours, &theirs) {
            (Some(ours), Some(theirs)) => ours.chars().zip(theirs.chars()).take_while(|(a, b)| a == b).count(),
            _ => 0,
        };
        [ours, theirs].map(|text| {
            let Some(text) = text else { return "deleted".to_owned() };
            let from = text.chars().take(shared).collect::<String>().rfind('(').unwrap_or(0);
            let mut shown: String = text[from..].chars().take(120).collect();
            if from + shown.len() < text.len() {
                shown.push_str("...");
            }
            shown
        })
    }

    pub fn summary(&self) -> String {
        match (&self.ours.text, &self.theirs.text) {
            (None, _) => format!("{}: you deleted it, they changed it", self.name),
            (_, None) => format!("{}: you changed it, they deleted it", self.name),
            _ => format!("{}: you both changed its {}", self.name, self.fields.join(", ")),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Joined {
    pub text: String,
    pub clashes: Vec<Clash>,
}

impl Joined {
    pub fn open_clashes(&self) -> impl Iterator<Item = &Clash> {
        self.clashes.iter().filter(|clash| clash.taken.is_none())
    }
}

#[derive(PartialEq, Eq, Hash, Clone)]
struct Key<'a> {
    name: &'a str,
    identity: Cow<'a, str>,
    occurrence: usize,
}

type Edit = (Range<usize>, String);

struct Sources<'a> {
    ours: &'a str,
    theirs: &'a str,
}

struct Item {
    side: Side,
    fields: Vec<String>,
}

impl Item {
    fn clash(&mut self, field: &str) -> bool {
        if !self.fields.iter().any(|known| known == field) {
            self.fields.push(field.to_owned());
        }
        self.side == Side::Theirs
    }
}

pub fn join_tree(base: &str, ours: &str, theirs: &str, take: &Take) -> Result<Joined, ParseError> {
    let (b, o, t) = (sexpr::parse(base)?, sexpr::parse(ours)?, sexpr::parse(theirs)?);
    let sources = Sources { ours, theirs };
    let mut edits = Vec::new();
    let mut clashes = Vec::new();
    let (base_items, our_items, their_items) = (keyed(&b), keyed(&o), keyed(&t));
    let base_map: HashMap<&Key, &List> = base_items.iter().map(|(key, list)| (key, *list)).collect();
    let our_map: HashMap<&Key, &List> = our_items.iter().map(|(key, list)| (key, *list)).collect();
    let their_map: HashMap<&Key, &List> = their_items.iter().map(|(key, list)| (key, *list)).collect();

    let mut report = |id: String, mine: Option<&List>, other: Option<&List>, fields: Vec<String>| {
        let shown = mine.or(other).expect("a clash has a version");
        clashes.push(Clash {
            taken: take.of(&id),
            id,
            kind: shown.name().to_owned(),
            name: name_of(shown),
            fields,
            ours: version(sources.ours, mine),
            theirs: version(sources.theirs, other),
        });
    };

    if !same_atoms(&o, &t) && !same_atoms(&b, &t) {
        let mut item = Item { side: take.of("name").unwrap_or(Side::Ours), fields: Vec::new() };
        if same_atoms(&b, &o) || item.clash("name") {
            take_atoms(&sources, &o, &t, &mut edits);
        }
        if !item.fields.is_empty() {
            report("name".to_owned(), Some(&o), Some(&t), item.fields);
        }
    }

    let mut inserts: Vec<(Option<Key>, &List)> = Vec::new();
    for (key, mine) in &our_items {
        if matches!(key.name, "version" | "generator" | "generator_version") {
            continue;
        }
        let side = take.of(&id_of(key)).unwrap_or(Side::Ours);
        match (base_map.get(key), their_map.get(key)) {
            (Some(was), Some(other)) => {
                let mut item = Item { side, fields: Vec::new() };
                node(&sources, mine, was, other, &mut item, &mut edits);
                if !item.fields.is_empty() {
                    report(id_of(key), Some(mine), Some(other), item.fields);
                }
            }
            (Some(was), None) => {
                if same(was, mine) {
                    edits.push(removal(sources.ours, mine));
                } else {
                    report(id_of(key), Some(mine), None, Vec::new());
                    if side == Side::Theirs {
                        edits.push(removal(sources.ours, mine));
                    }
                }
            }
            (None, Some(other)) => {
                if !same(mine, other) {
                    report(id_of(key), Some(mine), Some(other), vec!["content".to_owned()]);
                    if side == Side::Theirs {
                        edits.push((mine.span.clone(), sources.theirs[other.span.clone()].to_owned()));
                    }
                }
            }
            (None, None) => {}
        }
    }
    let mut previous: Option<Key> = None;
    for (key, other) in &their_items {
        if our_map.contains_key(key) {
            previous = Some(key.clone());
            continue;
        }
        match base_map.get(key) {
            None => inserts.push((previous.clone(), other)),
            Some(was) if !same(was, other) => {
                report(id_of(key), None, Some(other), Vec::new());
                if take.of(&id_of(key)) == Some(Side::Theirs) {
                    inserts.push((previous.clone(), other));
                }
            }
            Some(_) => {}
        }
    }
    insert(&sources, &o, &our_items, &inserts, &mut edits);
    Ok(Joined { text: apply(ours, edits), clashes })
}

fn version(source: &str, list: Option<&List>) -> Version {
    Version { text: list.map(|list| source[list.span.clone()].to_owned()), at: list.and_then(position) }
}

fn position(list: &List) -> Option<(f64, f64)> {
    let point = |list: &List| Some((list.atom(0)?.f64()?, list.atom(1)?.f64()?));
    let direct = ["at", "start", "center"].iter().find_map(|name| list.child(name)).and_then(point);
    direct.or_else(|| list.child("pts").or_else(|| list.child("polygon")?.child("pts")).and_then(|pts| pts.child("xy")).and_then(point))
}

fn name_of(list: &List) -> String {
    let property = |wanted: &str| {
        list.children()
            .find(|child| child.name() == "property" && child.atom(0).is_some_and(|name| name.raw == wanted))
            .and_then(|child| child.atom(1))
            .map(|value| value.text().into_owned())
    };
    if let Some(reference) = property("Reference").filter(|reference| reference != "REF**") {
        return reference;
    }
    let word = match list.name() {
        "segment" | "arc" => "track",
        "gr_text" | "text" | "fp_text" => "text",
        "gr_line" | "gr_rect" | "gr_arc" | "gr_circle" | "gr_poly" => "drawing",
        "wire" => "wire",
        "global_label" | "hierarchical_label" | "label" => "label",
        "setup" | "general" | "paper" | "title_block" | "layers" => return format!("{} settings", list.name().replace('_', " ")),
        other => other,
    };
    if let Some(name) = list.atom(0).filter(|atom| atom.quoted) {
        return format!("{word} \"{}\"", name.text());
    }
    match position(list) {
        Some((x, y)) => format!("{word} at {x}, {y}"),
        None => word.replace('_', " "),
    }
}

fn identity<'a>(list: &List<'a>) -> Cow<'a, str> {
    for id in ["uuid", "tstamp", "id", "name"] {
        if let Some(atom) = list.child(id).and_then(|child| child.atom(0)) {
            return atom.raw.into();
        }
    }
    if list.name() == "zone" {
        let mut outline = String::new();
        for child in list.children().filter(|child| matches!(child.name(), "net" | "layer" | "layers" | "polygon")) {
            flat(child, &mut outline);
        }
        return outline.into();
    }
    match list.atom(0) {
        Some(atom) if matches!(list.name(), "property" | "comment") => atom.raw.into(),
        Some(atom) if atom.quoted && (list.children().next().is_some() || matches!(list.name(), "alternate" | "class")) => atom.raw.into(),
        _ => "".into(),
    }
}

fn flat(list: &List, text: &mut String) {
    for node in &list.items {
        match node {
            Node::Atom(atom) => {
                text.push_str(atom.raw);
                text.push(' ');
            }
            Node::List(child) => flat(child, text),
        }
    }
}

fn keyed<'a, 's>(list: &'a List<'s>) -> Vec<(Key<'s>, &'a List<'s>)> {
    let mut seen: HashMap<(&str, Cow<str>), usize> = HashMap::new();
    list.children()
        .map(|child| {
            let (name, identity) = (child.name(), identity(child));
            let count = seen.entry((name, identity.clone())).or_insert(0);
            let occurrence = *count;
            *count += 1;
            (Key { name, identity, occurrence }, child)
        })
        .collect()
}

fn id_of(key: &Key) -> String {
    let base = if key.identity.is_empty() || key.name == "zone" && key.identity.contains(' ') { key.name.to_owned() } else { key.identity.to_string() };
    match key.occurrence {
        0 => base,
        more => format!("{base}#{more}"),
    }
}

pub(super) fn same(a: &List, b: &List) -> bool {
    a.items.len() == b.items.len()
        && a.items.iter().zip(&b.items).all(|pair| match pair {
            (Node::Atom(x), Node::Atom(y)) => x.raw == y.raw && x.quoted == y.quoted,
            (Node::List(x), Node::List(y)) => same(x, y),
            _ => false,
        })
}

fn atoms<'a, 's>(list: &'a List<'s>) -> Vec<&'a sexpr::Atom<'s>> {
    list.items.iter().filter_map(Node::as_atom).skip(1).collect()
}

fn same_atoms(a: &List, b: &List) -> bool {
    let (a, b) = (atoms(a), atoms(b));
    a.len() == b.len() && a.iter().zip(&b).all(|(x, y)| x.raw == y.raw && x.quoted == y.quoted)
}

fn whole(sources: &Sources, o: &List, b: &List, t: &List, item: &mut Item, field: &str, edits: &mut Vec<Edit>) {
    if same(o, t) || same(b, t) {
        return;
    }
    if same(b, o) || item.clash(field) {
        edits.push((o.span.clone(), sources.theirs[t.span.clone()].to_owned()));
    }
}

fn node(sources: &Sources, o: &List, b: &List, t: &List, item: &mut Item, edits: &mut Vec<Edit>) {
    if same(o, t) || same(b, t) {
        return;
    }
    if same(b, o) {
        edits.push((o.span.clone(), sources.theirs[t.span.clone()].to_owned()));
        return;
    }
    if o.name() == "members" {
        edits.push((o.span.clone(), members(o, b, t)));
        return;
    }
    let atomic = matches!(o.name(), "pts" | "polygon" | "primitives" | "data") || o.children().next().is_none();
    let atoms_clash = !same_atoms(o, t) && !same_atoms(o, b) && !same_atoms(t, b);
    let uneven = !same_atoms(o, t) && atoms(o).len() != atoms(t).len();
    if atomic || uneven {
        whole(sources, o, b, t, item, &field_name(o), edits);
        return;
    }
    let (base_items, our_items, their_items) = (keyed(b), keyed(o), keyed(t));
    if shifted(&base_items, &our_items, &their_items) {
        whole(sources, o, b, t, item, &field_name(o), edits);
        return;
    }
    if !same_atoms(o, t) && (same_atoms(o, b) || atoms_clash && item.clash(&field_name(o))) {
        take_atoms(sources, o, t, edits);
    }
    let base_map: HashMap<&Key, &List> = base_items.iter().map(|(key, list)| (key, *list)).collect();
    let our_keys: HashSet<&Key> = our_items.iter().map(|(key, _)| key).collect();
    let their_map: HashMap<&Key, &List> = their_items.iter().map(|(key, list)| (key, *list)).collect();
    let geometry = geometry_clash(o, b, t);
    let take_geometry = geometry && item.clash("shape");
    let symbol = o.name() == "symbol";

    for (key, mine) in &our_items {
        if geometry && matches!(key.name, "start" | "mid" | "end") {
            if take_geometry && let Some(other) = their_map.get(key) {
                edits.push((mine.span.clone(), sources.theirs[other.span.clone()].to_owned()));
            }
            continue;
        }
        match (base_map.get(key), their_map.get(key)) {
            (Some(was), Some(other)) if symbol && key.name == "symbol" => whole(sources, mine, was, other, item, "drawing", edits),
            (Some(was), Some(other)) => node(sources, mine, was, other, item, edits),
            (Some(was), None) => {
                if same(was, mine) || item.clash(&field_name(mine)) {
                    edits.push(removal(sources.ours, mine));
                }
            }
            (None, Some(other)) => {
                if !same(mine, other) && item.clash(&field_name(mine)) {
                    edits.push((mine.span.clone(), sources.theirs[other.span.clone()].to_owned()));
                }
            }
            (None, None) => {}
        }
    }
    let mut inserts = Vec::new();
    let mut previous: Option<Key> = None;
    for (key, other) in &their_items {
        if our_keys.contains(key) {
            previous = Some(key.clone());
            continue;
        }
        if base_map.get(key).is_none_or(|was| !same(was, other) && item.clash(&field_name(other))) {
            inserts.push((previous.clone(), *other));
        }
    }
    insert(sources, o, &our_items, &inserts, edits);
}

fn take_atoms(sources: &Sources, o: &List, t: &List, edits: &mut Vec<Edit>) {
    for (mine, other) in atoms(o).into_iter().zip(atoms(t)) {
        edits.push((mine.span(), sources.theirs[other.span()].to_owned()));
    }
}

fn shifted(base: &[(Key, &List)], ours: &[(Key, &List)], theirs: &[(Key, &List)]) -> bool {
    let repeated: HashSet<(&str, &str)> = [base, ours, theirs].into_iter().flatten().filter(|(key, _)| key.occurrence > 0).map(|(key, _)| (key.name, key.identity.as_ref())).collect();
    repeated.into_iter().any(|(name, identity)| {
        let [was, mine, other] = [base, ours, theirs].map(|items| items.iter().filter(|(key, _)| key.name == name && key.identity == identity).map(|(_, list)| *list).collect::<Vec<_>>());
        let equal = |a: &[&List], b: &[&List]| a.len() == b.len() && a.iter().zip(b).all(|(x, y)| same(x, y));
        (mine.len() != was.len() || other.len() != was.len()) && !equal(&mine, &was) && !equal(&other, &was) && !equal(&mine, &other)
    })
}

fn field_name(list: &List) -> String {
    match list.name() {
        "property" => list.atom(0).map_or_else(|| "property".to_owned(), |name| name.text().to_lowercase()),
        "at" => "position".to_owned(),
        "pts" => "shape".to_owned(),
        "pad" => format!("pad {}", list.atom(0).map(|name| name.text().into_owned()).unwrap_or_default()),
        other => other.replace('_', " "),
    }
}

fn geometry_clash(o: &List, b: &List, t: &List) -> bool {
    let shape = |list: &List| {
        let mut text = String::new();
        for child in list.children().filter(|child| matches!(child.name(), "start" | "mid" | "end")) {
            flat(child, &mut text);
        }
        text
    };
    let (o, b, t) = (shape(o), shape(b), shape(t));
    o != t && o != b && t != b
}

fn members(o: &List, b: &List, t: &List) -> String {
    let raw = |list: &List| atoms(list).iter().map(|atom| atom.raw.to_owned()).collect::<Vec<_>>();
    let (mine, was, other) = (raw(o), raw(b), raw(t));
    let kept = mine.iter().filter(|id| !was.contains(id) || other.contains(id));
    let added = other.iter().filter(|id| !was.contains(id) && !mine.contains(id));
    let quoted = atoms(o).first().or(atoms(t).first()).is_some_and(|atom| atom.quoted);
    let words: String = kept.chain(added).map(|id| if quoted { format!(" \"{id}\"") } else { format!(" {id}") }).collect();
    format!("(members{words})")
}

fn leading(source: &str, start: usize) -> usize {
    source[..start].trim_end_matches([' ', '\t', '\r', '\n']).len()
}

fn removal(source: &str, list: &List) -> Edit {
    (leading(source, list.span.start)..list.span.end, String::new())
}

fn insert<'s>(sources: &Sources, parent: &List<'s>, ours: &[(Key<'s>, &List<'s>)], inserts: &[(Option<Key<'s>>, &List<'s>)], edits: &mut Vec<Edit>) {
    let mut grouped: BTreeMap<usize, String> = BTreeMap::new();
    for (after, list) in inserts {
        let anchor = after.as_ref().and_then(|key| ours.iter().find(|(mine, _)| mine == key));
        let anchor = anchor.or_else(|| ours.iter().rev().find(|(mine, _)| mine.name == list.name()));
        let at = anchor.map_or_else(|| leading(sources.ours, parent.span.end - 1), |(_, mine)| mine.span.end);
        let out = grouped.entry(at).or_default();
        out.push_str(&sources.theirs[leading(sources.theirs, list.span.start)..list.span.end]);
    }
    edits.extend(grouped.into_iter().map(|(at, text)| (at..at, text)));
}

pub(super) fn apply(source: &str, mut edits: Vec<Edit>) -> String {
    edits.sort_by_key(|(span, _)| (span.start, span.end));
    let mut out = String::with_capacity(source.len());
    let mut done = 0;
    for (span, text) in edits {
        assert!(span.start >= done, "two edits of one design file overlap");
        out.push_str(&source[done..span.start]);
        out.push_str(&text);
        done = span.end;
    }
    out.push_str(&source[done..]);
    out
}

fn zones<'a, 's>(root: &'a List<'s>) -> impl Iterator<Item = &'a List<'s>> {
    root.children().filter(|child| child.name() == "zone")
}

pub(super) fn without_fills(source: &str) -> Result<String, ParseError> {
    let root = sexpr::parse(source)?;
    let mut edits = Vec::new();
    for zone in zones(&root) {
        edits.extend(zone.children().filter(|child| matches!(child.name(), "filled_polygon" | "fill_segments")).map(|fill| removal(source, fill)));
    }
    Ok(apply(source, edits))
}

pub(super) fn with_fills(merged: &str, filled: &str) -> Result<String, String> {
    let read = |text| sexpr::parse(text).map_err(|error| error.to_string());
    let (into, from) = (read(merged)?, read(filled)?);
    let sources: HashMap<Cow<str>, &List> = zones(&from).map(|zone| (identity(zone), zone)).collect();
    let mut edits = Vec::new();
    for zone in zones(&into) {
        let source = sources.get(&identity(zone)).ok_or_else(|| format!("{} was not found again after the fill", name_of(zone)))?;
        let fills: String = source.children().filter(|child| child.name() == "filled_polygon").map(|fill| filled[leading(filled, fill.span.start)..fill.span.end].to_owned()).collect();
        let at = leading(merged, zone.span.end - 1);
        edits.push((at..at, fills));
    }
    Ok(apply(merged, edits))
}
