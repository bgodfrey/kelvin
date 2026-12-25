// Port of KiCad 10.0.8 pcbnew/dialogs/panel_setup_tuning_profiles.cpp and
// pcbnew/dialogs/panel_setup_tuning_profile_info.cpp (GetProfile, ValidateProfile, the track calculations), with the
// writer of common/project/tuning_profiles.cpp and the profile renames of DIALOG_BOARD_SETUP::TransferDataFromWindow.

use crate::core::ReadScope;
use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use crate::calc::coupled_microstrip::{self, CoupledMicrostripInput, SynthesisTarget};
use crate::calc::coupled_stripline::{self, CoupledStriplineInput};
use crate::calc::microstrip::{self, MicrostripInput};
use crate::calc::stripline::{self, StriplineInput};
use crate::calc::transline::{ParamStatus, Status};
use crate::libeval::units::{EdaUnits, PCB_IU_SCALE, from_user_unit};
use crate::pcb::board::Board;
use crate::pcb::board_stackup::board_stackup;
use crate::pcb::layer::*;
use crate::pcb::length_delay::tuning_profiles::{ProfileType, TuningProfile, read_tuning_profiles as read_profiles};
use crate::pcb::setup::{StackupItem, StackupItemType};
use crate::project::project_file::ProjectFile;

use super::super::args::{ArgDef, ArgKind, Args};
use super::super::commands::CommandDef;
use super::super::commit::Commit;
use super::super::queries::QueryDef;
use super::super::{CommandError, Engine};
use super::refuse_unknown;

const PROFILES: &str = "tuning_profiles.tuning_profiles_impedance_geometric";
const RHO: f64 = 1.72e-8;
const FREQUENCY: f64 = 1_000_000_000.0;
const PROFILE_FIELDS: [&str; 7] = ["name", "type", "target_impedance", "enable_time_domain_tuning", "via_prop_delay", "tracks", "via_overrides"];
const TRACK_FIELDS: [&str; 6] = ["signal_layer", "top_reference_layer", "bottom_reference_layer", "width", "diff_pair_gap", "delay"];
const VIA_FIELDS: [&str; 5] = ["signal_layer_from", "signal_layer_to", "via_layer_from", "via_layer_to", "delay"];

fn copper_layers(board: &Board) -> Vec<PcbLayerId> {
    Lset::all_cu_mask(board.copper_layer_count).cu_stack()
}

fn layer_value(layer: PcbLayerId) -> Value {
    if layer == UNDEFINED_LAYER { Value::Null } else { json!(layer.name()) }
}

fn profile_value(profile: &TuningProfile) -> Value {
    let tracks: Vec<Value> = profile
        .track_propagation_entries
        .iter()
        .map(|entry| {
            json!({
                "signal_layer": layer_value(entry.signal_layer),
                "top_reference_layer": layer_value(entry.top_reference_layer),
                "bottom_reference_layer": layer_value(entry.bottom_reference_layer),
                "width": entry.width,
                "diff_pair_gap": entry.diff_pair_gap,
                "delay": entry.get_delay(true),
            })
        })
        .collect();
    let vias: Vec<Value> = profile
        .via_overrides
        .iter()
        .map(|entry| {
            json!({
                "signal_layer_from": layer_value(entry.signal_layer_from),
                "signal_layer_to": layer_value(entry.signal_layer_to),
                "via_layer_from": layer_value(entry.via_layer_from),
                "via_layer_to": layer_value(entry.via_layer_to),
                "delay": entry.delay,
            })
        })
        .collect();
    json!({
        "name": profile.profile_name,
        "type": match profile.type_ { ProfileType::Single => "single", ProfileType::Differential => "differential" },
        "target_impedance": profile.target_impedance,
        "enable_time_domain_tuning": profile.enable_time_domain_tuning,
        "via_prop_delay": profile.via_propagation_delay,
        "tracks": tracks,
        "via_overrides": vias,
    })
}

