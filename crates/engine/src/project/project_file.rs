// Port of KiCad 10.0.8 common/project/project_file.cpp, common/project/net_settings.cpp,
// common/project/board_project_settings.cpp, pcbnew/board_design_settings.cpp (JSON side),
// eeschema/schematic_settings.cpp and eeschema/erc/erc_settings.cpp.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::json;
use crate::kiid::Kiid;

pub(crate) mod defaults;
#[cfg(test)]
mod defaults_tests;
mod legacy;
mod migration;
#[cfg(test)]
mod migration_tests;

pub const PROJECT_FILE_SCHEMA_VERSION: i64 = 3;

#[derive(Debug, Clone, PartialEq)]
pub struct ProjectFile {
    document: Value,
}

#[derive(Debug)]
pub enum ProjectFileError {
    Json(json::JsonError),
    NotAnObject,
}

impl fmt::Display for ProjectFileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProjectFileError::Json(error) => error.fmt(f),
            ProjectFileError::NotAnObject => f.write_str("the top-level JSON value is not an object"),
        }
    }
}

impl std::error::Error for ProjectFileError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileInfoPair {
    pub uuid: Kiid,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TopLevelSheet {
    pub uuid: String,
    pub name: String,
    pub filename: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
    Ignore,
}

impl Severity {
    pub fn from_json_name(name: &str) -> Severity {
        match name {
            "warning" => Severity::Warning,
            "ignore" => Severity::Ignore,
            _ => Severity::Error,
        }
    }

