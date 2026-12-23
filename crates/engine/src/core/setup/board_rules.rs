// Port of KiCad 10.0.8 pcbnew/dialogs/panel_setup_teardrops.cpp, pcbnew/dialogs/panel_setup_tuning_patterns.cpp and
// pcbnew/dialogs/panel_setup_mask_and_paste.cpp (TransferDataFromWindow), with the teardrop_options,
// teardrop_parameters and tuning_pattern_settings parameters of pcbnew/board_design_settings.cpp.

use serde_json::{Map, Value, json};

use crate::pcb::board::Board;
use crate::pcb::design_settings::{curved_edges_of, BoardDesignSettings, T_JUNCTION_KEY};
use crate::pcb::units::mm_to_iu;
use crate::project::project_file::ProjectFile;

use super::super::args::{ArgDef, ArgKind, Args};
use super::super::commands::CommandDef;
use super::super::commit::Commit;
use super::super::CommandError;
use super::{DESIGN_SETTINGS, mm, refuse_unknown};

pub const TEARDROP_TARGETS: [(&str, &str); 3] = [("round", "td_round_shape"), ("rect", "td_rect_shape"), ("track", "td_track_end")];
const T_JUNCTION_OPTION: &str = "td_ontjunction";
const T_JUNCTION_NAME: &str = "td_t_junction";
const TEARDROP_FIELDS: [&str; 8] = ["max_length", "max_width", "length_ratio", "width_ratio", "width_to_size_filter_ratio", "curved_edges", "allow_two_tracks", "prefer_zone_connection"];
const T_JUNCTION_FIELDS: [&str; 9] = ["max_length", "max_width", "length_ratio", "width_ratio", "width_to_size_filter_ratio", "curved_edges", "allow_two_tracks", "prefer_zone_connection", "enabled"];
const MEANDER_FIELDS: [&str; 6] = ["min_amplitude", "max_amplitude", "spacing", "corner_style", "corner_radius_percentage", "single_sided"];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Teardrop {
    pub enabled: bool,
    pub max_length: i64,
    pub max_width: i64,
    pub length_ratio: f64,
    pub width_ratio: f64,
    pub filter_ratio: f64,
    pub curved_edges: bool,
    pub allow_two_tracks: bool,
    pub on_pads_in_zones: bool,
}

impl Teardrop {
    pub fn t_junction() -> Teardrop {
        Teardrop { max_length: 2_000_000, max_width: 6_000_000, length_ratio: 1.0, width_ratio: 3.0, filter_ratio: 1.0, curved_edges: true, ..Teardrop::default() }
    }
}

impl Default for Teardrop {
    fn default() -> Teardrop {
        Teardrop {
            enabled: false,
            max_length: 1_000_000,
            max_width: 2_000_000,
            length_ratio: 0.5,
            width_ratio: 1.0,
            filter_ratio: 0.9,
            curved_edges: false,
            allow_two_tracks: true,
            on_pads_in_zones: false,
        }
    }
}

