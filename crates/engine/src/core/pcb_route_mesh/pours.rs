// Forced by crates/engine/src/core/pcb_route_auto/planes/shade.rs: the planner lays all nets at once, so the tracks it is still moving must price each other as saved ones do.

use super::halo::{Crowd, Piece, Span, band};
use super::lattice::Lattice;
use super::nets::Net;

const UNDER_A_CLOCK: i32 = 500_000;
const WIDE: i32 = 1_350_000;
const NARROW: i32 = 1_000_000;
pub(super) const MARKS: usize = 3;

#[derive(Clone, Copy)]
pub(super) struct Toll<'a> {
    counts: &'a [u8],
    owners: Option<&'a [u16]>,
    price: u32,
}

impl Toll<'_> {
    pub(super) fn at(&self, net: u16, at: usize) -> u32 {
        let pays = self.counts[at] > 0 && self.owners.is_none_or(|owners| owners.get(at).is_some_and(|&owner| owner != 0 && owner != net));
        if pays { self.price } else { 0 }
    }
}

pub(super) struct Pours {
    owners: Vec<u16>,
    carriers: Vec<Vec<usize>>,
    prices: [u32; 2],
    beside: i32,
}

impl Pours {
    pub(super) fn of(lattice: &Lattice, owners: Vec<u16>, prices: [u32; 2], wide: bool) -> Pours {
        let count = lattice.layers.len();
        let poured: Vec<bool> = owners.chunks(lattice.flat).map(|layer| layer.iter().any(|&owner| owner != 0)).collect();
        let carriers = (0..count).map(|own| {
            let beside = [own.checked_sub(1), Some(own + 1)].into_iter().flatten().filter(|&other| other < count && poured[other]);
            let (inner, outer): (Vec<usize>, Vec<usize>) = beside.partition(|&other| other > 0 && other + 1 < count);
            if inner.is_empty() { outer } else { inner }
        }).collect();
        Pours { owners, carriers, prices, beside: if wide { WIDE } else { NARROW } }
    }

    fn cuts(&self, lattice: &Lattice, code: u16, layer: usize, a: (f64, f64), b: (f64, f64)) -> bool {
        let steps = (b.0 - a.0).abs().max((b.1 - a.1).abs()).ceil().max(1.0) as i32;
        (0..=steps).any(|step| {
            let part = f64::from(step) / f64::from(steps);
            let (x, y) = ((a.0 + (b.0 - a.0) * part).round() as i32, (a.1 + (b.1 - a.1) * part).round() as i32);
            lattice.holds(x, y) && ![0, code].contains(&self.owners[lattice.node(layer, x, y) as usize])
        })
    }

    pub(super) fn marks(&self, lattice: &Lattice, net: &Net, code: u16, pieces: &[Piece]) -> [Vec<Span>; MARKS] {
        let (mut needed, mut missing) = (Vec::new(), Vec::new());
        for piece in pieces {
            let Piece::Track { layer, a, b, .. } = *piece else { continue };
            if net.returns {
                needed.extend(self.carriers[layer].iter().map(|&carrier| (carrier, a, b)));
            }
            if self.cuts(lattice, code, layer, a, b) {
                missing.extend((0..self.carriers.len()).filter(|&other| self.carriers[other].contains(&layer)).map(|other| (other, a, b)));
            }
        }
        [(&needed, UNDER_A_CLOCK), (&needed, self.beside), (&missing, self.beside)].map(|(runs, reach)| band(lattice, runs, f64::from(reach) / f64::from(lattice.pitch)))
    }

    pub(super) fn tolls<'a>(&'a self, [needed, beside, missing]: [&'a Crowd; MARKS], net: &Net) -> [Option<Toll<'a>>; MARKS] {
        let [cut, gap] = self.prices;
        [
            Some(Toll { counts: needed.counts(), owners: Some(&self.owners), price: cut }),
            Some(Toll { counts: beside.counts(), owners: Some(&self.owners), price: gap }),
            net.returns.then(|| Toll { counts: missing.counts(), owners: None, price: gap }),
        ]
    }
}
