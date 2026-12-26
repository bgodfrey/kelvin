use std::collections::HashMap;

use crate::sexpr::{self, List, Node};

use super::scaled::{scale_child, Edits, Scale};
use super::view::{self, Kind};
use super::ViewError;

pub(super) struct Untouched<'s> {
    pub(super) footprints: HashMap<&'s str, ScaledOne<'s>>,
}

pub(super) struct ScaledOne<'s> {
    pub(super) scale: Scale,
    pub(super) raw: [&'s str; 2],
    children: HashMap<String, Child<'s>>,
}

struct Child<'s> {
    read: Vec<String>,
    original: &'s str,
    atoms: Vec<&'s str>,
}

fn tokens<'s>(list: &List<'s>, found: &mut Vec<&'s str>) {
    for node in &list.items {
        match node {
            Node::Atom(atom) => found.push(atom.raw),
            Node::List(child) => {
                found.push("(");
                tokens(child, found);
                found.push(")");
            }
        }
    }
}

fn words(list: &List) -> Vec<String> {
    let mut found = Vec::new();
    tokens(list, &mut found);
    found.into_iter().map(str::to_owned).collect()
}

fn uuid<'s>(list: &List<'s>) -> Option<&'s str> {
    Some(list.child("uuid")?.atom(0)?.raw)
}

impl<'s> Untouched<'s> {
    pub(super) fn of(original: &'s str, before: &List<'s>, kind: Kind) -> Result<Untouched<'s>, ViewError> {
        let mut footprints = HashMap::new();
        if !view::footprints(before).iter().any(|footprint| Scale::of(footprint).is_some()) {
            return Ok(Untouched { footprints });
        }
        let renamed = view::rename(original, kind)?;
        let read = view::tree(&renamed)?;
        let read: HashMap<&str, Vec<String>> = view::footprints(&read)
            .into_iter()
            .flat_map(|footprint| footprint.children())
            .filter_map(|child| Some((uuid(child)?, words(child))))
            .collect();
        for footprint in view::footprints(before) {
            let (Some(scale), Some(id), Some(list)) = (Scale::of(footprint), uuid(footprint), footprint.child("transform").and_then(|transform| transform.child("scale"))) else { continue };
            let raw = [0, 1].map(|index| list.atom(index).map_or("1", |atom| atom.raw));
            let children = footprint
                .children()
                .filter_map(|child| {
                    let id = uuid(child)?;
                    let mut atoms = Vec::new();
                    tokens(child, &mut atoms);
                    Some((id.to_owned(), Child { read: read.get(id)?.clone(), original: &original[child.span.clone()], atoms }))
                })
                .collect();
            footprints.insert(id, ScaledOne { scale, raw, children });
        }
        Ok(Untouched { footprints })
    }
}

impl ScaledOne<'_> {
    pub(super) fn unscaled(&self, merged: &str, footprint: &List, degrees: f64) -> Option<Edits> {
        let mut edits = Vec::new();
        for child in footprint.children().filter(|child| !matches!(child.name(), "zone" | "point")) {
            self.unscale(merged, child, degrees, &mut edits).ok()?;
        }
        Some(edits)
    }

    fn unscale(&self, merged: &str, child: &List, footprint_degrees: f64, edits: &mut Edits) -> Result<(), ViewError> {
        let was = uuid(child).and_then(|id| self.children.get(id));
        if let Some(was) = was.filter(|was| was.read == words(child)) {
            edits.push((child.span.clone(), was.original.to_owned()));
            return Ok(());
        }
        let mut own = Vec::new();
        scale_child(child, self.scale.inverted(), footprint_degrees, &mut own)?;
        if own.is_empty() {
            return Ok(());
        }
        let start = child.span.start;
        let shifted = own.into_iter().map(|(span, text)| (span.start - start..span.end - start, text)).collect();
        let mut text = view::apply(&merged[child.span.clone()], shifted);
        if let Some(was) = was {
            text = snapped(&text, &was.atoms)?;
        }
        edits.push((child.span.clone(), text));
        Ok(())
    }
}

// Forced by KiCad: the inverse of the scale rounds, so a number that an edit left alone keeps the text KiCad wrote.
fn snapped(text: &str, original: &[&str]) -> Result<String, ViewError> {
    let root = sexpr::parse(text)?;
    let mut now = Vec::new();
    tokens(&root, &mut now);
    if now.len() != original.len() {
        return Ok(text.to_owned());
    }
    let mut edits = Vec::new();
    let mut index = 0;
    near(&root, original, &mut index, &mut edits);
    Ok(view::apply(text, edits))
}

fn near(list: &List, original: &[&str], index: &mut usize, edits: &mut Edits) {
    for node in &list.items {
        match node {
            Node::Atom(atom) => {
                let kept = original[*index];
                if let (Some(a), Some(b)) = (atom.f64(), kept.parse::<f64>().ok()) {
                    if a != b && (a - b).abs() <= 2e-6 {
                        edits.push((atom.span(), kept.to_owned()));
                    }
                }
                *index += 1;
            }
            Node::List(child) => {
                *index += 1;
                near(child, original, index, edits);
                *index += 1;
            }
        }
    }
}
