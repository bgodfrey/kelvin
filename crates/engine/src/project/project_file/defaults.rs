// Port of KiCad 10.0.8 common/project/project_file.cpp, common/project/net_settings.cpp, common/project/component_class_settings.cpp,
// common/project/tuning_profiles.cpp, pcbnew/board_design_settings.cpp, eeschema/schematic_settings.cpp,
// eeschema/sim/spice_settings.cpp and eeschema/erc/erc_settings.cpp (the parameter registrations and the initial values).

use serde_json::{Map, Value, json};

use super::ProjectFile;
use crate::core::setup::pin_map::level;
use crate::core::setup::severity_name;
use crate::pcb::board::Board;
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::drc::code::DrcCode;
use crate::sch::erc::item::ErcCode;
use crate::sch::erc::settings::{DEFAULT_PIN_MAP, ErcSettings};
use crate::settings::bom_settings::{BomFmtPreset, BomPreset};
use crate::settings::params::ParamValue;

fn project() -> Value {
    json!({
        "sheets": [],
        "boards": [],
        "text_variables": {},
        "libraries": { "pinned_symbol_libs": [], "pinned_footprint_libs": [] },
        "cvpcb": { "equivalence_files": [] },
        "pcbnew": {
            "page_layout_descr_file": "",
            "last_paths": { "netlist": "", "idf": "", "vrml": "", "specctra_dsn": "", "plot": "", "step": "" },
        },
        "schematic": { "top_level_sheets": [], "legacy_lib_dir": "", "legacy_lib_list": [], "bus_aliases": {} },
        "board": {
            "layer_presets": [],
            "viewports": [],
            "3dviewports": [],
            "layer_pairs": [],
            "ipc2581": { "internal_id": "", "mpn": "", "mfg": "", "distpn": "", "dist": "", "bom_rev": "", "sch_revision": "" },
        },
        "net_settings": {
            "meta": { "version": 5 },
            "classes": [{
                "name": "Default",
                "priority": i32::MAX,
                "schematic_color": "rgba(0, 0, 0, 0.000)",
                "pcb_color": "rgba(0, 0, 0, 0.000)",
                "tuning_profile": "",
                "wire_width": 6,
                "bus_width": 12,
                "line_style": 0,
                "clearance": 0.2,
                "track_width": 0.2,
                "via_diameter": 0.6,
                "via_drill": 0.3,
                "microvia_diameter": 0.3,
                "microvia_drill": 0.1,
                "diff_pair_width": 0.2,
                "diff_pair_gap": 0.25,
                "diff_pair_via_gap": 0.25,
            }],
            "net_colors": null,
            "netclass_assignments": null,
            "netclass_patterns": [],
        },
        "component_class_settings": { "meta": { "version": 0 }, "sheet_component_classes": { "enabled": false }, "assignments": [] },
        "tuning_profiles": { "meta": { "version": 0 }, "tuning_profiles_impedance_geometric": [] },
    })
}

fn layer_class(prefix: &str, line: f64, text: Option<(f64, f64)>) -> Vec<(String, Value)> {
    let mut rows = vec![(format!("{prefix}_line_width"), json!(line))];
    if let Some((size, thickness)) = text {
        rows.push((format!("{prefix}_text_size_h"), json!(size)));
        rows.push((format!("{prefix}_text_size_v"), json!(size)));
        rows.push((format!("{prefix}_text_thickness"), json!(thickness)));
        rows.push((format!("{prefix}_text_italic"), json!(false)));
        rows.push((format!("{prefix}_text_upright"), json!(false)));
    }
    rows
}

fn board_defaults() -> Value {
    let mut defaults = Map::new();
    let classes = [
        layer_class("silk", 0.1, Some((1.0, 0.1))),
        layer_class("copper", 0.2, Some((1.5, 0.3))),
        layer_class("board_outline", 0.05, None),
        layer_class("courtyard", 0.05, None),
        layer_class("fab", 0.1, Some((1.0, 0.15))),
        layer_class("other", 0.1, Some((1.0, 0.15))),
    ];
    for (key, value) in classes.into_iter().flatten() {
        defaults.insert(key, value);
    }
    for flag in ["fields", "text", "shapes", "dimensions", "barcodes"] {
        defaults.insert(format!("apply_defaults_to_fp_{flag}"), json!(false));
    }
    defaults.insert("dimension_units".into(), json!(3));
    defaults.insert("dimension_precision".into(), json!(4));
    defaults.insert(
        "dimensions".into(),
        json!({ "units_format": 0, "suppress_zeroes": true, "text_position": 0, "keep_text_aligned": true, "arrow_length": 1_270_000, "extension_offset": 500_000 }),
    );
    defaults.insert(
        "zones".into(),
        json!({
            "min_clearance": 0.5,
            "min_thickness": 0.25,
            "fill_mode": 0,
            "hatch_thickness": 1.0,
            "hatch_gap": 1.5,
            "hatch_orientation": 0.0,
            "hatch_smoothing_level": 0,
            "hatch_smoothing_value": 0.1,
            "border_display_style": 2,
            "border_hatch_pitch": 0.5,
            "thermal_relief_gap": 0.5,
            "thermal_relief_spoke_width": 0.5,
            "pad_connection": 1,
            "corner_smoothing": 0,
            "corner_radius": 0.0,
            "remove_islands": 0,
            "min_island_area": 10.0,
        }),
    );
    defaults.insert("pads".into(), json!({ "width": 2.54, "height": 1.27, "drill": 0.8 }));
    Value::Object(defaults)
}