pub struct Teardrops {
    pub options: [(&'static str, bool); 5],
    pub targets: [Teardrop; 3],
    pub t_junction: Option<Teardrop>,
    pub t_junction_option: Option<bool>,
}

fn iu_of(value: &Value) -> Option<i64> {
    value.as_f64().map(|mm| i64::from(mm_to_iu(mm)))
}

pub fn load_teardrops(file: &ProjectFile) -> Teardrops {
    let mut list = Teardrops {
        options: [("td_onvia", true), ("td_onpthpad", true), ("td_onsmdpad", true), ("td_ontrackend", false), ("td_onroundshapesonly", false)],
        targets: [Teardrop::default(); 3],
        t_junction: None,
        t_junction_option: None,
    };
    let entries = |key: &str| match file.get(&format!("{DESIGN_SETTINGS}.{key}")) {
        Some(Value::Array(entries)) => entries.iter().filter_map(Value::as_object).filter(|entry| !entry.is_empty()).cloned().collect(),
        _ => Vec::new(),
    };
    let native = crate::backplane::compatible();
    for entry in entries("teardrop_options") {
        if native && let Some(on) = entry.get(T_JUNCTION_OPTION).and_then(Value::as_bool) {
            list.t_junction_option = Some(on);
        }
        for (key, on) in &mut list.options {
            if let Some(value) = entry.get(*key).and_then(Value::as_bool) {
                *on = value;
            }
        }
        for target in &mut list.targets {
            if let Some(value) = entry.get("td_allow_use_two_tracks").and_then(Value::as_bool) {
                target.allow_two_tracks = value;
            }
            if let Some(curved) = entry.get("td_curve_segcount").and_then(curved_edges_of) {
                target.curved_edges = curved;
            }
            if let Some(value) = entry.get("td_on_pad_in_zone").and_then(Value::as_bool) {
                target.on_pads_in_zones = value;
            }
        }
    }
    for entry in entries("teardrop_parameters") {
        let Some(name) = entry.get("td_target_name").and_then(Value::as_str) else { continue };
        if native && name == T_JUNCTION_NAME {
            read_entry(list.t_junction.get_or_insert_with(Teardrop::t_junction), &entry);
        }
        let Some(index) = TEARDROP_TARGETS.iter().position(|(_, canonical)| *canonical == name) else { continue };
        read_entry(&mut list.targets[index], &entry);
    }
    if let Some(Value::Object(entry)) = file.get(&format!("{DESIGN_SETTINGS}.{T_JUNCTION_KEY}")) {
        let mut target = Teardrop::t_junction();
        read_entry(&mut target, entry);
        list.t_junction.get_or_insert(target);
        list.t_junction_option = list.t_junction_option.or(entry.get(T_JUNCTION_OPTION).and_then(Value::as_bool));
    }
    list
}

fn read_entry(target: &mut Teardrop, entry: &Map<String, Value>) {
    if let Some(value) = entry.get("td_enabled").and_then(Value::as_bool) {
        target.enabled = value;
    }
    if let Some(value) = entry.get("td_maxlen").and_then(iu_of) {
        target.max_length = value;
    }
    if let Some(value) = entry.get("td_maxheight").and_then(iu_of) {
        target.max_width = value;
    }
    if let Some(value) = entry.get("td_length_ratio").and_then(Value::as_f64) {
        target.length_ratio = value;
    }
    if let Some(value) = entry.get("td_height_ratio").and_then(Value::as_f64) {
        target.width_ratio = value;
    }
    if let Some(curved) = entry.get("td_curve_segcount").and_then(curved_edges_of) {
        target.curved_edges = curved;
    }
    if let Some(value) = entry.get("td_width_to_size_filter_ratio").and_then(Value::as_f64) {
        target.filter_ratio = value;
    }
    if let Some(value) = entry.get("td_allow_use_two_tracks").and_then(Value::as_bool) {
        target.allow_two_tracks = value;
    }
    if let Some(value) = entry.get("td_on_pad_in_zone").and_then(Value::as_bool) {
        target.on_pads_in_zones = value;
    }
}

pub fn read_teardrops(file: &ProjectFile) -> Value {
    let list = load_teardrops(file);
    let mut out = Map::new();
    for ((name, _), target) in TEARDROP_TARGETS.iter().zip(&list.targets) {
        let mut entry = target_json(target);
        if *name != "track" {
            entry["prefer_zone_connection"] = json!(!target.on_pads_in_zones);
        }
        out.insert((*name).to_string(), entry);
    }
    let mut t_junction = target_json(&list.t_junction.unwrap_or_else(Teardrop::t_junction));
    t_junction["enabled"] = json!(list.t_junction.is_some_and(|target| target.enabled));
    out.insert("t_junction".to_string(), t_junction);
    Value::Object(out)
}

fn target_json(target: &Teardrop) -> Value {
    json!({
        "max_length": target.max_length,
        "max_width": target.max_width,
        "length_ratio": target.length_ratio,
        "width_ratio": target.width_ratio,
        "width_to_size_filter_ratio": target.filter_ratio,
        "curved_edges": target.curved_edges,
        "allow_two_tracks": target.allow_two_tracks,
    })
}

pub const TEARDROPS: CommandDef = CommandDef {
    name: "teardrops.set",
    effects: &[],
    title: "Set teardrop defaults",
    description: "Sets the default teardrop properties for round pads and vias, rectangular pads, and \
                  track-to-track joints, as the Teardrops page of Board Setup does. Lengths are in nanometres; \
                  ratios are fractions (0.5 is 50%). An absent field keeps its value. The setup query with page \
                  teardrops returns them. Unknown fields are refused.",
    args: &[
        ArgDef::new("round", ArgKind::Json, "Object for round pads and vias: max_length, max_width (integer nm); length_ratio, width_ratio, width_to_size_filter_ratio (fractions); curved_edges, allow_two_tracks, prefer_zone_connection (true or false). Omitted or null keeps all; each omitted field is kept. Example: {\"max_length\":1000000,\"length_ratio\":0.5}."),
        ArgDef::new("rect", ArgKind::Json, "Object for rectangular pads, with the fields of round. Omitted object or field is kept. Example: {\"curved_edges\":true}."),
        ArgDef::new("track", ArgKind::Json, "Object for track-to-track joints, with the fields of round; prefer_zone_connection is ignored. Omitted object or field is kept. Example: {\"max_width\":2000000}."),
        ArgDef::new("t_junction", ArgKind::Json, "Object for the fillets in the inside corners of a T-junction of tracks, with the fields of round and enabled (true or false); prefer_zone_connection is ignored. length_ratio is the length up the stem and width_ratio the span along the crossing track, as multiples of the crossing track width (defaults 1 and 3). width_to_size_filter_ratio is the widest stem as a multiple of the crossing track width. Omitted object or field is kept. Example: {\"enabled\":true}."),
    ],
    kicad_actions: &[],
    run: teardrops_set,
};

fn field<'a>(given: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    given.get(key).filter(|value| !value.is_null())
}

fn number(given: &Map<String, Value>, arg: &str, key: &str) -> Result<Option<f64>, CommandError> {
    field(given, key).map(|value| value.as_f64().ok_or_else(|| CommandError::argument(arg, format!("{key} is a number")))).transpose()
}

fn whole(given: &Map<String, Value>, arg: &str, key: &str, what: &str) -> Result<Option<i64>, CommandError> {
    field(given, key)
        .map(|value| value.as_i64().filter(|value| i32::try_from(*value).is_ok()).ok_or_else(|| CommandError::argument(arg, format!("{key} is {what}"))))
        .transpose()
}

fn length(given: &Map<String, Value>, arg: &str, key: &str) -> Result<Option<i64>, CommandError> {
    whole(given, arg, key, "an integer in nanometres that fits a board length")
}

fn flag(given: &Map<String, Value>, arg: &str, key: &str) -> Result<Option<bool>, CommandError> {
    field(given, key).map(|value| value.as_bool().ok_or_else(|| CommandError::argument(arg, format!("{key} is true or false")))).transpose()
}

fn object<'a>(args: &'a Args, name: &str, known: &[&str]) -> Result<Option<&'a Map<String, Value>>, CommandError> {
    match args.opt_json(name) {
        None | Some(Value::Null) => Ok(None),
        Some(value @ Value::Object(given)) => refuse_unknown(value, known, name).map(|()| Some(given)),
        Some(_) => Err(CommandError::argument(name, "the value is an object".to_string())),
    }
}

