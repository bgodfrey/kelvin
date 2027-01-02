// Port of KiCad 10.0.8 pcbnew/generators/pcb_tuning_pattern.cpp (CreateNew, the constructor, initBaseLine,
// initBaseLines, the m_updateSideFromEnd branch of EditStart, and the tuning pattern part of
// DRAWING_TOOL::PlaceTuningPattern), and of the `tuning_pattern_settings` parameter of
// pcbnew/board_design_settings.cpp.

use serde_json::Value;

use crate::core::design::RulesText;

use crate::geom::seg::Seg;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::generator::{Generator, TuningMode, TuningPattern, TuningStatus};
use crate::pcb::layer::UNDEFINED_LAYER;
use crate::pcb::track::Track;
use crate::pcb::units::mm_to_iu;
use crate::project::project_file::ProjectFile;

use crate::router::pns_kicad_iface::{net_code, net_handle, KicadIface};
use crate::router::pns_meander::{MeanderSettings, MeanderSide, MeanderStyle};
use crate::router::pns_node::World;
use crate::router::pns_router::Router;
use crate::router::pns_tool_base::ToolBase;

use super::{pick_segment, snap_to_nearest_track, track_net, PatternChange, PcbTuningPattern, Regenerated};

fn read_settings(entry: &Value) -> MeanderSettings {
    let mut settings = MeanderSettings::default();
    let mm = |key: &str| entry.get(key).and_then(Value::as_f64).map(mm_to_iu);

    if let Some(value) = mm("min_amplitude") {
        settings.min_amplitude = value;
    }
    if let Some(value) = mm("max_amplitude") {
        settings.max_amplitude = value;
    }
    if let Some(value) = mm("spacing") {
        settings.spacing = value;
    }
    if let Some(style) = entry.get("corner_style") {
        settings.corner_style = if *style == 0 { MeanderStyle::Chamfer } else { MeanderStyle::Round };
    }
    if let Some(value) = entry.get("corner_radius_percentage").and_then(Value::as_i64) {
        settings.corner_radius_percentage = value as i32;
    }
    if let Some(value) = entry.get("single_sided").and_then(Value::as_bool) {
        settings.single_sided = value;
    }
    settings
}

fn meander_defaults(project: Option<&ProjectFile>, mode: TuningMode) -> MeanderSettings {
    let (key, spacing_mm) = match mode {
        TuningMode::Single => ("single_track_defaults", 0.6),
        TuningMode::DiffPair => ("diff_pair_defaults", 1.0),
        TuningMode::DiffPairSkew => ("diff_pair_skew_defaults", 0.6),
    };
    let entry = project.and_then(|project| project.get("board.design_settings.tuning_pattern_settings")).and_then(|js| js.get(key));
    match entry {
        Some(entry) => read_settings(entry),
        None => MeanderSettings { spacing: mm_to_iu(spacing_mm), ..MeanderSettings::default() },
    }
}

pub fn defaults_json(project: Option<&ProjectFile>, mode: TuningMode) -> Value {
    let settings = meander_defaults(project, mode);
    serde_json::json!({
        "min_amplitude": settings.min_amplitude,
        "max_amplitude": settings.max_amplitude,
        "spacing": settings.spacing,
        "corner_style": if settings.corner_style == MeanderStyle::Chamfer { "chamfer" } else { "round" },
        "corner_radius_percentage": settings.corner_radius_percentage,
        "single_sided": settings.single_sided,
    })
}

fn init_base_line(router: &Router<'_>, pns_layer: i32, board: &Board, start: &mut V2, end: &mut V2, net: i32) -> Option<ShapeLineChain> {
    *start = snap_to_nearest_track(*start, board, Some(net)).0;
    *end = snap_to_nearest_track(*end, board, Some(net)).0;

    let no_baseline = ShapeLineChain::new();
    let (start_item, start_snap_point) = pick_segment(router, *start, pns_layer, &no_baseline)?;
    let (_, end_snap_point) = pick_segment(router, *end, pns_layer, &no_baseline)?;

    let line = router.get_world().assemble_line(World::ROOT, start_item);
    let (_, mid, _) = line.line.split3(start_snap_point, end_snap_point);
    Some(mid)
}