fn board_severities() -> Value {
    let settings = BoardDesignSettings::load(None, &Board::default());
    let kicad_10 = DrcCode::with_severities().iter().copied().filter(|code| !matches!(code, DrcCode::NetChainReturnPath | DrcCode::NetChainStubLength));
    let rows = kicad_10.map(|code| {
        let name = match settings.severity(code) {
            crate::libeval::drc_rule::Severity::Ignore => "ignore",
            crate::libeval::drc_rule::Severity::Warning => "warning",
            _ => "error",
        };
        let key = if code == DrcCode::TextThickness { "text_thickness" } else { code.settings_key() };
        (key.to_owned(), json!(name))
    });
    Value::Object(rows.collect())
}

fn meander(spacing: f64) -> Value {
    json!({ "min_amplitude": 0.2, "max_amplitude": 1.0, "spacing": spacing, "corner_style": 1, "corner_radius_percentage": 80, "single_sided": false })
}

fn teardrop_parameters() -> Value {
    let target = |name: &str| {
        json!({
            "td_target_name": name,
            "td_enabled": false,
            "td_maxlen": 1.0,
            "td_maxheight": 2.0,
            "td_length_ratio": 0.5,
            "td_height_ratio": 1.0,
            "td_curve_segcount": 0,
            "td_width_to_size_filter_ratio": 0.9,
            "td_allow_use_two_tracks": true,
            "td_on_pad_in_zone": false,
        })
    };
    json!([target("td_round_shape"), target("td_rect_shape"), target("td_track_end")])
}

pub(crate) fn board_design_settings() -> Value {
    json!({
        "meta": { "version": 2 },
        "rules": {
            "use_height_for_length_calcs": true,
            "min_clearance": 0.0,
            "min_connection": 0.0,
            "min_track_width": 0.2,
            "min_via_annular_width": 0.1,
            "min_via_diameter": 0.5,
            "min_through_hole_diameter": 0.3,
            "min_microvia_diameter": 0.2,
            "min_microvia_drill": 0.1,
            "min_hole_to_hole": 0.25,
            "min_hole_clearance": 0.25,
            "min_silk_clearance": 0.0,
            "min_groove_width": 0.0,
            "min_resolved_spokes": 2,
            "min_text_height": 0.8,
            "min_text_thickness": 0.08,
            "min_copper_edge_clearance": 0.5,
            "max_error": 0.005,
            "solder_mask_to_copper_clearance": 0.0,
        },
        "rule_severities": board_severities(),
        "drc_exclusions": [],
        "track_widths": [],
        "via_dimensions": [],
        "diff_pair_dimensions": [],
        "teardrop_options": [{ "td_onvia": true, "td_onpthpad": true, "td_onsmdpad": true, "td_ontrackend": false, "td_onroundshapesonly": false }],
        "teardrop_parameters": teardrop_parameters(),
        "tuning_pattern_settings": {
            "single_track_defaults": meander(0.6),
            "diff_pair_defaults": meander(1.0),
            "diff_pair_skew_defaults": meander(0.6),
        },
        "defaults": board_defaults(),
        "zones_allow_external_fillets": false,
    })
}

fn erc_settings() -> Value {
    let defaults = ErcSettings::default();
    let severities = ErcCode::WITH_SEVERITIES.iter().map(|&code| (code.key().to_owned(), json!(severity_name(defaults.severity(code)))));
    let pin_map: Vec<Vec<i64>> = DEFAULT_PIN_MAP.iter().map(|row| row.iter().map(|&error| level(error)).collect()).collect();
    json!({
        "meta": { "version": 0 },
        "rule_severities": Value::Object(severities.collect()),
        "erc_exclusions": [],
        "pin_map": pin_map,
    })
}

