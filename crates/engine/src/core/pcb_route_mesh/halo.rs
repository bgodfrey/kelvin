use super::blind::Blind;
use super::lattice::Lattice;
use super::style::{Gaps, Grade, Style};

const EPSILON: f64 = 1e-6;

#[derive(Clone, Copy, Debug)]
pub(super) enum Piece {
    Track { layer: usize, a: (f64, f64), b: (f64, f64), thin: bool },
    Via { at: (f64, f64), hole: u8 },
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Span {
    plane: u16,
    row: u16,
    first: u16,
    last: u16,
}

pub(super) struct Reach {
    track: [Vec<f64>; 2],
    track_to_via: [Vec<Vec<f64>>; 2],
    via_to_track: Vec<Vec<f64>>,
    vias: Vec<Vec<f64>>,
}

impl Reach {
    pub(super) fn between(seen_by: &Grade, owner: &Style, gaps: &Gaps, lattice: &Lattice) -> Reach {
        let layers = 0..seen_by.layers();
        let scale = f64::from(lattice.pitch);
        let blinds = &lattice.blinds;
        let owned = [false, true].map(|thin| owner.grade(thin));
        let held = |blind: &Blind, layer: usize, gap: f64| if blind.holds(layer) { gap / scale } else { 0.0 };
        Reach {
            track: [false, true].map(|thin| layers.clone().map(|layer| seen_by.track_gap(&owner.grade(thin), layer) / scale).collect()),
            track_to_via: [0, 1].map(|thin| {
                let through = layers.clone().map(|layer| seen_by.via_gap(&owned[thin], layer, gaps) / scale).collect();
                std::iter::once(through).chain(blinds.iter().map(|blind| layers.clone().map(|layer| held(blind, layer, seen_by.drilled(blind).via_gap(&owned[thin], layer, gaps))).collect())).collect()
            }),
            via_to_track: {
                let through = owned.iter().map(|owned| layers.clone().map(|layer| owned.via_gap(seen_by, layer, gaps) / scale).collect());
                through.chain(blinds.iter().map(|blind| layers.clone().map(|layer| held(blind, layer, owned[0].drilled(blind).via_gap(seen_by, layer, gaps))).collect())).collect()
            },
            vias: {
                let through = owned.iter().map(|owned| {
                    std::iter::once(seen_by.vias_gap(owned, gaps) / scale).chain(blinds.iter().map(|blind| seen_by.drilled(blind).vias_gap_on(owned, blind.layers(), gaps) / scale)).collect()
                });
                through.chain(blinds.iter().map(|own| {
                    let drilled = owned[0].drilled(own);
                    std::iter::once(seen_by.vias_gap_on(&drilled, own.layers(), gaps) / scale).chain(blinds.iter().map(|blind| seen_by.drilled(blind).vias_gap_on(&drilled, own.meets(blind), gaps) / scale)).collect()
                })).collect()
            },
        }
    }
}

struct Raster<'a> {
    lattice: &'a Lattice,
    spans: Vec<Span>,
}

