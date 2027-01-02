// Port of KiCad 10.0.8 pcbnew/router/pns_routing_settings.h and pns_routing_settings.cpp.

use crate::geom::direction45::{CornerMode, Direction45, Directions};
use crate::settings::json_settings::NestedSettings;
use crate::settings::params::{Param, ParamEnum};
use crate::settings_struct;

use super::time_limit::TimeLimit;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PnsMode {
    MarkObstacles = 0,
    Shove = 1,
    Walkaround = 2,
    HugThenShove = 3,
}

impl PnsMode {
    pub(crate) fn can_shove(self) -> bool {
        matches!(self, Self::Shove | Self::HugThenShove)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PnsOptimizationEffort {
    Low = 0,
    Medium = 1,
    Full = 2,
}

pub const PNS_SCHEMA_VERSION: i32 = 0;

settings_struct! {
    pub struct RoutingSettings {
        param routing_mode: i32 = Param::new("mode", PnsMode::Walkaround as i32),
        param optimizer_effort: i32 = Param::new("effort", PnsOptimizationEffort::Medium as i32),
        param remove_loops: bool = Param::new("remove_loops", true),
        param smart_pads: bool = Param::new("smart_pads", true),
        param shove_vias: bool = Param::new("shove_vias", true),
        param suggest_finish: bool = Param::new("suggest_finish", false),
        param follow_mouse: bool = Param::new("follow_mouse", true),
        param start_diagonal: bool = Param::new("start_diagonal", false),
        param shove_iteration_limit: i32 = Param::new("shove_iteration_limit", 250),
        param via_force_prop_iteration_limit: i32 = Param::new("via_force_prop_iteration_limit", 40),
        param shove_time_limit: i32 = Param::new("shove_time_limit", 1000),
        param walkaround_iteration_limit: i32 = Param::new("walkaround_iteration_limit", 40),
        param jump_over_obstacles: bool = Param::new("jump_over_obstacles", false),
        param smooth_dragged_segments: bool = Param::new("smooth_dragged_segments", true),
        param allow_drc_violations: bool = Param::new("can_violate_drc", false),
        param free_angle_mode: bool = Param::new("free_angle_mode", false),
        param snap_to_tracks: bool = Param::new("snap_to_tracks", false),
        param snap_to_pads: bool = Param::new("snap_to_pads", false),
        param optimize_entire_dragged_track: bool = Param::new("optimize_dragged_track", false),
        param auto_posture: bool = Param::new("auto_posture", true),
        param fix_all_segments: bool = Param::new("fix_all_segments", true),
        param orthogonal_pad_entry: bool = Param::new("orthogonal_pad_entry", true),
        param corner_mode: i32 = ParamEnum::new(
            "corner_mode",
            CornerMode::Mitered45 as i32,
            CornerMode::Rounded90 as i32,
            CornerMode::Mitered45 as i32
        ),
        param walkaround_hug_length_threshold: f64 = Param::new("walkaround_hug_length_threshold", 1.5),
    }
}

pub fn new_routing_settings(path: &str) -> NestedSettings<RoutingSettings> {
    NestedSettings::new("pns", PNS_SCHEMA_VERSION, path)
}

fn corner_mode_from_i32(mode: i32) -> CornerMode {
    match mode {
        1 => CornerMode::Rounded45,
        2 => CornerMode::Mitered90,
        3 => CornerMode::Rounded90,
        _ => CornerMode::Mitered45,
    }
}

impl RoutingSettings {
    pub fn mode(&self) -> PnsMode {
        match self.routing_mode {
            0 => PnsMode::MarkObstacles,
            1 => PnsMode::Shove,
            3 => PnsMode::HugThenShove,
            _ => PnsMode::Walkaround,
        }
    }

    pub fn set_mode(&mut self, mode: PnsMode) {
        self.routing_mode = mode as i32;
    }

    pub fn get_optimizer_effort(&self) -> PnsOptimizationEffort {
        match self.optimizer_effort {
            0 => PnsOptimizationEffort::Low,
            2 => PnsOptimizationEffort::Full,
            _ => PnsOptimizationEffort::Medium,
        }
    }

    pub fn follow_mouse(&self) -> bool {
        self.follow_mouse && self.mode() != PnsMode::MarkObstacles
    }

    pub fn allow_drc_violations(&self) -> bool {
        self.mode() == PnsMode::MarkObstacles && self.allow_drc_violations
    }

    pub fn initial_direction(&self) -> Direction45 {
        if self.start_diagonal { Direction45::new(Directions::NE) } else { Direction45::new(Directions::N) }
    }

    pub fn shove_time_limit(&self) -> TimeLimit {
        TimeLimit::new(self.shove_time_limit)
    }

    pub fn get_corner_mode(&self) -> CornerMode {
        corner_mode_from_i32(self.corner_mode)
    }

    pub fn set_corner_mode(&mut self, mode: CornerMode) {
        self.corner_mode = mode as i32;
    }
}