    pub fn json_name(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Ignore => "ignore",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NetClass {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schematic_color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pcb_color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tuning_profile: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", serialize_with = "serialize_whole_mils")]
    pub wire_width: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none", serialize_with = "serialize_whole_mils")]
    pub bus_width: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_style: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clearance: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track_width: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via_diameter: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via_drill: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub microvia_diameter: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub microvia_drill: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff_pair_width: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff_pair_gap: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff_pair_via_gap: Option<f64>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

fn serialize_whole_mils<S: serde::Serializer>(mils: &Option<f64>, serializer: S) -> Result<S::Ok, S::Error> {
    match mils {
        Some(mils) => serializer.serialize_i64(mils.round() as i64),
        None => serializer.serialize_none(),
    }
}

impl NetClass {
    pub const DEFAULT_NAME: &'static str = "Default";

    pub fn is_default(&self) -> bool {
        self.name == NetClass::DEFAULT_NAME
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetClassPattern {
    pub pattern: String,
    pub netclass: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct NetSettings {
    pub classes: Vec<NetClass>,
    pub net_colors: BTreeMap<String, String>,
    pub netclass_assignments: BTreeMap<String, Vec<String>>,
    pub netclass_patterns: Vec<NetClassPattern>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BoardRules {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_error: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_clearance: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_connection: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_copper_edge_clearance: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_groove_width: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_hole_clearance: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_hole_to_hole: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_microvia_diameter: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_microvia_drill: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_resolved_spokes: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_silk_clearance: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_text_height: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_text_thickness: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_through_hole_diameter: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_track_width: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_via_annular_width: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_via_diameter: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub solder_mask_to_copper_clearance: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub use_height_for_length_calcs: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ViaDimension {
    pub diameter: f64,
    pub drill: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DiffPairDimension {
    pub gap: f64,
    pub via_gap: f64,
    pub width: f64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct BoardDesignSettings {
    pub rules: BoardRules,
    pub track_widths: Vec<f64>,
    pub via_dimensions: Vec<ViaDimension>,
    pub diff_pair_dimensions: Vec<DiffPairDimension>,
    pub rule_severities: BTreeMap<String, Severity>,
    pub drc_exclusions: Vec<(String, String)>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ErcSettings {
    pub rule_severities: BTreeMap<String, Severity>,
    pub pin_map: Vec<Vec<u8>>,
    pub erc_exclusions: Vec<(String, String)>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SchematicDrawing {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_line_thickness: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_text_size: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pin_symbol_size: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_offset_ratio: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label_size_ratio: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overbar_offset_ratio: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub junction_size_choice: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hop_over_size_choice: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dashed_lines_dash_length_ratio: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dashed_lines_gap_length_ratio: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intersheets_ref_show: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intersheets_ref_own_page: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intersheets_ref_short: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intersheets_ref_prefix: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intersheets_ref_suffix: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field_names: Option<Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LayerPreset {
    pub name: String,
    pub active_layer: i64,
    pub flip_board: bool,
    pub layers: Vec<i64>,
    pub render_layers: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Viewport2d {
    pub name: String,
    #[serde(default)]
    pub x: f64,
    #[serde(default)]
    pub y: f64,
    #[serde(default)]
    pub w: f64,
    #[serde(default)]
    pub h: f64,
}

impl ProjectFile {
    pub fn parse(text: &str) -> Result<ProjectFile, ProjectFileError> {
        let document = json::parse(text).map_err(ProjectFileError::Json)?;
        if !document.is_object() {
            return Err(ProjectFileError::NotAnObject);
        }
        Ok(ProjectFile { document })
    }

    pub fn load(text: &str) -> Result<ProjectFile, ProjectFileError> {
        let mut file = ProjectFile::parse(text)?;
        file.migrate();
        Ok(file)
    }

    pub fn of(document: Value) -> ProjectFile {
        ProjectFile { document }
    }

    pub fn document(&self) -> &Value {
        &self.document
    }

    pub fn write(&self) -> String {
        json::dump(&self.document)
    }

    pub fn get(&self, path: &str) -> Option<&Value> {
        json::at(&self.document, path)
    }

    pub fn set(&mut self, path: &str, value: Value) {
        json::set(&mut self.document, path, value);
    }

    pub fn changed_sections(&self, other: &ProjectFile) -> Vec<String> {
        fn walk(a: &Value, b: &Value, path: &str, depth: usize, out: &mut Vec<String>) {
            match (a, b) {
                (Value::Object(a), Value::Object(b)) if depth < 3 => {
                    let keys: std::collections::BTreeSet<&String> = a.keys().chain(b.keys()).collect();
                    for key in keys {
                        let at = if path.is_empty() { key.clone() } else { format!("{path}.{key}") };
                        match (a.get(key), b.get(key)) {
                            (Some(x), Some(y)) => walk(x, y, &at, depth + 1, out),
                            _ => out.push(at),
                        }
                    }
                }
                _ if a != b => out.push(path.to_string()),
                _ => {}
            }
        }
        let mut out = Vec::new();
        walk(&self.document, &other.document, "", 0, &mut out);
        out
    }

    fn get_as<T: serde::de::DeserializeOwned>(&self, path: &str) -> Option<T> {
        serde_json::from_value(self.get(path)?.clone()).ok()
    }

    fn list<T: serde::de::DeserializeOwned>(&self, path: &str) -> Vec<T> {
        match self.get(path) {
            Some(Value::Array(items)) => items.iter().filter_map(|item| serde_json::from_value(item.clone()).ok()).collect(),
            _ => Vec::new(),
        }
    }

    fn string(&self, path: &str) -> String {
        self.get(path).and_then(Value::as_str).unwrap_or_default().to_string()
    }

    pub fn schema_version(&self) -> Option<i64> {
        self.get("meta.version")?.as_i64()
    }

    pub fn is_current_schema(&self) -> bool {
        self.schema_version() == Some(PROJECT_FILE_SCHEMA_VERSION)
    }

    fn file_info_pairs(&self, path: &str) -> Vec<FileInfoPair> {
        let Some(Value::Array(pairs)) = self.get(path) else { return Vec::new() };
        pairs
            .iter()
            .filter_map(|pair| {
                let pair = pair.as_array()?;
                Some(FileInfoPair { uuid: Kiid::parse(pair.first()?.as_str()?)?, name: pair.get(1)?.as_str()?.to_string() })
            })
            .collect()
    }

    pub fn sheets(&self) -> Vec<FileInfoPair> {
        self.file_info_pairs("sheets")
    }

    pub fn boards(&self) -> Vec<FileInfoPair> {
        self.file_info_pairs("boards")
    }

    pub fn top_level_sheets(&self) -> Vec<TopLevelSheet> {
        self.list("schematic.top_level_sheets")
    }

    pub fn text_variables(&self) -> BTreeMap<String, String> {
        match self.get("text_variables") {
            Some(Value::Object(members)) => {
                members.iter().filter_map(|(name, value)| Some((name.clone(), value.as_str()?.to_string()))).collect()
            }
            _ => BTreeMap::new(),
        }
    }

    pub fn set_text_variables(&mut self, variables: &BTreeMap<String, String>) {
        let members: Map<String, Value> = variables.iter().map(|(name, value)| (name.clone(), json!(value))).collect();
        self.set("text_variables", Value::Object(members));
    }

    pub fn pinned_symbol_libs(&self) -> Vec<String> {
        self.list("libraries.pinned_symbol_libs")
    }

    pub fn pinned_footprint_libs(&self) -> Vec<String> {
        self.list("libraries.pinned_footprint_libs")
    }

    pub fn equivalence_files(&self) -> Vec<String> {
        self.list("cvpcb.equivalence_files")
    }

    pub fn board_drawing_sheet_file(&self) -> String {
        self.string("pcbnew.page_layout_descr_file")
    }

    pub fn schematic_drawing_sheet_file(&self) -> String {
        self.string("schematic.page_layout_descr_file")
    }

    pub fn bus_aliases(&self) -> BTreeMap<String, Vec<String>> {
        let Some(Value::Object(aliases)) = self.get("schematic.bus_aliases") else { return BTreeMap::new() };
        aliases
            .iter()
            .filter_map(|(name, members)| {
                let members: Vec<String> =
                    members.as_array()?.iter().filter_map(Value::as_str).map(|m| m.trim().to_string()).filter(|m| !m.is_empty()).collect();
                let name = name.trim();
                (!name.is_empty()).then(|| (name.to_string(), members))
            })
            .collect()
    }

    pub fn net_settings(&self) -> NetSettings {
        let string_map = |path: &str| -> BTreeMap<String, String> {
            match self.get(path) {
                Some(Value::Object(members)) => {
                    members.iter().filter_map(|(key, value)| Some((key.clone(), value.as_str()?.to_string()))).collect()
                }
                _ => BTreeMap::new(),
            }
        };
        let assignments = match self.get("net_settings.netclass_assignments") {
            Some(Value::Object(members)) => members
                .iter()
                .map(|(net, classes)| {
                    let classes = match classes {
                        Value::Array(names) => names.iter().filter_map(Value::as_str).map(String::from).collect(),
                        Value::String(name) if !name.is_empty() => vec![name.clone()],
                        _ => Vec::new(),
                    };
                    (net.clone(), classes)
                })
                .collect(),
            _ => BTreeMap::new(),
        };
        let classes = match self.get("net_settings.classes") {
            Some(Value::Array(entries)) => entries
                .iter()
                .filter(|entry| entry.get("name").is_some())
                .filter_map(|entry| serde_json::from_value(entry.clone()).ok())
                .collect(),
            _ => Vec::new(),
        };
        NetSettings {
            classes,
            net_colors: string_map("net_settings.net_colors"),
            netclass_assignments: assignments,
            netclass_patterns: self.list("net_settings.netclass_patterns"),
        }
    }

    pub fn set_net_settings(&mut self, settings: &NetSettings) {
        let map_or_null = |entries: Map<String, Value>| if entries.is_empty() { Value::Null } else { Value::Object(entries) };
        let classes = settings.classes.iter().map(|class| serde_json::to_value(class).expect("a net class is JSON")).collect();
        self.set("net_settings.classes", Value::Array(classes));
        self.set(
            "net_settings.net_colors",
            map_or_null(settings.net_colors.iter().map(|(net, color)| (net.clone(), json!(color))).collect()),
        );
        self.set(
            "net_settings.netclass_assignments",
            map_or_null(settings.netclass_assignments.iter().map(|(net, classes)| (net.clone(), json!(classes))).collect()),
        );
        let patterns = settings.netclass_patterns.iter().map(|p| serde_json::to_value(p).expect("a pattern is JSON")).collect();
        self.set("net_settings.netclass_patterns", Value::Array(patterns));
    }

    fn severities(&self, path: &str) -> BTreeMap<String, Severity> {
        match self.get(path) {
            Some(Value::Object(members)) => members
                .iter()
                .filter_map(|(code, name)| Some((code.clone(), Severity::from_json_name(name.as_str()?))))
                .collect(),
            _ => BTreeMap::new(),
        }
    }

    fn exclusions(&self, path: &str) -> Vec<(String, String)> {
        let Some(Value::Array(entries)) = self.get(path) else { return Vec::new() };
        entries
            .iter()
            .filter_map(|entry| {
                let entry = entry.as_array()?;
                Some((entry.first()?.as_str()?.to_string(), entry.get(1)?.as_str()?.to_string()))
            })
            .collect()
    }

    pub fn board_design_settings(&self) -> BoardDesignSettings {
        const BASE: &str = "board.design_settings";
        BoardDesignSettings {
            rules: self.get_as(&format!("{BASE}.rules")).unwrap_or_default(),
            track_widths: self.list(&format!("{BASE}.track_widths")),
            via_dimensions: self.list(&format!("{BASE}.via_dimensions")),
            diff_pair_dimensions: self.list(&format!("{BASE}.diff_pair_dimensions")),
            rule_severities: self.severities(&format!("{BASE}.rule_severities")),
            drc_exclusions: self.exclusions(&format!("{BASE}.drc_exclusions")),
        }
    }

    pub fn erc_settings(&self) -> ErcSettings {
        ErcSettings {
            rule_severities: self.severities("erc.rule_severities"),
            pin_map: self.list("erc.pin_map"),
            erc_exclusions: self.exclusions("erc.erc_exclusions"),
        }
    }

    pub fn schematic_drawing(&self) -> SchematicDrawing {
        let mut drawing: SchematicDrawing = self.get_as("schematic.drawing").unwrap_or_default();
        let version = self.get("schematic.meta.version").and_then(|version| version.as_i64());
        if version == Some(0) && drawing.text_offset_ratio.is_some() {
            drawing.label_size_ratio = drawing.text_offset_ratio;
        }
        drawing
    }

    pub fn layer_presets(&self) -> Vec<LayerPreset> {
        self.list("board.layer_presets")
    }

    pub fn viewports_2d(&self) -> Vec<Viewport2d> {
        self.list("board.viewports")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
  "meta": {"version": 3},
  "net_settings": {
    "classes": [{"name": "Default", "clearance": 0.2, "priority": 2147483647}],
    "net_colors": null,
    "netclass_patterns": [{"netclass": "USB", "pattern": "/USB*"}],
    "unknown": 1
  },
  "text_variables": {"REV": "A"},
  "sheets": [["b33e81d6-18a9-4b9d-a239-76a7c253462f", "Root"]]
}"#;

    #[test]
    fn typed_views_read_and_unmodelled_keys_survive() {
        let mut project = ProjectFile::parse(SAMPLE).unwrap();
        assert!(project.is_current_schema());
        assert_eq!(project.sheets()[0].name, "Root");
        assert_eq!(project.text_variables()["REV"], "A");
        let mut net_settings = project.net_settings();
        assert!(net_settings.classes[0].is_default());
        assert_eq!(net_settings.classes[0].clearance, Some(0.2));
        net_settings.netclass_patterns.clear();
        project.set_net_settings(&net_settings);
        assert_eq!(project.get("net_settings.unknown"), Some(&json!(1)));
        assert_eq!(project.get("net_settings.netclass_assignments"), Some(&Value::Null));
        assert_eq!(project.net_settings(), net_settings);
    }

    #[test]
    fn net_class_assignment_reads_the_string_form_of_older_files() {
        let project = ProjectFile::parse(
            r#"{"net_settings": {"netclass_assignments": {"/A": "Power", "/B": ["USB", "HV"], "/C": ""}}}"#,
        )
        .unwrap();
        let assignments = project.net_settings().netclass_assignments;
        assert_eq!(assignments["/A"], ["Power"]);
        assert_eq!(assignments["/B"], ["USB", "HV"]);
        assert!(assignments["/C"].is_empty());
    }
}
