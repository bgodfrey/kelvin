use std::collections::HashSet;

use kelvin_engine::core::{Call, DocId};
use kelvin_engine::sch::screen::SchItem;
use kelvin_engine::sch::wires::symbol_pins;
use serde_json::json;

use super::failure::Fix;
use crate::shell::feedback::Kind;
use crate::shell::{State, View};

const TITLE: &str = "Simulator";

pub(super) fn reference_of(s: &State, owner: &str) -> Option<String> {
    let stripped = owner.chars().next().map(|first| &owner[first.len_utf8()..]);
    s.doc.components.iter().find(|component| !component.symbols.is_empty() && (component.reference == owner || Some(component.reference.as_str()) == stripped)).map(|component| component.reference.clone())
}

pub(super) fn ground_target(s: &State) -> Option<(usize, [i64; 2])> {
    let design = s.engine.as_ref()?.design();
    let schematic = design.schematic.as_ref()?;
    let source = s.doc.components.iter().find(|component| component.reference.starts_with('V') && !component.symbols.is_empty())?.symbols[0].id;
    schematic.screens.iter().enumerate().find_map(|(index, entry)| {
        entry.screen.items.iter().find_map(|item| match item {
            SchItem::Symbol(symbol) if symbol.uuid == source => {
                let pins = symbol_pins(symbol, entry.screen.lib_symbols.get(&symbol.sch_symbol_library_name()));
                let pin = pins.iter().find(|pin| pin.number == "2").or(pins.last())?;
                Some((index, [i64::from(pin.position.x) * 100, i64::from(pin.position.y) * 100]))
            }
            _ => None,
        })
    })
}

impl State {
    pub(crate) fn simulator_apply_fix(&mut self, fix: &Fix) {
        match fix {
            Fix::ShowSymbol(reference) => {
                self.simulator_reveal(reference);
            }
            Fix::ChooseModel(reference) => {
                if self.simulator_reveal(reference) {
                    self.open_sim_model_dialog();
                }
            }
            Fix::AddGround => self.simulator_add_ground(),
        }
    }

    fn simulator_reveal(&mut self, reference: &str) -> bool {
        let Some(first) = self.doc.components.iter().find(|component| component.reference == reference).and_then(|component| component.symbols.first().cloned()) else {
            self.say(Kind::Refusal { near: None }, TITLE, format!("{reference} is no longer in the schematic."));
            return false;
        };
        self.simulator_expand(false);
        self.set_view(View::Schematic);
        if self.sheets.as_ref().is_some_and(|sheets| sheets.current != first.sheet) {
            self.go_to_sheet(first.sheet);
        }
        self.set_selection(HashSet::from([first.id]));
        self.zoom_to_selection(true);
        true
    }

    fn simulator_add_ground(&mut self) {
        let Some((index, at)) = ground_target(self) else {
            return self.say(Kind::Refusal { near: None }, TITLE, "No voltage source was found to connect a ground to.");
        };
        self.simulator_ground(index, at, None);
    }