pub fn read_tuning_profiles(file: &ProjectFile, board: Option<&Board>) -> Value {
    let layers: Vec<Value> = board
        .map(|board| copper_layers(board).into_iter().map(|layer| json!({ "layer": layer.name(), "name": board.layer_name(layer) })).collect())
        .unwrap_or_default();
    let profiles: Vec<Value> = read_profiles(file).iter().map(profile_value).collect();
    json!({ "layers": layers, "profiles": profiles })
}

pub const TUNING_PROFILES: CommandDef = CommandDef {
    name: "tuning_profiles.set",
    effects: &[],
    title: "Set tuning profiles",
    description: "Replaces the project's tuning profiles, as the Tuning Profiles page of Board Setup does. A \
                  profile has name, type (single or differential), target_impedance in ohms, \
                  enable_time_domain_tuning, via_prop_delay (the global via unit delay, in attoseconds per \
                  millimetre), tracks, and via_overrides. A track row has signal_layer, top_reference_layer and \
                  bottom_reference_layer (a copper layer such as F.Cu or In1.Cu, or null for none), width and \
                  diff_pair_gap in nanometres, and delay. A via override has signal_layer_from, signal_layer_to, \
                  via_layer_from, via_layer_to, and delay. renames maps an old profile name to its new name, so \
                  that the net classes that use the old name take the new one. The setup query with page \
                  tuning_profiles returns them. Track delay is in attoseconds per millimetre (1000000 is 1 ps/mm); \
                  a via override delay is in attoseconds. An omitted number is 0, and a profile or row that is not \
                  sent is removed. Unknown fields are refused.",
    args: &[
        ArgDef::new("profiles", ArgKind::Json, "All profiles in order: {name (required, unique), type \"single\" (default) or \"differential\", target_impedance (ohms), enable_time_domain_tuning, via_prop_delay, tracks: [{signal_layer (required, one row per layer), top_reference_layer, bottom_reference_layer (copper name or null), width, diff_pair_gap, delay}], via_overrides: [{signal_layer_from, signal_layer_to, via_layer_from, via_layer_to (all required), delay}]}. Omitted numbers are 0. Example: [{\"name\":\"50R\",\"target_impedance\":50,\"tracks\":[{\"signal_layer\":\"F.Cu\",\"bottom_reference_layer\":\"B.Cu\",\"width\":300000}]}].").required(),
        ArgDef::new("renames", ArgKind::Json, "Object of old profile name to new name, e.g. {\"50R\":\"50R-outer\"}; updates net classes. Default {}.").default("{}"),
    ],
    kicad_actions: &[],
    run: tuning_profiles_set,
};

fn copper_layer(entry: &Value, key: &str, arg: &str, layers: &[PcbLayerId], optional: bool) -> Result<PcbLayerId, CommandError> {
    let name = match entry.get(key) {
        None | Some(Value::Null) if optional => return Ok(UNDEFINED_LAYER),
        Some(Value::String(name)) => name,
        _ => return Err(CommandError::argument(arg, format!("{key} is the name of a copper layer"))),
    };
    PcbLayerId::name_to_layer(name)
        .filter(|layer| layers.contains(layer))
        .ok_or_else(|| CommandError::argument(arg, format!("{name} is not a copper layer of the board")))
}

fn int(entry: &Value, key: &str, arg: &str) -> Result<i32, CommandError> {
    match entry.get(key) {
        None | Some(Value::Null) => Ok(0),
        Some(value) => value
            .as_i64()
            .and_then(|value| i32::try_from(value).ok())
            .ok_or_else(|| CommandError::argument(arg, format!("{key} is a whole number"))),
    }
}