impl PcbTuningPattern {
    fn create_new(project: Option<&ProjectFile>, track: &Track, mode: TuningMode) -> PcbTuningPattern {
        PcbTuningPattern {
            layer: track.layer,
            origin: V2::ZERO,
            end: V2::new(mm_to_iu(10.0), 0),
            settings: meander_defaults(project, mode),
            tuning_mode: mode,
            track_width: 0,
            diff_pair_gap: 0,
            base_line: None,
            base_line_coupled: None,
            assembled_line_width: 0,
            tuning_length: 0,
            tuning_delay: None,
            tuning_status: TuningStatus::Tuned,
            last_net_name: String::new(),
            update_side_from_end: false,
        }
    }

    pub(super) fn init_base_lines(&mut self, board: &Board, router: &Router<'_>, pns_layer: i32) -> bool {
        self.base_line_coupled = None;

        let (origin, track) = snap_to_nearest_track(self.origin, board, None);
        self.origin = origin;
        let Some(track) = track else { return false };
        let net = track_net(track);

        match init_base_line(router, pns_layer, board, &mut self.origin, &mut self.end, net) {
            Some(base_line) => self.base_line = Some(base_line),
            None => return false,
        }

        if matches!(self.tuning_mode, TuningMode::DiffPair | TuningMode::DiffPairSkew) {
            let resolver = router.get_rule_resolver().expect("the board adapter has a rule resolver");
            let coupled_net = resolver.dp_coupled_net(net_handle(net));
            if coupled_net.is_null() {
                return false;
            }
            let coupled_net = net_code(coupled_net);
            let mut coupled_start = snap_to_nearest_track(self.origin, board, Some(coupled_net)).0;
            let mut coupled_end = snap_to_nearest_track(self.end, board, Some(coupled_net)).0;
            self.base_line_coupled = init_base_line(router, pns_layer, board, &mut coupled_start, &mut coupled_end, coupled_net);
            return self.base_line_coupled.is_some();
        }

        true
    }

    pub(super) fn update_side(&mut self) {
        let centerline_offset_end = match (&self.base_line, &self.base_line_coupled) {
            (Some(base_line), Some(coupled)) if self.tuning_mode == TuningMode::DiffPair && coupled.segment_count() > 0 => {
                (coupled.clast_point() - base_line.clast_point()) / 2.0
            }
            _ => V2::ZERO,
        };

        let base_end = match &self.base_line {
            Some(base_line) if base_line.segment_count() > 0 => base_line.csegment(-1),
            _ => Seg::new(self.origin, self.end),
        };
        let base_end = Seg::new(base_end.a + centerline_offset_end, base_end.b + centerline_offset_end);

        if base_end.a != base_end.b {
            self.settings.initial_side = if base_end.side(self.end) < 0 { MeanderSide::Left } else { MeanderSide::Right };
        }

        self.update_side_from_end = false;
    }
}

pub(super) fn apply_options(settings: &mut MeanderSettings, options: &PlaceOptions) {
    settings.min_amplitude = options.min_amplitude.unwrap_or(settings.min_amplitude);
    settings.max_amplitude = options.max_amplitude.unwrap_or(settings.max_amplitude);
    settings.spacing = options.spacing.unwrap_or(settings.spacing);
    settings.corner_radius_percentage = options.corner_radius_percentage.unwrap_or(settings.corner_radius_percentage);
    settings.single_sided = options.single_sided.unwrap_or(settings.single_sided);
    settings.override_custom_rules = options.override_custom_rules.unwrap_or(settings.override_custom_rules);
    if let Some(rounded) = options.rounded {
        settings.corner_style = if rounded { MeanderStyle::Round } else { MeanderStyle::Chamfer };
    }
    if let Some(target) = options.target_length {
        settings.set_target_length(target);
    }
    settings.is_time_domain = options.time_domain.unwrap_or(settings.is_time_domain);
    if let Some(target) = options.target_delay {
        settings.set_target_length_delay(target);
    }
    if let Some(target) = options.target_skew {
        settings.set_target_skew(target);
    }
    if let Some(target) = options.target_skew_delay {
        settings.set_target_skew_delay(target);
    }
}

