// Port of KiCad 10.0.8 pcbnew/board_design_settings.cpp (the values that design rules read: rule minimums, DRC
// severities, exclusions, and the project parameters that override the board file).

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value};

use crate::libeval::drc_rule::Severity;
use crate::project::project_file::ProjectFile;

use super::board::Board;
use super::drc::code::DrcCode;
use super::length_delay::tuning_profiles::{read_tuning_profiles, TuningProfile};
use super::padstack::Teardrop;
use super::shape::ARC_HIGH_DEF;
use super::units::{ki_round, mm_to_iu, IU_PER_MM};

const BDS_SCHEMA_VERSION: i64 = 2;

pub const DEFAULT_SILK_TEXT_SIZE: f64 = 1.0;
pub const DEFAULT_SILK_TEXT_WIDTH: f64 = 0.1;

#[derive(Debug, Clone, PartialEq)]
pub struct BoardDesignSettings {
    pub use_height_for_length_calcs: bool,
    pub min_clearance: i32,
    pub min_conn: i32,
    pub track_min_width: i32,
    pub vias_min_annular_width: i32,
    pub vias_min_size: i32,
    pub min_through_drill: i32,
    pub micro_vias_min_size: i32,
    pub micro_vias_min_drill: i32,
    pub copper_edge_clearance: i32,
    pub hole_clearance: i32,
    pub hole_to_hole_min: i32,
    pub silk_clearance: i32,
    pub min_resolved_spokes: i32,
    pub min_silk_text_height: i32,
    pub min_silk_text_thickness: i32,
    pub min_groove_width: i32,
    pub max_error: i32,
    pub silk_line_width: i32,
    pub solder_mask_to_copper_clearance: i32,
    pub zone_keep_external_fillets: bool,
    pub solder_mask_expansion: i32,
    pub solder_mask_min_width: i32,
    pub solder_paste_margin: i32,
    pub solder_paste_margin_ratio: f64,
    pub tuning_profiles: Vec<TuningProfile>,
    drc_severities: BTreeMap<DrcCode, Severity>,
    pub drc_exclusions: BTreeSet<String>,
    pub drc_exclusion_comments: BTreeMap<String, String>,
    pub teardrop_track: Teardrop,
    pub teardrop_t_junction: Teardrop,
}

