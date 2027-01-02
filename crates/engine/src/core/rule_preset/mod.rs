use std::collections::BTreeSet;

use serde_json::{Value, json};

use crate::pcb::board::Board;
use crate::pcb::drc::dp_suffix::match_dp_suffix;
use crate::pcb::drc::job::DrcBoard;
use crate::pcb::expr::ExprBoard;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::net_rules::SET_NET_RULE;
use super::pcb_net_query::net_code;
use super::queries::QueryDef;
use super::{CommandError, Engine, ReadScope, signal_type};

mod checks;

const FIELDS: &[ArgDef] = &[
    ArgDef::new("net", ArgKind::Text, "The net name. Choose either leg for USB.").required(),
    ArgDef::new("preset", ArgKind::Text, "The rule set to review or apply.").values(&["usb2", "usb3", "hand_solder", "high_voltage"]).required(),
    ArgDef::new("width", ArgKind::Integer, "Preferred track width in nm for hand soldering or high voltage. USB uses stackup widths."),
    ArgDef::new("clearance", ArgKind::Integer, "Minimum clearance to other nets in nm. Required for high voltage. Use your design's approved limit."),
    ArgDef::new("gap", ArgKind::Integer, "Preferred gap between the two USB traces in nm."),
    ArgDef::new("first_bend", ArgKind::Integer, "Minimum distance in nm between pad copper and the first bend."),
    ArgDef::new("interlayer", ArgKind::Integer, "Minimum distance in nm between copper on different layers. Required for high voltage."),
];

pub(super) const CHECK: QueryDef = QueryDef {
    name: "board.rule_preset",
    effects: &[],
    scope: ReadScope::Board,
    title: "Check a rule preset",
    description: "Preview USB, hand soldering or high voltage rules for a net and inspect existing copper. Kelvin checks pad entry, first bend and spacing between layers. Use the same arguments with board.apply_rule_preset to write the KiCad rules. No preset certifies electrical safety.",
    args: FIELDS,
    run: review,
};

pub(super) const APPLY: CommandDef = CommandDef {
    name: "board.apply_rule_preset",
    effects: &[],
    title: "Apply a rule preset",
    description: "Set KiCad rules for a USB pair, hand soldering or high voltage in a single undo step. Use board.rule_preset to inspect existing copper and run the extra Kelvin checks with these same limits. High voltage requires project-specific clearance and interlayer limits.",
    args: FIELDS,
    kicad_actions: &[],
    run: apply,
};

struct Plan {
    nets: Vec<i32>,
    signal: Option<Value>,
    overrides: Vec<Value>,
    first_bend: i32,
    interlayer: Option<i32>,
}

fn distance(args: &Args, key: &'static str) -> Result<Option<i32>, CommandError> {
    args.opt_int(key).map(|raw| i32::try_from(raw).ok().filter(|v| (1..=500_000_000).contains(v))
        .ok_or_else(|| CommandError::bad_argument(key, "enter a positive distance of at most 500 mm"))).transpose()
}

fn plan(board: &Board, args: &Args) -> Result<Plan, CommandError> {
    let code = net_code(board, args.text("net"))?;
    if code <= 0 { return Err(CommandError::bad_argument("net", "choose a connected net")); }
    let name = board.net_name(code);
    if name.contains(['*', '?']) { return Err(CommandError::bad_argument("net", "a pattern cannot identify one net")); }
    let preset = args.text("preset");
    let usb = matches!(preset, "usb2" | "usb3");
    let hand = preset == "hand_solder";
    let width = distance(args, "width")?.or(hand.then_some(300_000));
    let clearance = distance(args, "clearance")?.or(hand.then_some(250_000));
    let gap = distance(args, "gap")?;
    let first_bend = distance(args, "first_bend")?.unwrap_or(if hand { 300_000 } else { 150_000 });
    let interlayer = distance(args, "interlayer")?;
    if preset == "high_voltage" && (clearance.is_none() || interlayer.is_none()) {
        return Err(CommandError::Refused("Enter the approved clearance and interlayer spacing for this design. Kelvin cannot infer either limit from voltage alone.".into()));
    }
    let (polarity, other, _) = match_dp_suffix(name);
    let partner = board.find_net_by_name(&other).filter(|&n| n > 0 && polarity != 0);
    if preset == "high_voltage" && partner.is_some() {
        return Err(CommandError::Refused("A pair has a separate gap rule. Review both nets and set their clearance and pair gap explicitly.".into()));
    }
    if !usb && gap.is_some() { return Err(CommandError::bad_argument("gap", "only a USB pair takes a gap")); }
    if usb && width.is_some() { return Err(CommandError::bad_argument("width", "USB widths come from the impedance profile for each layer")); }
    let mut nets = vec![code];
    let mut signal = None;
    if usb {
        let partner = partner.ok_or_else(|| CommandError::bad_argument("net", "USB needs a pair with matching + and - or P and N suffixes"))?;
        nets.push(partner);
        let mut request = json!({"nets":[name, other],"signal":preset});
        if let Some(gap) = gap { request["gap"] = json!(gap); }
        signal = Some(request);
    }
    let mut overrides = Vec::new();
    for &net in &nets {
        let net = board.net_name(net);
        if let Some(value) = width { overrides.push(json!({"net":net,"rule":"width","opt":value})); }
        if let Some(value) = clearance { overrides.push(json!({"net":net,"rule":"clearance","min":value})); }
    }
    Ok(Plan { nets, signal, overrides, first_bend, interlayer })
}

