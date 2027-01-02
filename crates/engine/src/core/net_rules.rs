use std::path::Path;

use serde_json::{Value, json};

use crate::pcb::board::Board;
use crate::pcb::drc::job::DrcBoard;
use crate::pcb::drc::net_rules::{self, Answer, ImpedanceTarget, NetRules, NetRulesInput, Origin};
use crate::pcb::drc::rule_text;
use crate::pcb::drc::rule_editor::check_board_rules_text;
use crate::pcb::drc::dp_suffix::match_dp_suffix;
use crate::pcb::item::PCB_PAD_T;
use crate::pcb::net_settings::NetSettings;
use crate::pcb::text_vars;
use crate::project::project_file::ProjectFile;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::pcb_net_query::{missing_net, named_net, net_code};
use super::queries::QueryDef;
use super::{CommandError, Engine, ReadScope, setup, signal_type};

pub(super) const NET_RULES: QueryDef = QueryDef {
    name: "board.net_rules",
    effects: &[],
    scope: ReadScope::Board,
    title: "Effective rules by net",
    description: "Lists the width, clearance, differential pair gap, length and impedance rules that apply to nets: the winning value, the rule DRC names, where each value comes from, the layers it applies to, and layers evaluated on a probe outside the board because the net has no copper there. Without nets it lists every net that has a pad; filter keeps names or net classes containing its text. detail evaluates clearance against every net and impedance estimates, and needs one to eight nets.",
    args: &[
        ArgDef::new("nets", ArgKind::Texts, "The exact net names. Omit for every net with a pad."),
        ArgDef::new("filter", ArgKind::Text, "Only nets whose name or net class contains this text, case ignored."),
        ArgDef::new("detail", ArgKind::Bool, "Evaluate against every net and estimate impedance; needs one to eight nets.").default("false"),
    ],
    run: net_rules_query,
};

pub(super) const SET_NET_RULE: CommandDef = CommandDef {
    name: "board.set_net_rule",
    effects: &[],
    title: "Edit net rule",
    description: "Enter one limit, a preferred value or an impedance target. Choose source only to change the shared class, board setting or rule. Reset removes the override for this net.",
    args: &[
        ArgDef::new("net", ArgKind::Text, "The exact net name.").required(),
        ArgDef::new("rule", ArgKind::Text, "The rule kind.").values(&["width", "clearance", "gap", "length", "impedance"]).required(),
        ArgDef::new("min", ArgKind::Integer, "The minimum in nanometres."),
        ArgDef::new("opt", ArgKind::Integer, "Preferred value in nanometres."),
        ArgDef::new("max", ArgKind::Integer, "The maximum in nanometres."),
        ArgDef::new("ohms", ArgKind::Number, "The impedance in ohms, for rule impedance."),
        ArgDef::new("where", ArgKind::Text, "net writes this net's own custom rule; source edits the setting that supplies the value.").values(&["net", "source"]).default("\"net\""),
        ArgDef::new("reset", ArgKind::Bool, "Remove the net's own custom rule instead of writing it.").default("false"),
    ],
    kicad_actions: &[],
    run: set_net_rule,
};

fn project_file(engine: &Engine) -> Option<&ProjectFile> {
    engine.project.as_ref().map(|project| &project.file)
}

fn evaluate(path: &Path, board: &Board, project: Option<ProjectFile>, rules: Option<&str>, rules_file: &str, nets: Vec<i32>, every_net: bool) -> Result<Vec<NetRules>, CommandError> {
    let mut board = board.clone();
    text_vars::set_project_from(&mut board, path, project.as_ref());
    board.synchronize_properties();
    let mut drc = DrcBoard::new(path, board, project);
    drc.finish_connectivity();
    net_rules::net_rules(&drc, rules, rules_file, NetRulesInput { nets, every_net }).map_err(|error| CommandError::Refused(error.to_string()))
}

fn evaluate_engine(engine: &Engine, nets: Vec<i32>, every_net: bool) -> Result<Vec<NetRules>, CommandError> {
    let design = engine.design();
    let (path, board) = design.board.as_ref().ok_or_else(|| CommandError::Refused("the design has no board".to_string()))?;
    evaluate(path, board, project_file(engine).cloned(), design.drc_rules.as_deref(), &design.drc_rules_file().map(|file| file.to_string_lossy().into_owned()).unwrap_or_default(), nets, every_net)
}