impl BoardDesignSettings {
    pub(crate) fn from_board(board: &Board) -> BoardDesignSettings {
        let mut drc_severities: BTreeMap<DrcCode, Severity> = DrcCode::all().iter().copied().map(|c| (c, Severity::Error)).collect();
        use DrcCode::*;
        for (code, severity) in [
            (DrilledHolesColocated, Severity::Warning),
            (DrilledHolesTooClose, Severity::Warning),
            (MissingCourtyard, Severity::Ignore),
            (PthInCourtyard, Severity::Error),
            (NpthInCourtyard, Severity::Error),
            (DanglingTrack, Severity::Warning),
            (DanglingVia, Severity::Warning),
            (CopperSliver, Severity::Warning),
            (IsolatedCopper, Severity::Warning),
            (Padstack, Severity::Warning),
            (MissingFootprint, Severity::Warning),
            (DuplicateFootprint, Severity::Warning),
            (ExtraFootprint, Severity::Warning),
            (NetConflict, Severity::Warning),
            (SchematicParity, Severity::Warning),
            (FootprintFilters, Severity::Ignore),
            (SchematicFieldsParity, Severity::Warning),
            (SilkClearance, Severity::Warning),
            (SilkMaskClearance, Severity::Warning),
            (SilkEdgeClearance, Severity::Warning),
            (TextHeight, Severity::Warning),
            (TextThickness, Severity::Warning),
            (LineWidth, Severity::Warning),
            (CopperOutsideBoard, Severity::Warning),
            (FootprintTypeMismatch, Severity::Ignore),
            (LibFootprintIssues, Severity::Warning),
            (LibFootprintMismatch, Severity::Warning),
            (ConnectionWidth, Severity::Warning),
            (MirroredTextOnFrontLayer, Severity::Warning),
            (NonmirroredTextOnBackLayer, Severity::Warning),
            (MissingTuningProfile, Severity::Warning),
            (TuningProfileImplicitRules, Severity::Ignore),
            (TrackNotCenteredOnVia, Severity::Ignore),
            (MicroviaStackNotFilled, Severity::Warning),
            (MicroviaCrossesCore, Severity::Warning),
            (MicroviaSpansDielectrics, Severity::Warning),
        ] {
            drc_severities.insert(code, severity);
        }
        let design = &board.design;
        BoardDesignSettings {
            use_height_for_length_calcs: true,
            min_clearance: 0,
            min_conn: 0,
            track_min_width: mm_to_iu(0.2),
            vias_min_annular_width: mm_to_iu(0.5 - 0.3) / 2,
            vias_min_size: mm_to_iu(0.5),
            min_through_drill: mm_to_iu(0.3),
            micro_vias_min_size: mm_to_iu(0.2),
            micro_vias_min_drill: mm_to_iu(0.1),
            copper_edge_clearance: mm_to_iu(0.5),
            hole_clearance: mm_to_iu(0.25),
            hole_to_hole_min: mm_to_iu(0.25),
            silk_clearance: 0,
            min_resolved_spokes: 2,
            min_silk_text_height: mm_to_iu(DEFAULT_SILK_TEXT_SIZE * 0.8),
            min_silk_text_thickness: mm_to_iu(DEFAULT_SILK_TEXT_WIDTH * 0.8),
            min_groove_width: 0,
            max_error: design.max_error,
            silk_line_width: mm_to_iu(0.1),
            solder_mask_to_copper_clearance: 0,
            zone_keep_external_fillets: false,
            solder_mask_expansion: design.solder_mask_expansion,
            solder_mask_min_width: design.solder_mask_min_width,
            solder_paste_margin: design.solder_paste_margin,
            solder_paste_margin_ratio: design.solder_paste_margin_ratio,
            tuning_profiles: Vec::new(),
            drc_severities,
            drc_exclusions: BTreeSet::new(),
            drc_exclusion_comments: BTreeMap::new(),
            teardrop_track: Teardrop::default(),
            teardrop_t_junction: Teardrop::t_junction(),
        }
    }

    pub fn load(project: Option<&ProjectFile>, board: &Board) -> BoardDesignSettings {
        let mut bds = BoardDesignSettings::from_board(board);
        bds.tuning_profiles = project.map(read_tuning_profiles).unwrap_or_default();
        let legacy = &board.legacy;
        if legacy.design_settings_loaded {
            for (target, value) in [
                (&mut bds.min_clearance, legacy.min_clearance),
                (&mut bds.track_min_width, legacy.track_min_width),
                (&mut bds.vias_min_annular_width, legacy.vias_min_annular_width),
                (&mut bds.vias_min_size, legacy.vias_min_size),
                (&mut bds.min_through_drill, legacy.min_through_drill),
                (&mut bds.hole_to_hole_min, legacy.hole_to_hole_min),
                (&mut bds.micro_vias_min_size, legacy.micro_vias_min_size),
                (&mut bds.micro_vias_min_drill, legacy.micro_vias_min_drill),
                (&mut bds.copper_edge_clearance, legacy.copper_edge_clearance),
                (&mut bds.hole_clearance, legacy.hole_clearance),
            ] {
                if let Some(value) = value {
                    *target = value;
                }
            }
            return bds;
        }
        let mut json = match project.and_then(|p| p.get("board.design_settings")) {
            Some(Value::Object(json)) => json.clone(),
            _ => Map::new(),
        };
        let found = project.and_then(|p| p.get("board.design_settings")).is_some();
        if found {
            let version = json.get("meta").and_then(|meta| meta.get("version")).and_then(Value::as_i64);
            if let Some(version) = version.filter(|&v| v >= 0 && v < BDS_SCHEMA_VERSION) {
                if version < 2 {
                    bds.migrate_schema_1_to_2(&json);
                }
            }
        }
        migrate_legacy_severities(&mut json);
        bds.read(&json);
        if json.contains_key("legacy") {
            bds.zone_keep_external_fillets = true;
        }
        bds
    }

