// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_footprint_checker.cpp (runChecks and the markers it adds, with the
// severities of the footprint editor's board).

use crate::core::ReadScope;
use serde_json::{Value, json};

use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::footprint_editor::checker::run_checks;

use super::super::args::{ArgDef, ArgKind, Args};
use super::super::commands::CommandDef;
use super::super::commit::Commit;
use super::super::design::{Design, DocId};
use super::super::queries::QueryDef;
use super::super::{CommandError, Engine};
use super::footprint_document;

pub(in super::super) const CHECK: QueryDef = QueryDef {
    name: "footprint.check",
    effects: &[],
    scope: ReadScope::Board,
    title: "Footprint checker",
    description: "Runs the footprint editor's checker on a library footprint: courtyard, footprint type, pads, \
                  shorting pads, net ties and clipped silk. Returns each marker with its code, title, severity, detail, \
                  the uuids of its items and its position in nanometres, in KiCad's order.",
    args: &[ArgDef::new("document", ArgKind::Text, "The footprint document, as Nickname:Name.").required()],
    run: check,
};

fn check(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let design = engine.design();
    let doc = footprint_document(design, args.text("document"))?;
    Ok(json!({ "document": design.library_footprint(doc).lib_id(), "markers": markers(design, doc) }))
}

fn markers(design: &Design, doc: DocId) -> Vec<Value> {
    let original = design.library_footprint(doc).on_disk.as_ref().map(|(_, saved)| saved);
    let severities = BoardDesignSettings::load(None, &crate::pcb::board::Board::default());
    run_checks(design.footprint(doc), original, &design.footprint_editor.settings)
        .into_iter()
        .map(|marker| {
            json!({
                "code": marker.code.settings_key(),
                "title": marker.code.title(),
                "severity": format!("{:?}", severities.severity(marker.code)).to_lowercase(),
                "detail": marker.detail,
                "items": marker.items,
                "descriptions": marker.descriptions,
                "position": [marker.position.x, marker.position.y],
            })
        })
        .collect()
}

pub(in super::super) const CHECKER: CommandDef = CommandDef {
    name: "footprint.checker",
    effects: &[],
    title: "Footprint checker",
    description: "Runs the footprint editor's checker on a library footprint as the Footprint Checker window does. The output                   report has one row for each marker with its severity, its message (title, detail and position in millimetres), its position in nanometres (at) and the ids of its items,                   and the library footprint does not change.",
    args: &[ArgDef::new("document", ArgKind::Text, "The footprint document, as Nickname:Name.").required()],
    kicad_actions: &["pcbnew.ModuleEditor.checkFootprint"],
    run: checker,
};

fn checker(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let design = commit.design();
    let doc = footprint_document(design, args.text("document"))?;
    let rows: Vec<Value> = markers(design, doc)
        .into_iter()
        .map(|marker| {
            let text = |key: &str| marker[key].as_str().unwrap_or_default().to_owned();
            let (x, y) = (marker["position"][0].as_i64().unwrap_or(0), marker["position"][1].as_i64().unwrap_or(0));
            let severity = match text("severity").as_str() {
                "error" => "error",
                "warning" => "warning",
                _ => "info",
            };
            let detail = text("detail");
            let message = format!("{}{} at {:.4}, {:.4} mm", text("title"), if detail.is_empty() { String::new() } else { format!(" ({detail})") }, x as f64 / 1e6, y as f64 / 1e6);
            json!({ "severity": severity, "message": message, "at": [x, y], "items": marker["items"], "descriptions": marker["descriptions"] })
        })
        .collect();
    commit.output(json!({ "report": rows }));
    Ok(())
}
