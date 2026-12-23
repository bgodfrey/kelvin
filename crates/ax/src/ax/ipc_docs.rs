pub(crate) mod python;

use kelvin_engine::ax::{Doc, DocArg, merged, needs};

const IPC_GUIDE: &str = include_str!("../../../../docs/ax/ipc.md");
const GAPS_START: &str = "<!-- pcbnew-gaps:start -->";
const GAPS_END: &str = "<!-- pcbnew-gaps:end -->";
const REQUESTS_START: &str = "<!-- ipc-requests:start -->";
const REQUESTS_END: &str = "<!-- ipc-requests:end -->";
const PLUGIN_ROWS: usize = 5;

type Field = (&'static str, &'static str, &'static str, &'static str);

const HEADER: Field = ("header", "ItemHeader", "required", "Names the open board.");

const MESSAGES: [(&str, &str, &[Field]); 12] = [
    (
        "ipc.command.KelvinCommand",
        "IPC API message that runs one engine edit command. It is kiapi.board.commands.KelvinCommand and answers Empty. It applies at once as its own undo step, also while a commit is open. In the pcbnew package SaveBoard and FOOTPRINT.GetField send it.",
        &[HEADER, ("name", "text", "required", "The edit command."), ("arguments", "text", "required", "Its arguments, a JSON object. Lengths in nanometres.")],
    ),
    (
        "ipc.query.KelvinQuery",
        "IPC API message that reads one value of the pcbnew query set. It is kiapi.board.commands.KelvinQuery and answers JSON text (connectivity, geometry, net classes, libraries). It is not the engine query list, and an unknown name is AS_BAD_REQUEST.",
        &[HEADER, ("name", "text", "required", "The query of the pcbnew set."), ("arguments", "text", "required", "A JSON object. Lengths in nanometres.")],
    ),
    (
        "ipc.zone_fill.KelvinFillZones",
        "IPC API message that fills only the listed zones. It is kiapi.board.commands.KelvinFillZones and runs the engine operation `zone.fill_selected`. It answers Empty and applies at once, also while a commit is open. RefillZones with a zone list is AS_UNIMPLEMENTED. ZONE_FILLER.Fill sends it.",
        &[HEADER, ("zones", "KIID[]", "required", "The zones to fill.")],
    ),
    (
        "ipc.items_move.KelvinMoveItems",
        "IPC API message that moves top-level board items by a vector. It is kiapi.board.commands.KelvinMoveItems, answers KelvinMoveItemsResponse with a status for each id, and joins an open commit. BOARD_ITEM.Move and FOOTPRINT.SetPosition send it.",
        &[HEADER, ("items", "KIID[]", "required", "Items of the board."), ("delta", "Vector2", "required", "The move in nanometres.")],
    ),
    (
        "ipc.items_rotate.KelvinRotateItems",
        "IPC API message that turns items or sets footprint orientation. It is kiapi.board.commands.KelvinRotateItems, answers KelvinMoveItemsResponse and joins an open commit. BOARD_ITEM.Rotate and FOOTPRINT.SetOrientationDegrees send it.",
        &[
            HEADER,
            ("items", "KIID[]", "required", "Items of the board."),
            ("center", "Vector2", "optional", "The centre of the turn, needed unless set_orientation is true."),
            ("angle", "Angle", "required", "The turn, or the new orientation."),
            ("set_orientation", "bool", "optional", "True sets the orientation of footprints."),
        ],
    ),
    (
        "ipc.item_settings.KelvinSetItemSettings",
        "IPC API message for text box and dimension settings. It is kiapi.board.commands.KelvinSetItemSettings and answers Empty. The item messages lack these fields. The next CreateItems or UpdateItems that names the item applies them.",
        &[
            HEADER,
            ("item", "KIID", "required", "The item."),
            ("text_box", "KelvinTextBoxSettings", "optional", "Border, its width and the margins."),
            ("dimension_units", "DimensionUnit", "optional", "The unit of a dimension in automatic mode."),
        ],
    ),
    (
        "ipc.merge_primitives.KelvinMergePrimitives",
        "IPC API message that reads the merged polygon of a custom pad. It is kiapi.board.commands.KelvinMergePrimitives and answers KelvinMergePrimitivesResponse in pad coordinates. No pcbnew method sends it.",
        &[HEADER, ("pad", "KIID", "required", "The pad."), ("layer", "BoardLayer", "required", "The copper layer."), ("error_outside", "bool", "optional", "Put the arc approximation outside.")],
    ),
    (
        "ipc.arc_centers.KelvinGetArcCenters",
        "IPC API message that reads the stored centre of every arc shape. It is kiapi.board.commands.KelvinGetArcCenters and answers KelvinArcCentersResponse, footprint arcs included. The pcbnew arc reads send it.",
        &[HEADER],
    ),
    (
        "ipc.specctra_export.KelvinExportSpecctraDsn",
        "IPC API message that returns the Specctra DSN text of the board. It is kiapi.board.commands.KelvinExportSpecctraDsn and runs the engine operation `board.export_specctra_dsn`. The client writes the file. ExportSpecctraDSN sends it.",
        &[HEADER, ("path", "text", "required", "The PCB name written inside the text.")],
    ),
    (
        "ipc.specctra_import.KelvinImportSpecctraSession",
        "IPC API message that imports a routed Specctra session. It is kiapi.board.commands.KelvinImportSpecctraSession and runs the engine operation `board.import_specctra_session`. It answers Empty and applies at once, also while a commit is open. ImportSpecctraSES sends it.",
        &[HEADER, ("text", "text", "required", "The session file text.")],
    ),
    (
        "ipc.checked_save.KelvinCheckedSave",
        "IPC API message that saves only when the host's save check passes. Use pcbnew.KelvinCheckedSave(board) or kiapi.board.commands.KelvinCheckedSave. Success returns Empty. A hold returns AS_BAD_REQUEST with the blocking checks. A server with no gate answers AS_UNIMPLEMENTED. SaveDocument skips these checks.",
        &[
            ("document", "DocumentSpecifier", "required", "The open board."),
            ("expected_rules", "text", "optional", "JSON array of exact reviewed rule changes with path, before and after. A mismatch holds the save."),
            ("refill", "boolean", "optional", "Update stale filled pours in the open board before checking. This undo step remains if saving is blocked."),
        ],
    ),
    (
        "ipc.optimize_tracks.KelvinOptimizeTracks",
        "IPC API message that straightens and shortens routed lines. It is kiapi.board.commands.KelvinOptimizeTracks and runs the engine operation `board.optimize_tracks`. It answers KelvinOptimizeTracksResponse with the lines considered, optimized and skipped and the ids changed and removed, and applies at once as its own undo step, also while a commit is open. Differential pairs, lines with arcs and locked lines stay.",
        &[
            HEADER,
            ("items", "KIID[]", "optional", "Tracks or arcs whose lines to optimize. Not together with nets."),
            ("nets", "text[]", "optional", "Optimize the tracks of these nets. Neither items nor nets means the whole board."),
            ("effort", "text", "optional", "low, medium or full; empty means medium."),
            ("remove_loops", "bool", "optional", "Also remove other lines of the same net between the same two joints."),
        ],
    ),
];

