// Port of KiCad 10.0.8 pcbnew/dialogs/panel_setup_rules.cpp (TransferDataToWindow, TransferDataFromWindow, OnCompile).

use crate::core::ReadScope;
use std::path::Path;

use serde_json::{Value, json};

use crate::libeval::drc_rule::{Reporter, Severity};
use crate::libeval::drc_rules_parser::DrcRulesParser;
use crate::pcb::expr::{PcbExpr, PcbExprHost};

use super::super::args::{ArgDef, ArgKind, Args};
use super::super::commands::CommandDef;
use super::super::commit::Commit;
use super::super::queries::QueryDef;
use super::super::{CommandError, Engine};

fn convert_smart_quotes_and_dashes(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '\u{2018}' | '\u{2019}' => '\'',
            '\u{201C}' | '\u{201D}' => '"',
            '\u{2013}' | '\u{2014}' => '-',
            c => c,
        })
        .collect()
}

pub fn read_custom_rules(path: Option<&Path>) -> Value {
    let text = path.and_then(|path| std::fs::read(path).ok());
    custom_rules_page(text.as_deref().map(String::from_utf8_lossy).as_deref())
}

pub fn custom_rules_page(text: Option<&str>) -> Value {
    let Some(text) = text else {
        return json!({ "text": "(version 1)\n", "exists": false });
    };
    let mut out = String::new();
    let mut rest = text;
    while !rest.is_empty() {
        let end = rest.find(['\r', '\n']).unwrap_or(rest.len());
        out += &convert_smart_quotes_and_dashes(&rest[..end]);
        out.push('\n');
        rest = &rest[end..];
        rest = rest.strip_prefix("\r\n").or_else(|| rest.strip_prefix('\n')).or_else(|| rest.strip_prefix('\r')).unwrap_or(rest);
    }
    json!({ "text": out, "exists": true })
}

pub const CUSTOM_RULES: CommandDef = CommandDef {
    name: "custom_rules.set",
    effects: &[],
    title: "Set custom rules",
    description: "Replaces the text of the board's custom design rules file (.kicad_dru), as the Custom Rules page of \
                  Board Setup does. The text is the one that drc_rules.set changes: the save writes the file. The \
                  setup query with page custom_rules returns the text, and the query custom_rules.check reports its \
                  errors.",
    args: &[ArgDef::new("text", ArgKind::Text, "The rules text.").required()],
    kicad_actions: &[],
    run: custom_rules_set,
};

fn custom_rules_set(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    commit.set_drc_rules(Some(args.text("text").to_string()))
}

pub const CHECK_RULES: QueryDef = QueryDef {
    name: "custom_rules.check",
    effects: &[],
    scope: ReadScope::Any,
    title: "Check rule syntax",
    description: "Parses custom rules text as the Check rule syntax button of Board Setup does, and lists each message \
                  with its severity. A syntax error stops the parse and gives its line and offset.",
    args: &[ArgDef::new("text", ArgKind::Text, "The rules text.").required()],
    run: check_rules,
};

fn check_rules(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let reporter = Reporter::default();
    let host = PcbExprHost;
    let text = match engine.design().board.as_ref() {
        Some((path, board)) => {
            let mut board = crate::pcb::board::Board::clone(board);
            crate::pcb::text_vars::set_project_from(&mut board, path, engine.project.as_ref().map(|project| &project.file));
            crate::pcb::drc::engine::expand_rules_text(&board, args.text("text"))
        }
        None => args.text("text").to_owned(),
    };
    let mut parser = DrcRulesParser::<PcbExpr>::new(&text, "DRC rules", &host);
    let mut messages: Vec<Value> = Vec::new();
    let failure = parser.parse(Some(&reporter)).err();
    for (severity, message) in reporter.messages() {
        let severity = match severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
            _ => "info",
        };
        messages.push(json!({ "severity": severity, "message": message }));
    }
    if let Some(error) = failure {
        messages.push(json!({ "severity": "error", "message": format!("ERROR: {}", error.message), "line": error.line_number, "offset": error.offset }));
    }
    Ok(json!({ "messages": messages }))
}
