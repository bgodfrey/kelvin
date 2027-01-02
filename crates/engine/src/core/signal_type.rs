use std::collections::BTreeSet;
use std::sync::Arc;

use serde_json::{json, Value};

use crate::fab::stackup::Preset;
use crate::pcb::board::Board;
use crate::pcb::board_stackup::{board_stackup, build_default_stackup_list};
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::drc::dp_suffix::match_dp_suffix;
use crate::pcb::layer::{PcbLayerId, B_CU};
use crate::pcb::net_settings::NetSettings;
use crate::pcb::netclass;
use crate::pcb::setup::{Stackup, StackupItemType};
use crate::pcb::signal_marks::{mm, signal_marks};
use crate::project::project_file::ProjectFile;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::impedance_targets::{self, layer_rows, planes, pours_on_signal_layers, profile_name};
use super::pcb_net_query::{board_of, missing_net, named_net};
use super::queries::QueryDef;
use super::{setup, stackup_preset, CommandError, Engine, ReadScope};

const DEFAULT_GAP: i32 = 150_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SignalType {
    pub id: &'static str,
    pub name: &'static str,
    pub ohms: u32,
    pub pair: bool,
}

pub const SIGNAL_TYPES: [SignalType; 6] = [
    SignalType { id: "usb2", name: "USB 2.0", ohms: 90, pair: true },
    SignalType { id: "usb3", name: "USB 3", ohms: 90, pair: true },
    SignalType { id: "hdmi", name: "HDMI", ohms: 100, pair: true },
    SignalType { id: "ethernet", name: "Ethernet", ohms: 100, pair: true },
    SignalType { id: "pcie", name: "PCIe", ohms: 85, pair: true },
    SignalType { id: "antenna", name: "50 ohm antenna", ohms: 50, pair: false },
];

const IDS: [&str; SIGNAL_TYPES.len() + 1] = ["usb2", "usb3", "hdmi", "ethernet", "pcie", "antenna", "ohms"];

const ARGS: &[ArgDef] = &[
    ArgDef::new("nets", ArgKind::Texts, "The nets, such as [\"/USB_D+\",\"/USB_D-\"].").required(),
    ArgDef::new("signal", ArgKind::Text, "What the nets carry. ohms takes the number in ohms.").values(&IDS).required(),
    ArgDef::new("ohms", ArgKind::Number, "The impedance for signal ohms: above 1 and below 500. Two nets that KiCad names as a pair get it between them."),
    ArgDef::new("gap", ArgKind::Integer, "The gap of a pair in nanometres. Omit for the net class's own, else 0.15 mm."),
    ArgDef::new("stackup", ArgKind::Text, "A board house stackup to set first, for a board that has none (board_stackup.apply_preset lists the ids)."),
];

pub(super) const SET: CommandDef = CommandDef {
    name: "board.set_signal_type",
    effects: &[],
    title: "Set signal type",
    description: "Says what nets carry, such as USB 2.0 or a 50 ohm antenna, and makes that the rule of their net class in one \
                  undo step: the track width (and pair gap) for every signal layer of the board's stackup, as a tuning profile, \
                  so routing uses it and board.signal_marks finds copper that differs. Nets of the class Default move to a new \
                  class named for the signal; nets of another class keep it, and every net of that class gets the rule. \
                  board.signal_widths shows the widths without writing anything.",
    args: ARGS,
    kicad_actions: &[],
    run: set,
};

pub(super) const WIDTHS: QueryDef = QueryDef {
    name: "board.signal_widths",
    effects: &[],
    scope: ReadScope::Board,
    title: "Signal widths",
    description: "The track width and pair gap that a signal type needs on each signal layer of this board, without writing \
                  anything. stackup_from_board false means the board has no stackup and the thickness in thickness_mm with FR4 \
                  is assumed; presets lists board house stackups that fit the layer count.",
    args: ARGS,
    run: widths,
};

pub(super) const MARKS: QueryDef = QueryDef {
    name: "board.signal_marks",
    effects: &[],
    scope: ReadScope::Board,
    title: "Signal marks",
    description: "Lists where copper of nets with an impedance rule (board.set_signal_type) differs from it: a track of the \
                  wrong width, a pair with the wrong gap, or no solid plane below (a gap, the plane's edge, or a layer without \
                  one). These are Kelvin's own marks: the design rules check and its reports do not hold them.",
    args: &[],
    run: marks,
};

