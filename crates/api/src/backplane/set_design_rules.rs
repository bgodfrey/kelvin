// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) pcbnew/api/api_handler_pcb.cpp (handleSetBoardDesignRules),
// pcbnew/board_design_settings.cpp (ValidateDesignRules) and pcbnew/drc/drc_exclusion.cpp (canonicalizeExclusion, GetSortKey).

use std::collections::BTreeMap;
use std::sync::Arc;

use kelvin_engine::backplane::exclusion;
use kelvin_engine::core::setup::{check_via, load_teardrops, store_teardrops, Teardrop};
use kelvin_engine::core::typed_items::{Typed, SET_DESIGN_RULES};
use kelvin_engine::core::{Call, Engine};
use kelvin_engine::libeval::units::{EdaDataType, EdaUnits, PCB_IU_SCALE};
use kelvin_engine::pcb::drc::code::DrcCode;
use kelvin_engine::pcb::setup::DesignSettings;
use kelvin_engine::project::project_file::ProjectFile;
use kelvin_engine::properties::units::string_from_value;
use prost::Message;
use serde_json::{json, Map, Value};

use super::design_rules::{error_type, get};
use crate::editor::apply_typed_as;
use crate::kiapi::board as kb;
use crate::kiapi::board::commands as bc;
use crate::kiapi::board::types::BoardLayer;
use crate::kiapi::common::types as ct;
use crate::kiapi::common::ApiResponseStatus;
use crate::server::bad_request;

const BASE: &str = "board.design_settings";

fn nm(distance: Option<&ct::Distance>) -> i64 {
    distance.map_or(0, |distance| distance.value_nm)
}

fn mm(nm: i64) -> Value {
    json!(nm as f64 / 1e6)
}

fn invalid(setting: &str, message: &str) -> ApiResponseStatus {
    bad_request(format!("Invalid board design rules: {setting}: {message}"))
}

fn check_length(setting: &str, value: i64, min_mm: f64, max_mm: f64) -> Result<(), ApiResponseStatus> {
    let bound = |mm: f64| (mm * 1e6).round();
    if (bound(min_mm)..=bound(max_mm)).contains(&(value as f64)) {
        return Ok(());
    }
    let text = |mm: f64| string_from_value(&PCB_IU_SCALE, EdaUnits::Mm, bound(mm), true, EdaDataType::Distance);
    Err(invalid(setting, &format!("Value must be between {} and {}.", text(min_mm), text(max_mm))))
}

fn check_ratio(setting: &str, value: f64, min: f64, max: f64) -> Result<(), ApiResponseStatus> {
    if (min..=max).contains(&value) { Ok(()) } else { Err(invalid(setting, &format!("Value must be between {min:.3} and {max:.3}."))) }
}

fn constraints(file: &mut ProjectFile, given: &kb::MinimumConstraints) -> Result<(), ApiResponseStatus> {
    for (key, value, min, max) in [
        ("min_clearance", &given.min_clearance, 0.0, 25.0),
        ("min_connection", &given.min_connection_width, 0.0, 100.0),
        ("min_track_width", &given.min_track_width, 0.0, 25.0),
        ("min_via_annular_width", &given.min_via_annular_width, 0.0, 25.0),
        ("min_via_diameter", &given.min_via_size, 0.0, 25.0),
        ("min_through_hole_diameter", &given.min_through_drill, 0.0, 25.0),
        ("min_microvia_diameter", &given.min_microvia_size, 0.0, 10.0),
        ("min_microvia_drill", &given.min_microvia_drill, 0.0, 10.0),
        ("min_hole_to_hole", &given.hole_to_hole_min, 0.0, 10.0),
        ("min_hole_clearance", &given.hole_clearance, 0.0, 100.0),
        ("min_silk_clearance", &given.silk_clearance, -10.0, 100.0),
        ("min_groove_width", &given.min_groove_width, 0.0, 25.0),
        ("min_text_height", &given.min_silk_text_height, 0.0, 100.0),
        ("min_silk_line_width", &given.min_silk_text_thickness, 0.0, 25.0),
        ("min_copper_edge_clearance", &given.copper_edge_clearance, -0.01, 25.0),
    ] {
        let value = nm(value.as_ref());
        check_length(key, value, min, max)?;
        file.set(&format!("{BASE}.rules.{key}"), mm(value));
    }
    if !(0..=99).contains(&given.min_resolved_spokes) {
        return Err(invalid("min_resolved_spokes", "Value must be between 0 and 99."));
    }
    file.set(&format!("{BASE}.rules.min_resolved_spokes"), json!(given.min_resolved_spokes));
    Ok(())
}