fn review(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let design = engine.design();
    let (path, board) = design.board.as_ref().ok_or_else(|| CommandError::Refused("Open a board first.".into()))?;
    inspect(path, board, engine.project.as_ref().map(|p| p.file.clone()), args)
}

impl Engine {
    pub fn rule_preset_job(&self, fields: Value) -> Option<impl FnOnce() -> Result<Value, String> + Send + 'static> {
        let (path, board) = self.design().board.clone()?;
        let project = self.project.as_ref().map(|p| p.file.clone());
        Some(move || {
            Args::parse(FIELDS, &fields).and_then(|args| inspect(&path, &board, project, &args)).map_err(|e| e.to_string())
        })
    }
}

fn inspect(path: &std::path::Path, board: &Board, project: Option<crate::project::project_file::ProjectFile>, args: &Args) -> Result<Value, CommandError> {
    let plan = plan(board, args)?;
    let signal = plan.signal.as_ref().map(|request| signal_type::signal_widths(board, project.as_ref(), request)).transpose()?;
    let mut drc = DrcBoard::new(path, board.clone(), project);
    drc.finish_connectivity();
    let expr = ExprBoard::new(&drc.board, &drc.design, &drc.net_settings, &drc.connectivity);
    let selected = plan.nets.iter().copied().collect::<BTreeSet<_>>();
    let mut report = checks::Findings::default();
    checks::pad_exits(&expr, &selected, plan.first_bend, &mut report);
    if let Some(limit) = plan.interlayer {
        checks::interlayer(&expr, &selected, limit, &mut report);
    }
    Ok(json!({
        "preset":args.text("preset"), "nets":plan.nets.iter().map(|&n| board.net_name(n)).collect::<Vec<_>>(),
        "rules":plan.overrides, "signal":signal,
        "kelvin_only":{"first_bend":plan.first_bend,"interlayer":plan.interlayer,"pad_entry":"both edges of the entering trace must fit the pad through its center cross section"},
        "entries":report.entries,"bends":report.bends,"layer_pairs":report.layer_pairs,
        "issues":report.issues,"skipped":report.skipped,
    }))
}

fn apply(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let plan = plan(commit.design().open_board()?, args)?;
    let mut changes = Vec::new();
    for &code in &plan.nets {
        if let Some(target) = plan.overrides.iter().find_map(|rule| rule["min"].as_i64()) {
            let before = super::net_rules::evaluate_commit(commit, code)?;
            let strongest = before.clearance.iter().filter_map(|answer| answer.min).max().unwrap_or_default();
            if target < i64::from(strongest) {
                return Err(CommandError::Refused(format!("This preset would lower an existing clearance of {strongest} nm. Increase the clearance or edit the net separately.")));
            }
        }
    }
    if let Some(request) = plan.signal {
        signal_type::set_isolated(commit, &Args::parse(signal_type::SET.args, &request)?)?;
        changes.extend(commit.take_output());
    }
    for rule in plan.overrides {
        (SET_NET_RULE.run)(commit, &Args::parse(SET_NET_RULE.args, &rule)?)?;
        let result = commit.take_output().ok_or_else(|| CommandError::Refused("No rule result was returned.".into()))?;
        if result["wins"] != true {
            return Err(CommandError::Refused(format!("An existing constraint overrides {rule}. Review the net before applying the preset.")));
        }
        changes.push(result);
    }
    commit.output(json!({"preset":args.text("preset"), "changes":changes, "kelvin_only":{"first_bend":plan.first_bend,"interlayer":plan.interlayer}}));
    Ok(())
}