struct Request {
    codes: Vec<i32>,
    label: String,
    ohms: f64,
    pair: bool,
    gap: Option<i32>,
    stackup: Option<&'static Preset>,
}

fn request(board: &Board, args: &Args) -> Result<Request, CommandError> {
    let names = args.texts("nets");
    if names.is_empty() {
        return Err(CommandError::bad_argument("nets", "name at least one net"));
    }
    let codes = names.iter().map(|name| named_net(board, name).filter(|&code| code > 0).ok_or_else(|| missing_net(board, "nets", name))).collect::<Result<Vec<_>, _>>()?;
    let paired = codes.len() == 2 && {
        let (polarity, complement, _) = match_dp_suffix(board.net_name(codes[0]));
        polarity != 0 && complement == board.net_name(codes[1])
    };
    let (label, ohms, pair) = match SIGNAL_TYPES.iter().find(|kind| kind.id == args.text("signal")) {
        Some(kind) => (kind.name.to_owned(), f64::from(kind.ohms), kind.pair),
        None => {
            let ohms = args.opt_number("ohms").filter(|ohms| *ohms > 1.0 && *ohms < 500.0).ok_or_else(|| CommandError::bad_argument("ohms", "give a number between 1 and 500"))?;
            (format!("{ohms} ohm"), ohms, paired)
        }
    };
    let gap = args.opt_int("gap").map(|gap| i32::try_from(gap).ok().filter(|gap| *gap > 0).ok_or_else(|| CommandError::bad_argument("gap", "the gap is a length above 0"))).transpose()?;
    let stackup = args.opt_text("stackup").map(|id| Preset::find(id).ok_or_else(|| CommandError::argument("stackup", format!("no stackup preset is named {id:?}")))).transpose()?;
    if let Some(preset) = stackup.filter(|preset| preset.copper.len() != board.copper_layer_count as usize) {
        return Err(CommandError::argument("stackup", format!("{} has {} copper layers and this board has {}", preset.id, preset.copper.len(), board.copper_layer_count)));
    }
    Ok(Request { codes, label, ohms, pair, gap, stackup })
}

struct Placement {
    class: String,
    new: bool,
    join: Vec<String>,
    others: Vec<String>,
}

fn placement(board: &Board, file: &ProjectFile, request: &Request) -> Result<Placement, CommandError> {
    let classes = NetSettings::load(Some(file), &board.legacy);
    let of = |code: i32| -> Vec<String> {
        classes.effective_net_class(board.net_name(code)).constituent_names().iter().filter(|name| *name != netclass::DEFAULT).cloned().collect()
    };
    let held: BTreeSet<String> = request.codes.iter().flat_map(|&code| of(code)).collect();
    if held.len() > 1 {
        return Err(CommandError::Refused(format!("these nets are in different net classes ({}). Put them in one class first.", held.iter().cloned().collect::<Vec<_>>().join(", "))));
    }
    let class = held.into_iter().next().unwrap_or_else(|| request.label.clone());
    let new = !file.net_settings().classes.iter().any(|known| known.name == class);
    let join = request.codes.iter().filter(|&&code| !of(code).contains(&class)).map(|&code| board.net_name(code).to_owned()).collect();
    let others = (1..board.net_count() as i32).filter(|&code| !request.codes.contains(&code) && of(code).contains(&class)).map(|code| board.net_name(code).to_owned()).collect();
    Ok(Placement { class, new, join, others })
}

fn gap_of(request: &Request, file: &ProjectFile, class: &str, board: &Board) -> Option<i32> {
    let own = || file.net_settings().classes.iter().find(|known| known.name == class && !known.is_default()).and_then(|known| known.diff_pair_gap).map(|mm| (mm * 1e6).round() as i32);
    let least = BoardDesignSettings::load(Some(file), board).min_clearance;
    request.pair.then(|| request.gap.or_else(own).unwrap_or(DEFAULT_GAP).max(least))
}