impl Engine {
    pub fn net_rule_job(&self, nets: Vec<i32>, detail: bool) -> Option<impl FnOnce() -> Result<std::collections::BTreeMap<i32, Value>, String> + Send + 'static> {
        let design = self.design();
        let (path, board) = design.board.clone()?;
        if nets.iter().any(|&net| net <= 0 || net as usize >= board.net_count()) {
            return None;
        }
        let project = project_file(self).cloned();
        let rules = design.drc_rules.clone();
        let file = design.drc_rules_file().map(|path| path.to_string_lossy().into_owned()).unwrap_or_default();
        Some(move || {
            let rows = evaluate(&path, &board, project, rules.as_deref(), &file, nets, detail).map_err(|e| e.to_string())?;
            Ok(rows.iter().map(|row| (row.net, row_json(&board, row))).collect())
        })
    }
}

fn pad_nets(engine: &Engine, board: &Board) -> Result<Vec<i32>, CommandError> {
    let data = engine.design().open_connectivity()?;
    Ok((1..board.net_count() as i32).filter(|&code| !data.net_items(code, &[PCB_PAD_T]).is_empty()).collect())
}

fn source(origin: &Origin) -> Value {
    match origin {
        Origin::CustomRule { index, name } => json!({ "kind": "custom_rule", "index": index, "name": name }),
        Origin::NetClass { class, field } => json!({ "kind": "net_class", "class": class, "field": field }),
        Origin::TuningProfile { name } => json!({ "kind": "tuning_profile", "name": name }),
        Origin::BoardSetup { setting } => json!({ "kind": "board_setup", "setting": setting }),
        Origin::Item { text } => json!({ "kind": "item", "text": text }),
        Origin::Other { text } => json!({ "kind": "other", "text": text }),
    }
}

fn answer_json(board: &Board, answer: &Answer) -> Value {
    let from = |field: usize| answer.from[field].as_ref().map(source).unwrap_or(Value::Null);
    let shown: Vec<Value> = answer.with.iter().take(12).map(|&net| json!(board.net_name(net))).collect();
    json!({
        "min": answer.min,
        "opt": answer.opt,
        "max": answer.max,
        "unit": if answer.time { "ps" } else { "nm" },
        "rule": answer.rule,
        "source": source(&answer.winner),
        "from": { "min": from(0), "opt": from(1), "max": from(2) },
        "layers": answer.layers.iter().map(|&layer| board.layer_name(layer)).collect::<Vec<_>>(),
        "assumed_layers": answer.assumed_layers.iter().map(|&layer| board.layer_name(layer)).collect::<Vec<_>>(),
        "items": answer.items,
        "item": answer.item.map(|item| item.to_string()),
        "with": shown,
        "with_count": answer.with.len(),
        "checked": answer.unchecked.is_none(),
        "why_unchecked": answer.unchecked,
        "actual": answer.actual,
    })
}

fn impedance_json(board: &Board, impedance: &ImpedanceTarget) -> Value {
    json!({
        "ohms": impedance.ohms,
        "profile": impedance.profile,
        "class": impedance.class,
        "pair": impedance.pair,
        "layers": impedance.layers.iter().map(|layer| json!({ "layer": board.layer_name(layer.layer), "width": layer.width, "gap": layer.gap })).collect::<Vec<_>>(),
        "estimates": impedance.estimates.iter().map(|estimate| {
            let result = match &estimate.result {
                Ok(found) => json!({ "ohms": found.ohms, "model": format!("{:?}", found.model), "references": found.references.iter().map(|&layer| board.layer_name(layer)).collect::<Vec<_>>() }),
                Err(error) => json!({ "error": format!("{error:?}") }),
            };
            json!({ "layer": board.layer_name(estimate.layer), "width": estimate.width, "gap": estimate.gap, "result": result })
        }).collect::<Vec<_>>(),
    })
}