fn apply_given(target: &mut Teardrop, given: &Map<String, Value>, name: &str, prefer_zone_connection: bool) -> Result<(), CommandError> {
    if let Some(value) = length(given, name, "max_length")? {
        target.max_length = value;
    }
    if let Some(value) = length(given, name, "max_width")? {
        target.max_width = value;
    }
    if let Some(value) = number(given, name, "length_ratio")? {
        target.length_ratio = value;
    }
    if let Some(value) = number(given, name, "width_ratio")? {
        target.width_ratio = value;
    }
    if let Some(value) = number(given, name, "width_to_size_filter_ratio")? {
        target.filter_ratio = value;
    }
    if let Some(value) = flag(given, name, "curved_edges")? {
        target.curved_edges = value;
    }
    if let Some(value) = flag(given, name, "allow_two_tracks")? {
        target.allow_two_tracks = value;
    }
    if prefer_zone_connection
        && let Some(value) = flag(given, name, "prefer_zone_connection")?
    {
        target.on_pads_in_zones = !value;
    }
    Ok(())
}

fn teardrops_set(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let mut list = load_teardrops(commit.project_file()?);
    for ((name, _), target) in TEARDROP_TARGETS.iter().zip(&mut list.targets) {
        let Some(given) = object(args, name, &TEARDROP_FIELDS)? else { continue };
        apply_given(target, given, name, *name != "track")?;
    }
    if let Some(given) = object(args, "t_junction", &T_JUNCTION_FIELDS)? {
        let kept = list.t_junction;
        let mut target = kept.unwrap_or_else(Teardrop::t_junction);
        apply_given(&mut target, given, "t_junction", false)?;
        if let Some(value) = flag(given, "t_junction", "enabled")? {
            target.enabled = value;
        }
        list.t_junction = (kept.is_some() || target != Teardrop::t_junction()).then_some(target);
    }
    commit.edit_project(|file| {
        store_teardrops(file, &list);
        Ok(())
    })
}

