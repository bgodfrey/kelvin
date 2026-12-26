use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::Serialize;

use crate::geom::V2;
use crate::geom::corner_strategy::CornerStrategy;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::gerber::{Circuit, DrillHole};

const COPPER_SLACK: i32 = 50_000;
const COPPER_AREA: f64 = 2e10;
const HOLE_SLACK: i32 = 150_000;
const SIZE_SLACK: i32 = 110_000;
const OUTLINE_SLACK: i32 = 300_000;
const SHOWN_PER_KIND: usize = 50;
const SHOWN_SHAPES: usize = 5;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    ConnectionLost,
    ConnectionAdded,
    HoleMissing,
    CopperMissing,
    OutlineMissing,
    OutlineExtra,
    HoleExtra,
    CopperExtra,
    HoleSize,
    HolePlating,
}

#[derive(Debug, Clone, Serialize)]
pub struct Difference {
    pub kind: Kind,
    pub layer: Option<String>,
    #[serde(serialize_with = "millimetres")]
    pub at: V2,
    pub text: String,
}

impl Difference {
    pub fn place(&self) -> String {
        format!("{:.2}, {:.2} mm", f64::from(self.at.x) / 1e6, f64::from(self.at.y) / 1e6)
    }
}

fn millimetres<S: serde::Serializer>(at: &V2, serializer: S) -> Result<S::Ok, S::Error> {
    [f64::from(at.x) / 1e6, f64::from(at.y) / 1e6].serialize(serializer)
}

#[derive(Debug, Default, Serialize)]
pub struct LayerCopper {
    pub layer: String,
    pub old_mm2: f64,
    pub missing_mm2: f64,
    pub extra_mm2: f64,
    pub shape_missing_mm2: f64,
    pub shape_extra_mm2: f64,
    pub shape_spots: usize,
    pub shapes: Vec<Difference>,
}

impl LayerCopper {
    pub fn shape_total(&self) -> String {
        format!("{}: {:.1} mm\u{b2} gone, {:.1} mm\u{b2} new", self.layer, self.shape_missing_mm2, self.shape_extra_mm2)
    }
}

#[derive(Debug, Default, Serialize)]
pub struct Comparison {
    pub copper: Vec<LayerCopper>,
    pub old_holes: usize,
    pub holes_found: usize,
    pub new_holes: usize,
    pub outline_compared: bool,
    pub edge_skipped: Option<&'static str>,
    pub layers_not_compared: Vec<String>,
    pub old_connections: usize,
    pub totals: BTreeMap<Kind, usize>,
    pub differences: Vec<Difference>,
}

impl Comparison {
    fn add(&mut self, kind: Kind, layer: Option<&str>, at: V2, text: String) {
        let count = self.totals.entry(kind).or_default();
        *count += 1;
        if *count <= SHOWN_PER_KIND {
            self.differences.push(Difference { kind, layer: layer.map(str::to_owned), at, text });
        }
    }

    pub fn total(&self) -> usize {
        self.totals.values().sum()
    }

    pub fn shaped_layers(&self) -> Vec<&str> {
        self.copper.iter().filter(|row| row.shape_spots > 0).map(|row| row.layer.as_str()).collect()
    }
}

struct Near {
    cells: HashMap<(i32, i32), Vec<(V2, usize)>>,
    size: i32,
}

impl Near {
    fn new(size: i32, points: impl Iterator<Item = (V2, usize)>) -> Near {
        let mut cells: HashMap<(i32, i32), Vec<(V2, usize)>> = HashMap::new();
        for (at, id) in points {
            cells.entry((at.x.div_euclid(size), at.y.div_euclid(size))).or_default().push((at, id));
        }
        Near { cells, size }
    }

    fn within(&self, at: V2) -> impl Iterator<Item = (V2, usize)> + '_ {
        let (x, y) = (at.x.div_euclid(self.size), at.y.div_euclid(self.size));
        let reach = i64::from(self.size);
        (x - 1..=x + 1)
            .flat_map(move |x| (y - 1..=y + 1).map(move |y| (x, y)))
            .flat_map(|cell| self.cells.get(&cell).into_iter().flatten())
            .copied()
            .filter(move |(other, _)| (i64::from(other.x) - i64::from(at.x)).abs() <= reach && (i64::from(other.y) - i64::from(at.y)).abs() <= reach)
    }
}