fn assumed(board: &Board, preset: Option<&Preset>) -> Option<Stackup> {
    let preset = preset?;
    let mut stackup = build_default_stackup_list(board);
    let (mut copper, mut between) = (preset.copper.iter(), preset.between.iter());
    for item in &mut stackup.items {
        match item.item_type {
            StackupItemType::Copper => {
                if let (Some(&thickness), Some(sublayer)) = (copper.next(), item.sublayers.first_mut()) {
                    sublayer.thickness = thickness;
                }
            }
            StackupItemType::Dielectric => {
                if let (Some(dielectric), Some(sublayer)) = (between.next(), item.sublayers.first_mut()) {
                    (sublayer.thickness, sublayer.epsilon_r) = (dielectric.thickness, dielectric.epsilon_r);
                }
            }
            _ => {}
        }
    }
    Some(stackup)
}

fn references(board: &Board) -> (Vec<PcbLayerId>, bool) {
    let found = planes(board);
    if found.is_empty() && board.copper_layer_count == 2 && pours_on_signal_layers(board, &[]).is_empty() { (vec![B_CU], true) } else { (found, false) }
}

fn warnings(board: &Board, request: &Request, placement: &Placement) -> Vec<String> {
    let names = |codes: &[String]| codes.iter().map(|name| name.trim_start_matches('/')).collect::<Vec<_>>().join(", ");
    let mut warnings = Vec::new();
    if references(board).1 {
        warnings.push("The widths are for a ground plane on B.Cu, and this board has none yet. Pour a ground zone there.".to_owned());
    }
    let unpaired = request.codes.iter().any(|&code| {
        let (polarity, complement, _) = match_dp_suffix(board.net_name(code));
        polarity == 0 || !request.codes.iter().any(|&other| board.net_name(other) == complement)
    });
    if request.pair && unpaired {
        warnings.push("A pair is two nets named alike that end in _P and _N or + and -. Without that, KiCad and Kelvin do not check the gap.".to_owned());
    }
    if !placement.others.is_empty() {
        let shown = &placement.others[..placement.others.len().min(6)];
        let more = placement.others.len() - shown.len();
        let more = if more > 0 { format!(" and {more} more") } else { String::new() };
        warnings.push(format!("The class {} also holds {}{more}. They get the same rule.", placement.class, names(shown)));
    }
    warnings
}

fn no_project() -> CommandError {
    CommandError::Refused("the board has no project file to hold the rule".to_string())
}

fn widths(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let (board, _) = board_of(engine)?;
    solve(board, &engine.project.as_ref().ok_or_else(no_project)?.file, args)
}

pub fn signal_widths(board: &Board, file: Option<&ProjectFile>, args: &Value) -> Result<Value, CommandError> {
    solve(board, file.ok_or_else(no_project)?, &Args::parse(WIDTHS.args, args)?)
}

fn solve(board: &Board, file: &ProjectFile, args: &Args) -> Result<Value, CommandError> {
    let request = request(board, args)?;
    let placement = placement(board, file, &request)?;
    let gap = gap_of(&request, file, &placement.class, board);
    let minimum = BoardDesignSettings::load(Some(file), board).track_min_width;
    let mut solved = board.clone();
    if let Some(stackup) = assumed(board, request.stackup) {
        solved.design.stackup = stackup;
        solved.design.has_stackup = true;
    }
    let (rows, skipped) = layer_rows(&solved, &references(&solved).0, request.ohms, gap, minimum);
    let thickness: i64 = board_stackup(&solved).items.iter().flat_map(|item| &item.sublayers).map(|sublayer| i64::from(sublayer.thickness)).sum();
    let presets: Vec<Value> = crate::fab::stackup::PRESETS
        .iter()
        .filter(|preset| preset.copper.len() == board.copper_layer_count as usize)
        .map(|preset| json!({ "id": preset.id, "name": preset.name }))
        .collect();
    Ok(json!({
        "signal": request.label,
        "ohms": request.ohms,
        "pair": request.pair,
        "netclass": placement.class,
        "new_class": placement.new,
        "layers": rows,
        "skipped": skipped,
        "stackup_from_board": board.design.has_stackup,
        "thickness_mm": (thickness as f64 / 1e4).round() / 100.0,
        "presets": presets,
        "warnings": warnings(board, &request, &placement),
    }))
}

