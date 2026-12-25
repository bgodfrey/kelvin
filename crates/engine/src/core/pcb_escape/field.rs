use crate::geom::V2;

use super::lattice::{Column, FREE, Lattice, SHUT, columns, lines};
use super::outline::{Bounds, Outline};
use super::problem::{Problem, SURFACE, Want};

pub(crate) struct Field {
    layers: Vec<Lattice>,
    offset: Vec<usize>,
    places: Vec<(V2, u8, bool)>,
    owners: Vec<i32>,
}

fn half_sizes(outline: &Outline) -> (i32, i32) {
    let Bounds { low, high } = outline.bounds();
    ((high.x - low.x) / 2, (high.y - low.y) / 2)
}

fn grid(problem: &Problem, layer: usize, seats: &[Option<V2>]) -> Lattice {
    let rules = &problem.rules;
    let mut across = Vec::new();
    let mut along = Vec::new();
    if layer == SURFACE {
        for pin in &problem.pins {
            let (x, y) = half_sizes(&pin.outline);
            across.push(Column { at: pin.at.x, half: x });
            along.push(Column { at: pin.at.y, half: y });
        }
    } else {
        let half = rules.via / 2 + rules.via_gap() - rules.clearance;
        for at in seats.iter().flatten() {
            across.push(Column { at: at.x, half });
            along.push(Column { at: at.y, half });
        }
    }
    let Bounds { low, high } = problem.pads().grown(problem.margin);
    let near = problem.pitch / 10;
    let xs = lines(&columns(across, near), low.x, high.x, problem.widths[layer], rules.clearance);
    let ys = lines(&columns(along, near), low.y, high.y, problem.widths[layer], rules.clearance);
    Lattice::new(xs, ys, problem.widths[layer])
}

pub(crate) struct Ground {
    layers: Vec<Lattice>,
}

impl Ground {
    pub(crate) fn new(problem: &Problem, seats: &[Option<V2>]) -> Ground {
        let mut layers: Vec<Lattice> = (0..problem.layers()).map(|layer| grid(problem, layer, seats)).collect();
        for wall in &problem.walls {
            for (_, layer) in layers.iter_mut().enumerate().filter(|(index, _)| wall.layers >> index & 1 == 1) {
                layer.stamp(&wall.block);
            }
        }
        for pin in &problem.pins {
            layers[SURFACE].stamp(&problem.soft(problem.pad_block(pin)));
        }
        Ground { layers }
    }
}

impl Field {
    pub(crate) fn new(problem: &Problem, ground: &Ground, dives: &[Option<V2>]) -> Field {
        let mut layers = ground.layers.clone();
        for (pin, dive) in problem.pins.iter().zip(dives) {
            let Some(at) = *dive else { continue };
            for layer in &mut layers {
                layer.stamp(&problem.soft(problem.via_block(pin, at)));
            }
            layers[SURFACE].stamp(&problem.soft(problem.stub_block(pin, at)));
        }
        let mut offset = vec![0];
        for layer in &layers {
            offset.push(offset[offset.len() - 1] + layer.nodes.len());
        }
        let place = |(index, layer): (usize, &Lattice)| -> Vec<(V2, u8, bool)> { (0..layer.nodes.len()).map(|node| (layer.at(node), index as u8, layer.is_exit(node))).collect() };
        let places = layers.iter().enumerate().flat_map(place).collect();
        let owners = layers.iter().flat_map(|layer| layer.nodes.iter().copied()).collect();
        Field { layers, offset, places, owners }
    }

    pub(crate) fn len(&self) -> usize {
        self.offset[self.layers.len()]
    }

    pub(crate) fn layer_of(&self, node: usize) -> usize {
        usize::from(self.places[node].1)
    }

    pub(crate) fn at(&self, node: usize) -> V2 {
        self.places[node].0
    }

    pub(crate) fn node(&self, layer: usize, at: V2) -> usize {
        self.offset[layer] + self.layers[layer].nearest(at)
    }

    pub(crate) fn owner(&self, node: usize) -> i32 {
        self.owners[node]
    }

    pub(crate) fn is_exit(&self, node: usize) -> bool {
        self.places[node].2
    }

    pub(crate) fn neighbours(&self, node: usize) -> impl Iterator<Item = (usize, i32)> + '_ {
        let layer = self.layer_of(node);
        let offset = self.offset[layer];
        self.layers[layer].neighbours(node - offset).map(move |(next, owner)| (next + offset, owner))
    }

    pub(crate) fn allows(&self, path: &[u32]) -> bool {
        let last = path[path.len() - 1] as usize;
        self.owner(last) == FREE && path.windows(2).all(|pair| self.joins(pair[0] as usize, pair[1] as usize))
    }

    fn joins(&self, from: usize, to: usize) -> bool {
        let owner = self.owner(from);
        let open = |other: i32| other == FREE || owner != FREE && other == owner;
        owner != SHUT && (owner != FREE || !self.is_exit(from)) && open(self.owner(to)) && self.neighbours(from).any(|(next, way)| next == to && open(way))
    }

    pub(crate) fn starts(&self, problem: &Problem, pin: usize, seat: Option<V2>) -> Vec<usize> {
        let mut starts = Vec::new();
        if let Want::Leave { .. } = problem.pins[pin].want {
            starts.push(self.node(SURFACE, problem.pins[pin].at));
            starts.extend(seat.into_iter().flat_map(|at| (1..self.layers.len()).map(move |layer| self.node(layer, at))));
        }
        starts.retain(|&node| self.owner(node) != SHUT);
        starts
    }
}
