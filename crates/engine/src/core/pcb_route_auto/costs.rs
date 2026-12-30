use crate::core::args::Args;
use crate::pcb::layer_direction::TrackDirections;
use crate::pcb::route_costs::RouteCosts;
use crate::project::project_file::ProjectFile;

use super::Plan;

const MOST_VIA_COST: i64 = 200_000_000;

fn usable(nm: i64) -> i64 {
    nm.clamp(0, MOST_VIA_COST)
}

fn nanometres(mm: f64) -> i64 {
    usable((mm * 1e6).round() as i64)
}

pub(super) fn via_cost(args: &Args) -> i64 {
    asked_or(args, RouteCosts::usual_via_mm(false))
}

fn asked_or(args: &Args, mm: f64) -> i64 {
    args.opt_int("via_cost").map_or_else(|| nanometres(mm), usable)
}

impl Plan {
    pub(in crate::core) fn follows_directions(&self, paired: bool) -> bool {
        !paired && !self.directions.is_empty()
    }

    pub(in crate::core) fn follow_project(&mut self, args: &Args, project: Option<&ProjectFile>) {
        self.directions = TrackDirections::read(project);
        let directed = !self.directions.is_empty();
        self.via_cost = asked_or(args, RouteCosts::read(project).via_mm(directed));
        self.pair_via_cost = if directed { self.via_cost.max(nanometres(RouteCosts::usual_via_mm(false))) } else { self.via_cost };
    }

    pub(in crate::core) fn cap_via_cost(&mut self, most: i64) {
        self.via_cost = self.via_cost.min(most);
        self.pair_via_cost = self.pair_via_cost.min(most);
    }

    pub(in crate::core) fn via_cost_and_usual(&self, paired: bool) -> [u64; 2] {
        let cost = if paired { self.pair_via_cost } else { self.via_cost };
        [cost, nanometres(RouteCosts::usual_via_mm(self.follows_directions(paired)))].map(|nm| nm as u64)
    }
}