const NOTES: [(&str, &str); 3] = [
    (
        "ipc.unhandled.UpdateBoardStackup",
        "IPC API request with no handler; it answers AS_UNHANDLED. kiapi.board.commands.UpdateBoardStackup has no handler in KiCad 10.0.8 either. Send KelvinCommand with `board_stackup.set` or `board_stackup.apply_preset` instead.",
    ),
    (
        "ipc.unhandled.RefreshEditor",
        "IPC API request with no handler; it answers AS_UNHANDLED. kiapi.common.commands.RefreshEditor has no handler in KiCad 10.0.8 either. Nothing needs to be sent, because the Kelvin app redraws after each change.",
    ),
    (
        "ipc.headless",
        "IPC API on a headless server, what editor-only requests answer. `kelvin api serve` has no editor, so RunAction and InteractiveMoveItems answer AS_UNIMPLEMENTED, as does RefillZones with a zone list. Selection, visible layers, active layer and appearance stay in server memory. SaveDocument writes the board file.",
    ),
];

fn table(start: &str, end: &str) -> impl Iterator<Item = Vec<&'static str>> {
    let body = IPC_GUIDE.split_once(start).and_then(|(_, rest)| rest.split_once(end)).map_or("", |(body, _)| body);
    body.lines().filter(|line| line.starts_with("| `")).map(|line| line.trim_matches('|').split('|').map(str::trim).collect())
}

fn gaps() -> String {
    let rows = table(GAPS_START, GAPS_END).map(|cells| format!("{} {}", cells[0].trim_matches('`'), cells[1].trim_matches('`')));
    format!("IPC API Python package pcbnew: these methods raise NotImplementedError in Kelvin. {}.", rows.collect::<Vec<_>>().join("; "))
}

fn doc(name: &str, about: String, args: Vec<DocArg>) -> Doc {
    Doc { name: name.to_owned(), via: "ipc", about, args }
}

fn request(cells: Vec<&str>) -> Doc {
    let [request, does, documents, headless, writes, _, equivalent] = cells[..] else { unreachable!("a row of the request table has seven cells: {cells:?}") };
    let Some((package, name)) = request.trim_matches('`').split_once('.') else { unreachable!("a request is package.Name: {request}") };
    let equivalent = if equivalent == "none" { String::new() } else { format!("Agent equivalent {equivalent}. ") };
    doc(
        &format!("ipc.request.{name}"),
        format!("{equivalent}{does}. IPC API request kiapi.{package}.commands.{name} of a plugin. Documents: {documents}. kelvin api serve: {headless}. Writes: {writes}."),
        Vec::new(),
    )
}

