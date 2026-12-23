// Port of KiCad 10.0.8 eeschema/sch_edit_frame.cpp (StartCrossProbeFlash, OnCrossProbeFlashTimer) and pcbnew/pcb_edit_frame.cpp (StartCrossProbeFlash, OnCrossProbeFlashTimer): the selection of a cross-probe clears and returns every 500 ms and ends restored.

use std::collections::HashSet;

use kelvin_engine::kiid::Kiid;

use super::{State, View};

const PERIOD_SECONDS: f64 = 0.5;
const LAST_PHASE: u32 = 6;

pub struct CrossFlash {
    items: HashSet<Kiid>,
    phase: u32,
    receiver: Option<View>,
    due: f64,
}

impl State {
    pub(super) fn start_cross_flash(&mut self) {
        if !self.cross_probing().cross_probing_flash_selection || self.selected.is_empty() {
            return;
        }
        self.flash_selection(None);
    }

    pub(super) fn flash_selection(&mut self, receiver: Option<View>) {
        self.cross_flash = Some(CrossFlash { receiver, items: HashSet::clone(&self.selected), phase: 0, due: self.ui.now + PERIOD_SECONDS });
    }

    pub(super) fn flash_hides(&self, view: View) -> bool {
        self.cross_flash.as_ref().is_some_and(|flash| flash.receiver == Some(view) && flash.phase % 2 == 1 && flash.items == *self.selected)
    }

    pub(super) fn tick_cross_flash(&mut self, now: f64) -> bool {
        let Some(flash) = self.cross_flash.as_mut().filter(|flash| now >= flash.due) else { return false };
        flash.due = now + PERIOD_SECONDS;
        let split = flash.receiver.is_some();
        let items = flash.items.clone();
        let restored = flash.phase % 2 == 1;
        flash.phase += 1;
        let finished = flash.phase > LAST_PHASE;
        if finished || (split && items != *self.selected) {
            self.cross_flash = None;
        }
        if split {
            self.emphasize();
        } else {
            self.set_selection(if restored || finished { items } else { HashSet::new() });
        }
        true
    }
}
