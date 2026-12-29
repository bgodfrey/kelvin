use kelvin_engine::core::Call;
use kelvin_engine::kiid::Kiid;
use serde_json::{Value, json};

use crate::shell::State;
use crate::shell::feedback::Kind;

impl State {
    pub fn symbol_drawing_locked(&self) -> Option<String> {
        let editor = &self.symbol_editor;
        let name = editor.open.as_deref()?.split_once(':')?.1;
        (!editor.parent.is_empty()).then(|| format!("{name} derives from {}; its drawing is the parent's. Edit {} or flatten {name} first.", editor.parent, editor.parent))
    }

    pub fn synced_pins_on(&self) -> bool {
        let editor = &self.symbol_editor;
        editor.units > 1 && !editor.units_locked && editor.synced_pins.unwrap_or(editor.parent.is_empty())
    }

    pub(super) fn symbol_args(&self, command: &str, mut args: Value) -> Option<Value> {
        let (library, symbol) = self.symbol_editor.open.as_deref()?.split_once(':')?;
        args["library"] = json!(library);
        args["symbol"] = json!(symbol);
        if self.symbol_editor.synced_pins.is_some() && matches!(command, "lib_pin.add" | "lib_pin.set" | "lib_pin.repeat" | "lib_item.delete") {
            args["synchronized"] = json!(self.synced_pins_on());
        }
        Some(args)
    }

    pub fn symbol_call(&mut self, command: &str, args: Value) -> bool {
        let Some(args) = self.symbol_args(command, args) else { return false };
        match self.apply_symbol_call(command, args) {
            Ok(()) => true,
            Err(reason) => {
                self.say(Kind::Refusal { near: None }, "Not done", reason);
                false
            }
        }
    }

    pub fn symbol_parts_call(&self, command: &str, ids: &[Kiid], extra: Value) -> Option<Call> {
        let (library, symbol) = self.symbol_editor.open.as_deref()?.split_once(':')?;
        let mut args = self.symbol_parts_args(ids, extra)?;
        args["library"] = json!(library);
        args["symbol"] = json!(symbol);
        Some(Call { command: command.to_owned(), args })
    }

    fn symbol_parts_args(&self, ids: &[Kiid], mut extra: Value) -> Option<Value> {
        let parts = &self.symbol_editor.parts;
        let picked = || ids.iter().filter_map(|id| parts.iter().find(|p| p.id == *id));
        let items: Vec<String> = picked().filter(|p| p.field.is_none()).map(|p| p.id.to_string()).collect();
        let fields: Vec<&str> = picked().filter_map(|p| p.field.as_deref()).collect();
        if items.is_empty() && fields.is_empty() {
            return None;
        }
        if !items.is_empty() {
            extra["ids"] = json!(items);
        }
        extra["fields"] = json!(fields);
        Some(extra)
    }

    pub fn symbol_edit_parts(&mut self, command: &str, ids: &[Kiid], extra: Value) -> bool {
        let Some(args) = self.symbol_parts_args(ids, extra) else { return false };
        self.symbol_call(command, args)
    }

    pub fn symbol_edit_selection(&mut self, command: &str, extra: Value) -> bool {
        let ids = self.shown_selection();
        self.symbol_edit_parts(command, &ids, extra)
    }

    fn symbol_item_ids(&self) -> Vec<String> {
        let shown = self.shown_selection();
        self.symbol_editor.parts.iter().filter(|part| part.field.is_none() && shown.contains(&part.id)).map(|part| part.id.to_string()).collect()
    }

    pub fn symbol_items_text(&mut self) -> Option<String> {
        let (library, symbol) = self.symbol_editor.open.as_deref().and_then(|lib_id| lib_id.split_once(':')).map(|(a, b)| (a.to_owned(), b.to_owned()))?;
        let ids = self.symbol_item_ids();
        if ids.is_empty() {
            return None;
        }
        match self.engine.as_ref()?.query("lib_item.copy", &json!({ "library": library, "symbol": symbol, "ids": ids })) {
            Ok(result) => Some(result["text"].as_str().unwrap_or_default().to_owned()),
            Err(error) => {
                let words = self.command_error_words("lib_item.copy", &error);
                self.say(Kind::Refusal { near: None }, "Not done", words);
                None
            }
        }
    }

    pub fn symbol_placed(&mut self, call: kelvin_engine::core::Call) {
        let nm = |axis: usize| call.args["at"][axis].as_i64().and_then(|v| i32::try_from(v / 100).ok()).unwrap_or(0);
        let at = kelvin_engine::geom::V2::new(nm(0), nm(1));
        let before: std::collections::HashSet<Kiid> = self.symbol_editor.parts.iter().map(|part| part.id).collect();
        if !self.symbol_call(&call.command, call.args.clone()) {
            return;
        }
        let added: std::collections::HashSet<Kiid> = self.symbol_editor.parts.iter().map(|part| part.id).filter(|id| !before.contains(id)).collect();
        if !added.is_empty() {
            self.set_selection(added);
            crate::shell::tools::carry_symbol_item(self, call, at);
        }
    }

    fn symbol_parts_added(&mut self, command: &str, args: Value) {
        let before: std::collections::HashSet<Kiid> = self.symbol_editor.parts.iter().map(|part| part.id).collect();
        if !self.symbol_call(command, args) {
            return;
        }
        let added: std::collections::HashSet<Kiid> = self.symbol_editor.parts.iter().map(|part| part.id).filter(|id| !before.contains(id)).collect();
        if !added.is_empty() {
            self.set_selection(added);
            crate::shell::tools::start_move(self);
        }
    }

    pub fn symbol_paste(&mut self, text: &str) {
        let (unit, body_style) = (self.symbol_editor.unit, self.symbol_editor.body_style);
        self.symbol_parts_added("lib_item.paste", json!({ "text": text, "unit": unit, "body_style": body_style }));
    }

    pub fn symbol_duplicate(&mut self) {
        let ids = self.symbol_item_ids();
        if !ids.is_empty() {
            self.symbol_parts_added("lib_item.duplicate", json!({ "ids": ids }));
        }
    }

    pub fn symbol_created(&mut self, args: Value) {
        let (library, name) = (args["library"].as_str().unwrap_or_default().to_owned(), args["name"].as_str().unwrap_or_default().replace(' ', "_"));
        if let Err(reason) = self.apply_symbol_call("lib_symbol.create", args) {
            return self.say(Kind::Refusal { near: None }, "New Symbol", reason);
        }
        self.symbol_rows();
        self.open_library_symbol(format!("{library}:{name}"), true);
    }

    pub fn symbol_repeat_pin(&mut self) {
        let Some(source) = self.symbol_editor.last_pin else {
            self.say(Kind::Refusal { near: None }, "Repeat Last Item", "Place a pin first.");
            return;
        };
        let copy = Kiid::random();
        let prefs = &self.ui.symbol_editor;
        let args = json!({ "id": source.to_string(), "copy_id": copy.to_string(), "step": i64::from(prefs.repeat_pin_step) * 25_400, "increment": prefs.repeat_label_delta });
        if self.symbol_call("lib_pin.repeat", args) {
            self.symbol_editor.last_pin = Some(copy);
            self.select_symbol_part(copy);
        }
    }

    pub fn select_symbol_part(&mut self, id: Kiid) {
        self.set_selection([id].into_iter().collect());
    }
}