fn target_entry(target: &Teardrop) -> Map<String, Value> {
    let Value::Object(entry) = json!({
        "td_enabled": target.enabled,
        "td_maxlen": mm(target.max_length),
        "td_maxheight": mm(target.max_width),
        "td_length_ratio": target.length_ratio,
        "td_height_ratio": target.width_ratio,
        "td_curve_segcount": if target.curved_edges { 1 } else { 0 },
        "td_width_to_size_filter_ratio": target.filter_ratio,
        "td_allow_use_two_tracks": target.allow_two_tracks,
        "td_on_pad_in_zone": target.on_pads_in_zones,
    }) else { unreachable!("a json object literal is an object") };
    entry
}

pub fn store_teardrops(file: &mut ProjectFile, list: &Teardrops) {
    let original = load_teardrops(file);
    let mut options: Map<String, Value> = list.options.iter().map(|(key, value)| ((*key).to_string(), json!(value))).collect();
    let mut parameters: Vec<Value> = TEARDROP_TARGETS
        .iter()
        .zip(&list.targets)
        .map(|((_, canonical), target)| {
            let mut entry = target_entry(target);
            entry.insert("td_target_name".to_string(), json!(canonical));
            Value::Object(entry)
        })
        .collect();
    let native = crate::backplane::compatible();
    let unchanged = list.t_junction == original.t_junction && list.t_junction_option == original.t_junction_option;
    let stored = |key: &str, holds: fn(&Value) -> bool| file.get(&format!("{DESIGN_SETTINGS}.{key}")).and_then(Value::as_array).is_some_and(|entries| entries.iter().any(holds));
    let held = stored("teardrop_options", |entry| entry.get(T_JUNCTION_OPTION).is_some()) || stored("teardrop_parameters", |entry| entry["td_target_name"] == T_JUNCTION_NAME);
    if native && (held || !unchanged) {
        if let Some(on) = list.t_junction_option {
            options.insert(T_JUNCTION_OPTION.to_string(), json!(on));
        }
        if let Some(target) = &list.t_junction {
            let mut entry = target_entry(target);
            entry.insert("td_target_name".to_string(), json!(T_JUNCTION_NAME));
            parameters.push(Value::Object(entry));
        }
    }
    file.set(&format!("{DESIGN_SETTINGS}.teardrop_options"), json!([options]));
    file.set(&format!("{DESIGN_SETTINGS}.teardrop_parameters"), Value::Array(parameters));
    let t_junction_path = format!("{DESIGN_SETTINGS}.{T_JUNCTION_KEY}");
    if native || unchanged {
        return;
    }
    if let Some(target) = &list.t_junction {
        let base = target_entry(&original.t_junction.unwrap_or_else(Teardrop::t_junction));
        let mut object = match file.get(&t_junction_path) {
            Some(Value::Object(existing)) => existing.clone(),
            _ => Map::new(),
        };
        for (key, value) in target_entry(target) {
            if base.get(&key) != Some(&value) {
                object.insert(key, value);
            }
        }
        if let Some(value) = list.t_junction_option.filter(|_| list.t_junction_option != original.t_junction_option) {
            object.insert(T_JUNCTION_OPTION.to_string(), json!(value));
        }
        file.set(&t_junction_path, Value::Object(object));
    }
}