fn mask_and_paste(file: &mut ProjectFile, design: &mut DesignSettings, given: &kb::SolderMaskPasteDefaults) -> Result<(), ApiResponseStatus> {
    let length = |key: &str, value: &Option<ct::Distance>, min: f64| {
        let value = nm(value.as_ref());
        check_length(key, value, min, 25.0).map(|()| value as i32)
    };
    design.solder_mask_expansion = length("solder_mask_expansion", &given.mask_expansion, -25.0)?;
    design.solder_mask_min_width = length("solder_mask_min_width", &given.mask_min_width, 0.0)?;
    let to_copper = length("solder_mask_to_copper_clearance", &given.mask_to_copper_clearance, 0.0)?;
    file.set(&format!("{BASE}.rules.solder_mask_to_copper_clearance"), mm(i64::from(to_copper)));
    design.solder_paste_margin = length("solder_paste_margin", &given.paste_margin, -25.0)?;
    check_ratio("solder_paste_margin_ratio", given.paste_margin_ratio, -1.0, 1.0)?;
    design.solder_paste_margin_ratio = given.paste_margin_ratio;
    design.allow_soldermask_bridges_in_fps = given.allow_soldermask_bridges_in_footprints;
    Ok(())
}

fn teardrops(file: &mut ProjectFile, given: &kb::TeardropDefaults) -> Result<(), ApiResponseStatus> {
    let mut list = load_teardrops(file);
    let on = [given.target_vias, given.target_pth_pads, given.target_smd_pads, given.target_track_to_track, given.use_round_shapes_only];
    for ((_, option), on) in list.options.iter_mut().zip(on) {
        *option = on;
    }
    list.t_junction_option = given.target_t_junction.or(list.t_junction_option);
    for entry in &given.target_params {
        let params = entry.params.clone().unwrap_or_default();
        let (name, junction) = match entry.target() {
            kb::TeardropTarget::TdtUnknown => continue,
            kb::TeardropTarget::TdtRound => ("td_round_shape", false),
            kb::TeardropTarget::TdtRect => ("td_rect_shape", false),
            kb::TeardropTarget::TdtTrack => ("td_track_end", false),
            kb::TeardropTarget::TdtTJunction => ("td_t_junction", true),
        };
        for (field, value, (min, max)) in [
            ("best_length_ratio", params.best_length_ratio, if junction { (0.1, 5.0) } else { (0.0, 1.0) }),
            ("best_width_ratio", params.best_width_ratio, if junction { (1.0, 10.0) } else { (0.0, 1.0) }),
            ("width_to_size_filter_ratio", params.width_to_size_filter_ratio, if junction { (0.1, 2.0) } else { (0.0, 1.0) }),
        ] {
            check_ratio(&format!("teardrop_parameters[{name}].{field}"), value, min, max)?;
        }
        let target = Teardrop {
            enabled: params.enabled,
            max_length: nm(params.max_length.as_ref()),
            max_width: nm(params.max_width.as_ref()),
            length_ratio: params.best_length_ratio,
            width_ratio: params.best_width_ratio,
            filter_ratio: params.width_to_size_filter_ratio,
            curved_edges: params.curved_edges,
            allow_two_tracks: params.allow_two_tracks,
            on_pads_in_zones: params.on_pads_in_zones,
        };
        match entry.target() {
            kb::TeardropTarget::TdtRect => list.targets[1] = target,
            kb::TeardropTarget::TdtTrack => list.targets[2] = target,
            kb::TeardropTarget::TdtTJunction => list.t_junction = Some(target),
            _ => list.targets[0] = target,
        }
    }
    store_teardrops(file, &list);
    Ok(())
}