fn profile_entry(profile: &Value, arg: &str, layers: &[PcbLayerId]) -> Result<Value, CommandError> {
    refuse_unknown(profile, &PROFILE_FIELDS, arg)?;
    let profile_type = match profile.get("type") {
        None | Some(Value::Null) => 0,
        Some(Value::String(name)) if name == "single" => 0,
        Some(Value::String(name)) if name == "differential" => 1,
        Some(Value::String(other)) => return Err(CommandError::argument(arg, format!("no profile type is named {other:?}"))),
        Some(_) => return Err(CommandError::bad_argument(arg, "type is \"single\" or \"differential\"")),
    };
    let time_domain = match profile.get("enable_time_domain_tuning") {
        None | Some(Value::Null) => false,
        Some(value) => value.as_bool().ok_or_else(|| CommandError::bad_argument(arg, "enable_time_domain_tuning is true or false"))?,
    };
    let target_impedance = match profile.get("target_impedance") {
        None | Some(Value::Null) => 0.0,
        Some(value) => value.as_f64().ok_or_else(|| CommandError::bad_argument(arg, "target_impedance is a number"))?,
    };
    let list = |key: &str| -> Result<Vec<Value>, CommandError> {
        match profile.get(key) {
            None | Some(Value::Null) => Ok(Vec::new()),
            Some(Value::Array(list)) => Ok(list.clone()),
            Some(_) => Err(CommandError::argument(arg, format!("{key} is a list"))),
        }
    };
    let mut tracks = Vec::new();
    for (row, track) in list("tracks")?.iter().enumerate() {
        let arg = format!("{arg}.tracks[{row}]");
        refuse_unknown(track, &TRACK_FIELDS, &arg)?;
        tracks.push(json!({
            "signal_layer": copper_layer(track, "signal_layer", &arg, layers, false)?.name(),
            "top_reference_layer": copper_layer(track, "top_reference_layer", &arg, layers, true)?.name(),
            "bottom_reference_layer": copper_layer(track, "bottom_reference_layer", &arg, layers, true)?.name(),
            "width": int(track, "width", &arg)?,
            "diff_pair_gap": int(track, "diff_pair_gap", &arg)?,
            "delay": int(track, "delay", &arg)?,
        }));
    }
    let mut vias = Vec::new();
    for (row, via) in list("via_overrides")?.iter().enumerate() {
        let arg = format!("{arg}.via_overrides[{row}]");
        refuse_unknown(via, &VIA_FIELDS, &arg)?;
        let layer = |key: &str| copper_layer(via, key, &arg, layers, false);
        let (mut signal_from, mut signal_to) = (layer("signal_layer_from")?, layer("signal_layer_to")?);
        let (mut via_from, mut via_to) = (layer("via_layer_from")?, layer("via_layer_to")?);
        if is_copper_layer_lower_than(signal_from, signal_to) {
            std::mem::swap(&mut signal_from, &mut signal_to);
        }
        if is_copper_layer_lower_than(via_from, via_to) {
            std::mem::swap(&mut via_from, &mut via_to);
        }
        vias.push(json!({
            "signal_layer_from": signal_from.name(),
            "signal_layer_to": signal_to.name(),
            "via_layer_from": via_from.name(),
            "via_layer_to": via_to.name(),
            "delay": int(via, "delay", &arg)?,
        }));
    }
    Ok(json!({
        "profile_name": profile.get("name").and_then(Value::as_str).unwrap_or_default(),
        "type": profile_type,
        "target_impedance": target_impedance,
        "enable_time_domain_tuning": time_domain,
        "layer_entries": tracks,
        "via_prop_delay": int(profile, "via_prop_delay", arg)?,
        "via_overrides": vias,
    }))
}

fn validate(profiles: &[Value]) -> Result<(), CommandError> {
    let name = |profile: &Value| profile["profile_name"].as_str().unwrap_or_default().to_owned();
    for (index, profile) in profiles.iter().enumerate() {
        let own = name(profile);
        if own.is_empty() {
            return Err(CommandError::Refused("Tuning profile must have a name".to_string()));
        }
        if profiles.iter().enumerate().any(|(other, p)| other != index && name(p) == own) {
            return Err(CommandError::Refused("Tuning profile name already in use".to_string()));
        }
        let mut layers = Vec::new();
        for track in profile["layer_entries"].as_array().into_iter().flatten() {
            let layer = track["signal_layer"].as_str().unwrap_or_default();
            if layers.contains(&layer) {
                return Err(CommandError::Refused("Duplicated signal layer configuration in tuning profile".to_string()));
            }
            layers.push(layer);
        }
    }
    Ok(())
}

