use std::collections::HashSet;

use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::kiid::Kiid;
use crate::sch::bounding_box::{label_bbox, symbol_body_bbox, symbol_field_bbox, text_bbox};
use crate::sch::common::{Color, LineStyle, Stroke};
use crate::sch::connectivity::items::is_point_on_segment;
use crate::sch::field::{Field, FieldId};
use crate::sch::items::{Junction, Line, LineLayer};
use crate::sch::label::{Label, SpinStyle, set_spin_style};
use crate::sch::lib_symbol::LibItem;
use crate::sch::screen::SchItem;
use crate::sch::symbol::Symbol;
use crate::sch::wires;

use super::GRID;
use crate::core::CommandError;
use crate::core::commit::Commit;
use crate::core::design::{Design, DocId, Item};
use crate::core::sch_create::shown_reference;
use crate::core::sch_edit::autoplace_placed_label;

const TOUCH: i32 = 2000;
const GAP: i32 = 5000;
const KISS: i32 = 1000;
const NUMBER: i32 = 14_000;
const CROSS: i32 = 6_350;
const EDGE: i32 = 100_000;
const PASSES: usize = 4;

#[derive(Clone, Copy)]
struct Area(i32, i32, i32, i32);

impl Area {
    fn of(a: V2, b: V2) -> Area {
        Area(a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y))
    }

    fn boxed(bbox: Box2I) -> Area {
        Area::of(bbox.origin(), bbox.end())
    }

    fn inner(self, by: i32) -> Area {
        Area(self.0 + by, self.1 + by, self.2 - by, self.3 - by)
    }

    fn spaced(self) -> Area {
        Area(self.0 - GAP, self.1 + KISS, self.2 + GAP, self.3 - KISS)
    }

    fn meets(self, other: Area) -> bool {
        self.0 <= other.2 && other.0 <= self.2 && self.1 <= other.3 && other.1 <= self.3
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Owner {
    Field(Kiid, usize),
    Label(Kiid),
    Note(Kiid),
}

#[derive(Clone, Default)]
struct Scene {
    texts: Vec<(Owner, String, Area)>,
    shapes: Vec<(String, Area)>,
    wires: Vec<(V2, V2)>,
    pins: Vec<V2>,
    anchors: Vec<(Owner, V2)>,
}

impl Scene {
    fn read(design: &Design, doc: DocId) -> Scene {
        let screen = design.screen(doc);
        let mut scene = Scene::default();
        for item in &screen.items {
            match item {
                SchItem::Symbol(symbol) => scene.symbol(design, doc, symbol),
                SchItem::Label(label) => {
                    scene.anchors.push((Owner::Label(label.uuid), label.text.pos));
                    scene.texts.push((Owner::Label(label.uuid), format!("label {}", label.text.text), label_area(design, label)));
                }
                SchItem::Text(text) => scene.texts.push((Owner::Note(text.uuid), "a note".to_owned(), Area::boxed(text_bbox(&text.text, &text.text.text)))),
                SchItem::Line(line) if line.layer == LineLayer::Wire => scene.wires.push((line.start, line.end)),
                SchItem::NoConnect(flag) => {
                    let half = V2::new(CROSS, CROSS);
                    scene.shapes.push(("a no-connect cross".to_owned(), Area::of(flag.position - half, flag.position + half)));
                }
                _ => {}
            }
        }
        scene
    }

    fn symbol(&mut self, design: &Design, doc: DocId, symbol: &Symbol) {
        let lib = design.screen(doc).lib_symbols.get(&symbol.sch_symbol_library_name());
        let reference = shown_reference(design, doc, symbol);
        for (index, field) in symbol.fields.iter().enumerate().filter(|(_, field)| field.text.visible && !field.text.text.is_empty()) {
            self.texts.push((Owner::Field(symbol.uuid, index), format!("\"{}\" of {reference}", shown(field, &reference)), Area::boxed(symbol_field_bbox(symbol, field, shown(field, &reference)))));
        }
        let body = symbol_body_bbox(symbol, lib, false, design.drawing.max_error);
        if body.width() != 0 && body.height() != 0 {
            self.shapes.push((format!("the body of {reference}"), Area::boxed(body)));
        }
        for pin in wires::symbol_pins(symbol, lib) {
            self.pins.push(pin.position);
            let length = symbol.pins.iter().find(|held| held.uuid == pin.uuid).and_then(|held| held.lib_pin).and_then(|index| match lib?.items.get(index) {
                Some(LibItem::Pin(held)) if held.visible => Some(held.length),
                _ => None,
            });
            let Some(length) = length.filter(|length| *length > 0) else { continue };
            let outward = crate::core::sch_create::pin_outward(symbol, lib, pin.uuid);
            let root = pin.position - V2::new(outward.x.signum() * length, outward.y.signum() * length);
            let number = match lib {
                Some(lib) if lib.show_pin_numbers && outward.y == 0 => V2::new(0, -NUMBER),
                Some(lib) if lib.show_pin_numbers => V2::new(-NUMBER, 0),
                _ => V2::ZERO,
            };
            self.shapes.push((format!("a pin of {reference}"), Area::of(pin.position, root + number)));
        }
    }

    fn hits(&self, own: Owner, area: Area) -> Vec<&str> {
        let texts = self.texts.iter().filter(|(owner, _, held)| *owner != own && area.spaced().meets(held.spaced())).map(|(_, name, _)| name.as_str());
        let tight = area.inner(TOUCH);
        let shapes = self.shapes.iter().filter(|(_, held)| tight.meets(*held)).map(|(name, _)| name.as_str());
        let named = self.anchors.iter().find(|(owner, _)| *owner == own).map(|(_, at)| *at);
        let along = |a: V2, b: V2| named.is_some_and(|at| is_point_on_segment(a, b, at) && if area.2 - area.0 > area.3 - area.1 { a.y == b.y } else { a.x == b.x });
        let lines = self.wires.iter().filter(|(a, b)| tight.meets(Area::of(*a, *b)) && !along(*a, *b)).map(|_| "a wire");
        texts.chain(shapes).chain(lines).collect()
    }

    fn clear(&self, own: Owner, area: Area) -> bool {
        area.0 >= EDGE && area.1 >= EDGE && self.hits(own, area).is_empty()
    }

    fn joined(&self, at: V2) -> Vec<(V2, V2)> {
        let mut held: Vec<(V2, V2)> = self.wires.iter().copied().filter(|(a, b)| is_point_on_segment(*a, *b, at)).collect();
        loop {
            let more: Vec<(V2, V2)> = self.wires.iter().copied().filter(|&(a, b)| !held.contains(&(a, b)) && held.iter().any(|&(c, d)| a == c || a == d || b == c || b == d)).collect();
            if more.is_empty() {
                return held;
            }
            held.extend(more);
        }
    }
}

fn shown<'a>(field: &'a Field, reference: &'a str) -> &'a str {
    if field.id == FieldId::Reference { reference } else { &field.text.text }
}

fn label_area(design: &Design, label: &Label) -> Area {
    Area::boxed(label_bbox(label, &label.text.text, &design.drawing, &|_| String::new()))
}

pub fn crowded_texts(design: &Design, doc: DocId) -> Vec<String> {
    let scene = Scene::read(design, doc);
    let mut found = Vec::new();
    for (index, (owner, name, area)) in scene.texts.iter().enumerate() {
        let later: HashSet<&str> = scene.texts[index + 1..].iter().map(|(_, name, _)| name.as_str()).collect();
        for other in scene.hits(*owner, *area) {
            let text = scene.texts.iter().any(|(_, held, _)| held == other);
            if !text || later.contains(other) {
                found.push(format!("{name} over {other}"));
            }
        }
    }
    found
}

fn around(centre: V2) -> Vec<V2> {
    let step = GRID / 2;
    let mut moves: Vec<V2> = (-24..=24).flat_map(|y| (-24..=24).map(move |x| V2::new(x * step, y * step))).collect();
    moves.sort_by_key(|by| (i64::from(by.x - centre.x).pow(2) + i64::from(by.y - centre.y).pow(2), by.y, by.x));
    moves
}

fn field_moved(symbol: &Symbol, field: &Field, text: &str, by: V2) -> Field {
    let corner = |field: &Field| symbol_field_bbox(symbol, field, text).origin();
    let start = corner(field);
    let probe = |step: V2| {
        let mut next = field.clone();
        next.text.pos += step;
        corner(&next) - start
    };
    let (right, down) = (probe(V2::new(GRID, 0)), probe(V2::new(0, GRID)));
    let along = |axis: V2| ((i64::from(by.x) * i64::from(axis.x) + i64::from(by.y) * i64::from(axis.y)) / i64::from(GRID)) as i32;
    let mut next = field.clone();
    next.text.pos += V2::new(along(right), along(down));
    next
}

fn move_field(commit: &mut Commit, doc: DocId, scene: &Scene, id: Kiid, index: usize) -> Result<bool, CommandError> {
    let design = commit.design();
    let Some(symbol) = design.screen(doc).items.iter().find_map(|item| match item { SchItem::Symbol(symbol) if symbol.uuid == id => Some(symbol), _ => None }) else { return Ok(false) };
    let reference = shown_reference(design, doc, symbol);
    let area = |field: &Field| Area::boxed(symbol_field_bbox(symbol, field, shown(field, &reference)));
    let visible: Vec<usize> = scene.texts.iter().filter_map(|(owner, ..)| match owner { Owner::Field(held, index) if *held == id => Some(*index), _ => None }).collect();
    let others = Scene { texts: scene.texts.iter().filter(|(owner, ..)| !matches!(owner, Owner::Field(held, _) if *held == id)).cloned().collect(), ..scene.clone() };
    let apart = visible.iter().enumerate().all(|(at, &one)| visible[at + 1..].iter().all(|&other| !area(&symbol.fields[one]).spaced().meets(area(&symbol.fields[other]).spaced())));
    let moved = |scene: &Scene, indices: &[usize]| {
        let boxes = indices.iter().map(|&index| area(&symbol.fields[index])).reduce(|a, b| Area(a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)))?;
        let centre = V2::new((boxes.0 + boxes.2) / 2 - symbol.position.x, (boxes.1 + boxes.3) / 2 - symbol.position.y);
        around(centre).into_iter().find_map(|target| {
            indices.iter().map(|&index| {
                let field = &symbol.fields[index];
                let next = field_moved(symbol, field, shown(field, &reference), target - centre);
                scene.clear(Owner::Field(id, index), area(&next)).then_some((index, next))
            }).collect::<Option<Vec<(usize, Field)>>>()
        })
    };
    let together = if apart && visible.len() > 1 { moved(&others, &visible) } else { None };
    let Some(found) = together.or_else(|| moved(scene, &[index])) else { return Ok(false) };
    commit.modify(doc, id, |item| {
        if let Item::Sch(SchItem::Symbol(symbol)) = item {
            for (index, next) in found {
                symbol.fields[index] = next;
            }
        }
    })?;
    Ok(true)
}

