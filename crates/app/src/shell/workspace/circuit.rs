use kelvin_engine::core::{Call, DocId};
use serde_json::{Value, json};

use super::super::{SCH_IU_NM, SHEET, State, View};
use crate::shell::feedback::Kind;

pub struct Clip {
    pub project: String,
    pub schematic: String,
    pub board: String,
}

fn sheet_document(s: &State) -> Option<(String, String)> {
    let design = s.engine.as_ref()?.design();
    let (sheets, schematic) = (s.sheets.as_ref()?, design.schematic.as_ref()?);
    let screen = sheets.screen(schematic);
    let index = schematic.screens.iter().position(|loaded| std::ptr::eq(&*loaded.screen, screen))?;
    Some((design.name(DocId::Screen(index)), sheets.entries[sheets.current].page.clone()))
}

fn schematic_selection(s: &State) -> Vec<String> {
    let Some(sheets) = s.sheets.as_ref() else { return Vec::new() };
    let on_sheet = |id: &kelvin_engine::kiid::Kiid| sheets.items.iter().any(|item| item.uuid == *id);
    s.selected.iter().filter(|id| on_sheet(id)).map(ToString::to_string).collect()
}

fn left_out(answer: &Value, why: &str) -> String {
    match answer["left_out"].as_u64().unwrap_or(0) {
        0 => String::new(),
        count => format!(" {count} more left behind: {why}."),
    }
}

fn named(references: &[String]) -> String {
    match references {
        [] => String::new(),
        [one] => one.clone(),
        [first, .., last] if references.len() > 4 => format!("{first} … {last}"),
        many => many.join(", "),
    }
}

pub fn copy(s: &mut State) {
    let ids = schematic_selection(s);
    if ids.is_empty() {
        s.say(Kind::Refusal { near: None }, "Nothing to copy", "Select the symbols and wires of a circuit on the open sheet of the schematic.");
        return;
    }
    let page = sheet_document(s).map(|(_, page)| page);
    let Some(engine) = s.engine.as_ref() else { return };
    let answer = engine.query("circuit.copy", &json!({ "ids": ids, "page": page }));
    let answer = match answer {
        Ok(answer) => answer,
        Err(error) => {
            let words = s.command_error_words("circuit.copy", &error);
            s.say(Kind::Refusal { near: None }, "Not copied", words);
            return;
        }
    };
    let text = |key: &str| answer[key].as_str().unwrap_or_default().to_owned();
    let references: Vec<String> = answer["references"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect();
    let tracks = answer["tracks"].as_u64().unwrap_or(0);
    let what = if references.is_empty() { "Wires and labels only, no parts on this sheet.".to_owned() } else { format!("{}, {tracks} tracks and vias.{}", named(&references), left_out(&answer, "they reach other parts")) };
    let detail = format!("{what} Paste it in another project tab.");
    s.workspace.circuit = Some(Clip { project: s.doc.project.clone(), schematic: text("schematic"), board: text("board") });
    s.say(Kind::Info, "Circuit copied", detail);
}

pub fn paste(s: &mut State) {
    if s.workspace.circuit.is_none() {
        s.say(Kind::Refusal { near: None }, "No circuit to paste", "Copy a circuit with Copy circuit first.");
        return;
    }
    let (Some(_), Some((document, page))) = (s.pcb.as_ref(), sheet_document(s)) else {
        s.say(Kind::Refusal { near: None }, "Not pasted", "Paste a circuit into a project that has a schematic and a board.");
        return;
    };
    let canvas = &s.canvases[SHEET];
    let [width, height] = canvas.viewport();
    let [centre_x, centre_y] = canvas.world_at([width / 3.0, height / 3.0]);
    let at = [centre_x.round() as i64 * i64::from(SCH_IU_NM), centre_y.round() as i64 * i64::from(SCH_IU_NM)];
    let options = super::sync::options(s);
    let Some(clip) = s.workspace.circuit.as_ref() else { return };
    let args = json!({ "document": document, "page": page, "schematic": clip.schematic, "board": clip.board, "at": at, "options": options });
    let from = clip.project.clone();
    match s.engine_apply(Call { command: "circuit.paste".into(), args }) {
        Ok(Some(_)) => {}
        Ok(None) => return,
        Err(error) if error.to_lowercase().contains("waits for") => {
            s.say(Kind::Refusal { near: None }, "Update the board first", "This board waits for updates from its schematic. Run Update PCB from Schematic, then paste again, so that the paste changes only the pasted circuit.");
            return;
        }
        Err(error) => {
            s.say(Kind::Refusal { near: None }, "Not pasted", error);
            return;
        }
    }
    let output = std::mem::take(&mut s.last_output);
    let added: std::collections::HashSet<_> = std::mem::take(&mut s.last_added).into_iter().collect();
    s.set_selection(added);
    let left = left_out(&output, "their pads have other nets here");
    let summary = output["connection_summary"].as_str().filter(|summary| !summary.is_empty());
    if summary.is_some() || !left.is_empty() {
        let title = if summary.is_some() { "Pasted wires joined this sheet's wires" } else { "Circuit pasted" };
        s.say(Kind::HiddenEdit { undo: true }, title, format!("From {from}.{left} {}", summary.unwrap_or_default()));
    }
    if s.ui.view == View::Board {
        s.zoom_to_selection(false);
    }
}