fn tuning_profiles_set(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let Value::Array(given) = args.json("profiles") else {
        return Err(CommandError::bad_argument("profiles", "the value is a list"));
    };
    let Value::Object(given_renames) = args.json("renames") else {
        return Err(CommandError::bad_argument("renames", "the value is an object of old name to new name"));
    };
    let mut renames = BTreeMap::new();
    for (old, new) in given_renames {
        let new = new.as_str().ok_or_else(|| CommandError::argument("renames", format!("the new name of {old:?} is not text")))?;
        renames.insert(old.clone(), new.to_owned());
    }
    let layers = copper_layers(commit.design().pcb());
    let profiles = given.iter().enumerate().map(|(index, profile)| profile_entry(profile, &format!("profiles[{index}]"), &layers)).collect::<Result<Vec<_>, _>>()?;
    validate(&profiles)?;
    commit.edit_project(|file| {
        if file.get("tuning_profiles.meta").is_none() {
            file.set("tuning_profiles.meta", json!({ "version": 0 }));
        }
        file.set(PROFILES, Value::Array(profiles));
        if let Some(Value::Array(classes)) = file.get("net_settings.classes").cloned().filter(|_| !renames.is_empty()) {
            let classes = classes.into_iter().map(|class| remap_profile(class, &renames)).collect();
            file.set("net_settings.classes", Value::Array(classes));
        }
        Ok(())
    })
}

fn remap_profile(mut class: Value, renames: &BTreeMap<String, String>) -> Value {
    let renamed = class.get("tuning_profile").and_then(Value::as_str).and_then(|profile| renames.get(profile)).cloned();
    if let (Some(new), Value::Object(fields)) = (renamed, &mut class) {
        fields.insert("tuning_profile".to_string(), Value::String(new));
    }
    class
}

pub const CALCULATE: QueryDef = QueryDef {
    name: "tuning_profile.calculate",
    effects: &[],
    scope: ReadScope::Any,
    title: "Calculate track propagation",
    description: "Calculates one row of a tuning profile from the board's stackup, as the calculate button of a \
                  Track Propagation cell on the Tuning Profiles page of Board Setup does. solve is width, \
                  diff_pair_gap (differential profiles only), or delay. An outer signal layer is a microstrip over \
                  its inner reference layer; an inner one is a stripline between its top and bottom reference \
                  layers. Returns the solved width or diff_pair_gap in nanometres, and the unit delay in \
                  attoseconds per millimetre, as KiCad writes them into the row.",
    args: &[
        ArgDef::new("type", ArgKind::Text, "Profile type: single (default) or differential.").default("\"single\"").values(&["single", "differential"]),
        ArgDef::new("target_impedance", ArgKind::Number, "Target impedance in ohms, above 0, needed for every solve.").required(),
        ArgDef::new("signal_layer", ArgKind::Text, "Copper layer of the track, such as F.Cu.").required(),
        ArgDef::new("top_reference_layer", ArgKind::Text, "Copper reference layer above the signal. Required for B.Cu and inner layers; omit for F.Cu (ignored)."),
        ArgDef::new("bottom_reference_layer", ArgKind::Text, "Copper reference layer below the signal. Required for F.Cu and inner layers; omit for B.Cu (ignored)."),
        ArgDef::new("width", ArgKind::Integer, "Track width in nanometres. Required above 0 to solve diff_pair_gap or delay; omit when solving width (ignored)."),
        ArgDef::new("diff_pair_gap", ArgKind::Integer, "Diff pair gap in nanometres, differential only. Required above 0 to solve width or delay; omit otherwise."),
        ArgDef::new("solve", ArgKind::Text, "Value to calculate; diff_pair_gap needs type differential.").required().values(&["width", "diff_pair_gap", "delay"]),
    ],
    run: calculate_query,
};

#[derive(Clone, Copy, PartialEq)]
enum Solve {
    Width,
    Gap,
    Delay,
}