#[derive(Clone, Debug, Default)]
pub struct PlaceOptions {
    pub spacing_steps: i32,
    pub amplitude_steps: i32,
    pub min_amplitude: Option<i32>,
    pub max_amplitude: Option<i32>,
    pub spacing: Option<i32>,
    pub rounded: Option<bool>,
    pub corner_radius_percentage: Option<i32>,
    pub single_sided: Option<bool>,
    pub override_custom_rules: Option<bool>,
    pub target_length: Option<i64>,
    pub time_domain: Option<bool>,
    pub target_delay: Option<i64>,
    pub target_skew: Option<i32>,
    pub target_skew_delay: Option<i32>,
}

#[allow(clippy::too_many_arguments)]
pub fn place(
    board: &Board,
    project: Option<&ProjectFile>,
    rules: Option<&RulesText>,
    use_connected_track_width: bool,
    track: &Track,
    mode: TuningMode,
    at: V2,
    to: V2,
    options: &PlaceOptions,
) -> Result<Regenerated, String> {
    let (spacing_steps, amplitude_steps) = (options.spacing_steps, options.amplitude_steps);
    let mut pattern = PcbTuningPattern::create_new(project, track, mode);
    apply_options(&mut pattern.settings, options);

    let mut closest = V2::ZERO;
    if track.effective_shape(UNDEFINED_LAYER, board).as_ref().collide_point(at, i32::MAX / 2, None, Some(&mut closest)) {
        pattern.origin = closest;
        pattern.end = closest;
    }

    let uuid = Kiid::random();
    let mut tool = ToolBase::new(board, project, rules, |board, rules| {
        Ok(KicadIface::new(board, rules, project, use_connected_track_width)?.into_generator(uuid))
    })
    .map_err(|e| e.to_string())?;

    let changes = tool.with(|iface, router| -> Result<Vec<PatternChange>, String> {
        for pass in 0..2 {
            pattern.end = to;
            pattern.update_side_from_end = true;

            if pattern.origin != pattern.end {
                iface.clear_generator_changes();
                if pass != 0 {
                    router.sync_world();
                }
                pattern.edit_start(board, iface, router)?;
                pattern.update(board, iface, router);
            }
        }

        for (steps, spacing) in [(spacing_steps, true), (amplitude_steps, false)] {
            for _ in 0..steps.abs() {
                if spacing {
                    router.spacing_step(steps.signum());
                } else {
                    router.amplitude_step(steps.signum());
                }
            }
        }
        if let Some(settings) = router.placer().and_then(|placer| placer.meander_settings()).filter(|_| spacing_steps != 0 || amplitude_steps != 0) {
            pattern.settings.spacing = settings.spacing;
            pattern.settings.max_amplitude = settings.max_amplitude;
        }

        iface.clear_generator_changes();
        router.sync_world();
        pattern.edit_start(board, iface, router)?;
        pattern.update(board, iface, router);
        Ok(pattern.edit_finish(iface, router))
    })?;

    let mut generator = Generator {
        uuid,
        locked: false,
        layer: pattern.layer,
        name: "Tuning Pattern".to_string(),
        members: Vec::new(),
        update_order: 0,
        pattern: TuningPattern { tuning_mode: mode, ..TuningPattern::default() },
    };
    pattern.store(&mut generator.pattern);
    Ok(Regenerated { generator, changes, delay: pattern.tuning_delay })
}