fn row_json(board: &Board, row: &NetRules) -> Value {
    json!({
        "code": row.net,
        "name": board.net_name(row.net),
        "netclass": row.class,
        "partner": row.partner.map(|net| board.net_name(net)),
        "routed": row.routed,
        "width": row.width.iter().map(|answer| answer_json(board, answer)).collect::<Vec<_>>(),
        "clearance": row.clearance.iter().map(|answer| answer_json(board, answer)).collect::<Vec<_>>(),
        "gap": row.gap.iter().map(|answer| answer_json(board, answer)).collect::<Vec<_>>(),
        "length": row.length.iter().map(|answer| answer_json(board, answer)).collect::<Vec<_>>(),
        "impedance": row.impedance.as_ref().map(|impedance| impedance_json(board, impedance)),
    })
}

fn net_rules_query(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let board = engine.design().open_board()?;
    let detail = args.opt_bool("detail").unwrap_or(false);
    let settings = NetSettings::load(project_file(engine), &board.legacy);
    let mut nets = if args.opt_texts("nets").is_some() {
        args.texts("nets").iter().map(|name| named_net(board, name).filter(|&code| code > 0).ok_or_else(|| missing_net(board, "nets", name))).collect::<Result<Vec<_>, _>>()?
    } else {
        pad_nets(engine, board)?
    };
    let filter = args.opt_text("filter").unwrap_or_default().to_uppercase();
    if !filter.is_empty() {
        nets.retain(|&code| board.net_name(code).to_uppercase().contains(&filter) || settings.effective_net_class(board.net_name(code)).name().to_uppercase().contains(&filter));
    }
    nets.sort_unstable();
    nets.dedup();
    if detail && !(1..=8).contains(&nets.len()) {
        return Err(CommandError::bad_argument("detail", "detail needs one to eight nets"));
    }
    let rows = evaluate_engine(engine, nets, detail)?;
    let assumed = rows.iter().any(|row| {
        row.width.iter().chain(&row.clearance).chain(&row.gap).chain(&row.length).any(|answer| !answer.assumed_layers.is_empty())
    });
    Ok(json!({
        "nets": rows.iter().map(|row| row_json(board, row)).collect::<Vec<_>>(),
        "assumed_note": assumed.then_some("Layers without copper of a net are evaluated on a probe outside the board; they are listed as assumed_layers."),
    }))
}

fn field_given(args: &Args) -> Result<Option<(usize, i32)>, CommandError> {
    let fields = ["min", "opt", "max"].into_iter().enumerate().filter_map(|(index, name)| args.opt_int(name).map(|value| (index, value))).collect::<Vec<_>>();
    if fields.len() > 1 {
        return Err(CommandError::bad_argument("min", "Change one value at a time."));
    }
    let Some((index, value)) = fields.into_iter().next() else { return Ok(None) };
    let value = i32::try_from(value).ok().filter(|&value| value > 0 && value <= 500_000_000).ok_or_else(|| CommandError::bad_argument("rule", "Enter a positive distance up to 500 mm."))?;
    Ok(Some((index, value)))
}

fn validate_order(min: Option<i32>, opt: Option<i32>, max: Option<i32>) -> Result<(), CommandError> {
    if min.zip(opt).is_some_and(|(min, opt)| min > opt) || opt.zip(max).is_some_and(|(opt, max)| opt > max) || min.zip(max).is_some_and(|(min, max)| min > max) {
        return Err(CommandError::bad_argument("min", "min must be at most opt, and opt at most max"));
    }
    Ok(())
}

fn net_rule_name(net: &str, kind: &str) -> String {
    format!("Net {net}: {kind}")
}

fn rule_constraint(kind: &str) -> &'static str {
    match kind {
        "width" => "track_width",
        "clearance" => "clearance",
        "gap" => "diff_pair_gap",
        "length" => "length",
        _ => unreachable!("only a length rule kind reaches here"),
    }
}

fn mm_text(value: i32) -> String {
    if value % 1_000_000 == 0 { format!("{}mm", value / 1_000_000) } else { format!("{}mm", value as f64 / 1_000_000.0) }
}