pub struct GlobalTargets {
    pub vias: bool,
    pub pth_pads: bool,
    pub smd_pads: bool,
    pub track_to_track: bool,
    pub round_shapes_only: bool,
    pub t_junction: bool,
}

pub fn global_targets(file: &ProjectFile) -> GlobalTargets {
    let list = load_teardrops(file);
    let [vias, pth_pads, smd_pads, track_to_track, round_shapes_only] = list.options.map(|(_, on)| on);
    GlobalTargets { vias, pth_pads, smd_pads, track_to_track, round_shapes_only, t_junction: list.t_junction_option.unwrap_or(false) }
}

pub fn set_global_targets(file: &mut ProjectFile, targets: &GlobalTargets, track_enabled: Option<bool>, t_junction_enabled: Option<bool>) {
    let mut list = load_teardrops(file);
    if targets.t_junction || list.t_junction_option.is_some() {
        list.t_junction.get_or_insert_with(Teardrop::t_junction);
        list.t_junction_option = Some(targets.t_junction);
    }
    if let Some(enabled) = t_junction_enabled.filter(|&enabled| enabled || list.t_junction.is_some()) {
        list.t_junction.get_or_insert_with(Teardrop::t_junction).enabled = enabled;
    }
    list.options = [("td_onvia", targets.vias), ("td_onpthpad", targets.pth_pads), ("td_onsmdpad", targets.smd_pads), ("td_ontrackend", targets.track_to_track), ("td_onroundshapesonly", targets.round_shapes_only)];
    if let Some(enabled) = track_enabled {
        list.targets[2].enabled = enabled;
    }
    store_teardrops(file, &list);
}

pub fn pad_defaults(file: &ProjectFile, round: bool) -> crate::pcb::padstack::Teardrop {
    let target = load_teardrops(file).targets[usize::from(!round)];
    crate::pcb::padstack::Teardrop {
        max_len: target.max_length.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        max_width: target.max_width.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        best_length_ratio: target.length_ratio,
        best_width_ratio: target.width_ratio,
        filter_ratio: target.filter_ratio,
        curved_edges: target.curved_edges,
        enabled: target.enabled,
        allow_two_tracks: target.allow_two_tracks,
        on_pads_in_zones: target.on_pads_in_zones,
    }
}

pub const TUNING_KINDS: [(&str, &str, i64); 3] =
    [("single_track", "single_track_defaults", 600_000), ("diff_pair", "diff_pair_defaults", 1_000_000), ("diff_pair_skew", "diff_pair_skew_defaults", 600_000)];

#[derive(Debug, Clone, Copy, PartialEq)]
struct Meander {
    min_amplitude: i64,
    max_amplitude: i64,
    spacing: i64,
    fillet: bool,
    corner_radius_percentage: i64,
    single_sided: bool,
}

impl Default for Meander {
    fn default() -> Meander {
        Meander { min_amplitude: 200_000, max_amplitude: 1_000_000, spacing: 600_000, fillet: true, corner_radius_percentage: 80, single_sided: false }
    }
}

