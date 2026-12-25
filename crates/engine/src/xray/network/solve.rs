use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use faer::linalg::solvers::Solve;
use faer::sparse::linalg::solvers::Llt;
use faer::sparse::{SparseColMat, Triplet};

use crate::pcb::layer::PcbLayerId;

use super::{Joined, Network, Segment, Stamp, SupplyNodes, element, resistor};
use crate::xray::{Stop, XrayError};

struct Part {
    root: u32,
    nodes: Vec<u32>,
    free: Vec<u32>,
    held: Vec<u32>,
    supplies: Vec<usize>,
    boundary: Vec<(usize, u32, f64)>,
    factor: Option<(u64, Arc<Llt<usize, f64>>)>,
}

pub(in crate::xray) struct Factored {
    pub(super) stamps: Vec<Stamp>,
    pub(super) segments: Vec<Segment>,
    pub(super) link_segments: Vec<(String, u32, u32, f64)>,
    pub(super) triangles: usize,
    pub(super) component: Vec<u32>,
    parts: Vec<Part>,
}

#[cfg(test)]
impl Factored {
    pub(in crate::xray) fn factors_shared_with(&self, earlier: &Factored) -> usize {
        let factors = |factored: &Factored| factored.parts.iter().filter_map(|part| part.factor.as_ref().map(|(_, factor)| Arc::as_ptr(factor))).collect::<BTreeSet<_>>();
        factors(self).intersection(&factors(earlier)).count()
    }
}

pub(super) struct Solved {
    pub(super) volts: Vec<Vec<f64>>,
    pub(super) reference: Vec<BTreeMap<u32, (f64, f64)>>,
}

fn matrix_key(size: usize, entries: &[Triplet<usize, usize, f64>]) -> u64 {
    let mut hasher = DefaultHasher::new();
    size.hash(&mut hasher);
    entries.iter().for_each(|entry| (entry.row, entry.col, entry.val.to_bits()).hash(&mut hasher));
    hasher.finish()
}

impl Network {
    pub(in crate::xray) fn marks(&self, factored: &Factored) -> HashMap<u32, u64> {
        let mut marks: HashMap<u32, DefaultHasher> = HashMap::new();
        for part in &factored.parts {
            let mark = marks.entry(part.root).or_default();
            part.factor.as_ref().map(|(key, _)| *key).hash(mark);
            for &number in &part.supplies {
                self.supplies[number].supply.volts.to_bits().hash(mark);
            }
        }
        for (index, patch) in self.patches.iter().enumerate() {
            let nodes = patch.first as usize..patch.first as usize + patch.mesh.points.len();
            let touched: BTreeSet<u32> = self.dof_of[nodes].iter().map(|&dof| factored.component[dof as usize]).collect();
            for root in touched {
                let mark = marks.entry(root).or_default();
                (patch.key, self.zoned[index]).hash(mark);
                self.lines[index].iter().for_each(|line| line.id().hash(mark));
            }
        }
        marks.into_iter().map(|(root, mark)| (root, mark.finish())).collect()
    }

    pub(in crate::xray) fn component_of(&self, factored: &Factored, terminal: usize) -> u32 {
        factored.component[self.pin_dof(terminal) as usize]
    }