fn centre_of(points: impl Iterator<Item = V2>) -> Option<(V2, V2)> {
    points.fold(None, |found, p| {
        let (min, max) = found.unwrap_or((p, p));
        Some((V2::new(min.x.min(p.x), min.y.min(p.y)), V2::new(max.x.max(p.x), max.y.max(p.y))))
    })
}

fn flashes(circuit: &Circuit) -> Vec<(V2, i32)> {
    circuit.holes.iter().map(|hole| (hole.centre(), hole.drill)).chain(circuit.lands.iter().filter(|land| land.layer == 0).map(|land| (land.at, land.size.x.min(land.size.y)))).collect()
}

pub(super) fn align(old: &Circuit, new: &Circuit) -> (V2, f64) {
    let theirs = flashes(old);
    let ours = flashes(new);
    let mut votes: HashMap<(i32, i32), (usize, V2)> = HashMap::new();
    let step = (theirs.len() / 150).max(1);
    for &(from, size) in theirs.iter().step_by(step) {
        for &(to, other) in &ours {
            if (size - other).abs() <= SIZE_SLACK {
                let offset = to - from;
                let entry = votes.entry((offset.x / 20_000, offset.y / 20_000)).or_insert((0, offset));
                entry.0 += 1;
            }
        }
    }
    let mut candidates: Vec<((i32, i32), (usize, V2))> = votes.into_iter().collect();
    candidates.sort_by_key(|(cell, (count, _))| (std::cmp::Reverse(*count), *cell));
    let mut offsets: Vec<V2> = candidates.iter().take(8).map(|(_, (_, offset))| *offset).collect();
    if let (Some((a, b)), Some((c, d))) = (old.extent, new.extent) {
        offsets.push(c - a);
        offsets.push(d - b);
    }
    offsets.push(V2::ZERO);
    let near = Near::new(HOLE_SLACK, ours.iter().enumerate().map(|(id, (at, _))| (*at, id)));
    let found = |offset: V2| theirs.iter().filter(|(at, _)| near.within(*at + offset).next().is_some()).count();
    let best = offsets.into_iter().map(|offset| (found(offset), offset)).max_by_key(|(count, _)| *count).unwrap_or((0, V2::ZERO));
    let share = if theirs.is_empty() { 0.0 } else { best.0 as f64 / theirs.len() as f64 };
    (best.1, share)
}

fn layer_name(circuit: &Circuit, layer: usize) -> String {
    circuit.copper.get(layer).map_or_else(String::new, |file| file.layer.name().to_owned())
}

fn matching_layer(old: &Circuit, new: &Circuit, layer: usize) -> Option<usize> {
    if old.copper.len() == new.copper.len() {
        return Some(layer);
    }
    new.copper.iter().position(|file| file.layer == old.copper[layer].layer)
}

struct Spot {
    at: V2,
    area: f64,
    outline: ShapePolySet,
}

impl Spot {
    fn lies_in(mut self, areas: &ShapePolySet) -> bool {
        self.outline.boolean_subtract(areas);
        self.outline.area() < COPPER_AREA
    }
}

fn filled_areas(old: &Circuit, layer: usize, offset: V2, zones: &[(Vec<String>, Vec<V2>)], name: &str) -> ShapePolySet {
    let mut areas = old.region_set(layer);
    areas.move_by(offset);
    for (_, points) in zones.iter().filter(|(layers, _)| layers.iter().any(|layer| layer == name)) {
        let outline = areas.new_outline();
        for point in points {
            areas.append(*point, outline, -1);
        }
    }
    areas.inflate(2 * COPPER_SLACK, CornerStrategy::RoundAllCorners, 5_000, false);
    areas
}

fn leftovers(from: &ShapePolySet, other: &ShapePolySet) -> Vec<Spot> {
    let mut grown = other.clone();
    grown.inflate(COPPER_SLACK, CornerStrategy::RoundAllCorners, 5_000, false);
    let mut rest = from.clone();
    rest.boolean_subtract(&grown);
    let ring = |points: &[V2]| {
        let mut set = ShapePolySet::new();
        let outline = set.new_outline();
        for point in points {
            set.append(*point, outline, -1);
        }
        set.area()
    };
    let mut found = Vec::new();
    for index in 0..rest.outline_count() {
        let points = rest.coutline(index).cpoints();
        let area = ring(points) - (0..rest.hole_count(index)).map(|hole| ring(rest.chole(index, hole).cpoints())).sum::<f64>();
        if area >= COPPER_AREA
            && let Some((min, max)) = centre_of(points.iter().copied())
        {
            let mut outline = ShapePolySet::new();
            let index = outline.new_outline();
            for point in points {
                outline.append(*point, index, -1);
            }
            found.push(Spot { at: V2::new(min.x + (max.x - min.x) / 2, min.y + (max.y - min.y) / 2), area, outline });
        }
    }
    found
}