fn load_tuning(file: &ProjectFile) -> [Meander; 3] {
    let settings = file.get(&format!("{DESIGN_SETTINGS}.tuning_pattern_settings"));
    TUNING_KINDS.map(|(_, key, spacing)| match settings.and_then(|settings| settings.get(key)) {
        None => Meander { spacing, ..Meander::default() },
        Some(entry) => {
            let mut meander = Meander::default();
            if let Some(value) = entry.get("min_amplitude").and_then(iu_of) {
                meander.min_amplitude = value;
            }
            if let Some(value) = entry.get("max_amplitude").and_then(iu_of) {
                meander.max_amplitude = value;
            }
            if let Some(value) = entry.get("spacing").and_then(iu_of) {
                meander.spacing = value;
            }
            if let Some(style) = entry.get("corner_style") {
                meander.fillet = style != &json!(0);
            }
            if let Some(value) = entry.get("corner_radius_percentage").and_then(Value::as_i64) {
                meander.corner_radius_percentage = value;
            }
            if let Some(value) = entry.get("single_sided").and_then(Value::as_bool) {
                meander.single_sided = value;
            }
            meander
        }
    })
}

pub fn read_tuning(file: &ProjectFile) -> Value {
    let kinds = load_tuning(file);
    let out: Map<String, Value> = TUNING_KINDS
        .iter()
        .zip(kinds)
        .map(|((name, _, _), meander)| {
            let entry = json!({
                "min_amplitude": meander.min_amplitude,
                "max_amplitude": meander.max_amplitude,
                "spacing": meander.spacing,
                "corner_style": if meander.fillet { "fillet" } else { "chamfer" },
                "corner_radius_percentage": meander.corner_radius_percentage,
                "single_sided": meander.single_sided,
            });
            ((*name).to_string(), entry)
        })
        .collect();
    Value::Object(out)
}

pub const TUNING_PATTERNS: CommandDef = CommandDef {
    name: "tuning_patterns.set",
    effects: &[],
    title: "Set tuning pattern defaults",
    description: "Sets the default properties of length-tuning patterns for single tracks, differential pairs, and \
                  differential pair skew, as the Length-tuning Patterns page of Board Setup does. Lengths are in \
                  nanometres; corner_style is chamfer or fillet. An absent field keeps its value. The setup query \
                  with page tuning_patterns returns them. Unknown fields are refused.",
    args: &[
        ArgDef::new("single_track", ArgKind::Json, "Object: min_amplitude, max_amplitude, spacing (integer nm); corner_style (\"chamfer\" or \"fillet\"); corner_radius_percentage (integer percent); single_sided (true or false). Omitted or null keeps all; each omitted field is kept. Example: {\"max_amplitude\":1000000,\"corner_style\":\"fillet\"}."),
        ArgDef::new("diff_pair", ArgKind::Json, "Object for differential pairs, with the fields of single_track. Omitted object or field is kept. Example: {\"spacing\":1000000}."),
        ArgDef::new("diff_pair_skew", ArgKind::Json, "Object for differential pair skew, with the fields of single_track. Omitted object or field is kept. Example: {\"single_sided\":true}."),
    ],
    kicad_actions: &[],
    run: tuning_patterns_set,
};

fn tuning_patterns_set(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let mut kinds = load_tuning(commit.project_file()?);
    for ((name, _, _), meander) in TUNING_KINDS.iter().zip(&mut kinds) {
        let Some(given) = object(args, name, &MEANDER_FIELDS)? else { continue };
        if let Some(value) = length(given, name, "min_amplitude")? {
            meander.min_amplitude = value;
        }
        if let Some(value) = length(given, name, "max_amplitude")? {
            meander.max_amplitude = value;
        }
        if let Some(value) = length(given, name, "spacing")? {
            meander.spacing = value;
        }
        match field(given, "corner_style").map(Value::as_str) {
            None => {}
            Some(Some("chamfer")) => meander.fillet = false,
            Some(Some("fillet")) => meander.fillet = true,
            Some(_) => return Err(CommandError::argument(name, "corner_style is chamfer or fillet".to_string())),
        }
        if let Some(value) = whole(given, name, "corner_radius_percentage", "a whole number of percent")? {
            meander.corner_radius_percentage = value;
        }
        if let Some(value) = flag(given, name, "single_sided")? {
            meander.single_sided = value;
        }
    }
    let settings: Map<String, Value> = TUNING_KINDS
        .iter()
        .zip(kinds)
        .map(|((_, key, _), meander)| {
            let entry = json!({
                "min_amplitude": mm(meander.min_amplitude),
                "max_amplitude": mm(meander.max_amplitude),
                "spacing": mm(meander.spacing),
                "corner_style": if meander.fillet { 1 } else { 0 },
                "corner_radius_percentage": meander.corner_radius_percentage,
                "single_sided": meander.single_sided,
            });
            ((*key).to_string(), entry)
        })
        .collect();
    commit.edit_project(|file| {
        file.set(&format!("{DESIGN_SETTINGS}.tuning_pattern_settings"), Value::Object(settings));
        Ok(())
    })
}

