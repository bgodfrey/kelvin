use super::super::pcb_escape::problem::Rules;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Style {
    pub(super) widths: Vec<i32>,
    pub(super) gaps: Vec<i32>,
    pub(super) clearance: i32,
    pub(super) rules: Rules,
    pub(super) class: usize,
    pub(super) aparts: Vec<i32>,
}

impl Style {
    pub(super) fn half(&self, layer: usize) -> i32 {
        self.widths[layer] + self.gaps[layer] / 2
    }

    pub(super) fn pitch(&self, layer: usize) -> i32 {
        self.widths[layer] + self.gaps[layer]
    }

    pub(super) fn via_pitch(&self) -> i32 {
        let widest = (0..self.widths.len()).map(|layer| self.pitch(layer)).max().unwrap_or_default();
        self.rules.via_step().max(widest)
    }

    pub(super) fn widest_apart(&self) -> i32 {
        self.aparts.iter().copied().max().unwrap_or_default().max(self.rules.ring_gap())
    }

    pub(super) fn via_ring(&self) -> i32 {
        self.rules.via / 2 + self.rules.via_gap()
    }
}