    fn simulator_ground(&mut self, index: usize, at: [i64; 2], resistor: Option<&str>) {
        let Some(engine) = self.engine.as_mut() else { return };
        let document = engine.design().name(DocId::Screen(index));
        let mut calls = Vec::new();
        let mut ground = at;
        if let Some(ohms) = resistor {
            let [x, y] = at;
            calls.push(Call { command: "symbol.place".into(), args: json!({ "document": document, "lib_id": "Device:R", "value": ohms, "at": [x, y + 3_810_000] }) });
            ground[1] += 7_620_000;
        }
        calls.push(Call { command: "symbol.place".into(), args: json!({ "document": document, "lib_id": "power:GND", "at": ground }) });
        let trial = engine.preview_batch_with(&calls, |design, diff| {
            let screen = design.screen(DocId::Screen(index));
            let mut found = Vec::new();
            for item in &screen.items {
                let SchItem::Symbol(symbol) = item else { continue };
                let id = symbol.uuid.to_string();
                if !diff.added.iter().any(|change| change.id == id) {
                    continue;
                }
                let mut pins: Vec<_> = symbol_pins(symbol, screen.lib_symbols.get(&symbol.sch_symbol_library_name()))
                    .iter()
                    .map(|pin| [i64::from(pin.position.x) * 100, i64::from(pin.position.y) * 100])
                    .collect();
                pins.sort_unstable();
                found.push(pins);
            }
            found.len() == calls.len() && found.contains(&vec![ground]) && (resistor.is_none() || found.contains(&vec![at, ground]))
        });
        match trial {
            Ok((_, true)) => self.engine_send_checked(
                calls,
                |s| {
                    s.say(Kind::HiddenEdit { undo: true }, "Schematic updated", "Running the simulation again.");
                    s.simulator_run();
                },
                |s, error| s.say(Kind::Refusal { near: None }, "Schematic unchanged", error),
            ),
            Ok(_) => self.say(Kind::Refusal { near: None }, "Schematic unchanged", "The library pins do not line up with this connection. Place the symbols manually."),
            Err(error) => self.say_refusal("Schematic unchanged", &error.command, &error.error),
        }
    }

    pub(super) fn simulator_repair(&mut self, stamp: &kelvin_engine::core::Stamp, repair: &serde_json::Value) {
        let Some(engine) = self.engine.as_ref().filter(|engine| &engine.stamp() == stamp) else {
            return self.say(Kind::Refusal { near: None }, TITLE, "The schematic changed. Run again before applying a fix.");
        };
        let reference = repair["reference"].as_str().unwrap_or_default();
        let action = repair["do"].as_str().unwrap_or_default();
        let field = |reference: &str, name: &str, value: &serde_json::Value| json!({ "reference": reference, "field": name, "value": value });
        let mut calls = Vec::new();
        let edits: Vec<_> = match action {
            "edit_value" => {
                if self.simulator_reveal(reference) {
                    self.run(crate::shell::keymap::Action::Properties);
                }
                return;
            }
            "add_source" => return self.simulator_guide_place("Simulation_SPICE:VDC"),
            "set_command" => {
                if let Some(command) = repair["command"].as_str() {
                    super::sim(self).command = rune::TextEdit::new(command);
                    self.simulator_run();
                }
                return;
            }
            "add_ground" | "tie_to_ground" => {
                let Some(index) = repair["screen"].as_u64().map(|n| n as usize).filter(|&n| engine.design().schematic.as_ref().is_some_and(|d| n < d.screens.len())) else { return };
                let (Some(x), Some(y)) = (repair["at"][0].as_i64(), repair["at"][1].as_i64()) else { return };
                let resistor = if action == "tie_to_ground" {
                    let Some(ohms) = repair["ohms"].as_str().filter(|value| !value.is_empty()) else { return };
                    Some(ohms)
                } else {
                    None
                };
                return self.simulator_ground(index, [x * 100, y * 100], resistor);
            }
            "set_library" => repair["references"].as_array().into_iter().flatten().filter_map(|name| name.as_str()).map(|name| field(name, "Sim.Library", &repair["library"])).collect(),
            "use_model" => repair["fields"].as_object().into_iter().flatten().map(|(key, value)| field(reference, key, value)).collect(),
            "leave_out" => vec![field(reference, "${EXCLUDE_FROM_SIM}", &json!("1"))],
            _ => return,
        };
        if !edits.is_empty() {
            calls.push(Call { command: "symbol.set_fields".into(), args: json!({ "edits": edits }) });
        }
        if !calls.is_empty() {
            self.engine_send_checked(calls, |s| {
                s.say(Kind::HiddenEdit { undo: true }, "Schematic updated", "Running the simulation again.");
                s.simulator_run();
            }, |s, error| s.say(Kind::Refusal { near: None }, "Schematic unchanged", error));
        }
    }
}