fn turned_at(design: &Design, doc: DocId, label: &Label, at: V2, spin: usize) -> Label {
    let mut next = label.clone();
    let by = at - next.text.pos;
    next.text.pos = at;
    for field in &mut next.fields {
        field.text.pos += by;
    }
    let style = [SpinStyle::Right, SpinStyle::Bottom, SpinStyle::Left, SpinStyle::Up][spin];
    let centers = next.centers_vertically();
    set_spin_style(&mut next.text, style, centers);
    autoplace_placed_label(design, doc, &mut next);
    next
}

fn move_label(commit: &mut Commit, doc: DocId, scene: &Scene, id: Kiid) -> Result<bool, CommandError> {
    let design = commit.design();
    let Some(label) = design.screen(doc).items.iter().find_map(|item| match item { SchItem::Label(label) if label.uuid == id => Some(label), _ => None }) else { return Ok(false) };
    let home = label.text.pos;
    let net = scene.joined(home);
    let own = |at: V2| net.iter().any(|&(a, b)| is_point_on_segment(a, b, at));
    let foreign = |at: V2| scene.wires.iter().any(|&(a, b)| !net.contains(&(a, b)) && is_point_on_segment(a, b, at));
    let mut spots = vec![home];
    for &(a, b) in &net {
        let length = (b.x - a.x).abs().max((b.y - a.y).abs()) / GRID;
        let step = V2::new((b.x - a.x).signum() * GRID, (b.y - a.y).signum() * GRID);
        spots.extend((0..=length).map(|count| a + V2::new(step.x * count, step.y * count)));
    }
    spots.sort_by_key(|at| (i64::from(at.x - home.x).pow(2) + i64::from(at.y - home.y).pow(2), at.y, at.x));
    spots.dedup();
    let ways_out: HashSet<(i32, i32)> = net.iter().filter(|&&(a, b)| is_point_on_segment(a, b, home)).flat_map(|&(a, b)| [a, b]).filter(|&end| end != home).map(|end| ((end.x - home.x).signum(), (end.y - home.y).signum())).collect();
    if ways_out.is_empty() && !scene.pins.contains(&home) {
        return Ok(false);
    }
    let free_end = !scene.pins.contains(&home) && ways_out.len() == 1;
    if free_end {
        spots = vec![home];
    }
    let fits = |next: &Label| scene.clear(Owner::Label(id), label_area(design, next));
    for &at in spots.iter().filter(|&&at| !foreign(at) && (own(at) || at == home)) {
        if let Some(next) = (0..4).map(|spin| turned_at(design, doc, label, at, spin)).find(|next| fits(next)) {
            commit.replace(doc, id, Item::Sch(SchItem::Label(next)))?;
            return Ok(true);
        }
    }
    let open = |from: V2, to: V2| {
        let step = V2::new((to.x - from.x).signum() * GRID / 2, (to.y - from.y).signum() * GRID / 2);
        let path = Area::of(from + step, to);
        !scene.shapes.iter().any(|(_, held)| path.meets(*held))
            && !scene.wires.iter().any(|&(a, b)| path.meets(Area::of(a, b)))
            && !scene.pins.iter().any(|pin| path.meets(Area::of(*pin, *pin)))
            && !scene.texts.iter().any(|(owner, _, held)| *owner != Owner::Label(id) && path.meets(held.inner(TOUCH)))
    };
    let ways = [V2::new(1, 0), V2::new(0, 1), V2::new(-1, 0), V2::new(0, -1)];
    let by = |way: V2, length: i32| V2::new(way.x * length * GRID, way.y * length * GRID);
    let mut stub = None;
    'search: for (first, second) in [(2, 0), (4, 0), (6, 0), (8, 0), (12, 0), (16, 0), (2, 2), (2, 4), (4, 4), (2, 8), (4, 8), (8, 4), (8, 8), (2, 12), (12, 8)] {
        for &from in &spots {
            for (spin, way) in ways.into_iter().enumerate() {
                let elbow = from + by(way, first);
                if !open(from, elbow) {
                    continue;
                }
                let turns: &[usize] = if second == 0 { &[0] } else { &[1, 3] };
                for &turn in turns {
                    let facing = (spin + turn) % 4;
                    let end = elbow + by(ways[facing], second);
                    if second != 0 && !open(elbow, end) {
                        continue;
                    }
                    let next = turned_at(design, doc, label, end, facing);
                    let path = if second == 0 { vec![from, end] } else { vec![from, elbow, end] };
                    if fits(&next) {
                        stub = Some((path, next));
                        break 'search;
                    }
                }
            }
        }
    }
    let Some((path, next)) = stub else { return if free_end { off_its_stub(commit, doc, scene, label.clone(), &net) } else { Ok(false) } };
    let from = path[0];
    let branches = scene.wires.iter().filter(|&&(a, b)| a == from || b == from).count() + 2 * scene.wires.iter().filter(|&&(a, b)| a != from && b != from && is_point_on_segment(a, b, from)).count() + usize::from(scene.pins.contains(&from));
    commit.replace(doc, id, Item::Sch(SchItem::Label(next)))?;
    for leg in path.windows(2) {
        let line = Line { endings: Default::default(), layer: LineLayer::Wire, start: leg[0], end: leg[1], stroke: Stroke::new(0, LineStyle::Default), uuid: Kiid::random() };
        commit.add(doc, Item::Sch(SchItem::Line(line)))?;
    }
    if branches >= 2 {
        commit.add(doc, Item::Sch(SchItem::Junction(Junction { position: from, diameter: 0, color: Color::UNSPECIFIED, uuid: Kiid::random() })))?;
    }
    Ok(true)
}

