use crate::geom::V2;

use super::lattice::Block;
use super::outline::{Bounds, Outline};

pub(crate) const SURFACE: usize = 0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Want {
    Nothing,
    Plane,
    Leave { toward: V2 },
}

#[derive(Clone, Debug)]
pub(crate) struct Pin {
    pub(crate) at: V2,
    pub(crate) net: i32,
    pub(crate) outline: Outline,
    pub(crate) want: Want,
    pub(crate) gap: i32,
    pub(crate) mate: Option<usize>,
    pub(crate) open: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Rules {
    pub(crate) width: i32,
    pub(crate) clearance: i32,
    pub(crate) via: i32,
    pub(crate) drill: i32,
    pub(crate) hole_gap: i32,
    pub(crate) hole_clearance: i32,
}

impl Rules {
    pub(crate) fn step(&self) -> i32 {
        self.width + self.clearance
    }

    pub(crate) fn via_step(&self) -> i32 {
        (self.via + self.via_gap()).max(self.drill + self.hole_gap)
    }

    pub(crate) fn via_gap(&self) -> i32 {
        self.clearance.max(self.ring_gap())
    }

    pub(crate) fn ring_gap(&self) -> i32 {
        self.hole_clearance - (self.via - self.drill) / 2
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Wall {
    pub(crate) layers: u64,
    pub(crate) vias: bool,
    pub(crate) block: Block,
}

#[derive(Clone, Debug)]
pub(crate) struct Problem {
    pub(crate) rules: Rules,
    pub(crate) widths: Vec<i32>,
    pub(crate) pitch: i32,
    pub(crate) margin: i32,
    pub(crate) pins: Vec<Pin>,
    pub(crate) walls: Vec<Wall>,
}

impl Problem {
    pub(crate) fn pads(&self) -> Bounds {
        Bounds::of(self.pins.iter().map(|pin| pin.at)).expect("a chip has pins")
    }

    pub(crate) fn layers(&self) -> usize {
        self.widths.len()
    }

    pub(crate) fn outlines(&self) -> Bounds {
        Bounds::of(self.pins.iter().flat_map(|pin| {
            let Bounds { low, high } = pin.outline.bounds();
            [low, high]
        }))
        .expect("a chip has pins")
    }

    pub(crate) fn via_area(&self) -> Bounds {
        self.pads().grown(self.margin - self.rules.via / 2 - self.rules.via_gap() - 2 * self.widths[SURFACE])
    }

    pub(crate) fn middle(&self) -> V2 {
        let Bounds { low, high } = self.pads();
        V2::new(low.x + (high.x - low.x) / 2, low.y + (high.y - low.y) / 2)
    }

    pub(crate) fn is_array(&self) -> bool {
        let places: Vec<V2> = self.pins.iter().map(|pin| pin.at).collect();
        is_array(&places, self.pitch)
    }

    pub(crate) fn gap(&self, pin: &Pin) -> i32 {
        self.rules.clearance.max(pin.gap)
    }

    pub(crate) fn pad_block(&self, pin: &Pin) -> Block {
        Block { outline: pin.outline.clone(), net: pin.net, gap: self.gap(pin) }
    }

    pub(crate) fn stub_block(&self, pin: &Pin, via: V2) -> Block {
        Block { outline: Outline::Capsule { a: pin.at, b: via, radius: self.widths[SURFACE] / 2 }, net: pin.net, gap: self.gap(pin) }
    }

    pub(crate) fn via_block(&self, pin: &Pin, at: V2) -> Block {
        Block { outline: Outline::Disc { at, radius: self.rules.via / 2 }, net: pin.net, gap: self.gap(pin).max(self.rules.via_gap()) }
    }

    pub(crate) fn soft(&self, block: Block) -> Block {
        let least = self.rules.clearance.max(block.gap - self.slack());
        Block { gap: block.gap.min(least), ..block }
    }

    pub(crate) fn slack(&self) -> i32 {
        self.rules.width / 4
    }
}

pub(crate) fn is_array(places: &[V2], pitch: i32) -> bool {
    let inner = Bounds::of(places.iter().copied()).map(|all| all.grown(-pitch / 2));
    inner.is_some_and(|inner| 5 * places.iter().filter(|&&at| inner.holds(at)).count() >= places.len())
}

pub(crate) fn apart(a: V2, b: V2) -> f64 {
    (f64::from(a.x) - f64::from(b.x)).hypot(f64::from(a.y) - f64::from(b.y))
}