fn checked_values(text: &str, kind: &str, net: &str, partner: Option<&str>) -> Result<[Option<String>; 3], String> {
    let name = net_rule_name(net, kind);
    let mut matching = rule_text::rules(text).into_iter().filter(|rule| rule.name == name);
    let mut values = [None, None, None];
    let Some(rule) = matching.next() else { return Ok(values) };
    if matching.next().is_some() {
        return Err(format!("Several rules are named {name:?}. Give each rule a different name in Board Setup."));
    }
    let body = &text[rule.range];
    for (index, field) in ["min", "opt", "max"].iter().enumerate() {
        if let Some((_, rest)) = body.split_once(&format!("({field} "))
            && let Some((value, _)) = rest.split_once(')')
            && let Some(mm) = value.strip_suffix("mm").and_then(|v| v.parse::<f64>().ok())
            && mm.is_finite() && mm > 0.0
        {
            values[index] = Some(value.to_owned());
        }
    }
    if body.replace("\r\n", "\n") != make_rule(kind, net, partner, values.clone(), None, None) {
        return Err(format!("A custom rule already uses the name {name:?}. Edit or rename it in Board Setup first."));
    }
    Ok(values)
}

fn condition_for(kind: &str, net: &str, partner: Option<&str>) -> String {
    let escaped = net.replace('\\', "\\\\").replace('\'', "\\'");
    match kind {
        "clearance" if partner.is_some() => format!("A.NetName == '{escaped}' && !AB.isCoupledDiffPair()"),
        "gap" => {
            let other = partner.unwrap_or(net).replace('\\', "\\\\").replace('\'', "\\'");
            format!("A.NetName == '{escaped}' || A.NetName == '{other}'")
        }
        _ => format!("A.NetName == '{escaped}'"),
    }
}

fn make_rule(kind: &str, net: &str, partner: Option<&str>, old: [Option<String>; 3], field: Option<usize>, value: Option<i32>) -> String {
    let mut values = old;
    if let (Some(index), Some(value)) = (field, value) {
        values[index] = Some(mm_text(value));
    }
    let mut parts = String::new();
    for (text, field) in values.iter().zip(["min", "opt", "max"]) {
        if let Some(text) = text {
            parts.push_str(&format!(" ({field} {text})"));
        }
    }
    format!("(rule {}\n  (condition {})\n  (constraint {}{}))", rule_text::quoted(&net_rule_name(net, kind)), rule_text::quoted(&condition_for(kind, net, partner)), rule_constraint(kind), parts)
}

pub(super) fn evaluate_commit(commit: &Commit, code: i32) -> Result<NetRules, CommandError> {
    let design = commit.design();
    let (path, board) = design.board.as_ref().ok_or_else(|| CommandError::Refused("the design has no board".to_string()))?;
    let project = commit.project_file().ok().cloned();
    let mut rows = evaluate(path, board, project, design.drc_rules.as_deref(), &design.drc_rules_file().map(|file| file.to_string_lossy().into_owned()).unwrap_or_default(), vec![code], false)?;
    rows.pop().ok_or_else(|| CommandError::Refused("the net is not on the board".to_string()))
}

fn answers_of<'a>(row: &'a NetRules, kind: &str) -> &'a [Answer] {
    match kind {
        "width" => &row.width,
        "clearance" => &row.clearance,
        "gap" => &row.gap,
        "length" => &row.length,
        _ => &[],
    }
}

fn field_value(answer: &Answer, field: usize) -> Option<i32> {
    match field {
        0 => answer.min,
        1 => answer.opt,
        _ => answer.max,
    }
}

fn still(board: &Board, row: &NetRules, kind: &str, field: usize, value: i32) -> (bool, Vec<Value>) {
    let partner = row.partner;
    let checked: Vec<&Answer> = answers_of(row, kind)
        .iter()
        .filter(|answer| answer.unchecked.is_none())
        .filter(|answer| !(kind == "clearance" && partner.is_some_and(|partner| answer.with == [partner])))
        .collect();
    let losing: Vec<Value> = checked
        .iter()
        .filter(|answer| field_value(answer, field) != Some(value))
        .map(|answer| json!({ "rule": answer.rule, "value": field_value(answer, field), "layers": answer.layers.iter().map(|&layer| board.layer_name(layer)).collect::<Vec<_>>() }))
        .collect();
    (!checked.is_empty() && losing.is_empty(), losing)
}

fn first_answer<'a>(row: &'a NetRules, kind: &str) -> Result<&'a Answer, CommandError> {
    answers_of(row, kind).first().ok_or_else(|| CommandError::Refused(format!("no {kind} rule applies to this net")))
}

