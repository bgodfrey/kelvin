use rune::Tx;
use serde_json::json;

use kelvin_engine::core::Call;
use kelvin_engine::geom::V2;
use kelvin_engine::pcb::layer::PcbLayerId;

use super::palette::form::{Form, current_document};
use crate::dialogs::pcb::paste_special::PASTE_SPECIAL;
use super::{State, View, tools};
use crate::shell::feedback::Kind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clip {
    Copy,
    CopyAt { at: V2, clear: bool },
    Cut,
    Paste,
    PasteSpecial,
    CopyAsText,
    SheetImage,
}

impl State {
    pub fn request_clipboard(&mut self, clip: Clip) {
        if clip == Clip::PasteSpecial && !matches!(self.ui.view, View::Board | View::Schematic) {
            return;
        }
        if matches!(self.ui.view, View::Board | View::Schematic | View::Footprint | View::Symbol) && (self.ui.view != View::Symbol || matches!(clip, Clip::Copy | Clip::Cut | Clip::Paste | Clip::CopyAsText)) {
            self.clipboard = Some(clip);
        }
    }

    pub fn take_clipboard(&mut self, tx: &mut Tx) -> bool {
        let Some(clip) = self.clipboard.take() else { return false };
        match clip {
            Clip::Copy => {
                self.copy_selection(tx, None);
            }
            Clip::CopyAt { at, clear } => {
                self.copy_selection(tx, Some(at));
                if clear {
                    self.set_selection(Default::default());
                }
            }
            Clip::Cut => {
                if self.copy_selection(tx, None) {
                    self.run(super::keymap::Action::Delete);
                }
            }
            Clip::CopyAsText => {
                if let Some(text) = self.selection_as_text().filter(|text| !text.is_empty()) {
                    tx.copy(text);
                }
            }
            Clip::SheetImage => self.copy_sheet_image(tx),
            Clip::PasteSpecial => tx.read_clipboard(|s: &mut State, content, _| s.open_paste_special(content.text(), content.image().map(|image| kelvin_engine::sch::items::base64_encode(image.png())))),
            Clip::Paste => tx.read_clipboard(|s: &mut State, content, _| s.paste_content(content.text(), content.image().map(|image| kelvin_engine::sch::items::base64_encode(image.png())))),
        }
        true
    }

    fn copy_selection(&mut self, tx: &mut Tx, reference: Option<V2>) -> bool {
        let Some(text) = self.selection_text_at(reference) else { return false };
        tx.copy(text);
        true
    }

    pub(super) fn selection_text_at(&mut self, reference: Option<V2>) -> Option<String> {
        if self.ui.view == View::Symbol {
            return self.symbol_items_text();
        }
        let ids: Vec<String> = self.shown_selection().iter().map(ToString::to_string).collect();
        if ids.is_empty() {
            return None;
        }
        let mut args = json!({ "ids": ids });
        if let Some(at) = reference {
            args["reference"] = json!([at.x, at.y]);
        }
        match self.engine.as_ref()?.query("clipboard.copy", &args) {
            Ok(result) => Some(result["text"].as_str().unwrap_or_default().to_owned()),
            Err(error) => {
                let words = self.command_error_words("clipboard.copy", &error);
                self.say(Kind::Refusal { near: None }, "Not done", words);
                None
            }
        }
    }

    pub(super) fn selection_as_text(&mut self) -> Option<String> {
        let mut args = json!({});
        let ids: Vec<String> = if self.ui.view == View::Symbol {
            let (library, symbol) = self.symbol_editor.open.as_deref().and_then(|lib_id| lib_id.split_once(':'))?;
            args["library"] = json!(library);
            args["symbol"] = json!(symbol);
            let shown = self.shown_selection();
            self.symbol_editor.parts.iter().filter(|part| part.field.is_none() && shown.contains(&part.id)).map(|part| part.id.to_string()).collect()
        } else {
            self.shown_selection().iter().map(ToString::to_string).collect()
        };
        if ids.is_empty() {
            return None;
        }
        args["ids"] = json!(ids);
        match self.engine.as_ref()?.query("clipboard.copy_as_text", &args) {
            Ok(result) => Some(result["text"].as_str().unwrap_or_default().to_owned()),
            Err(error) => {
                let words = self.command_error_words("clipboard.copy_as_text", &error);
                self.say(Kind::Refusal { near: None }, "Not done", words);
                None
            }
        }
    }

    pub(super) fn paste_text(&mut self, text: &str) {
        if self.tour_closed() {
            return;
        }
        self.paste_content(text, None);
    }

    pub(super) fn open_paste_special(&mut self, text: &str, image: Option<String>) {
        if text.is_empty() && image.is_none() {
            return;
        }
        self.paste_special = Some((text.to_owned(), image));
        self.ui.palette_open = true;
        if let Some(form) = Form::of_dialog(self, &PASTE_SPECIAL) {
            crate::dialogs::show(self, &PASTE_SPECIAL, form);
        }
    }

    pub(crate) fn paste_special_apply(&mut self, options: &serde_json::Value) {
        if let Some((text, image)) = self.paste_special.take() {
            self.paste_with(&text, image, Some(options));
        }
    }

    pub(super) fn paste_content(&mut self, text: &str, image: Option<String>) {
        self.paste_with(text, image, None);
    }

    fn paste_with(&mut self, text: &str, image: Option<String>, options: Option<&serde_json::Value>) {
        if text.is_empty() && image.is_none() {
            return;
        }
        if self.ui.view == View::Symbol {
            self.symbol_paste(text);
            return;
        }
        let footprint = self.ui.view == View::Footprint;
        let Some(document) = (if footprint { self.footprint_editor.open.clone() } else { current_document(self) }) else { return };
        let mut args = json!({ "document": document, "text": text });
        if let Some(options) = options.and_then(serde_json::Value::as_object) {
            for (name, value) in options {
                args[name] = value.clone();
            }
        }
        if let Some(image) = image.filter(|_| self.ui.view == View::Board) {
            args["image"] = json!(image);
        }
        if matches!(self.ui.view, View::Board | View::Footprint)
            && let Some(row) = self.doc.layer(self.doc.active_layer)
        {
            args["layer"] = json!(if footprint { PcbLayerId(i32::from(row.id.0)).name() } else { row.name.clone() });
        }
        let cells = self.ui.view == View::Board && !self.selected.is_empty() && self.engine.as_ref().and_then(|engine| engine.design().board.as_ref()).is_some_and(|(_, board)| self.selected.iter().all(|id| tools::cell_of(board, *id).is_some()));
        if cells {
            args["ids"] = json!(self.selected.iter().map(ToString::to_string).collect::<Vec<_>>());
        }
        let pointer = tools::pointer_snapped(self);
        if let Some(at) = pointer {
            let at = tools::board::mirror(self, at);
            let nm_per_iu = if self.ui.view == View::Schematic { 100 } else { 1 };
            args["at"] = json!([i64::from(at.x) * nm_per_iu, i64::from(at.y) * nm_per_iu]);
        }
        let call = Call { command: "clipboard.paste".into(), args };
        self.engine_send(call.clone(), super::engine_away::Preview::None, move |s| {
            let added: std::collections::HashSet<_> = std::mem::take(&mut s.last_added).into_iter().collect();
            if !added.is_empty() {
                s.set_selection(added);
                if let Some(at) = pointer.filter(|_| !cells) {
                    tools::carry_pasted(s, call, at);
                }
            }
        });
    }
}