fn sizes(file: &mut ProjectFile, given: &kb::PredefinedSizes) -> Result<(), ApiResponseStatus> {
    let mut tracks = vec![mm(0)];
    tracks.extend(given.tracks.iter().map(|track| mm(nm(track.width.as_ref()))));
    let mut pairs = vec![json!({ "width": mm(0), "gap": mm(0), "via_gap": mm(0) })];
    for (row, pair) in given.diff_pairs.iter().enumerate() {
        let [width, gap, via_gap] = [&pair.width, &pair.gap, &pair.via_gap].map(|value| nm(value.as_ref()));
        if width > 0 && gap <= 0 {
            return Err(invalid(&format!("diff_pair_dimensions_list[{}].gap", row + 1), "No differential pair gap defined."));
        }
        pairs.push(json!({ "width": mm(width), "gap": mm(gap), "via_gap": mm(via_gap) }));
    }
    let mut vias = vec![json!({ "diameter": mm(0), "drill": mm(0) })];
    for (row, via) in given.vias.iter().enumerate() {
        let [diameter, drill] = [&via.diameter, &via.drill].map(|value| nm(value.as_ref()));
        let positive = |value: i64| Some(value).filter(|value| *value > 0);
        if let Err((_, message)) = check_via(positive(diameter), positive(drill)) {
            let message = if message.starts_with("Via hole size") { message.trim_end_matches('.') } else { message };
            return Err(invalid(&format!("via_dimensions_list[{}]", row + 1), message));
        }
        vias.push(json!({ "diameter": mm(diameter), "drill": mm(drill) }));
    }
    for (key, list) in [("track_widths", tracks), ("via_dimensions", vias), ("diff_pair_dimensions", pairs)] {
        file.set(&format!("{BASE}.{key}"), Value::Array(list));
    }
    Ok(())
}

fn severities(file: &mut ProjectFile, given: &[kb::DrcSeveritySetting]) -> Result<(), ApiResponseStatus> {
    let path = format!("{BASE}.rule_severities");
    let mut stored = match file.get(&path) {
        Some(Value::Object(stored)) => stored.clone(),
        _ => Map::new(),
    };
    for code in DrcCode::with_severities() {
        stored.remove(code.settings_key());
    }
    for setting in given {
        let severity = match setting.severity() {
            ct::RuleSeverity::RsError => "error",
            ct::RuleSeverity::RsWarning => "warning",
            ct::RuleSeverity::RsIgnore => "ignore",
            _ => return Err(bad_request("DRC severity must be error, warning, or ignore".to_string())),
        };
        if let Some(code) = DrcCode::with_severities().iter().find(|code| error_type(**code) == setting.rule_type()) {
            stored.insert(code.settings_key().to_string(), json!(severity));
        }
    }
    file.set(&path, Value::Object(stored));
    Ok(())
}

fn in_order(given: impl Iterator<Item = kb::DrcExclusion>) -> Vec<kb::DrcExclusion> {
    let mut sorted = BTreeMap::new();
    for mut exclusion in given {
        let Some(marker) = &mut exclusion.marker else { continue };
        *marker = kb::DrcMarker { error_type: marker.error_type, position: marker.position, items: std::mem::take(&mut marker.items), layer: marker.layer, marker_type: marker.marker_type, ..Default::default() };
        let mut key = marker.clone();
        if key.error_type() == kb::DrcErrorType::DrcetUnconnectedItems {
            key.layer = 0;
        }
        sorted.entry(key.encode_to_vec()).or_insert(exclusion);
    }
    sorted.into_values().collect()
}