pub(crate) struct BoardParameters {
    pub(crate) dielectric_constant: f64,
    pub(crate) top_dielectric_thickness: f64,
    pub(crate) bottom_dielectric_thickness: f64,
    pub(crate) signal_thickness: f64,
    pub(crate) loss_tangent: f64,
}

pub(crate) struct DielectricInfo {
    pub(crate) height: f64,
    pub(crate) e_r: f64,
    pub(crate) loss_tangent: f64,
}

fn iu_to_mm(iu: i32) -> f64 {
    f64::from(iu) / PCB_IU_SCALE.iu_per_mm
}

fn stackup_layer_id(list: &[StackupItem], layer: PcbLayerId) -> i64 {
    list.iter().position(|item| item.layer == layer).map_or(-1, |index| index as i64)
}

fn dielectric_layers(list: &[StackupItem], signal: i64, reference: i64) -> Vec<usize> {
    (signal.min(reference) + 1..signal.max(reference))
        .map(|index| index as usize)
        .filter(|&index| list[index].item_type == StackupItemType::Dielectric && list[index].has_epsilon_r_value())
        .collect()
}

fn average_dielectric(list: &[StackupItem], ids: &[usize]) -> DielectricInfo {
    averaged(ids.iter().flat_map(|&index| list[index].sublayers.iter().map(|sub| (sub.thickness, sub.epsilon_r, sub.loss_tangent))))
}

pub(crate) fn averaged(sublayers: impl Iterator<Item = (i32, f64, f64)>) -> DielectricInfo {
    let (mut height, mut e_r, mut loss_tangent) = (0.0, 0.0, 0.0);
    for (thickness, epsilon_r, tangent) in sublayers {
        let thickness = iu_to_mm(thickness);
        height += thickness;
        e_r += epsilon_r * thickness;
        loss_tangent += tangent * thickness;
    }
    DielectricInfo { height: height / 1000.0, e_r: e_r / height, loss_tangent: loss_tangent / height }
}

struct Row<'a> {
    signal: PcbLayerId,
    top: Option<&'a str>,
    bottom: Option<&'a str>,
}

fn refused(message: &str) -> CommandError {
    CommandError::Refused(format!("Error: {message}"))
}

fn reference(name: Option<&str>, layers: &[PcbLayerId]) -> Option<PcbLayerId> {
    name.and_then(PcbLayerId::name_to_layer).filter(|layer| layers.contains(layer))
}

pub(crate) fn copper_thickness(iu: i32) -> f64 {
    iu_to_mm(iu) / 1000.0
}

fn signal_thickness(list: &[StackupItem], signal_id: i64) -> Result<f64, CommandError> {
    if signal_id == -1 {
        return Err(refused("Signal layer not found in stackup"));
    }
    let thickness = copper_thickness(list[signal_id as usize].sublayers[0].thickness);
    if thickness <= 0.0 {
        return Err(refused("Signal layer thickness must be greater than 0"));
    }
    Ok(thickness)
}

fn microstrip_parameters(board: &Board, row: &Row, layers: &[PcbLayerId]) -> Result<BoardParameters, CommandError> {
    let list = board_stackup(board).items;
    let signal_id = stackup_layer_id(&list, row.signal);
    let signal_thickness = signal_thickness(&list, signal_id)?;
    let name = if row.signal == F_CU { row.bottom } else { row.top };
    let reference = reference(name, layers).ok_or_else(|| refused("Reference layer not found in stackup"))?;
    let reference_id = stackup_layer_id(&list, reference);
    if signal_id == reference_id {
        return Err(refused("Reference layer must be different to signal layer"));
    }
    let info = average_dielectric(&list, &dielectric_layers(&list, signal_id, reference_id));
    if info.height <= 0.0 {
        return Err(refused("Dielectric height must be greater than 0"));
    }
    Ok(BoardParameters {
        dielectric_constant: info.e_r,
        top_dielectric_thickness: info.height,
        bottom_dielectric_thickness: 0.0,
        signal_thickness,
        loss_tangent: info.loss_tangent,
    })
}