fn source_edit(commit: &mut Commit, row: &NetRules, kind: &str, field: usize, value: i32) -> Result<(String, Option<i64>, Option<String>), CommandError> {
    let answer = first_answer(row, kind)?;
    if answers_of(row, kind).iter().any(|other| other.unchecked.is_some() || other.from[field] != answer.from[field]) {
        return Err(CommandError::Refused(format!("The {kind} source varies or is unknown. Choose a specific rule in Board Setup.")));
    }
    let note = None;
    let origin = answer.from[field].clone().ok_or_else(|| CommandError::Refused(format!("nothing sets {} for this net; use where:\"net\"", ["min", "opt", "max"][field])))?;
    match origin {
        Origin::NetClass { class, field: key } => {
            (setup::NET_CLASSES_MERGE.run)(commit, &Args::parse(setup::NET_CLASSES_MERGE.args, &json!({ "classes": [{ "name": class, key: value }] }))?)?;
            commit.take_output();
            let settings = NetSettings::load(commit.project_file().ok(), &commit.design().pcb().legacy);
            let count = (1..commit.design().pcb().net_count() as i32).filter(|&code| settings.effective_net_class(commit.design().pcb().net_name(code)).constituent_names().iter().any(|name| *name == class)).count() as i64;
            Ok((format!("net class {class}"), Some(count), note))
        }
        Origin::BoardSetup { setting } => {
            (setup::CONSTRAINTS_SET.run)(commit, &Args::parse(setup::CONSTRAINTS_SET.args, &json!({ setting: value }))?)?;
            commit.take_output();
            Ok(("Board Setup".to_string(), None, note))
        }
        Origin::CustomRule { index, name } => {
            let text = commit.design().drc_rules.clone().unwrap_or_default();
            let rules = rule_text::rules(&text);
            if rules.get(index).is_none_or(|r| r.name != name) || rules.iter().filter(|r| r.name == name).count() != 1 {
                return Err(CommandError::Refused("The winning rule could not be identified uniquely. Edit it in Board Setup.".into()));
            }
            let edited = rule_text::set_value(&text, index, rule_constraint(kind), ["min", "opt", "max"][field], &mm_text(value)).ok_or_else(|| CommandError::Refused("The custom rule has no unique value here. Edit it in Board Setup.".to_string()))?;
            check_board_rules_text(commit.design().pcb(), &edited, "board.set_net_rule").map_err(|error| CommandError::argument("text", error.to_string()))?;
            commit.set_drc_rules(Some(edited))?;
            Ok((rules_file_name(commit), None, note))
        }
        Origin::TuningProfile { .. } => Err(CommandError::Refused("a tuning profile sets this value; set the impedance instead".to_string())),
        Origin::Item { text } => Err(CommandError::Refused(format!("the item {text} sets this value"))),
        Origin::Other { text } => Err(CommandError::Refused(format!("{text} sets this value"))),
    }
}

fn rules_file_name(commit: &Commit) -> String {
    commit.design().drc_rules_file().and_then(|file| file.file_name().map(|name| name.to_string_lossy().into_owned())).unwrap_or_else(|| "design rules file".to_string())
}