fn current(commit: &Commit) -> Result<Arc<Board>, CommandError> {
    commit.design().board.as_ref().map(|(_, board)| board.clone()).ok_or_else(|| CommandError::Refused("the project has no board".to_string()))
}

fn set(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    set_target(commit, args, false)
}

pub(super) fn set_isolated(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    set_target(commit, args, true)
}

fn set_target(commit: &mut Commit, args: &Args, isolated: bool) -> Result<(), CommandError> {
    let asked = request(&*current(commit)?, args)?;
    if let Some(preset) = asked.stackup {
        (stackup_preset::APPLY.run)(commit, &Args::parse(stackup_preset::APPLY.args, &json!({ "preset": preset.id }))?)?;
        commit.take_output();
    }
    let board = current(commit)?;
    let placement = placement(&board, commit.project_file()?, &asked)?;
    if isolated && !placement.others.is_empty() {
        return Err(CommandError::Refused(format!("{} also applies to {} other nets. Choose a separate net class or use Set signal type to edit the class.", placement.class, placement.others.len())));
    }
    let gap = gap_of(&asked, commit.project_file()?, &placement.class, &board);
    if placement.new {
        let classes = json!({ "classes": [{ "name": placement.class }] });
        (setup::NET_CLASSES_MERGE.run)(commit, &Args::parse(setup::NET_CLASSES_MERGE.args, &classes)?)?;
    }
    if !placement.join.is_empty() {
        let assign = json!({ "netclass": placement.class, "patterns": placement.join });
        (setup::NETCLASS_ASSIGN.run)(commit, &Args::parse(setup::NETCLASS_ASSIGN.args, &assign)?)?;
    }
    let mut target = json!({ "netclass": placement.class, "ohms": asked.ohms, "type": if asked.pair { "differential" } else { "single" } });
    if let Some(gap) = gap {
        target["gap"] = json!(gap);
    }
    let mut targets = json!({ "targets": [target] });
    if references(&board).1 {
        targets["planes"] = json!(["B.Cu"]);
    }
    (impedance_targets::SET.run)(commit, &Args::parse(impedance_targets::SET.args, &targets)?)?;
    let report = commit.take_output().unwrap_or_default();
    let layers = report["targets"][0]["layers"].clone();
    let width = layers[0]["width"].as_i64();
    let profile = profile_name(asked.ohms, asked.pair);
    let mut rule = json!({ "name": placement.class, "tuning_profile": profile });
    if let Some(width) = width {
        rule[if asked.pair { "diff_pair_width" } else { "track_width" }] = json!(width);
    }
    if let Some(gap) = gap {
        rule["diff_pair_gap"] = json!(gap);
    }
    (setup::NET_CLASSES_MERGE.run)(commit, &Args::parse(setup::NET_CLASSES_MERGE.args, &json!({ "classes": [rule] }))?)?;
    commit.output(json!({
        "signal": asked.label,
        "netclass": placement.class,
        "profile": profile,
        "layers": layers,
        "skipped": report["targets"][0]["skipped"],
        "warnings": warnings(&board, &asked, &placement),
    }));
    Ok(())
}

fn marks(engine: &Engine, _: &Args) -> Result<Value, CommandError> {
    let (board, _) = board_of(engine)?;
    let found = signal_marks(board, engine.project.as_ref().map(|project| &project.file), mm);
    let rows: Vec<Value> = found
        .marks
        .iter()
        .map(|mark| {
            json!({
                "kind": mark.kind.id(),
                "net": board.net_name(mark.net),
                "layer": board.layer_name(mark.layer),
                "at": [mark.at.x, mark.at.y],
                "item": mark.item.to_string(),
                "title": mark.title,
                "detail": mark.detail,
            })
        })
        .collect();
    Ok(json!({
        "nets": found.nets.iter().map(|&net| board.net_name(net)).collect::<Vec<_>>(),
        "marks": rows,
        "zones_unfilled": found.unfilled,
    }))
}