fn stripline_parameters(board: &Board, row: &Row, layers: &[PcbLayerId]) -> Result<BoardParameters, CommandError> {
    let list = board_stackup(board).items;
    let signal_id = stackup_layer_id(&list, row.signal);
    let signal_thickness = signal_thickness(&list, signal_id)?;
    let top = reference(row.top, layers).ok_or_else(|| refused("Top reference layer not found in stackup"))?;
    let top_id = stackup_layer_id(&list, top);
    if !is_copper_layer_lower_than(row.signal, top) {
        return Err(refused("Top reference layer must be above signal layer in board stackup"));
    }
    let bottom = reference(row.bottom, layers).ok_or_else(|| refused("Bottom reference layer not found in stackup"))?;
    let bottom_id = stackup_layer_id(&list, bottom);
    if !is_copper_layer_lower_than(bottom, row.signal) {
        return Err(refused("Bottom reference layer must be below signal layer in board stackup"));
    }
    let top_ids = dielectric_layers(&list, signal_id, top_id);
    let bottom_ids = dielectric_layers(&list, signal_id, bottom_id);
    let all_ids: Vec<usize> = top_ids.iter().chain(&bottom_ids).copied().collect();
    let top_info = average_dielectric(&list, &top_ids);
    let bottom_info = average_dielectric(&list, &bottom_ids);
    let all_info = average_dielectric(&list, &all_ids);
    if top_info.height <= 0.0 && bottom_info.height <= 0.0 {
        return Err(refused("Dielectric heights must be greater than 0"));
    }
    Ok(BoardParameters {
        dielectric_constant: all_info.e_r,
        top_dielectric_thickness: top_info.height,
        bottom_dielectric_thickness: bottom_info.height,
        signal_thickness,
        loss_tangent: all_info.loss_tangent,
    })
}

fn failed(statuses: &[ParamStatus], param: &str) -> bool {
    statuses.iter().any(|status| status.param == param && status.status != Status::Ok)
}

fn to_iu_length(metres: f64) -> i32 {
    from_user_unit(&PCB_IU_SCALE, EdaUnits::Mm, metres * 1000.0) as i32
}

fn to_iu_delay(ps_per_cm: f64) -> i32 {
    from_user_unit(&PCB_IU_SCALE, EdaUnits::PsPerCm, ps_per_cm) as i32
}

struct Calculated {
    width: i32,
    gap: i32,
    delay: i32,
}

fn metres(iu: i64) -> f64 {
    iu as f64 / PCB_IU_SCALE.iu_per_mm / 1000.0
}

fn single(board: &Board, row: &Row, layers: &[PcbLayerId], target: f64, width: i64, solve: Solve, microstrip: bool) -> Result<Calculated, CommandError> {
    if target <= 0.0 {
        return Err(refused("Target impedance must be greater than 0"));
    }
    let p = if microstrip { microstrip_parameters(board, row, layers)? } else { stripline_parameters(board, row, layers)? };
    single_line(&p, target, width, solve, microstrip)
}