fn set_net_rule(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let board = commit.design().open_board()?.clone();
    let code = net_code(&board, args.text("net"))?;
    if code <= 0 {
        return Err(missing_net(&board, "net", args.text("net")));
    }
    let name = board.net_name(code);
    if name.contains(['*', '?']) {
        return Err(CommandError::bad_argument("net", "net names containing * or ? cannot be matched exactly by a design rule"));
    }
    let kind = args.text("rule");
    let place = args.text("where");
    let reset = args.opt_bool("reset").unwrap_or(false);
    let given = field_given(args)?;
    if kind == "impedance" {
        if reset || given.is_some() || place != "net" {
            return Err(CommandError::bad_argument("ohms", "set the impedance in ohms without min, opt, max, reset or a shared source"));
        }
        let ohms = args.opt_number("ohms").ok_or_else(|| CommandError::bad_argument("ohms", "give the target impedance in ohms"))?;
        let mut nets = vec![name.to_string()];
        let (polarity, other, _) = match_dp_suffix(name);
        if polarity != 0 && board.find_net_by_name(&other).is_some_and(|code| code > 0) {
            nets.push(other);
        }
        let request = Args::parse(signal_type::SET.args, &json!({ "nets": nets, "signal": "ohms", "ohms": ohms }))?;
        signal_type::set_isolated(commit, &request)?;
        let result = commit.take_output().unwrap_or_default();
        commit.output(json!({
            "net": name,
            "rule": kind,
            "changed": result["netclass"],
            "nets_changed": nets.len(),
            "wins": true,
            "still": [],
            "note": result["warnings"].as_array().map(|warnings| warnings.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" ")).filter(|note| !note.is_empty()),
        }));
        return Ok(());
    }
    if args.opt_number("ohms").is_some() {
        return Err(CommandError::bad_argument("ohms", "ohms applies only to impedance"));
    }
    if reset && place != "net" {
        return Err(CommandError::bad_argument("reset", "reset works only with where net"));
    }
    if reset && given.is_some() {
        return Err(CommandError::bad_argument("reset", "reset takes no min, opt or max"));
    }
    if !reset && given.is_none() {
        return Err(CommandError::bad_argument("min", "Enter a minimum, preferred value or maximum."));
    }
    let before = evaluate_commit(commit, code)?;
    if !reset && kind == "length" && before.length.iter().any(|answer| answer.time) {
        return Err(CommandError::Refused("A timing constraint applies to this net. Edit the delay in Board Setup.".into()));
    }
    let (field, value) = given.unwrap_or((0, 0));
    if !reset {
        let min = if field == 0 { Some(value) } else { before_answer_value(&before, kind, 0) };
        let opt = if field == 1 { Some(value) } else { before_answer_value(&before, kind, 1) };
        let max = if field == 2 { Some(value) } else { before_answer_value(&before, kind, 2) };
        validate_order(min, opt, max)?;
    }
    let changed;
    let mut nets_changed = None;
    let mut note = None;
    if place == "net" {
        let text = commit.design().drc_rules.clone().unwrap_or_default();
        let partner = before.partner.map(|partner| board.net_name(partner));
        if kind == "gap" && before.partner.is_none() {
            return Err(CommandError::Refused("the net has no differential pair partner".to_string()));
        }
        let polarity = match_dp_suffix(board.net_name(code)).0;
        let positive = if kind == "gap" && polarity < 0 { before.partner.unwrap() } else { code };
        let negative = if positive == code { before.partner.unwrap_or(code) } else { code };
        let positive_name = board.net_name(positive);
        let negative_name = board.net_name(negative);
        let (rule_net, rule_partner) = if kind == "gap" { (positive_name, Some(negative_name)) } else { (name, partner) };
        let rule_name = net_rule_name(rule_net, kind);
        let old = checked_values(&text, kind, rule_net, rule_partner).map_err(CommandError::Refused)?;
        let edited = if reset {
            rule_text::remove(&text, &[rule_name.clone()])
        } else {
            let rule = make_rule(kind, rule_net, rule_partner, old, given.map(|(field, _)| field), given.map(|(_, value)| value));
            rule_text::put(&text, &rule_name, &rule)
        };
        check_board_rules_text(commit.design().pcb(), &edited, "board.set_net_rule").map_err(|error| CommandError::argument("text", error.to_string()))?;
        commit.set_drc_rules(Some(edited))?;
        changed = rules_file_name(commit);
    } else if !reset {
        let result = source_edit(commit, &before, kind, field, value)?;
        changed = result.0;
        nets_changed = result.1;
        note = result.2;
    } else {
        return Err(CommandError::bad_argument("where", "use net or source"));
    }
    let after = evaluate_commit(commit, code)?;
    let (wins, still) = if reset { (true, Vec::new()) } else { still(&board, &after, kind, field, value) };
    commit.output(json!({
        "net": name,
        "rule": kind,
        "changed": changed,
        "nets_changed": nets_changed,
        "wins": wins,
        "still": still,
        "note": note,
    }));
    Ok(())
}

fn before_answer_value(row: &NetRules, kind: &str, field: usize) -> Option<i32> {
    first_answer(row, kind).ok().and_then(|answer| field_value(answer, field))
}