    pub fn write_margins_to(&self, board: &mut Board) {
        board.design.solder_mask_expansion = self.solder_mask_expansion;
        board.design.solder_mask_min_width = self.solder_mask_min_width;
        board.design.solder_paste_margin = self.solder_paste_margin;
        board.design.solder_paste_margin_ratio = self.solder_paste_margin_ratio;
    }

    fn migrate_schema_1_to_2(&mut self, json: &Map<String, Value>) {
        let rule = |key: &str| json.get("rules").and_then(|rules| rules.get(key)).and_then(Value::as_f64);
        if let Some(value) = rule("solder_mask_clearance") {
            self.solder_mask_expansion = (value * IU_PER_MM) as i32;
        }
        if let Some(value) = rule("solder_mask_min_width") {
            self.solder_mask_min_width = (value * IU_PER_MM) as i32;
        }
        if let Some(value) = rule("solder_paste_clearance") {
            self.solder_paste_margin = (value * IU_PER_MM) as i32;
        }
        if let Some(value) = rule("solder_paste_margin_ratio") {
            self.solder_paste_margin_ratio = value;
        }
    }

    fn read(&mut self, json: &Map<String, Value>) {
        let rules = json.get("rules");
        let rule = |key: &str| rules.and_then(|rules| rules.get(key)).and_then(Value::as_f64);
        let scaled = |key: &str, current: i32, default: i32, min_mm: f64, max_mm: f64| -> i32 {
            let Some(value) = rule(key) else { return current };
            let value = ki_round(value * IU_PER_MM);
            if value > mm_to_iu(max_mm) || value < mm_to_iu(min_mm) { default } else { value }
        };
        if let Some(value) = rules.and_then(|r| r.get("use_height_for_length_calcs")).and_then(Value::as_bool) {
            self.use_height_for_length_calcs = value;
        }
        self.min_clearance = scaled("min_clearance", self.min_clearance, 0, 0.0, 25.0);
        self.min_conn = scaled("min_connection", self.min_conn, 0, 0.0, 100.0);
        self.track_min_width = scaled("min_track_width", self.track_min_width, mm_to_iu(0.2), 0.0, 25.0);
        self.vias_min_annular_width = scaled("min_via_annular_width", self.vias_min_annular_width, mm_to_iu(0.5), 0.0, 25.0);
        self.vias_min_size = scaled("min_via_diameter", self.vias_min_size, mm_to_iu(0.5), 0.0, 25.0);
        self.min_through_drill = scaled("min_through_hole_diameter", self.min_through_drill, mm_to_iu(0.3), 0.0, 25.0);
        self.micro_vias_min_size = scaled("min_microvia_diameter", self.micro_vias_min_size, mm_to_iu(0.2), 0.0, 10.0);
        self.micro_vias_min_drill = scaled("min_microvia_drill", self.micro_vias_min_drill, mm_to_iu(0.1), 0.0, 10.0);
        self.hole_to_hole_min = scaled("min_hole_to_hole", self.hole_to_hole_min, mm_to_iu(0.25), 0.0, 10.0);
        self.hole_clearance = scaled("min_hole_clearance", self.hole_clearance, mm_to_iu(0.25), 0.0, 100.0);
        self.silk_clearance = scaled("min_silk_clearance", self.silk_clearance, 0, -10.0, 100.0);
        self.min_groove_width = scaled("min_groove_width", self.min_groove_width, 0, 0.0, 25.0);
        if let Some(value) = rule("min_resolved_spokes").map(|value| value as i32) {
            self.min_resolved_spokes = if (0..=99).contains(&value) { value } else { 2 };
        }
        self.min_silk_text_height = scaled("min_text_height", self.min_silk_text_height, mm_to_iu(DEFAULT_SILK_TEXT_SIZE * 0.8), 0.0, 100.0);
        let renamed = crate::backplane::compatible() && rule("min_silk_line_width").is_some();
        let thickness_key = if renamed { "min_silk_line_width" } else { "min_text_thickness" };
        self.min_silk_text_thickness = scaled(thickness_key, self.min_silk_text_thickness, mm_to_iu(DEFAULT_SILK_TEXT_WIDTH * 0.8), 0.0, 25.0);
        self.copper_edge_clearance = scaled("min_copper_edge_clearance", self.copper_edge_clearance, mm_to_iu(0.5), -0.01, 25.0);
        self.max_error = scaled("max_error", self.max_error, ARC_HIGH_DEF, 0.0001, 1.0);
        self.min_silk_text_thickness = scaled("min_silk_line_width", self.min_silk_text_thickness, mm_to_iu(DEFAULT_SILK_TEXT_WIDTH * 0.8), 0.0, 25.0);
        if let Some(value) = json.get("defaults").and_then(|d| d.get("silk_line_width")).and_then(Value::as_f64) {
            let value = ki_round(value * IU_PER_MM);
            self.silk_line_width = if (1..=mm_to_iu(100.0)).contains(&value) { value } else { mm_to_iu(0.1) };
        }
        self.solder_mask_to_copper_clearance = scaled("solder_mask_to_copper_clearance", self.solder_mask_to_copper_clearance, 0, 0.0, 25.0);
        if let Some(value) = json.get("zones_allow_external_fillets").and_then(Value::as_bool) {
            self.zone_keep_external_fillets = value;
        }
        if let Some(Value::Object(severities)) = json.get("rule_severities") {
            if let Some(value) = severities.get("hole_near_hole") {
                self.drc_severities.insert(DrcCode::DrilledHolesTooClose, severity_from_string(value));
            }
            if let Some(value) = severities.get("text_thickness") {
                self.drc_severities.insert(DrcCode::TextThickness, severity_from_string(value));
            }
            for &code in DrcCode::with_severities() {
                if let Some(value) = severities.get(code.settings_key()) {
                    self.drc_severities.insert(code, severity_from_string(value));
                }
            }
            if let Some(value) = severities.get(DrcCode::LineWidth.settings_key()) {
                self.drc_severities.insert(DrcCode::TextThickness, severity_from_string(value));
            }
            if let Some(value) = severities.get(DrcCode::LineWidth.settings_key()).or_else(|| severities.get(DrcCode::TextThickness.settings_key())) {
                self.drc_severities.insert(DrcCode::LineWidth, severity_from_string(value));
            }
            if let Some(value) = severities.get(DrcCode::FootprintScaledWithPads.settings_key()) {
                self.drc_severities.insert(DrcCode::FootprintScaledWithPads, severity_from_string(value));
            }
            for code in [DrcCode::CopperOutsideBoard, DrcCode::NetChainStubLength, DrcCode::NetChainReturnPath] {
                if let Some(value) = severities.get(code.settings_key()) {
                    self.drc_severities.insert(code, severity_from_string(value));
                }
            }
        }
        self.read_teardrop_settings(json);
        self.drc_exclusions.clear();
        if let Some(Value::Array(entries)) = json.get("drc_exclusions") {
            for entry in entries {
                match entry {
                    Value::Array(pair) => {
                        let serialized = crate::backplane::exclusion::renamed(pair.first().and_then(Value::as_str).unwrap_or_default());
                        let comment = pair.get(1).and_then(Value::as_str).unwrap_or_default().to_string();
                        self.drc_exclusions.insert(serialized.clone());
                        self.drc_exclusion_comments.insert(serialized, comment);
                    }
                    Value::String(serialized) => {
                        self.drc_exclusions.insert(crate::backplane::exclusion::renamed(serialized));
                    }
                    Value::Object(_) if crate::backplane::compatible() => {
                        if let Some((serialized, comment)) = crate::backplane::exclusion::read(entry) {
                            self.drc_exclusions.insert(serialized.clone());
                            self.drc_exclusion_comments.insert(serialized, comment);
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    fn read_teardrop_settings(&mut self, json: &Map<String, Value>) {
        let entries = |key: &str| -> Vec<&Map<String, Value>> {
            match json.get(key) {
                Some(Value::Array(list)) => list.iter().filter_map(Value::as_object).filter(|entry| !entry.is_empty()).collect(),
                _ => Vec::new(),
            }
        };
        let flag = |entry: &Map<String, Value>, key: &str| entry.get(key).and_then(Value::as_bool);
        let curved = |entry: &Map<String, Value>| entry.get("td_curve_segcount").and_then(curved_edges_of);
        for entry in entries("teardrop_options") {
            let td = &mut self.teardrop_track;
            if let Some(value) = flag(entry, "td_allow_use_two_tracks") {
                td.allow_two_tracks = value;
            }
            if let Some(value) = curved(entry) {
                td.curved_edges = value;
            }
            if let Some(value) = flag(entry, "td_on_pad_in_zone") {
                td.on_pads_in_zones = value;
            }
        }
        let mut native_t_junction = false;
        for entry in entries("teardrop_parameters") {
            native_t_junction |= crate::backplane::compatible() && entry.get("td_target_name").is_some_and(|name| name == "td_t_junction");
            let td = match entry.get("td_target_name").and_then(Value::as_str) {
                Some("td_track_end") => &mut self.teardrop_track,
                Some("td_t_junction") if crate::backplane::compatible() => &mut self.teardrop_t_junction,
                _ => continue,
            };
            read_teardrop_entry(td, entry);
        }
        if let Some(Value::Object(entry)) = json.get(T_JUNCTION_KEY).filter(|_| !native_t_junction) {
            read_teardrop_entry(&mut self.teardrop_t_junction, entry);
        }
    }

    pub fn severity(&self, code: DrcCode) -> Severity {
        self.drc_severities.get(&code).copied().unwrap_or(match code {
            DrcCode::FootprintScaledWithPads => Severity::Warning,
            _ => Severity::Error,
        })
    }

    pub fn ignore(&self, code: DrcCode) -> bool {
        self.severity(code) == Severity::Ignore
    }

    pub fn set_severity(&mut self, code: DrcCode, severity: Severity) {
        self.drc_severities.insert(code, severity);
    }
}

pub const T_JUNCTION_KEY: &str = "teardrop_t_junction";

pub(crate) fn curved_edges_of(count: &Value) -> Option<bool> {
    count.as_f64().map(|count| count as i64 > 0)
}

fn read_teardrop_entry(td: &mut Teardrop, entry: &Map<String, Value>) {
    let flag = |key: &str| entry.get(key).and_then(Value::as_bool);
    if let Some(value) = flag("td_enabled") {
        td.enabled = value;
    }
    if let Some(value) = entry.get("td_maxlen").and_then(Value::as_f64) {
        td.max_len = mm_to_iu(value);
    }
    if let Some(value) = entry.get("td_maxheight").and_then(Value::as_f64) {
        td.max_width = mm_to_iu(value);
    }
    if let Some(value) = entry.get("td_length_ratio").and_then(Value::as_f64) {
        td.best_length_ratio = value;
    }
    if let Some(value) = entry.get("td_height_ratio").and_then(Value::as_f64) {
        td.best_width_ratio = value;
    }
    if let Some(curved) = entry.get("td_curve_segcount").and_then(curved_edges_of) {
        td.curved_edges = curved;
    }
    if let Some(value) = entry.get("td_width_to_size_filter_ratio").and_then(Value::as_f64) {
        td.filter_ratio = value;
    }
    if let Some(value) = flag("td_allow_use_two_tracks") {
        td.allow_two_tracks = value;
    }
    if let Some(value) = flag("td_on_pad_in_zone") {
        td.on_pads_in_zones = value;
    }
}

fn severity_from_string(value: &Value) -> Severity {
    match value.as_str() {
        Some("warning") => Severity::Warning,
        Some("ignore") => Severity::Ignore,
        _ => Severity::Error,
    }
}

fn migrate_legacy_severities(json: &mut Map<String, Value>) {
    let Some(Value::Object(severities)) = json.get_mut("rule_severities") else { return };
    for (legacy, code) in
        [("legacy_no_courtyard_defined", DrcCode::MissingCourtyard), ("legacy_courtyards_overlap", DrcCode::OverlappingFootprints)]
    {
        if let Some(value) = severities.remove(legacy) {
            let severity = if value.as_bool().unwrap_or(false) { "error" } else { "ignore" };
            severities.insert(code.settings_key().to_string(), Value::String(severity.to_string()));
        }
    }
}
