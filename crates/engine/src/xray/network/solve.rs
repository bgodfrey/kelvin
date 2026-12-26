use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use faer::linalg::solvers::Solve;
use faer::sparse::linalg::solvers::{Llt, SymbolicLlt};
use faer::sparse::{Argsort, Pair, SparseColMat, SymbolicSparseColMat, Triplet};
use rayon::prelude::*;

use super::{Celsius, Element, Joined, LinkSegment, Network, PerUnknown, Segment, Stamp, SupplyNodes, Unknown, resistor};
use crate::xray::{Stop, XrayError};

pub(super) const TIED: f64 = 1e4;

struct Part {
    root: Unknown,
    nodes: Vec<Unknown>,
    free: Vec<Unknown>,
    held: Vec<Unknown>,
    supplies: Vec<usize>,
    boundary: Vec<(usize, Unknown, f64)>,
    factor: Option<(u64, Arc<Llt<usize, f64>>)>,
}

pub(in crate::xray) struct Factored {
    pub(super) stamps: Vec<Stamp>,
    pub(super) segments: Vec<Segment>,
    pub(super) link_segments: Vec<LinkSegment>,
    pub(super) triangles: usize,
    pub(super) component: PerUnknown<Unknown>,
    parts: Vec<Part>,
}

#[cfg(test)]
impl Factored {
    pub(in crate::xray) fn factors_shared_with(&self, earlier: &Factored) -> usize {
        let factors = |factored: &Factored| factored.parts.iter().filter_map(|part| part.factor.as_ref().map(|(_, factor)| Arc::as_ptr(factor))).collect::<BTreeSet<_>>();
        factors(self).intersection(&factors(earlier)).count()
    }
}

struct Shape {
    symbolic: SymbolicSparseColMat<usize>,
    argsort: Argsort<usize>,
    cholesky: SymbolicLlt<usize>,
}

#[derive(Default)]
pub(in crate::xray) struct Shapes(HashMap<u64, Arc<Shape>>);

type NewShape = Option<(u64, Arc<Shape>)>;

impl Shapes {
    fn factor(&self, size: usize, entries: &[Triplet<usize, usize, f64>]) -> Result<(Llt<usize, f64>, NewShape), XrayError> {
        let unsolved = |error: &dyn std::fmt::Debug| XrayError::Solve(format!("{error:?}"));
        let mut hasher = DefaultHasher::new();
        size.hash(&mut hasher);
        entries.iter().for_each(|entry| (entry.row, entry.col).hash(&mut hasher));
        let pattern = hasher.finish();
        let (shape, new) = match self.0.get(&pattern) {
            Some(shape) => (Arc::clone(shape), None),
            None => {
                let pairs: Vec<Pair<usize, usize>> = entries.iter().map(|entry| Pair { row: entry.row, col: entry.col }).collect();
                let (symbolic, argsort) = SymbolicSparseColMat::try_new_from_indices(size, size, &pairs).map_err(|error| unsolved(&error))?;
                let cholesky = SymbolicLlt::try_new(symbolic.as_ref(), faer::Side::Lower).map_err(|error| unsolved(&error))?;
                let shape = Arc::new(Shape { symbolic, argsort, cholesky });
                (Arc::clone(&shape), Some((pattern, shape)))
            }
        };
        let values: Vec<f64> = entries.iter().map(|entry| entry.val).collect();
        let matrix = SparseColMat::new_from_argsort(shape.symbolic.clone(), &shape.argsort, &values).map_err(|error| unsolved(&error))?;
        let factor = Llt::try_new_with_symbolic(shape.cholesky.clone(), matrix.as_ref(), faer::Side::Lower).map_err(|error| unsolved(&error))?;
        Ok((factor, new))
    }
}

pub(super) type Solved = (PerUnknown<f64>, BTreeMap<Unknown, (f64, f64)>);

fn matrix_key(size: usize, entries: &[Triplet<usize, usize, f64>]) -> u64 {
    let mut hasher = DefaultHasher::new();
    size.hash(&mut hasher);
    entries.iter().for_each(|entry| (entry.row, entry.col, entry.val.to_bits()).hash(&mut hasher));
    hasher.finish()
}

impl Network {
    pub(in crate::xray) fn marks(&self, factored: &Factored) -> HashMap<Unknown, u64> {
        let mut marks: HashMap<Unknown, DefaultHasher> = HashMap::new();
        for part in &factored.parts {
            let mark = marks.entry(part.root).or_default();
            part.factor.as_ref().map(|(key, _)| *key).hash(mark);
            for &number in &part.supplies {
                self.supplies[number].supply.volts.to_bits().hash(mark);
            }
        }
        for ((patch, lines), zoned) in self.patches.iter().zip(&self.lines).zip(&self.zoned) {
            let touched: BTreeSet<Unknown> = patch.unknowns.iter().map(|&unknown| factored.component[unknown]).collect();
            for root in touched {
                let mark = marks.entry(root).or_default();
                (patch.key, zoned).hash(mark);
                lines.iter().for_each(|line| line.id().hash(mark));
            }
        }
        marks.into_iter().map(|(root, mark)| (root, mark.finish())).collect()
    }

