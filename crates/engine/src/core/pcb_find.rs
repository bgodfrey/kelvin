// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_find.cpp (DIALOG_FIND::search, the refresh of the list of hits) as the query
// the command `board.find` (it changes nothing; the output holds the hits): footprint reference designators, values, texts and fields, board texts, zone names and net names, in
// KiCad's order. The DRC markers are not searched: the engine does not keep them.

use serde_json::json;

use crate::font::strings::unescape_string;
use crate::pcb::board::Board;
use crate::pcb::item::Drawing;
use crate::pcb::text::Field;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::sch_find::text_matches;
use super::CommandError;

pub(super) const BOARD_FIND: CommandDef = CommandDef {
    name: "board.find",
    effects: &[],
    title: "Find",
    description: "Lists the hits of a text search on the board in the order of KiCad's Find dialog: for each footprint, one \
                  hit when its reference designator, its value, one of its texts or one of its fields matches, then the \
                  texts of the board, then the zone names, then the messages of the DRC markers, then the net names. A hidden field \
                  matches only with search_all_fields. Each hit has its kind (footprint, text, zone, marker or net), its id \
                  (net: the net code) and the text that matched; a marker hit also has its position.",
    args: &[
        ArgDef::new("find", ArgKind::Text, "The text to find.").required(),
        ArgDef::new("mode", ArgKind::Text, "How the text matches: anywhere, as a whole word, or as a wildcard pattern of the whole text with * and ?.")
            .values(&["plain", "whole_word", "wildcard"])
            .default("\"plain\""),
        ArgDef::new("match_case", ArgKind::Bool, "Match upper and lower case exactly.").default("false"),
        ArgDef::new("search_all_fields", ArgKind::Bool, "Also search hidden fields.").default("false"),
        ArgDef::new("references", ArgKind::Bool, "Search the reference designators of the footprints.").default("true"),
        ArgDef::new("values", ArgKind::Bool, "Search the values of the footprints.").default("true"),
        ArgDef::new("texts", ArgKind::Bool, "Search the other texts: footprint texts and fields, board texts and zone names.").default("true"),
        ArgDef::new("markers", ArgKind::Bool, "Search the messages of the DRC markers of the board.").default("true"),
        ArgDef::new("nets", ArgKind::Bool, "Search the net names.").default("true"),
    ],
    kicad_actions: &["common.Interactive.find"],
    run: find,
};

struct Search<'a> {
    find: &'a str,
    mode: &'a str,
    match_case: bool,
    all_fields: bool,
}

impl Search<'_> {
    fn matches(&self, text: &str) -> bool {
        text_matches(text, self.find, self.match_case, self.mode)
    }

    fn field(&self, field: &Field) -> Option<String> {
        if !field.text.base.visible && !self.all_fields {
            return None;
        }
        let text = unescape_string(&field.text.base.text);
        self.matches(&text).then_some(text)
    }
}

fn find(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let design = commit.design();
    design.open_board()?;
    let find = args.text("find");
    if find.is_empty() {
        return Err(CommandError::argument("find", "the text to find is empty".to_string()));
    }
    let search = Search { find, mode: args.text("mode"), match_case: args.bool("match_case"), all_fields: args.bool("search_all_fields") };
    let board: &Board = design.pcb();
    let (references, values, texts) = (args.bool("references"), args.bool("values"), args.bool("texts"));
    let mut hits = Vec::new();
    let hit = |kind: &str, id: String, text: String| json!({ "kind": kind, "id": id, "text": text });
    if references || values || texts {
        for footprint in &board.footprints {
            let mut found = None;
            if references {
                found = footprint.fields.iter().find(|field| field.id == crate::pcb::text::FieldId::Reference).and_then(|field| search.field(field));
            }
            if found.is_none() && values {
                found = footprint.fields.iter().find(|field| field.id == crate::pcb::text::FieldId::Value).and_then(|field| search.field(field));
            }
            if found.is_none() && texts {
                found = footprint
                    .drawings
                    .iter()
                    .find_map(|drawing| match drawing {
                        Drawing::Text(text) => Some(unescape_string(&text.base.text)).filter(|shown| search.matches(shown)),
                        _ => None,
                    })
                    .or_else(|| footprint.fields.iter().find_map(|field| search.field(field)));
            }
            if let Some(text) = found {
                hits.push(hit("footprint", footprint.uuid.to_string(), text));
            }
        }
        if texts {
            for drawing in &board.drawings {
                if let Drawing::Text(text) = drawing {
                    let shown = unescape_string(&text.base.text);
                    if search.matches(&shown) {
                        hits.push(hit("text", text.uuid.to_string(), shown));
                    }
                }
            }
            for zone in &board.zones {
                if search.matches(&zone.name) {
                    hits.push(hit("zone", zone.uuid.to_string(), zone.name.clone()));
                }
            }
        }
    }
    if args.bool("markers") {
        for marker in &board.markers {
            if search.matches(&marker.message) {
                hits.push(json!({ "kind": "marker", "id": marker.uuid.to_string(), "text": marker.message, "position": [marker.position.x, marker.position.y] }));
            }
        }
    }
    if args.bool("nets") {
        for (code, name) in board.nets.iter().enumerate() {
            if search.matches(name) {
                hits.push(hit("net", code.to_string(), name.clone()));
            }
        }
    }
    commit.output(json!({ "hits": hits }));
    Ok(())
}

pub(super) const FIND_FOOTPRINT: CommandDef = CommandDef {
    name: "board.find_footprint",
    effects: &[],
    title: "Find footprint",
    description: "Finds a footprint by its reference designator, ignoring case and the spaces around it, as KiCad's Get and \
                  Move Footprint dialog does. The output gives the id and the reference of the footprint. A reference that \
                  no footprint has is refused. The board does not change.",
    args: &[ArgDef::new("reference", ArgKind::Text, "The reference designator, such as R1.").required()],
    kicad_actions: &["pcbnew.InteractiveEdit.FindMove"],
    run: find_footprint,
};

fn find_footprint(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let wanted = args.text("reference").trim().to_lowercase();
    let footprint = commit
        .design()
        .pcb()
        .footprints
        .iter()
        .find(|footprint| !wanted.is_empty() && footprint.reference().to_lowercase() == wanted)
        .ok_or_else(|| CommandError::argument("reference", format!("The board has no footprint '{}'.", args.text("reference").trim())))?;
    let found = json!({ "id": footprint.uuid.to_string(), "reference": footprint.reference() });
    commit.output(found);
    Ok(())
}
