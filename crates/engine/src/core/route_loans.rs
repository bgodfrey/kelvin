use super::*;

impl Engine {
    pub fn lend_route_tool(&mut self) -> Option<route_steps::RouteLoan> {
        if self.drafting() {
            return None;
        }
        let board = self.design.board.as_ref().map(|(_, board)| board.clone())?;
        self.route.lend(board)
    }

    pub fn hurry_route(&self) {
        self.route.hurry();
    }

    pub fn lend_route_start(&mut self) -> Option<route_steps::RouteLoan> {
        if self.drafting() {
            return None;
        }
        let board = self.design.board.as_ref().map(|(_, board)| board.clone())?;
        let inputs = self.router_inputs();
        self.route.lend_new(board, inputs)
    }

    pub fn warm_route_tool(&mut self) {
        let Some(board) = self.design.board.as_ref().map(|(_, board)| board.clone()) else { return };
        let inputs = self.router_inputs();
        self.route.warm(&board, inputs);
    }

    pub fn retire_route_tool(&mut self) {
        self.end_route();
    }

    pub fn cool_route_tool(&mut self) {
        self.route.cool();
    }

    pub(super) fn router_inputs(&self) -> pcb_route::RouterInputs {
        pcb_route::RouterInputs::of(&self.design, self.project.as_ref(), self.route.size_choice.clone(), self.route.layer_pairs.clone())
    }

    pub fn wait_route_back(&mut self) -> Option<Result<RouteStep, CommandError>> {
        let ran = self.route.waited()?;
        Some(ran.and_then(|note| self.route_stepped("route.move", note)))
    }

    pub fn route_generation(&self) -> u64 {
        self.route.generation
    }

    pub fn route_lent(&self) -> bool {
        self.route.lent.is_some()
    }

    pub fn take_route_back(&mut self) -> Option<Result<RouteStep, CommandError>> {
        let ran = self.route.returned()?;
        Some(ran.and_then(|note| self.route_stepped("route.move", note)))
    }
}