    pub(in crate::xray) fn component_of(&self, factored: &Factored, terminal: usize) -> Unknown {
        factored.component[self.unknown_of(terminal)]
    }

    fn assemble(&self, celsius: &Celsius) -> (Vec<Stamp>, Vec<Segment>, Vec<LinkSegment>, usize) {
        let mut stamps: Vec<Stamp> = Vec::new();
        let mut triangles = 0;
        for patch in &self.patches {
            for face in patch.faces() {
                let Element { b, c, twice_area } = face.element();
                if twice_area <= 0.0 {
                    continue;
                }
                triangles += 1;
                let sheet = self.sheet_at(celsius, patch, &face);
                let sides = || face.unknowns.iter().zip(b.iter().zip(&c));
                for (&row, (bi, ci)) in sides() {
                    for (&column, (bj, cj)) in sides().filter(|&(&column, _)| row >= column) {
                        stamps.push((row, column, sheet * (bi * bj + ci * cj) / (2.0 * twice_area)));
                    }
                }
            }
        }

        let copper = &self.setup.copper;
        let mut segments = Vec::new();
        for barrel in &self.barrels {
            let at = barrel.at.to_v2d();
            for [above, below] in barrel.walls.array_windows() {
                let resistivity = copper.resistivity((celsius(above.layer, at) + celsius(below.layer, at)) / 2.0);
                let area = barrel.perimeter_mm * copper.via_plating_mm * 1e-6;
                let conductance = area / (resistivity * (below.depth_mm - above.depth_mm) * 1e-3);
                resistor(&mut stamps, above.unknown, below.unknown, conductance);
                segments.push(Segment { net: barrel.net, at: barrel.at, a: above.unknown, b: below.unknown, conductance });
            }
        }
        let mut link_segments = Vec::new();
        for (link, a, b) in &self.links {
            let (Some(&a), Some(&b)) = (a.first(), b.first()) else { continue };
            let (a, b, conductance) = (self.unknown_of(a), self.unknown_of(b), 1.0 / link.ohms);
            resistor(&mut stamps, a, b, conductance);
            link_segments.push(LinkSegment { part: link.part.clone(), a, b, conductance });
        }
        for (first, other) in self.tied_pins() {
            resistor(&mut stamps, first, other, TIED);
        }
        (stamps, segments, link_segments, triangles)
    }

