use crate::core::ReadScope;
use serde_json::{Value, json};

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::queries::QueryDef;
use super::{CommandError, Engine};
use crate::pcb::drc::rule_editor::check_board_rules_text;
use crate::libeval::units::EdaUnits;

use super::checks::DrcInput;

pub(super) const DRC_RULES_SET: CommandDef = CommandDef {
    name: "drc_rules.set",
    effects: &[],
    title: "Edit design rules",
    description: "Replaces the text of the board's custom design rules file (<board>.kicad_dru beside the board), as \
                  the DRC rule editor writes it. The text must parse as KiCad design rules. Save writes the file.",
    args: &[ArgDef::new("text", ArgKind::Text, "The whole rules file, starting with (version 1).").required()],
    kicad_actions: &["pcbnew.DRETool.drcRuleEditor"],
    run: drc_rules_set,
};

pub(super) const DRC_RULE_MATCHES: QueryDef = QueryDef {
    name: "drc_rules.matches",
    effects: &[],
    scope: ReadScope::Board,
    title: "Items that a design rule matches",
    description: "The board items that one custom design rule matches, as the DRC rule editor's Show Matches lists \
                  them: for each constraint of the rule, the items of the kind that the constraint tests, and every \
                  pair of items when the condition names B. Groups, tuning patterns and net info are left out. The \
                  rules come from `text` (a whole rules file, for a draft that is not saved) or from the open \
                  design rules file.",
    args: &[
        ArgDef::new("index", ArgKind::Integer, "The rule's place among the rules of the text, from 0.").required(),
        ArgDef::new("text", ArgKind::Text, "The rules file text; the open design rules file when it is not given."),
        ArgDef::new("units", ArgKind::Text, "Units of the item descriptions: mm, in or mils.").values(&["mm", "in", "mils"]).default("\"mm\""),
    ],
    run: drc_rule_matches,
};

pub(super) const DRC_RULES: QueryDef = QueryDef {
    name: "drc_rules",
    effects: &[],
    scope: ReadScope::Board,
    title: "Design rules file",
    description: "The board's custom design rules file: its name, whether it exists, whether a change is not saved \
                  yet, and its text (empty when there is no file).",
    args: &[],
    run: drc_rules,
};

fn drc_rules_set(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let text = args.text("text");
    check_board_rules_text(commit.design().pcb(), text, "drc_rules.set").map_err(|error| CommandError::argument("text", error.to_string()))?;
    commit.set_drc_rules(Some(text.to_string()))
}

fn drc_rule_matches(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let units = match args.text("units") {
        "mils" => EdaUnits::Mils,
        "in" => EdaUnits::Inch,
        _ => EdaUnits::Mm,
    };
    let index = usize::try_from(args.int("index")).map_err(|_| CommandError::bad_argument("index", "a rule's place is not negative"))?;
    let (name, items) = DrcInput::new(engine)?.matching_items(args.opt_text("text"), index, units)?;
    Ok(json!({
        "rule": name,
        "count": items.len(),
        "items": items.into_iter().map(|(id, description)| json!({ "id": id, "description": description })).collect::<Vec<_>>(),
    }))
}

fn drc_rules(engine: &Engine, _: &Args) -> Result<Value, CommandError> {
    let design = engine.design();
    let Some(file) = design.drc_rules_file() else {
        return Err(CommandError::Refused("the design has no board, so it has no design rules file".to_string()));
    };
    Ok(json!({
        "file": file.file_name().map(|name| name.to_string_lossy().into_owned()),
        "exists": design.drc_rules.is_some(),
        "modified": engine.drc_rules_modified(),
        "text": design.drc_rules.clone().unwrap_or_default(),
    }))
}
