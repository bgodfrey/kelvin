use std::sync::Arc;

use crate::pcb::plan::BoardPlan;

use super::{Commit, Picker};

impl Commit<'_> {
    pub(in crate::core) fn set_board_plan(&mut self, plan: Arc<BoardPlan>) {
        let other = self.design.swap_board_plan(plan);
        self.pickers.push(Picker::BoardPlan { other });
    }
}