pub const STYLE_FLAGS: [(&str, &str); 5] = [
    ("style_fp_fields", "apply_defaults_to_fp_fields"),
    ("style_fp_text", "apply_defaults_to_fp_text"),
    ("style_fp_shapes", "apply_defaults_to_fp_shapes"),
    ("style_fp_dimensions", "apply_defaults_to_fp_dimensions"),
    ("style_fp_barcodes", "apply_defaults_to_fp_barcodes"),
];

pub fn read_formatting(file: &ProjectFile, board: Option<&Board>) -> Value {
    let fallback = Board::default();
    let plot = &board.unwrap_or(&fallback).plot_params;
    let mut out = json!({ "dash_ratio": plot.dashed_line_dash_ratio, "gap_ratio": plot.dashed_line_gap_ratio });
    for (arg, key) in STYLE_FLAGS {
        out[arg] = json!(file.get(&format!("{DESIGN_SETTINGS}.defaults.{key}")).and_then(Value::as_bool).unwrap_or(false));
    }
    out
}

pub const FORMATTING: CommandDef = CommandDef {
    name: "board_formatting.set",
    effects: &[],
    title: "Set board formatting",
    description: "Sets the dash and gap lengths of dashed lines, as ratios of the line width, and whether the board \
                  defaults apply to footprints added to the board, as the Formatting page of Board Setup does. An \
                  absent argument keeps its value. The setup query with page board_formatting returns them.",
    args: &[
        ArgDef::new("dash_ratio", ArgKind::Json, "Dash length as a multiple of line width: a JSON number, e.g. 12. Omitted or null keeps it."),
        ArgDef::new("gap_ratio", ArgKind::Json, "Gap length as a multiple of line width: a JSON number, e.g. 3. Omitted or null keeps it."),
        ArgDef::new("style_fp_fields", ArgKind::Bool, "Apply board defaults to added footprint fields. Omit to keep."),
        ArgDef::new("style_fp_text", ArgKind::Bool, "Apply board defaults to added footprint text. Omit to keep."),
        ArgDef::new("style_fp_shapes", ArgKind::Bool, "Apply board defaults to added non-copper footprint shapes. Omit to keep."),
        ArgDef::new("style_fp_dimensions", ArgKind::Bool, "Apply board defaults to added footprint dimensions. Omit to keep."),
        ArgDef::new("style_fp_barcodes", ArgKind::Bool, "Apply board defaults to added footprint barcodes. Omit to keep."),
    ],
    kicad_actions: &[],
    run: formatting_set,
};

fn formatting_set(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let ratio = |name: &str| match args.opt_json(name) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value.as_f64().map(Some).ok_or_else(|| CommandError::argument(name, "the ratio is a number".to_string())),
    };
    let (dash, gap) = (ratio("dash_ratio")?, ratio("gap_ratio")?);
    commit.edit_board_settings(|settings| {
        if let Some(dash) = dash {
            settings.plot.dashed_line_dash_ratio = dash;
        }
        if let Some(gap) = gap {
            settings.plot.dashed_line_gap_ratio = gap;
        }
        Ok(())
    })?;
    let flags: Vec<(&str, bool)> = STYLE_FLAGS.iter().filter_map(|(arg, key)| args.opt_bool(arg).map(|on| (*key, on))).collect();
    if flags.is_empty() {
        return Ok(());
    }
    commit.edit_project(|file| {
        for (key, on) in flags {
            file.set(&format!("{DESIGN_SETTINGS}.defaults.{key}"), json!(on));
        }
        Ok(())
    })
}