pub fn docs() -> Vec<Doc> {
    let arg = |&(name, kind, need, about): &Field| DocArg { name: name.to_owned(), kind: kind.to_owned(), need, about: about.to_owned() };
    let messages = MESSAGES.iter().map(|(name, about, fields)| doc(name, (*about).to_owned(), fields.iter().map(arg).collect()));
    let notes = NOTES.iter().map(|(name, about)| doc(name, (*about).to_owned(), Vec::new()));
    let requests = table(REQUESTS_START, REQUESTS_END).map(request);
    messages.chain(notes).chain(std::iter::once(doc("ipc.pcbnew_gaps", gaps(), Vec::new()))).chain(requests).chain(python::docs()).collect()
}

fn names_the_ipc_api(words: &[String]) -> bool {
    words.iter().enumerate().any(|(at, word)| {
        let standard = || words.get(at + 1).is_some_and(|next| next == "d" || next == "class" || next == "netlist" || next.starts_with(|c: char| c.is_ascii_digit()) || next.starts_with("d3"));
        word == "pcbnew" || word == "kiapi" || word.starts_with("kiapi.") || (word == "ipc" && !standard())
    })
}

pub(super) fn beside<'d>(docs: &'d [Doc], query: &str, common: Vec<&'d Doc>) -> Vec<&'d Doc> {
    let rows: Vec<&Doc> = docs.iter().filter(|doc| matches!(doc.via, "ipc" | "python")).collect();
    let said: Vec<&str> = query.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '.')).map(|word| word.trim_matches('.')).filter(|word| !word.is_empty()).collect();
    let words: Vec<String> = said.iter().map(|word| word.to_lowercase()).collect();
    let called = |doc: &&Doc| {
        doc.name.rsplit_once('.').is_some_and(|(_, name)| name.chars().filter(|c| c.is_uppercase()).count() > 1 && said.iter().any(|word| word.rsplit('.').next() == Some(name)))
    };
    let mut hits: Vec<&Doc> = rows.iter().copied().filter(called).collect();
    let lower = query.to_lowercase();
    let first = !hits.is_empty() || names_the_ipc_api(&words) || lower.contains("from a plugin") || lower.contains("action plugin");
    if !first && !words.iter().any(|word| word == "python") {
        return common;
    }
    hits.extend(merged(&needs(&rows, query, |_, _| true)));
    let mut seen = std::collections::HashSet::new();
    hits.retain(|doc| seen.insert(doc.name.as_str()));
    hits.truncate(PLUGIN_ROWS);
    let (leading, trailing) = if first { (hits, common) } else { (common, hits) };
    (0..leading.len().max(trailing.len())).flat_map(|at| [leading.get(at), trailing.get(at)]).flatten().copied().collect()
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    

    
    use super::docs;

    const HANDLERS: &str = include_str!("../../../api/src/pcb/mod.rs");
    const SCHEMA: &str = include_str!("../../../api/proto/board/board_commands.proto");

    fn schema_fields(message: &str) -> Vec<String> {
        let mut lines = SCHEMA.lines().skip_while(|line| line.trim_end() != format!("message {message}"));
        assert!(lines.next().is_some(), "{message} is not in the schema");
        lines
            .take_while(|line| !line.starts_with('}'))
            .filter_map(|line| line.trim().split_once(" = "))
            .filter_map(|(declaration, _)| declaration.split_whitespace().last().map(str::to_owned))
            .collect()
    }

    #[test]
    fn contract_each_handled_kelvin_message_has_a_doc_with_the_fields_of_the_schema() {
        let handled: BTreeSet<&str> = HANDLERS.split("\"kiapi.board.commands.").skip(1).filter_map(|rest| rest.split_once('"')).map(|(name, _)| name).filter(|name| name.starts_with("Kelvin")).collect();
        let documented: BTreeMap<String, Vec<String>> = docs()
            .into_iter()
            .filter(|doc| doc.name.starts_with("ipc."))
            .filter_map(|doc| doc.name.rsplit_once('.').filter(|(_, name)| name.starts_with("Kelvin")).map(|(_, name)| (name.to_owned(), doc.args.iter().map(|arg| arg.name.clone()).collect())))
            .collect();
        assert_eq!(documented.keys().map(String::as_str).collect::<BTreeSet<_>>(), handled);
        for (message, fields) in &documented {
            assert_eq!(fields, &schema_fields(message), "{message}");
        }
    }

    #[test]
    fn contract_each_operation_that_the_ipc_docs_name_exists() {
        let known: BTreeSet<String> = crate::codemode::docs().into_iter().map(|doc| doc.name).collect();
        let named: BTreeSet<String> = docs()
            .iter()
            .flat_map(|doc| doc.about.split('`').skip(1).step_by(2))
            .filter(|name| !name.contains(' '))
            .map(str::to_owned)
            .collect();
        assert!(named.contains("board.set_origin"), "{named:?}");
        assert!(named.is_subset(&known), "{:?}", named.difference(&known).collect::<Vec<_>>());
    }

}