    fn assemble(&self, celsius: &dyn Fn(PcbLayerId, f64, f64) -> f64) -> (Vec<Stamp>, Vec<Segment>, Vec<(String, u32, u32, f64)>, usize) {
        let Network { setup, links, patches, dof_of, barrels, .. } = self;
        let dof = |node: u32| dof_of[node as usize];
        let pin_dof = |terminal: usize| self.pin_dof(terminal);
        let mut stamps: Vec<Stamp> = Vec::new();
        let mut triangles = 0;
        for patch in patches {
            for &corners in &patch.mesh.triangles {
                let (b, c, twice_area) = element(&patch.mesh.points, corners);
                if twice_area <= 0.0 {
                    continue;
                }
                triangles += 1;
                let sheet = self.sheet_at(celsius, patch, corners);
                let nodes = corners.map(|index| dof(patch.first + index));
                for i in 0..3 {
                    for j in 0..3 {
                        if nodes[i] >= nodes[j] {
                            stamps.push((nodes[i], nodes[j], sheet * (b[i] * b[j] + c[i] * c[j]) / (2.0 * twice_area)));
                        }
                    }
                }
            }
        }

        let mut segments = Vec::new();
        for barrel in barrels {
            for (pair, layers) in barrel.nodes.windows(2).zip(barrel.layers.windows(2)) {
                let [(above, top), (below, bottom)] = [pair[0], pair[1]];
                let (x, y) = (f64::from(barrel.at.x), f64::from(barrel.at.y));
                let resistivity = setup.copper.resistivity((celsius(layers[0], x, y) + celsius(layers[1], x, y)) / 2.0);
                let area = barrel.perimeter_mm * setup.copper.via_plating_mm * 1e-6;
                let conductance = area / (resistivity * (bottom - top) * 1e-3);
                resistor(&mut stamps, above, below, conductance);
                segments.push(Segment { net: barrel.net, at: barrel.at, a: above, b: below, conductance });
            }
        }
        let mut link_segments = Vec::new();
        for (link, a, b) in links {
            let (Some(&a), Some(&b)) = (a.first(), b.first()) else { continue };
            let conductance = 1.0 / link.ohms;
            resistor(&mut stamps, pin_dof(a), pin_dof(b), conductance);
            link_segments.push((link.part.clone(), pin_dof(a), pin_dof(b), conductance));
        }
        for (_, a, b) in links {
            for group in [a, b] {
                for &other in group.iter().skip(1) {
                    resistor(&mut stamps, pin_dof(group[0]), pin_dof(other), 1e4);
                }
            }
        }
        (stamps, segments, link_segments, triangles)
    }

    pub(in crate::xray) fn factor(&self, celsius: &dyn Fn(PcbLayerId, f64, f64) -> f64, stop: &Stop, earlier: Option<&Factored>) -> Result<Factored, XrayError> {
        let kept: HashMap<u64, &Arc<Llt<usize, f64>>> = earlier.into_iter().flat_map(|factored| factored.parts.iter().filter_map(|part| part.factor.as_ref().map(|(key, factor)| (*key, factor)))).collect();
        let (stamps, segments, link_segments, triangles) = self.assemble(celsius);
        let count = self.count as usize;
        let mut connected = Joined::new(count);
        for &(i, j, _) in &stamps {
            if i != j {
                connected.join(i, j);
            }
        }
        let component: Vec<u32> = (0..count as u32).map(|node| connected.find(node)).collect();
        let mut members: Vec<Vec<u32>> = vec![Vec::new(); count];
        for node in 0..count as u32 {
            members[component[node as usize] as usize].push(node);
        }
        let mut found: Vec<Vec<Stamp>> = vec![Vec::new(); count];
        for &stamp in &stamps {
            found[component[stamp.0 as usize] as usize].push(stamp);
        }
        let mut row_of = vec![None; count];
        let mut supplied: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
        for (number, entry) in self.supplies.iter().enumerate() {
            if let Some(&first) = entry.pins.first() {
                supplied.entry(component[self.pin_dof(first) as usize]).or_default().push(number);
            }
        }
        let mut waiting: Vec<u32> = supplied.keys().copied().collect();
        let mut parts = Vec::new();
        while !waiting.is_empty() {
            stop.check()?;
            let ready = |root: &u32| supplied[root].iter().flat_map(|&number| &self.supplies[number].returns).all(|&back| !waiting.contains(&component[self.pin_dof(back) as usize]));
            let root = match waiting.iter().position(|root| ready(root)) {
                Some(index) => waiting.remove(index),
                None => waiting.remove(0),
            };
            let mut held: Vec<u32> = supplied[&root].iter().flat_map(|&number| &self.supplies[number].pins).map(|&pin| self.pin_dof(pin)).collect();
            held.sort_unstable();
            held.dedup();
            let nodes = std::mem::take(&mut members[root as usize]);
            let free: Vec<u32> = nodes.iter().copied().filter(|node| held.binary_search(node).is_err()).collect();
            for (row, &node) in free.iter().enumerate() {
                row_of[node as usize] = Some(row);
            }
            let mut entries = Vec::new();
            let mut boundary = Vec::new();
            for (i, j, value) in std::mem::take(&mut found[root as usize]) {
                match (row_of[i as usize], row_of[j as usize]) {
                    (Some(row), Some(column)) => entries.push(Triplet::new(row.max(column), row.min(column), value)),
                    (Some(row), None) => boundary.push((row, j, value)),
                    (None, Some(column)) => boundary.push((column, i, value)),
                    (None, None) => {}
                }
            }
            let factor = if free.is_empty() {
                None
            } else if let Some((key, &factor)) = Some(matrix_key(free.len(), &entries)).and_then(|key| Some((key, kept.get(&key)?))) {
                Some((key, factor.clone()))
            } else {
                let matrix = SparseColMat::<usize, f64>::try_new_from_triplets(free.len(), free.len(), &entries).map_err(|error| XrayError::Solve(format!("{error:?}")))?;
                let factor = matrix.sp_cholesky(faer::Side::Lower).map_err(|error| XrayError::Solve(format!("{error:?}")))?;
                Some((matrix_key(free.len(), &entries), Arc::new(factor)))
            };
            parts.push(Part { root, nodes, free, held, supplies: supplied[&root].clone(), boundary, factor });
        }
        Ok(Factored { stamps, segments, link_segments, triangles, component, parts })
    }