pub fn read_mask_paste(file: &ProjectFile, board: Option<&Board>) -> Value {
    let fallback = Board::default();
    let board = board.unwrap_or(&fallback);
    let settings = BoardDesignSettings::load(Some(file), board);
    let design = &board.design;
    json!({
        "solder_mask_expansion": design.solder_mask_expansion,
        "solder_mask_min_width": design.solder_mask_min_width,
        "solder_mask_to_copper_clearance": settings.solder_mask_to_copper_clearance,
        "tent_vias_front": design.tent_vias_front,
        "tent_vias_back": design.tent_vias_back,
        "solder_paste_margin": design.solder_paste_margin,
        "solder_paste_margin_ratio": design.solder_paste_margin_ratio,
        "allow_soldermask_bridges_in_fps": design.allow_soldermask_bridges_in_fps,
    })
}

pub const MASK_PASTE: CommandDef = CommandDef {
    name: "mask_paste.set",
    effects: &[],
    title: "Set solder mask and paste",
    description: "Sets the board's solder mask and paste values, as the Solder Mask/Paste page of Board Setup does. \
                  Lengths are in nanometres; the paste ratio is a fraction (-0.05 is -5%). An absent argument keeps \
                  its value. The setup query with page mask_paste returns them.",
    args: &[
        ArgDef::new("solder_mask_expansion", ArgKind::Length, "Solder mask expansion around pads, integer nm. Omit to keep."),
        ArgDef::new("solder_mask_min_width", ArgKind::Length, "Minimum solder mask web width, integer nm. Omit to keep."),
        ArgDef::new("solder_mask_to_copper_clearance", ArgKind::Integer, "Solder mask to copper clearance, integer nm. Omit to keep."),
        ArgDef::new("tent_vias_front", ArgKind::Bool, "Cover front vias with solder mask. Omit to keep."),
        ArgDef::new("tent_vias_back", ArgKind::Bool, "Cover back vias with solder mask. Omit to keep."),
        ArgDef::new("solder_paste_margin", ArgKind::Length, "Absolute solder paste margin, integer nm; negative shrinks the paste. Omit to keep."),
        ArgDef::new("solder_paste_margin_ratio", ArgKind::Json, "Paste margin relative to pad size: a JSON number as a fraction, e.g. -0.05. Omitted or null keeps it."),
        ArgDef::new("allow_soldermask_bridges_in_fps", ArgKind::Bool, "Allow solder mask apertures to bridge pads within a footprint. Omit to keep."),
    ],
    kicad_actions: &[],
    run: mask_paste_set,
};

fn mask_paste_set(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let ratio = match args.opt_json("solder_paste_margin_ratio") {
        None | Some(Value::Null) => None,
        Some(value) => Some(value.as_f64().ok_or_else(|| CommandError::argument("solder_paste_margin_ratio", "the ratio is a number".to_string()))?),
    };
    let int = |name: &str| args.opt_length(name);
    commit.edit_board_settings(|settings| {
        let design = &mut settings.design;
        if let Some(value) = int("solder_mask_expansion") {
            design.solder_mask_expansion = value;
        }
        if let Some(value) = int("solder_mask_min_width") {
            design.solder_mask_min_width = value;
        }
        if let Some(value) = args.opt_bool("tent_vias_front") {
            design.tent_vias_front = value;
        }
        if let Some(value) = args.opt_bool("tent_vias_back") {
            design.tent_vias_back = value;
        }
        if let Some(value) = int("solder_paste_margin") {
            design.solder_paste_margin = value;
        }
        if let Some(value) = ratio {
            design.solder_paste_margin_ratio = value;
        }
        if let Some(value) = args.opt_bool("allow_soldermask_bridges_in_fps") {
            design.allow_soldermask_bridges_in_fps = value;
        }
        Ok(())
    })?;
    if let Some(value) = args.opt_int("solder_mask_to_copper_clearance") {
        commit.edit_project(|file| {
            file.set(&format!("{DESIGN_SETTINGS}.rules.solder_mask_to_copper_clearance"), mm(value));
            Ok(())
        })?;
    }
    Ok(())
}