    pub(super) fn tied_pins(&self) -> impl Iterator<Item = (Unknown, Unknown)> + '_ {
        let ties = self.links.iter().flat_map(|(_, a, b)| [a, b]).filter_map(|group| group.split_first());
        ties.flat_map(move |(&first, others)| others.iter().map(move |&other| (self.unknown_of(first), self.unknown_of(other))))
    }

    pub(in crate::xray) fn factor(&self, celsius: &Celsius, stop: &Stop, earlier: Option<&Factored>, shapes: &mut Shapes) -> Result<Factored, XrayError> {
        let kept: HashMap<u64, &Arc<Llt<usize, f64>>> = earlier.into_iter().flat_map(|factored| factored.parts.iter().filter_map(|part| part.factor.as_ref().map(|(key, factor)| (*key, factor)))).collect();
        let (stamps, segments, link_segments, triangles) = self.assemble(celsius);
        let count = self.count;
        let mut connected = Joined::new(count);
        for &(i, j, _) in &stamps {
            if i != j {
                connected.join_unknowns(i, j);
            }
        }
        let component = PerUnknown::of(count, |unknown| connected.root(unknown));
        let mut supplied: BTreeMap<Unknown, Vec<usize>> = BTreeMap::new();
        for (number, entry) in self.supplies.iter().enumerate() {
            if let Some(&first) = entry.pins.first() {
                supplied.entry(component[self.unknown_of(first)]).or_default().push(number);
            }
        }
        let mut waiting: Vec<Unknown> = supplied.keys().copied().collect();
        let mut place = PerUnknown::filled(count, None);
        let mut parts = Vec::new();
        while !waiting.is_empty() {
            let ready = |root: &Unknown| supplied[root].iter().flat_map(|&number| &self.supplies[number].returns).all(|&back| !waiting.contains(&component[self.unknown_of(back)]));
            let root = match waiting.iter().position(ready) {
                Some(index) => waiting.remove(index),
                None => waiting.remove(0),
            };
            let mut held: Vec<Unknown> = supplied[&root].iter().flat_map(|&number| &self.supplies[number].pins).map(|&pin| self.unknown_of(pin)).collect();
            held.sort_unstable();
            held.dedup();
            place[root] = Some(parts.len());
            parts.push(Part { root, nodes: Vec::new(), free: Vec::new(), held, supplies: supplied[&root].clone(), boundary: Vec::new(), factor: None });
        }
        let mut row_of = PerUnknown::filled(count, None);
        for (node, &root) in component.iter() {
            let Some(index) = place[root] else { continue };
            let part = &mut parts[index];
            part.nodes.push(node);
            if part.held.binary_search(&node).is_err() {
                row_of[node] = Some(part.free.len());
                part.free.push(node);
            }
        }
        let mut entries: Vec<Vec<Triplet<usize, usize, f64>>> = parts.iter().map(|_| Vec::new()).collect();
        for &(i, j, value) in &stamps {
            let Some(index) = place[component[i]] else { continue };
            match (row_of[i], row_of[j]) {
                (Some(row), Some(column)) => entries[index].push(Triplet::new(row.max(column), row.min(column), value)),
                (Some(row), None) => parts[index].boundary.push((row, j, value)),
                (None, Some(column)) => parts[index].boundary.push((column, i, value)),
                (None, None) => {}
            }
        }
        let made: Vec<Result<NewShape, XrayError>> = parts
            .par_iter_mut()
            .zip(entries)
            .map(|(part, entries)| {
                stop.check()?;
                if part.free.is_empty() {
                    return Ok(None);
                }
                let key = matrix_key(part.free.len(), &entries);
                let (factor, new) = match kept.get(&key) {
                    Some(&factor) => (Arc::clone(factor), None),
                    None => {
                        let (factor, new) = shapes.factor(part.free.len(), &entries)?;
                        (Arc::new(factor), new)
                    }
                };
                part.factor = Some((key, factor));
                Ok(new)
            })
            .collect();
        for new in made {
            shapes.0.extend(new?);
        }
        Ok(Factored { stamps, segments, link_segments, triangles, component, parts })
    }

    pub(super) fn volts_of(&self, factored: &Factored, injected: &PerUnknown<f64>, notes: &mut Vec<String>) -> Solved {
        self.volts(factored, std::slice::from_ref(injected), notes).swap_remove(0)
    }

    pub(super) fn volts(&self, factored: &Factored, injected: &[PerUnknown<f64>], notes: &mut Vec<String>) -> Vec<Solved> {
        let mut solved: Vec<Solved> = injected.iter().map(|_| (PerUnknown::filled(self.count, f64::NAN), BTreeMap::new())).collect();
        for part in &factored.parts {
            let supplies: Vec<&SupplyNodes> = part.supplies.iter().map(|&number| &self.supplies[number]).collect();
            for entry in &supplies {
                if let Some((volts, _)) = solved.first()
                    && !entry.returns.is_empty()
                    && entry.returns.iter().all(|&pin| !volts[self.unknown_of(pin)].is_finite())
                {
                    notes.push(format!("The ground of the supply at {} is not solved, so it is taken as 0 V.", entry.supply.pins[0]));
                }
                for (volts, _) in &mut solved {
                    let back: Vec<f64> = entry.returns.iter().map(|&pin| volts[self.unknown_of(pin)]).filter(|volts| volts.is_finite()).collect();
                    let value = entry.supply.volts + if back.is_empty() { 0.0 } else { back.iter().sum::<f64>() / back.len() as f64 };
                    for &pin in &entry.pins {
                        volts[self.unknown_of(pin)] = value;
                    }
                }
            }
            let level = |volts: &PerUnknown<f64>| {
                let first = part.held.first().map(|&node| volts[node])?;
                part.held.iter().all(|&node| volts[node] == first).then_some(first)
            };
            let mut driven = Vec::new();
            for ((volts, _), injected) in solved.iter_mut().zip(injected) {
                match level(volts) {
                    Some(value) if part.free.iter().all(|&node| injected[node] == 0.0) => {
                        for &node in &part.free {
                            volts[node] = value;
                        }
                    }
                    _ => driven.push((volts, injected)),
                }
            }
            if let Some((_, factor)) = &part.factor
                && !driven.is_empty()
            {
                let mut right = faer::Mat::from_fn(part.free.len(), driven.len(), |row, column| driven[column].1[part.free[row]]);
                for &(row, node, value) in &part.boundary {
                    for (column, (volts, _)) in driven.iter().enumerate() {
                        right[(row, column)] -= value * volts[node];
                    }
                }
                factor.solve_in_place(&mut right);
                for (column, (volts, _)) in driven.iter_mut().enumerate() {
                    for (row, &node) in part.free.iter().enumerate() {
                        volts[node] = right[(row, column)];
                    }
                }
            }
            for (volts, reference) in &mut solved {
                let (low, high) = part.held.iter().map(|&node| volts[node]).fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), value| (low.min(value), high.max(value)));
                if let [entry] = supplies.as_slice()
                    && let Some(sense) = entry.sense
                {
                    let shift = entry.supply.volts - volts[self.unknown_of(sense)];
                    for &node in &part.nodes {
                        volts[node] += shift;
                    }
                }
                reference.insert(part.root, (low, high));
            }
        }
        solved
    }
}