    pub(super) fn volts(&self, factored: &Factored, injected: &[Vec<f64>], notes: &mut Vec<String>) -> Solved {
        let count = self.count as usize;
        let mut volts = vec![vec![f64::NAN; count]; injected.len()];
        let mut reference: Vec<BTreeMap<u32, (f64, f64)>> = vec![BTreeMap::new(); injected.len()];
        for part in &factored.parts {
            let supplies: Vec<&SupplyNodes> = part.supplies.iter().map(|&number| &self.supplies[number]).collect();
            for entry in &supplies {
                if !entry.returns.is_empty() && entry.returns.iter().all(|&pin| !volts[0][self.pin_dof(pin) as usize].is_finite()) {
                    notes.push(format!("The ground of the supply at {} is not solved, so it is taken as 0 V.", entry.supply.pins[0]));
                }
                for volts in volts.iter_mut() {
                    let back: Vec<f64> = entry.returns.iter().map(|&pin| volts[self.pin_dof(pin) as usize]).filter(|volts| volts.is_finite()).collect();
                    let value = entry.supply.volts + if back.is_empty() { 0.0 } else { back.iter().sum::<f64>() / back.len() as f64 };
                    for &pin in &entry.pins {
                        volts[self.pin_dof(pin) as usize] = value;
                    }
                }
            }
            let level = |volts: &[f64]| {
                let first = part.held.first().map(|&node| volts[node as usize])?;
                part.held.iter().all(|&node| volts[node as usize] == first).then_some(first)
            };
            let mut driven = Vec::new();
            for (column, volts) in volts.iter_mut().enumerate() {
                match level(volts) {
                    Some(value) if part.free.iter().all(|&node| injected[column][node as usize] == 0.0) => {
                        for &node in &part.free {
                            volts[node as usize] = value;
                        }
                    }
                    _ => driven.push(column),
                }
            }
            if let Some((_, factor)) = &part.factor
                && !driven.is_empty()
            {
                let mut right = faer::Mat::from_fn(part.free.len(), driven.len(), |row, column| injected[driven[column]][part.free[row] as usize]);
                for &(row, node, value) in &part.boundary {
                    for (column, &solved) in driven.iter().enumerate() {
                        right[(row, column)] -= value * volts[solved][node as usize];
                    }
                }
                factor.solve_in_place(&mut right);
                for (column, &solved) in driven.iter().enumerate() {
                    for (row, &node) in part.free.iter().enumerate() {
                        volts[solved][node as usize] = right[(row, column)];
                    }
                }
            }
            for (index, volts) in volts.iter_mut().enumerate() {
                let (low, high) = part.held.iter().map(|&node| volts[node as usize]).fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), value| (low.min(value), high.max(value)));
                if let [entry] = supplies.as_slice()
                    && let Some(sense) = entry.sense
                {
                    let shift = entry.supply.volts - volts[self.pin_dof(sense) as usize];
                    for &node in &part.nodes {
                        volts[node as usize] += shift;
                    }
                }
                reference[index].insert(part.root, (low, high));
            }
        }
        Solved { volts, reference }
    }
}