fn schematic_settings() -> Value {
    json!({
        "meta": { "version": 1 },
        "drawing": {
            "intersheets_ref_show": false,
            "intersheets_ref_own_page": false,
            "intersheets_ref_short": false,
            "intersheets_ref_prefix": "",
            "intersheets_ref_suffix": "",
            "dashed_lines_dash_length_ratio": 12.0,
            "dashed_lines_gap_length_ratio": 3.0,
            "operating_point_overlay_v_precision": 3,
            "operating_point_overlay_v_range": "~V",
            "operating_point_overlay_i_precision": 3,
            "operating_point_overlay_i_range": "~A",
            "default_line_thickness": 6.0,
            "default_text_size": 50.0,
            "text_offset_ratio": 0.15,
            "label_size_ratio": 0.375,
            "overbar_offset_ratio": 1.23,
            "pin_symbol_size": 25.0,
            "junction_size_choice": 3,
            "hop_over_size_choice": 0,
            "field_names": [],
        },
        "connection_grid_size": 50.0,
        "bom_export_filename": "${PROJECTNAME}.csv",
        "bom_settings": BomPreset::default_editing().to_json(),
        "bom_presets": [],
        "bom_fmt_settings": BomFmtPreset::csv().to_json(),
        "bom_fmt_presets": [],
        "page_layout_descr_file": "",
        "plot_directory": "",
        "subpart_id_separator": 0,
        "subpart_first_id": 65,
        "annotate_start_num": 0,
        "annotation": { "sort_order": 0, "method": 0 },
        "ngspice": { "meta": { "version": 0 }, "workbook_filename": "", "fix_include_paths": true, "model_mode": 4 },
        "reuse_designators": true,
        "used_designators": "",
        "variants": [],
    })
}

pub(crate) fn merge_missing(target: &mut Value, defaults: Value) {
    let (Value::Object(target), Value::Object(defaults)) = (target, defaults) else { return };
    for (key, default) in defaults {
        match target.get_mut(&key) {
            Some(present) => merge_missing(present, default),
            None => {
                target.insert(key, default);
            }
        }
    }
}

const LEGACY_TEARDROP_KEYS: [&str; 3] = ["td_allow_use_two_tracks", "td_curve_segcount", "td_on_pad_in_zone"];

fn inherit_legacy_teardrop_options(document: &mut Value) {
    let mut inherited = serde_json::Map::new();
    if let Some(Value::Array(options)) = document.pointer("/board/design_settings/teardrop_options") {
        for entry in options.iter().filter_map(Value::as_object) {
            for key in LEGACY_TEARDROP_KEYS {
                if let Some(value) = entry.get(key) {
                    inherited.insert(key.to_string(), value.clone());
                }
            }
        }
    }
    if inherited.is_empty() {
        return;
    }
    let Some(Value::Object(settings)) = document.pointer_mut("/board/design_settings") else { return };
    let Value::Array(defaults) = teardrop_parameters() else { return };
    let present = settings.entry("teardrop_parameters").or_insert_with(|| json!([]));
    let Some(entries) = present.as_array_mut() else { return };
    for default in defaults {
        let position = entries.iter().position(|entry| entry["td_target_name"] == default["td_target_name"]);
        let entry = match position {
            Some(position) => &mut entries[position],
            None => {
                let mut entry = default;
                for (key, value) in &inherited {
                    entry[key] = value.clone();
                }
                entries.push(entry);
                continue;
            }
        };
        if let Value::Object(entry) = entry {
            for (key, value) in &inherited {
                entry.entry(key.clone()).or_insert_with(|| value.clone());
            }
        }
    }
}

fn complete_teardrop_targets(document: &mut Value) {
    let Some(slot) = document.pointer_mut("/board/design_settings/teardrop_parameters") else { return };
    let present = slot.as_array().cloned().unwrap_or_default();
    let Value::Array(targets) = teardrop_parameters() else { return };
    let complete = targets.into_iter().map(|default| match present.iter().find(|entry| entry["td_target_name"] == default["td_target_name"]) {
        Some(entry) => {
            let mut entry = entry.clone();
            merge_missing(&mut entry, default);
            entry
        }
        None => default,
    });
    let t_junction = present.iter().filter(|entry| crate::backplane::compatible() && entry["td_target_name"] == "td_t_junction").cloned();
    *slot = Value::Array(complete.chain(t_junction).collect());
}

const STROKE: (f64, f64) = (1e-6, 100.0);
const TEXT: (f64, f64) = (0.001, 250.0);

