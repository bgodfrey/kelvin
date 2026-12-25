// Port of KiCad 10.0.8 pcbnew/padstack.cpp, the backdrill functions.

use crate::geom::V2;

use super::layer::{PcbLayerId, B_CU, F_CU, UNDEFINED_LAYER};
use super::padstack::{DrillProps, DrillShape, Padstack};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackdrillMode {
    NoBackdrill,
    BackdrillBottom,
    BackdrillTop,
    BackdrillBoth,
}

#[derive(Clone, Copy)]
enum Slot {
    Secondary,
    Tertiary,
}

fn side_layer(top: bool) -> PcbLayerId {
    if top { F_CU } else { B_CU }
}

impl Padstack {
    fn slot(&self, slot: Slot) -> &DrillProps {
        match slot {
            Slot::Secondary => &self.secondary_drill,
            Slot::Tertiary => &self.tertiary_drill,
        }
    }

    fn slot_mut(&mut self, slot: Slot) -> &mut DrillProps {
        match slot {
            Slot::Secondary => &mut self.secondary_drill,
            Slot::Tertiary => &mut self.tertiary_drill,
        }
    }

    fn find_backdrill_slot(&self, top: bool) -> Option<Slot> {
        let side = side_layer(top);
        [Slot::Secondary, Slot::Tertiary].into_iter().find(|&slot| {
            let drill = self.slot(slot);
            drill.size.x > 0 && drill.start == side
        })
    }

    pub fn find_backdrill_drill(&self, top: bool) -> Option<&DrillProps> {
        self.find_backdrill_slot(top).map(|slot| self.slot(slot))
    }

    fn backdrill_write_slot(&mut self, top: bool) -> &mut DrillProps {
        if let Some(existing) = self.find_backdrill_slot(top) {
            return self.slot_mut(existing);
        }
        let (home, other) = if top { (Slot::Secondary, Slot::Tertiary) } else { (Slot::Tertiary, Slot::Secondary) };
        let other_side = side_layer(!top);
        let taken = self.slot(home).size.x > 0 && self.slot(home).start == other_side;
        self.slot_mut(if taken { other } else { home })
    }

    fn clear_backdrill_side(&mut self, top: bool) {
        let side = side_layer(top);
        for slot in [Slot::Secondary, Slot::Tertiary] {
            let drill = self.slot_mut(slot);
            if drill.start == side {
                drill.size = V2::default();
            }
        }
    }

    pub fn backdrill_mode(&self) -> BackdrillMode {
        match (self.find_backdrill_slot(true).is_some(), self.find_backdrill_slot(false).is_some()) {
            (true, true) => BackdrillMode::BackdrillBoth,
            (true, false) => BackdrillMode::BackdrillTop,
            (false, true) => BackdrillMode::BackdrillBottom,
            (false, false) => BackdrillMode::NoBackdrill,
        }
    }

    pub fn set_backdrill_mode(&mut self, mode: BackdrillMode) {
        let main_size = self.drill.size;
        let mut apply = |top: bool, want: bool| {
            if want {
                let drill = self.backdrill_write_slot(top);
                drill.start = side_layer(top);
                drill.shape = DrillShape::Circle;
                if drill.size.x <= 0 {
                    drill.size = V2 { x: (f64::from(main_size.x) * 1.1) as i32, y: (f64::from(main_size.y) * 1.1) as i32 };
                }
            } else {
                self.clear_backdrill_side(top);
            }
        };
        apply(true, matches!(mode, BackdrillMode::BackdrillTop | BackdrillMode::BackdrillBoth));
        apply(false, matches!(mode, BackdrillMode::BackdrillBottom | BackdrillMode::BackdrillBoth));
    }

    pub fn backdrill_size(&self, top: bool) -> Option<i32> {
        self.find_backdrill_drill(top).map(|drill| drill.size.x)
    }

    pub fn set_backdrill_size(&mut self, top: bool, size: Option<i32>) {
        match size {
            Some(size) => {
                let target = self.backdrill_write_slot(top);
                target.size = V2 { x: size, y: size };
                target.shape = DrillShape::Circle;
                target.start = side_layer(top);
            }
            None => self.clear_backdrill_side(top),
        }
    }

    pub fn backdrill_end_layer(&self, top: bool) -> PcbLayerId {
        self.find_backdrill_drill(top).map_or(UNDEFINED_LAYER, |drill| drill.end)
    }

    pub fn set_backdrill_end_layer(&mut self, top: bool, layer: PcbLayerId) {
        if layer == UNDEFINED_LAYER {
            self.clear_backdrill_side(top);
            return;
        }
        let target = self.backdrill_write_slot(top);
        target.end = layer;
        target.start = side_layer(top);
    }
}