fn copper(old: &Circuit, new: &Circuit, offset: V2, zones: &[(Vec<String>, Vec<V2>)], out: &mut Comparison) {
    let mut used = BTreeSet::new();
    for layer in 0..old.copper.len() {
        let name = layer_name(old, layer);
        let mut theirs = old.copper_set(layer);
        theirs.move_by(offset);
        let ours = match matching_layer(old, new, layer) {
            Some(at) => {
                used.insert(at);
                new.copper_set(at)
            }
            None => ShapePolySet::new(),
        };
        let mut row = LayerCopper { layer: name.clone(), old_mm2: theirs.area() / 1e12, ..LayerCopper::default() };
        let areas = filled_areas(old, layer, offset, zones, &name);
        let mut shapes: Vec<(f64, Difference)> = Vec::new();
        for (kind, from, other, word) in [(Kind::CopperMissing, &theirs, &ours, "gone"), (Kind::CopperExtra, &ours, &theirs, "new")] {
            for spot in leftovers(from, other) {
                let (at, mm2) = (spot.at, spot.area / 1e12);
                let missing = kind == Kind::CopperMissing;
                *if missing { &mut row.missing_mm2 } else { &mut row.extra_mm2 } += mm2;
                let text = format!("{mm2:.2} mm\u{b2} of copper on {name} is {word}");
                if spot.lies_in(&areas) {
                    *if missing { &mut row.shape_missing_mm2 } else { &mut row.shape_extra_mm2 } += mm2;
                    row.shape_spots += 1;
                    shapes.push((mm2, Difference { kind, layer: Some(name.clone()), at, text }));
                } else {
                    out.add(kind, Some(&name), at, text);
                }
            }
        }
        shapes.sort_by(|a, b| b.0.total_cmp(&a.0));
        row.shapes = shapes.into_iter().take(SHOWN_SHAPES).map(|(_, difference)| difference).collect();
        out.copper.push(row);
    }
    out.layers_not_compared = (0..new.copper.len()).filter(|at| !used.contains(at) && new.copper_set(*at).area() > 0.0).map(|at| layer_name(new, at)).collect();
}

fn same_slot(old: &DrillHole, new: &DrillHole) -> bool {
    let (was, now) = (old.end - old.start, new.end - new.start);
    (now - was).euclidean_norm() <= SIZE_SLACK || (now + was).euclidean_norm() <= SIZE_SLACK
}

fn shape(hole: &DrillHole) -> String {
    let width = f64::from(hole.drill) / 1e6;
    match hole.slot_length() {
        Some(length) => format!("{width:.2} x {:.2} mm slot", f64::from(length) / 1e6),
        None => format!("{width:.2} mm hole"),
    }
}

fn holes(old: &Circuit, new: &Circuit, offset: V2, out: &mut Comparison) {
    let near = Near::new(HOLE_SLACK, new.holes.iter().enumerate().map(|(id, hole)| (hole.centre(), id)));
    let mut taken = BTreeSet::new();
    let size = |hole: &DrillHole| f64::from(hole.drill) / 1e6;
    for hole in old.holes.iter().filter(|hole| hole.drill > 10_000) {
        let at = hole.centre() + offset;
        let found = near.within(at).filter(|(_, id)| !taken.contains(id)).min_by_key(|(other, id)| ((*other - at).euclidean_norm(), (new.holes[*id].drill - hole.drill).abs()));
        let Some((_, id)) = found else {
            out.add(Kind::HoleMissing, None, at, format!("The {:.2} mm hole here is gone", size(hole)));
            continue;
        };
        taken.insert(id);
        out.holes_found += 1;
        let other = &new.holes[id];
        if (other.drill - hole.drill).abs() > SIZE_SLACK || !same_slot(hole, other) {
            let (was, now) = (shape(hole), shape(other));
            let text = if was == now { "This slot now points another way".to_owned() } else { format!("This was a {was} and is now a {now}") };
            out.add(Kind::HoleSize, None, at, text);
        }
        if other.plated != hole.plated {
            let text = if hole.plated { "This hole was plated and is now unplated" } else { "This hole was unplated and is now plated" };
            out.add(Kind::HolePlating, None, at, text.to_owned());
        }
    }
    for (id, hole) in new.holes.iter().enumerate() {
        if !taken.contains(&id) {
            out.add(Kind::HoleExtra, None, hole.centre(), format!("A {:.2} mm hole here is not in the old files", size(hole)));
        }
    }
    out.old_holes = old.holes.iter().filter(|hole| hole.drill > 10_000).count();
    out.new_holes = new.holes.len();
}

