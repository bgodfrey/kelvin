// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) pcbnew/api/api_handler_pcb.cpp (handleGetBoardDesignRules).

use kelvin_engine::backplane::exclusion::error_name;
use kelvin_engine::core::setup::{load_teardrops, read_page, Teardrop};
use kelvin_engine::core::Engine;
use kelvin_engine::pcb::design_settings::BoardDesignSettings;
use kelvin_engine::pcb::drc::code::DrcCode;
use kelvin_engine::project::project_file::ProjectFile;
use serde_json::Value;

use super::rule_text::severity_message;
use crate::kiapi::board as kb;
use crate::kiapi::board::commands as bc;
use crate::kiapi::common::types as ct;
use crate::kiapi::common::ApiResponseStatus;
use crate::server::bad_request;

fn distance(value: i32) -> Option<ct::Distance> {
    Some(ct::Distance { value_nm: i64::from(value) })
}

fn length(value: &Value) -> Option<ct::Distance> {
    Some(ct::Distance { value_nm: value.as_i64().unwrap_or_default() })
}

fn list(page: &Value, key: &str) -> Vec<Value> {
    page[key].as_array().cloned().unwrap_or_default()
}

pub(super) fn error_type(code: DrcCode) -> kb::DrcErrorType {
    kb::DrcErrorType::from_str_name(&error_name(code)).unwrap_or(kb::DrcErrorType::DrcetUnknown)
}

fn predefined_sizes(file: &ProjectFile) -> kb::PredefinedSizes {
    let page = read_page("predefined_sizes", file, None).unwrap_or_default();
    kb::PredefinedSizes {
        tracks: list(&page, "track_widths").iter().map(|width| kb::PresetTrackWidth { width: length(width) }).collect(),
        vias: list(&page, "via_dimensions").iter().map(|via| kb::PresetViaDimension { diameter: length(&via["diameter"]), drill: length(&via["drill"]) }).collect(),
        diff_pairs: list(&page, "diff_pair_dimensions")
            .iter()
            .map(|pair| kb::PresetDiffPairDimension { width: length(&pair["width"]), gap: length(&pair["gap"]), via_gap: length(&pair["via_gap"]) })
            .collect(),
    }
}

fn teardrops(file: &ProjectFile) -> kb::TeardropDefaults {
    let list = load_teardrops(file);
    let [target_vias, target_pth_pads, target_smd_pads, target_track_to_track, use_round_shapes_only] = list.options.map(|(_, on)| on);
    let [round, rect, track] = list.targets;
    let targets = [
        (kb::TeardropTarget::TdtRound, round),
        (kb::TeardropTarget::TdtRect, rect),
        (kb::TeardropTarget::TdtTrack, track),
        (kb::TeardropTarget::TdtTJunction, list.t_junction.unwrap_or_else(Teardrop::t_junction)),
    ];
    let entry = |(target, of): (kb::TeardropTarget, Teardrop)| kb::TeardropTargetEntry {
        target: target as i32,
        params: Some(kb::TeardropTargetParams {
            enabled: of.enabled,
            max_length: Some(ct::Distance { value_nm: of.max_length }),
            max_width: Some(ct::Distance { value_nm: of.max_width }),
            best_length_ratio: of.length_ratio,
            best_width_ratio: of.width_ratio,
            width_to_size_filter_ratio: of.filter_ratio,
            curved_edges: of.curved_edges,
            allow_two_tracks: of.allow_two_tracks,
            on_pads_in_zones: of.on_pads_in_zones,
        }),
    };
    kb::TeardropDefaults {
        target_vias,
        target_pth_pads,
        target_smd_pads,
        target_track_to_track,
        use_round_shapes_only,
        target_params: targets.into_iter().map(entry).collect(),
        target_t_junction: Some(list.t_junction_option.unwrap_or(false)),
    }
}

pub(crate) fn get(engine: &Engine) -> Result<bc::BoardDesignRulesResponse, ApiResponseStatus> {
    let Some((_, board)) = &engine.design().board else { return Err(bad_request("the board is not open")) };
    let file = engine.project.as_ref().map(|project| &project.file);
    let settings = BoardDesignSettings::load(file, board);
    let rules = kb::BoardDesignRules {
        constraints: Some(kb::MinimumConstraints {
            min_clearance: distance(settings.min_clearance),
            min_groove_width: distance(settings.min_groove_width),
            min_connection_width: distance(settings.min_conn),
            min_track_width: distance(settings.track_min_width),
            min_via_annular_width: distance(settings.vias_min_annular_width),
            min_via_size: distance(settings.vias_min_size),
            min_through_drill: distance(settings.min_through_drill),
            min_microvia_size: distance(settings.micro_vias_min_size),
            min_microvia_drill: distance(settings.micro_vias_min_drill),
            copper_edge_clearance: distance(settings.copper_edge_clearance),
            hole_clearance: distance(settings.hole_clearance),
            hole_to_hole_min: distance(settings.hole_to_hole_min),
            silk_clearance: distance(settings.silk_clearance),
            min_resolved_spokes: settings.min_resolved_spokes,
            min_silk_text_height: distance(settings.min_silk_text_height),
            min_silk_text_thickness: distance(settings.min_silk_text_thickness),
        }),
        predefined_sizes: Some(file.map(predefined_sizes).unwrap_or_default()),
        solder_mask_paste: Some(kb::SolderMaskPasteDefaults {
            mask_expansion: distance(settings.solder_mask_expansion),
            mask_min_width: distance(settings.solder_mask_min_width),
            mask_to_copper_clearance: distance(settings.solder_mask_to_copper_clearance),
            paste_margin: distance(settings.solder_paste_margin),
            paste_margin_ratio: settings.solder_paste_margin_ratio,
            allow_soldermask_bridges_in_footprints: board.design.allow_soldermask_bridges_in_fps,
        }),
        teardrops: file.map(teardrops),
        via_protection: Some(kb::ViaProtectionDefaults {
            tent_front: board.design.tent_vias_front,
            tent_back: board.design.tent_vias_back,
            cover_front: board.design.cover_vias_front,
            cover_back: board.design.cover_vias_back,
            plug_front: board.design.plug_vias_front,
            plug_back: board.design.plug_vias_back,
            cap: board.design.cap_vias,
            fill: board.design.fill_vias,
        }),
        severities: DrcCode::all()
            .iter()
            .map(|code| kb::DrcSeveritySetting { rule_type: error_type(*code) as i32, severity: severity_message(settings.severity(*code)) as i32 })
            .collect(),
        exclusions: file.map(super::set_design_rules::exclusions).unwrap_or_default(),
    };
    Ok(bc::BoardDesignRulesResponse { rules: Some(rules), custom_rules_status: super::rules::status(engine) as i32 })
}