fn single_line(p: &BoardParameters, target: f64, width: i64, solve: Solve, microstrip: bool) -> Result<Calculated, CommandError> {
    let width = if solve == Solve::Width { 0.001 } else { metres(width) };
    let (width, delay, statuses) = if microstrip {
        let input = MicrostripInput {
            epsilon_r: p.dielectric_constant,
            tan_delta: p.loss_tangent,
            rho_ohm_m: RHO,
            frequency_hz: FREQUENCY,
            substrate_height_m: p.top_dielectric_thickness,
            cover_height_m: 1e20,
            conductor_thickness_m: p.signal_thickness,
            roughness_m: 0.0,
            mur_substrate: 1.0,
            mur_conductor: 1.0,
            width_m: width,
            length_m: 10.0,
            z0_ohm: target,
            angle_rad: 1.0,
        };
        let out = if solve == Solve::Width { microstrip::synthesize(&input).result } else { microstrip::analyse(&input) };
        (out.width_m, out.unit_prop_delay_ps_per_cm, out.statuses)
    } else {
        let input = StriplineInput {
            epsilon_r: p.dielectric_constant,
            tan_delta: p.loss_tangent,
            rho_ohm_m: RHO,
            frequency_hz: FREQUENCY,
            substrate_height_m: p.top_dielectric_thickness + p.signal_thickness + p.bottom_dielectric_thickness,
            distance_to_top_plane_m: p.top_dielectric_thickness,
            conductor_thickness_m: p.signal_thickness,
            mur_conductor: 1.0,
            width_m: width,
            length_m: 1.0,
            z0_ohm: target,
        };
        let out = if solve == Solve::Width { stripline::synthesize(&input).result } else { stripline::analyse(&input) };
        (out.width_m, out.unit_prop_delay_ps_per_cm, out.statuses)
    };
    if failed(&statuses, "width") {
        return Err(refused("Width calculation failed"));
    }
    Ok(Calculated { width: to_iu_length(width), gap: 0, delay: to_iu_delay(delay) })
}

fn differential(board: &Board, row: &Row, layers: &[PcbLayerId], target: f64, given: (Option<i64>, Option<i64>), solve: Solve, microstrip: bool) -> Result<Calculated, CommandError> {
    if target <= 0.0 {
        return Err(refused("Target impedance must be greater than 0"));
    }
    let p = if microstrip { microstrip_parameters(board, row, layers)? } else { stripline_parameters(board, row, layers)? };
    differential_line(&p, target, given, solve, microstrip)
}

fn differential_line(p: &BoardParameters, target: f64, given: (Option<i64>, Option<i64>), solve: Solve, microstrip: bool) -> Result<Calculated, CommandError> {
    let positive = |value: Option<i64>| value.filter(|&v| v > 0);
    let (mut width, mut gap) = (0.0, 0.0);
    match solve {
        Solve::Width => gap = metres(positive(given.1).ok_or_else(|| refused("Diff pair gap must be greater than 0 to calculate width"))?),
        Solve::Gap => width = metres(positive(given.0).ok_or_else(|| refused("Width must be greater than 0 to calculate diff pair gap"))?),
        Solve::Delay => {
            let (Some(w), Some(g)) = (positive(given.0), positive(given.1)) else {
                return Err(refused("Width and diff pair gap must be greater than 0 to calculate delay"));
            };
            (width, gap) = (metres(w), metres(g));
        }
    }
    let target_synthesis = if solve == Solve::Width { SynthesisTarget::FixSpacing } else { SynthesisTarget::FixWidth };
    let (width, gap, delay, statuses) = if microstrip {
        let input = CoupledMicrostripInput {
            epsilon_r: p.dielectric_constant,
            tan_delta: p.loss_tangent,
            rho_ohm_m: RHO,
            frequency_hz: FREQUENCY,
            substrate_height_m: p.top_dielectric_thickness,
            cover_height_m: 1e20,
            conductor_thickness_m: p.signal_thickness,
            roughness_m: 0.0,
            mur_conductor: 1.0,
            width_m: width,
            spacing_m: gap,
            length_m: 10.0,
            z0_even_ohm: target / 2.0,
            z0_odd_ohm: target / 2.0,
            angle_rad: 1.0,
        };
        let out = if solve == Solve::Delay { coupled_microstrip::analyse(&input) } else { coupled_microstrip::synthesize(&input, target_synthesis).result };
        (out.width_m, out.spacing_m, out.unit_prop_delay_odd_ps_per_cm, out.statuses)
    } else {
        let input = CoupledStriplineInput {
            epsilon_r: p.dielectric_constant,
            rho_ohm_m: RHO,
            frequency_hz: FREQUENCY,
            substrate_height_m: p.top_dielectric_thickness + p.signal_thickness + p.bottom_dielectric_thickness,
            conductor_thickness_m: p.signal_thickness,
            mur_conductor: 1.0,
            width_m: width,
            spacing_m: gap,
            length_m: 1.0,
            z0_even_ohm: target / 2.0,
            z0_odd_ohm: target / 2.0,
        };
        let out = if solve == Solve::Delay { coupled_stripline::analyse(&input) } else { coupled_stripline::synthesize(&input, target_synthesis).result };
        (out.width_m, out.spacing_m, out.unit_prop_delay_odd_ps_per_cm, out.statuses)
    };
    if failed(&statuses, "width") {
        return Err(refused("Width calculation failed"));
    }
    if failed(&statuses, "spacing") {
        return Err(refused("Diff pair gap calculation failed"));
    }
    Ok(Calculated { width: to_iu_length(width), gap: to_iu_length(gap), delay: to_iu_delay(delay) })
}