const SCALED_RULES: [(&str, f64, f64, f64); 17] = [
    ("min_clearance", 0.0, 0.0, 25.0),
    ("min_connection", 0.0, 0.0, 100.0),
    ("min_track_width", 0.2, 0.0, 25.0),
    ("min_via_annular_width", 0.5, 0.0, 25.0),
    ("min_via_diameter", 0.5, 0.0, 25.0),
    ("min_through_hole_diameter", 0.3, 0.0, 25.0),
    ("min_microvia_diameter", 0.2, 0.0, 10.0),
    ("min_microvia_drill", 0.1, 0.0, 10.0),
    ("min_hole_to_hole", 0.25, 0.0, 10.0),
    ("min_hole_clearance", 0.25, 0.0, 100.0),
    ("min_silk_clearance", 0.0, -10.0, 100.0),
    ("min_groove_width", 0.0, 0.0, 25.0),
    ("min_text_height", 0.8, 0.0, 100.0),
    ("min_text_thickness", 0.08, 0.0, 25.0),
    ("min_copper_edge_clearance", 0.5, -0.01, 25.0),
    ("max_error", 0.005, 0.0001, 1.0),
    ("solder_mask_to_copper_clearance", 0.0, 0.0, 25.0),
];

const SCALED_CLASSES: [(&str, f64, f64, f64); 6] = [
    ("silk", 0.1, 1.0, 0.1),
    ("copper", 0.2, 1.5, 0.3),
    ("fab", 0.1, 1.0, 0.15),
    ("other", 0.1, 1.0, 0.15),
    ("courtyard", 0.05, 1.0, 0.15),
    ("board_outline", 0.05, 1.0, 0.15),
];

fn scaled_value(millimetres: f64, default: f64, (low, high): (f64, f64)) -> f64 {
    let to_units = |value: f64| (value * 1e6).round();
    let units = to_units(millimetres);
    let units = if units > to_units(high) || units < to_units(low) { to_units(default) } else { units };
    units / 1e6
}

impl ProjectFile {
    fn normalize_scaled_parameters(&mut self) {
        let mut targets: Vec<(String, f64, (f64, f64))> = SCALED_RULES.iter().map(|&(key, default, low, high)| (format!("rules.{key}"), default, (low, high))).collect();
        for (class, line, size, thickness) in SCALED_CLASSES {
            targets.push((format!("defaults.{class}_line_width"), line, STROKE));
            if !matches!(class, "courtyard" | "board_outline") {
                targets.push((format!("defaults.{class}_text_size_h"), size, TEXT));
                targets.push((format!("defaults.{class}_text_size_v"), size, TEXT));
                targets.push((format!("defaults.{class}_text_thickness"), thickness, STROKE));
            }
        }
        for (key, default, limits) in targets {
            let path = format!("board.design_settings.{key}");
            if let Some(value) = self.get(&path).and_then(Value::as_f64) {
                self.set(&path, json!(scaled_value(value, default, limits)));
            }
        }
        let legacy = self.get("board.design_settings.rule_severities.hole_near_hole").cloned();
        if let Some(legacy) = legacy
            && self.get("board.design_settings.rule_severities.hole_to_hole").is_none()
        {
            self.set("board.design_settings.rule_severities.hole_to_hole", legacy);
        }
    }

    pub fn apply_defaults(&mut self, board: bool, schematic: bool) {
        merge_missing(&mut self.document, project());
        if board {
            inherit_legacy_teardrop_options(&mut self.document);
            merge_missing(&mut self.document, json!({ "board": { "design_settings": board_design_settings() } }));
            complete_teardrop_targets(&mut self.document);
        }
        if schematic {
            merge_missing(&mut self.document, json!({ "schematic": schematic_settings(), "erc": erc_settings() }));
        }
    }

    fn normalize_teardrop_options(&mut self) {
        let mut targets = [("td_onvia", true), ("td_onpthpad", true), ("td_onsmdpad", true), ("td_ontrackend", false), ("td_onroundshapesonly", false)];
        let Some(entries) = self.get("board.design_settings.teardrop_options").and_then(Value::as_array).cloned() else { return };
        for entry in entries.iter().filter_map(Value::as_object) {
            for (name, value) in &mut targets {
                if let Some(read) = entry.get(*name).and_then(Value::as_bool) {
                    *value = read;
                }
            }
        }
        let mut normalized: serde_json::Map<String, Value> = targets.iter().map(|(name, value)| (name.to_string(), json!(value))).collect();
        if crate::backplane::compatible() && let Some(on) = entries.iter().rev().find_map(|entry| entry.get("td_ontjunction")) {
            normalized.insert("td_ontjunction".to_string(), on.clone());
        }
        self.set("board.design_settings.teardrop_options", json!([normalized]));
    }

    pub fn complete_for_save(&mut self, source_stem: &str) {
        self.normalize_scaled_parameters();
        self.apply_defaults(true, false);
        self.normalize_teardrop_options();
        for key in ["net_settings.net_colors", "net_settings.netclass_assignments"] {
            if self.get(key).is_some_and(Value::is_null) {
                self.set(key, json!({}));
            }
        }
        if self.top_level_sheets().is_empty() {
            self.set("schematic.top_level_sheets", json!([{ "filename": format!("{source_stem}.kicad_sch"), "name": source_stem, "uuid": "00000000-0000-0000-0000-000000000000" }]));
        }
    }
}