impl Raster<'_> {
    fn capsule(&mut self, plane: usize, (ax, ay): (f64, f64), (bx, by): (f64, f64), radius: f64) {
        let (low, high) = (((ay.min(by) - radius).ceil() as i32).max(0), ((ay.max(by) + radius).floor() as i32).min(self.lattice.ny as i32 - 1));
        let (dx, dy) = (bx - ax, by - ay);
        let length = dx.hypot(dy);
        for y in low..=high {
            let row = f64::from(y);
            let (mut left, mut right) = (f64::INFINITY, f64::NEG_INFINITY);
            for (cx, cy) in [(ax, ay), (bx, by)] {
                let rest = radius * radius - (row - cy) * (row - cy);
                if rest > 0.0 {
                    left = left.min(cx - rest.sqrt());
                    right = right.max(cx + rest.sqrt());
                }
            }
            if length > 0.0 {
                let (nx, ny) = (-dy / length * radius, dx / length * radius);
                for side in [-1.0, 1.0] {
                    let (px, py) = (ax + side * nx, ay + side * ny);
                    if dy.abs() > EPSILON {
                        let t = (row - py) / dy;
                        if (0.0..=1.0).contains(&t) {
                            left = left.min(px + t * dx);
                            right = right.max(px + t * dx);
                        }
                    }
                }
            }
            let first = (left + EPSILON).ceil().max(0.0);
            let last = (right - EPSILON).floor().min(self.lattice.nx as f64 - 1.0);
            if first <= last {
                self.spans.push(Span { plane: plane as u16, row: y as u16, first: first as u16, last: last as u16 });
            }
        }
    }

    fn merged(mut self) -> Vec<Span> {
        self.spans.sort_unstable();
        self.spans.dedup_by(|next, kept| {
            let joins = (next.plane, next.row) == (kept.plane, kept.row) && next.first <= kept.last + 1;
            if joins {
                kept.last = kept.last.max(next.last);
            }
            joins
        });
        self.spans.shrink_to_fit();
        self.spans
    }
}

pub(super) fn halo(lattice: &Lattice, pieces: &[Piece], reach: &Reach) -> Vec<Span> {
    let mut raster = Raster { lattice, spans: Vec::new() };
    let vias = lattice.layers.len();
    for piece in pieces {
        match *piece {
            Piece::Track { layer, a, b, thin } => {
                raster.capsule(layer, a, b, reach.track[usize::from(thin)][layer]);
                for (plane, gaps) in reach.track_to_via[usize::from(thin)].iter().enumerate().filter(|(_, gaps)| gaps[layer] > 0.0) {
                    raster.capsule(vias + plane, a, b, gaps[layer]);
                }
            }
            Piece::Via { at, hole } => {
                for (plane, &gap) in reach.via_to_track[usize::from(hole)].iter().chain(&reach.vias[usize::from(hole)]).enumerate().filter(|(_, gap)| **gap > 0.0) {
                    raster.capsule(plane, at, at, gap);
                }
            }
        }
    }
    raster.merged()
}

pub(super) fn band(lattice: &Lattice, runs: &[(usize, (f64, f64), (f64, f64))], radius: f64) -> Vec<Span> {
    let mut raster = Raster { lattice, spans: Vec::new() };
    runs.iter().for_each(|&(layer, a, b)| raster.capsule(layer, a, b, radius));
    raster.merged()
}

pub(super) fn covers(lattice: &Lattice, spans: &[Span], node: u32) -> bool {
    let (layer, x, y) = lattice.split(node);
    let key = (layer as u16, y as u16);
    let next = spans.partition_point(|span| (span.plane, span.row, span.first) <= (key.0, key.1, x as u16));
    next.checked_sub(1).is_some_and(|at| (spans[at].plane, spans[at].row) == key && spans[at].last >= x as u16)
}

pub(super) struct Crowd {
    counts: Vec<u8>,
}

impl Crowd {
    pub(super) fn empty(lattice: &Lattice) -> Crowd {
        Crowd { counts: vec![0; lattice.cells()] }
    }

    pub(super) fn counts(&self) -> &[u8] {
        &self.counts
    }

    fn change(&mut self, lattice: &Lattice, spans: &[Span], change: impl Fn(&mut u8)) {
        for span in spans {
            let plane = &mut self.counts[span.plane as usize * lattice.flat..][..lattice.flat];
            for cells in lattice.row(i32::from(span.row), i32::from(span.first), i32::from(span.last)) {
                plane[cells].iter_mut().for_each(&change);
            }
        }
    }

    pub(super) fn add(&mut self, lattice: &Lattice, spans: &[Span]) {
        self.change(lattice, spans, |count| *count += 1);
    }

    pub(super) fn take(&mut self, lattice: &Lattice, spans: &[Span]) {
        self.change(lattice, spans, |count| *count -= 1);
    }
}