pub(crate) fn solved_width(board: &Board, signal: PcbLayerId, top: Option<&str>, bottom: Option<&str>, target: f64, gap: Option<i32>) -> Result<(i32, i32), CommandError> {
    let layers = copper_layers(board);
    let row = Row { signal, top, bottom };
    let microstrip = signal == F_CU || signal == B_CU;
    let calculated = match gap {
        Some(gap) => differential(board, &row, &layers, target, (None, Some(i64::from(gap))), Solve::Width, microstrip)?,
        None => single(board, &row, &layers, target, 0, Solve::Width, microstrip)?,
    };
    computed(calculated)
}

fn computed(calculated: Calculated) -> Result<(i32, i32), CommandError> {
    if calculated.width <= 0 || calculated.delay <= 0 {
        return Err(CommandError::Refused("Could not compute track width".to_string()));
    }
    Ok((calculated.width, calculated.delay))
}

pub(crate) fn line_width(p: &BoardParameters, target: f64, gap: Option<i32>, microstrip: bool) -> Option<i32> {
    let calculated = match gap {
        Some(gap) => differential_line(p, target, (None, Some(i64::from(gap))), Solve::Width, microstrip),
        None => single_line(p, target, 0, Solve::Width, microstrip),
    };
    calculated.and_then(computed).ok().map(|(width, _)| width)
}

fn calculate_query(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let board = engine.design().board.as_ref().map(|(_, board)| board).ok_or_else(|| CommandError::Refused("the design has no board".to_string()))?;
    let layers = copper_layers(board);
    let name = args.text("signal_layer");
    let signal = PcbLayerId::name_to_layer(name)
        .filter(|layer| layers.contains(layer))
        .ok_or_else(|| CommandError::argument("signal_layer", format!("{name} is not a copper layer of the board")))?;
    let differential_type = args.text("type") == "differential";
    let solve = match args.text("solve") {
        "width" => Solve::Width,
        "diff_pair_gap" if differential_type => Solve::Gap,
        "diff_pair_gap" => return Err(CommandError::bad_argument("solve", "a single profile has no diff pair gap")),
        _ => Solve::Delay,
    };
    let row = Row { signal, top: args.opt_text("top_reference_layer"), bottom: args.opt_text("bottom_reference_layer") };
    let target = args.number("target_impedance");
    let microstrip = signal == F_CU || signal == B_CU;
    let calculated = if differential_type {
        differential(board, &row, &layers, target, (args.opt_int("width"), args.opt_int("diff_pair_gap")), solve, microstrip)?
    } else {
        single(board, &row, &layers, target, args.opt_int("width").unwrap_or(0), solve, microstrip)?
    };
    if calculated.width <= 0 {
        return Err(CommandError::Refused("Could not compute track width".to_string()));
    }
    if differential_type && calculated.gap <= 0 {
        return Err(CommandError::Refused("Could not compute differential pair gap".to_string()));
    }
    if calculated.delay <= 0 {
        return Err(CommandError::Refused("Could not compute track propagation delay".to_string()));
    }
    let mut result = Map::new();
    match solve {
        Solve::Width => result.insert("width".to_string(), json!(calculated.width)),
        Solve::Gap => result.insert("diff_pair_gap".to_string(), json!(calculated.gap)),
        Solve::Delay => None,
    };
    result.insert("delay".to_string(), json!(calculated.delay));
    Ok(Value::Object(result))
}