fn exclusion_json(exclusion: &kb::DrcExclusion) -> Value {
    let mut entry = Map::new();
    if !exclusion.comment.is_empty() {
        entry.insert("comment".to_string(), json!(exclusion.comment));
    }
    let Some(from) = &exclusion.marker else { return Value::Object(entry) };
    let mut marker = Map::new();
    if from.error_type != 0 {
        marker.insert("error_type".to_string(), json!(from.error_type().as_str_name()));
    }
    if !from.items.is_empty() {
        marker.insert("items".to_string(), from.items.iter().map(|item| json!({ "value": item.value })).collect());
    }
    if from.layer != 0 {
        marker.insert("layer".to_string(), json!(from.layer().as_str_name()));
    }
    if from.marker_type != 0 {
        marker.insert("marker_type".to_string(), json!(from.marker_type().as_str_name()));
    }
    if let Some(position) = &from.position {
        let at = [("x_nm", position.x_nm), ("y_nm", position.y_nm)];
        marker.insert("position".to_string(), Value::Object(at.iter().filter(|(_, nm)| *nm != 0).map(|(key, nm)| ((*key).to_string(), json!(nm.to_string()))).collect()));
    }
    entry.insert("marker".to_string(), Value::Object(marker));
    Value::Object(entry)
}

fn exclusion_message(entry: &Value) -> kb::DrcExclusion {
    let marker = &entry["marker"];
    let name = |key: &str| marker[key].as_str().unwrap_or_default();
    let at = |key: &str| marker["position"][key].as_str().and_then(|nm| nm.parse().ok()).unwrap_or(0);
    kb::DrcExclusion {
        marker: Some(kb::DrcMarker {
            error_type: kb::DrcErrorType::from_str_name(name("error_type")).unwrap_or_default() as i32,
            position: marker.get("position").map(|_| ct::Vector2 { x_nm: at("x_nm"), y_nm: at("y_nm") }),
            items: marker["items"].as_array().into_iter().flatten().filter_map(|item| Some(ct::Kiid { value: item["value"].as_str()?.to_string() })).collect(),
            layer: BoardLayer::from_str_name(name("layer")).unwrap_or_default() as i32,
            marker_type: ct::MarkerType::from_str_name(name("marker_type")).unwrap_or_default() as i32,
            ..Default::default()
        }),
        comment: entry["comment"].as_str().unwrap_or_default().to_string(),
    }
}

pub(super) fn exclusions(file: &ProjectFile) -> Vec<kb::DrcExclusion> {
    in_order(exclusion::entries(file.get(exclusion::PATH)).iter().map(exclusion_message))
}

pub(crate) fn set(engine: &mut Engine, client: &str, given: &kb::BoardDesignRules) -> Result<bc::BoardDesignRulesResponse, ApiResponseStatus> {
    let Some((_, board)) = &engine.design().board else { return Err(bad_request("the board is not open")) };
    let Some(project) = &engine.project else { return Err(bad_request("the board has no project to keep its design rules")) };
    let mut file = project.file.clone();
    let mut design = board.design.clone();
    let whole = given.constraints.is_some() && given.predefined_sizes.is_some() && given.solder_mask_paste.is_some() && given.teardrops.is_some() && given.via_protection.is_some();
    if whole || !given.severities.is_empty() {
        severities(&mut file, &given.severities)?;
    }
    if let Some(given) = &given.constraints {
        constraints(&mut file, given)?;
    }
    if let Some(given) = &given.solder_mask_paste {
        mask_and_paste(&mut file, &mut design, given)?;
    }
    if let Some(given) = &given.teardrops {
        teardrops(&mut file, given)?;
    }
    if let Some(given) = &given.predefined_sizes {
        sizes(&mut file, given)?;
    }
    if let Some(given) = &given.via_protection {
        design.tent_vias_front = given.tent_front;
        design.tent_vias_back = given.tent_back;
        design.cover_vias_front = given.cover_front;
        design.cover_vias_back = given.cover_back;
        design.plug_vias_front = given.plug_front;
        design.plug_vias_back = given.plug_back;
        design.cap_vias = given.cap;
        design.fill_vias = given.fill;
    }
    if whole || !given.exclusions.is_empty() {
        let exclusions = in_order(given.exclusions.iter().cloned());
        file.set(exclusion::PATH, exclusions.iter().map(exclusion_json).collect());
    }
    if file != project.file || design != board.design {
        let rules = file.get(BASE).cloned().unwrap_or_default();
        let calls = vec![Call { command: SET_DESIGN_RULES.to_string(), args: json!({}) }];
        apply_typed_as(engine, client, "Set board design rules", calls, Typed { design_rules: Some(Arc::new((rules, design))), ..Typed::default() })?;
    }
    get(engine)
}