fn outline(old: &Circuit, new: &Circuit, offset: V2, out: &mut Comparison) {
    let theirs: Vec<V2> = old.outline_points(OUTLINE_SLACK).into_iter().map(|point| point + offset).collect();
    let ours = new.outline_points(OUTLINE_SLACK / 2);
    if theirs.is_empty() {
        out.edge_skipped = Some("the old files have none.");
        return;
    }
    if ours.is_empty() {
        out.edge_skipped = Some("this board has none.");
        return;
    }
    let apart = |from: &[V2], to: &[V2]| -> Vec<V2> {
        let near = Near::new(OUTLINE_SLACK, to.iter().enumerate().map(|(id, at)| (*at, id)));
        from.iter().copied().filter(|at| near.within(*at).next().is_none()).collect()
    };
    let lost = apart(&theirs, &ours);
    if lost.len() * 2 > theirs.len() {
        out.edge_skipped = Some("most of the old one is not on this one. The size may differ, or it was drawn on another layer.");
        return;
    }
    out.outline_compared = true;
    let extra = apart(&ours, &theirs);
    for (kind, points, words) in [(Kind::OutlineMissing, lost, "The board edge here is not where it was"), (Kind::OutlineExtra, extra, "A board edge here is not in the old files")] {
        let mut shown: Vec<V2> = Vec::new();
        for at in points {
            if shown.iter().all(|other| (*other - at).euclidean_norm() > 10 * OUTLINE_SLACK) {
                shown.push(at);
                out.add(kind, Some("Edge.Cuts"), at, words.to_owned());
            }
        }
    }
}

fn connections(old: &Circuit, new: &Circuit, offset: V2, out: &mut Comparison) {
    let mut ours_of: BTreeMap<u32, BTreeMap<u32, (usize, V2)>> = BTreeMap::new();
    let mut theirs_of: BTreeMap<u32, BTreeMap<u32, (usize, V2)>> = BTreeMap::new();
    for pad in &old.pads {
        let Some(&land) = pad.lands.first() else { continue };
        let Some(layer) = matching_layer(old, new, old.lands[land].layer) else { continue };
        let at = pad.at + offset;
        let ours = new.net_at(layer, old.lands[land].at + offset);
        if ours == 0 {
            continue;
        }
        theirs_of.entry(pad.net).or_default().entry(ours).or_insert((0, at)).0 += 1;
        ours_of.entry(ours).or_default().entry(pad.net).or_insert((0, at)).0 += 1;
    }
    out.old_connections = old.nets.iter().filter(|net| net.pads.len() > 1).count();
    let odd_one = |parts: &BTreeMap<u32, (usize, V2)>| parts.values().min_by_key(|(count, at)| (*count, at.x, at.y)).map(|(_, at)| *at);
    let name = |net: u32| {
        let name = &old.nets[net as usize - 1].name;
        if name.is_empty() { String::new() } else { format!(" of net {name}") }
    };
    for (net, parts) in &theirs_of {
        if parts.len() > 1
            && let Some(at) = odd_one(parts)
        {
            out.add(Kind::ConnectionLost, None, at, format!("Pads{} that were joined are now in {} separate pieces", name(*net), parts.len()));
        }
    }
    let all_joins_known = old.copper.len() >= new.copper.len() && (!old.holes.is_empty() || new.holes.is_empty());
    for parts in ours_of.values().filter(|_| all_joins_known) {
        if parts.len() > 1
            && let Some(at) = odd_one(parts)
        {
            out.add(Kind::ConnectionAdded, None, at, format!("Copper here now joins {} groups of pads that were apart", parts.len()));
        }
    }
}

pub(super) fn compare(old: &Circuit, new: &Circuit, offset: V2, zones: &[(Vec<String>, Vec<V2>)]) -> Comparison {
    let mut out = Comparison::default();
    connections(old, new, offset, &mut out);
    if old.holes.is_empty() {
        out.new_holes = new.holes.len();
    } else {
        holes(old, new, offset, &mut out);
    }
    copper(old, new, offset, zones, &mut out);
    outline(old, new, offset, &mut out);
    out.differences.sort_by_key(|difference| difference.kind);
    out
}