fn off_its_stub(commit: &mut Commit, doc: DocId, scene: &Scene, label: Label, net: &[(V2, V2)]) -> Result<bool, CommandError> {
    let (id, home) = (label.uuid, label.text.pos);
    let Some(&(a, b)) = net.iter().find(|&&(a, b)| a == home || b == home) else { return Ok(false) };
    let root = if a == home { b } else { a };
    let rest: Vec<(V2, V2)> = net.iter().copied().filter(|&wire| wire != (a, b) && wire != (b, a)).collect();
    let mut spots: Vec<V2> = rest.iter().flat_map(|&(a, b)| {
        let length = (b.x - a.x).abs().max((b.y - a.y).abs()) / GRID;
        let step = V2::new((b.x - a.x).signum() * GRID, (b.y - a.y).signum() * GRID);
        (0..=length).map(move |count| a + V2::new(step.x * count, step.y * count))
    }).collect();
    spots.sort_by_key(|at| (i64::from(at.x - home.x).pow(2) + i64::from(at.y - home.y).pow(2), at.y, at.x));
    spots.dedup();
    let foreign = |at: V2| scene.wires.iter().any(|&(a, b)| !net.contains(&(a, b)) && is_point_on_segment(a, b, at));
    let design = commit.design();
    let Some(next) = spots.into_iter().filter(|&at| !foreign(at)).flat_map(|at| (0..4).map(move |spin| (at, spin))).map(|(at, spin)| turned_at(design, doc, &label, at, spin)).find(|next| scene.clear(Owner::Label(id), label_area(design, next))) else {
        return Ok(false);
    };
    let plain = rest.iter().filter(|&&(a, b)| a == root || b == root).count() <= 2 && !rest.iter().any(|&(a, b)| a != root && b != root && is_point_on_segment(a, b, root)) && !scene.pins.contains(&root);
    let gone: Vec<Kiid> = design.screen(doc).items.iter().filter_map(|item| match item {
        SchItem::Line(line) if line.layer == LineLayer::Wire && [(a, b), (b, a)].contains(&(line.start, line.end)) => Some(line.uuid),
        SchItem::Junction(junction) if plain && junction.position == root => Some(junction.uuid),
        _ => None,
    }).collect();
    commit.replace(doc, id, Item::Sch(SchItem::Label(next)))?;
    for item in gone {
        commit.remove(doc, item)?;
    }
    Ok(true)
}

pub(super) fn declutter(commit: &mut Commit, doc: DocId, mine: &HashSet<Kiid>) -> Result<(), CommandError> {
    let mut scene = Scene::read(commit.design(), doc);
    for _ in 0..PASSES {
        let owners: Vec<Owner> = scene.texts.iter().map(|(owner, ..)| *owner).collect();
        for owner in owners {
            let Some(&(_, _, area)) = scene.texts.iter().find(|(held, ..)| *held == owner) else { continue };
            if scene.hits(owner, area).is_empty() {
                continue;
            }
            let moved = match owner {
                Owner::Field(id, index) if mine.contains(&id) => move_field(commit, doc, &scene, id, index)?,
                Owner::Label(id) if mine.contains(&id) => move_label(commit, doc, &scene, id)?,
                _ => false,
            };
            if moved {
                scene = Scene::read(commit.design(), doc);
            }
        }
    }
    Ok(())
}
