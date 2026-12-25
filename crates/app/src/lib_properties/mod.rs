// Port of KiCad 10.0.8 eeschema/dialogs/dialog_lib_symbol_properties.cpp (DIALOG_LIB_SYMBOL_PROPERTIES: the fields grid with Add, Delete, Move Up and Move Down, the symbol name, keywords and parent, the power symbol and attribute choices, the pin text options, the units and body styles, the footprint filters and the jumper pin groups; TransferDataFromWindow) for the symbol editor.

use crate::shell::feedback::Kind;

mod fields;
pub mod scenes;
mod view;

use kelvin_engine::core::Call;
use kelvin_engine::font::strings::{EscapeContext, escape_string};
use kelvin_engine::sch::lib_symbol::{LibSymbol, PowerKind};
use rune::TextEdit;
use rune_kit::Kit;
use serde_json::{Value, json};

pub use fields::FieldDraft;
pub use view::view;

use crate::shell::model::{Units, field_length};
use crate::shell::palette::form::length_nm;
use crate::shell::State;
use crate::theme::kit;

pub const TITLE: &str = "Symbol Properties";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    General,
    Fields,
    Units,
    Filters,
    Jumpers,
    Simulation,
}

impl Tab {
    pub const ALL: [Tab; 6] = [Tab::General, Tab::Fields, Tab::Units, Tab::Filters, Tab::Jumpers, Tab::Simulation];

    pub fn label(self) -> &'static str {
        match self {
            Tab::General => "General",
            Tab::Fields => "Fields",
            Tab::Units => "Units and body styles",
            Tab::Filters => "Footprint filters",
            Tab::Jumpers => "Jumpers",
            Tab::Simulation => "Simulation model",
        }
    }
}

pub const POWER: [&str; 3] = ["None", "Global power symbol", "Local power symbol"];
pub const BODY: [&str; 3] = ["One body style", "Standard and alternate", "Custom body styles"];
pub const ATTRIBUTES: [(&str, &str); 4] = [
    ("Exclude from simulation", "exclude_from_sim"),
    ("Exclude from bill of materials", "exclude_from_bom"),
    ("Exclude from board", "exclude_from_board"),
    ("Exclude from position files", "exclude_from_pos_files"),
];

pub struct Original {
    pub name: String,
    pub parent: String,
    pub unit_count: i32,
    pub interchangeable: bool,
    pub unit_names: Vec<String>,
    pub body: usize,
    pub body_names: Vec<String>,
}

pub struct LibProperties {
    pub library: String,
    pub symbol: String,
    pub derived: bool,
    pub tab: Tab,
    pub name: TextEdit,
    pub parent: TextEdit,
    pub keywords: TextEdit,
    pub power: usize,
    pub exclude: [bool; 4],
    pub numbers: bool,
    pub names: bool,
    pub inside: bool,
    pub offset: TextEdit,
    pub unit_count: TextEdit,
    pub interchangeable: bool,
    pub unit_names: Vec<TextEdit>,
    pub body: usize,
    pub body_names: Vec<TextEdit>,
    pub fields: Vec<FieldDraft>,
    pub removed: Vec<String>,
    pub active_field: usize,
    pub filters: Vec<TextEdit>,
    pub jumpers: bool,
    pub groups: Vec<TextEdit>,
    pub sim: Option<Box<crate::sim_model_dialog::SimModelDialog>>,
    pub original: Original,
    pub status: Option<(String, bool)>,
    pub display: Units,
    pub kit: Kit,
}

fn props(s: &mut State) -> &mut LibProperties {
    s.lib_properties.as_mut().expect("Symbol Properties is open")
}

pub fn name_edit(s: &mut State) -> &mut TextEdit {
    &mut props(s).name
}

pub fn parent_edit(s: &mut State) -> &mut TextEdit {
    &mut props(s).parent
}

pub fn keywords_edit(s: &mut State) -> &mut TextEdit {
    &mut props(s).keywords
}

pub fn offset_edit(s: &mut State) -> &mut TextEdit {
    &mut props(s).offset
}

pub fn unit_count_edit(s: &mut State) -> &mut TextEdit {
    &mut props(s).unit_count
}

pub fn unit_name_edit(s: &mut State, at: usize) -> &mut TextEdit {
    &mut props(s).unit_names[at]
}

pub fn body_name_edit(s: &mut State, at: usize) -> &mut TextEdit {
    &mut props(s).body_names[at]
}

pub fn filter_edit(s: &mut State, at: usize) -> &mut TextEdit {
    &mut props(s).filters[at]
}

pub fn group_edit(s: &mut State, at: usize) -> &mut TextEdit {
    &mut props(s).groups[at]
}

fn nm_of_iu(iu: i32) -> i64 {
    i64::from(iu) * 100
}

fn joined(names: &std::collections::BTreeSet<String>) -> String {
    names.iter().cloned().collect::<Vec<_>>().join(", ")
}

impl LibProperties {
    fn load(symbol: &LibSymbol, library: &str, display: Units, kit: Kit) -> LibProperties {
        let unit_names: Vec<String> = (1..=symbol.unit_count.max(1)).map(|unit| symbol.unit_display_names.get(&unit).cloned().unwrap_or_default()).collect();
        let body = if symbol.demorgan {
            1
        } else if symbol.body_style_names.len() > 1 {
            2
        } else {
            0
        };
        let power = match symbol.power {
            PowerKind::Normal => 0,
            PowerKind::Global => 1,
            PowerKind::Local => 2,
        };
        let interchangeable = !symbol.units_locked || symbol.unit_count == 1;
        let name = kelvin_engine::font::strings::unescape_string(&symbol.name);
        LibProperties {
            library: library.to_owned(),
            symbol: symbol.name.clone(),
            derived: !symbol.parent_name.is_empty(),
            tab: Tab::General,
            name: TextEdit::new(&name),
            parent: TextEdit::new(kelvin_engine::font::strings::unescape_string(&symbol.parent_name)),
            keywords: TextEdit::new(&symbol.keywords),
            power,
            exclude: [symbol.excluded_from_sim, symbol.excluded_from_bom, symbol.excluded_from_board, symbol.excluded_from_pos_files],
            numbers: symbol.show_pin_numbers,
            names: symbol.show_pin_names,
            inside: symbol.pin_name_offset != 0,
            offset: TextEdit::new(field_length(nm_of_iu(symbol.pin_name_offset), display)),
            unit_count: TextEdit::new(symbol.unit_count.to_string()),
            interchangeable,
            unit_names: unit_names.iter().map(TextEdit::new).collect(),
            body,
            body_names: symbol.body_style_names.iter().map(TextEdit::new).collect(),
            fields: symbol.ordered_fields().into_iter().enumerate().map(|(at, field)| FieldDraft::of(field, at, display)).collect(),
            removed: Vec::new(),
            active_field: 0,
            filters: symbol.fp_filters.iter().map(TextEdit::new).collect(),
            jumpers: symbol.duplicate_pin_numbers_are_jumpers,
            groups: symbol.jumper_pin_groups.iter().map(|group| TextEdit::new(joined(group))).collect(),
            sim: None,
            original: Original {
                name,
                parent: symbol.parent_name.clone(),
                unit_count: symbol.unit_count,
                interchangeable,
                unit_names,
                body,
                body_names: symbol.body_style_names.clone(),
            },
            status: None,
            display,
            kit,
        }
    }

    pub fn length_unit(&self) -> &'static str {
        self.display.short_name()
    }

    pub fn is_power(&self) -> bool {
        self.power != 0
    }

    pub fn resize_unit_names(&mut self) {
        let count = self.unit_count.text.trim().parse::<usize>().unwrap_or(0).clamp(1, 64);
        self.unit_names.resize_with(count, || TextEdit::new(""));
    }
}

fn texts(edits: &[TextEdit]) -> Vec<String> {
    edits.iter().map(|edit| edit.text.trim().to_owned()).collect()
}

impl State {
    pub fn open_lib_properties(&mut self) {
        let Some((library, symbol)) = self.symbol_editor.open.as_deref().and_then(|lib_id| lib_id.split_once(':')).map(|(a, b)| (a, b)) else {
            self.say(Kind::Refusal { near: None }, TITLE, "Open a symbol first.");
            return;
        };
        if self.ui.view != crate::shell::View::Symbol {
            return;
        }
        let symbol = match self.symbol_view(&library, &symbol) {
            Ok(symbol) => symbol,
            Err(reason) => {
                self.say(Kind::Refusal { near: None }, TITLE, reason);
                return;
            }
        };
        let display = self.doc.cursor.units;
        self.lib_properties = Some(Box::new(LibProperties::load(&symbol, &library, display, kit(&self.theme.c))));
        self.ui.palette_open = false;
    }

    pub fn close_lib_properties(&mut self) {
        self.lib_properties = None;
    }

    pub fn lib_properties_tab(&mut self, tab: Tab) {
        props(self).tab = tab;
        if tab == Tab::Simulation {
            self.open_library_sim_model_dialog();
        }
    }

    pub fn lib_properties_power(&mut self, power: usize) {
        let p = props(self);
        p.power = power;
        if power != 0 {
            p.exclude = [true; 4];
        }
    }

    pub fn lib_properties_exclude(&mut self, at: usize) {
        let p = props(self);
        if !p.is_power() {
            p.exclude[at] = !p.exclude[at];
        }
    }

    pub fn lib_properties_flip(&mut self, which: &'static str) {
        let p = props(self);
        match which {
            "numbers" => p.numbers = !p.numbers,
            "names" => p.names = !p.names,
            "inside" => p.inside = !p.inside,
            "interchangeable" => p.interchangeable = !p.interchangeable,
            _ => p.jumpers = !p.jumpers,
        }
    }

    pub fn lib_properties_unit_count(&mut self) {
        props(self).resize_unit_names();
    }

    pub fn lib_properties_body(&mut self, body: usize) {
        let p = props(self);
        p.body = body;
        if body == 2 && p.body_names.len() < 2 {
            p.body_names.resize_with(2, || TextEdit::new(""));
        }
    }

    pub fn lib_properties_list(&mut self, which: &'static str, add: bool, at: usize) {
        let p = props(self);
        let list = match which {
            "body" => &mut p.body_names,
            "filters" => &mut p.filters,
            _ => &mut p.groups,
        };
        if add {
            list.push(TextEdit::new(""));
        } else if at < list.len() {
            list.remove(at);
        }
    }

    fn lib_properties_calls(&self) -> Result<Vec<Call>, String> {
        let p = self.lib_properties.as_ref().ok_or("Symbol Properties is closed.")?;
        let name = p.name.text.trim();
        if name.is_empty() {
            return Err("Symbol must have a name.".to_owned());
        }
        let mut symbol = p.symbol.clone();
        let mut calls = Vec::new();
        let on = |symbol: &str, command: &str, mut args: Value| {
            args["library"] = json!(p.library);
            args["symbol"] = json!(symbol);
            Call { command: command.to_owned(), args }
        };
        if name != p.original.name {
            let used = self.engine.as_ref().and_then(|engine| engine.design().library_view(&p.library).ok()).is_some_and(|library| {
                let wanted = escape_string(&name, EscapeContext::LibId).to_lowercase();
                library.symbols.iter().any(|other| other.name != p.symbol && kelvin_engine::font::strings::unescape_string(&other.name).to_lowercase() == kelvin_engine::font::strings::unescape_string(&wanted).to_lowercase())
            });
            if used {
                return Err(format!("Symbol name '{name}' already in use in library '{}'.", p.library));
            }
            calls.push(on(&symbol, "lib_symbol.rename", json!({ "new_name": name })));
            symbol = escape_string(&name, EscapeContext::LibId);
        }
        calls.extend(fields::calls(p, &symbol, &on)?);
        let power = ["no", "global", "local"][p.power];
        let mut args = json!({
            "keywords": p.keywords.text,
            "power": power,
            "exclude_from_sim": p.exclude[0],
            "exclude_from_bom": p.exclude[1],
            "exclude_from_board": p.exclude[2],
            "exclude_from_pos_files": p.exclude[3],
            "show_pin_numbers": p.numbers,
            "show_pin_names": p.names,
            "pin_names_inside": p.inside,
            "footprint_filters": texts(&p.filters).into_iter().filter(|filter| !filter.is_empty()).collect::<Vec<_>>(),
            "duplicate_pins_are_jumpers": p.jumpers,
            "jumper_pin_groups": texts(&p.groups).into_iter().filter(|group| !group.is_empty()).collect::<Vec<_>>(),
        });
        if p.inside {
            let offset = length_nm(p.offset.text.trim(), p.display).ok_or("The pin name offset is not a length.")?;
            args["pin_name_offset"] = json!(offset);
        }
        if p.derived {
            let parent = p.parent.text.trim();
            if parent.is_empty() {
                return Err("Derived symbol must have a parent selected".to_owned());
            }
            if escape_string(parent, EscapeContext::LibId) != p.original.parent {
                args["parent"] = json!(parent);
            }
        } else {
            let count = p.unit_count.text.trim().parse::<i64>().ok().filter(|count| (1..=64).contains(count)).ok_or("The number of units is 1 to 64.")?;
            let names = texts(&p.unit_names);
            let body_names: Vec<String> = texts(&p.body_names).into_iter().filter(|name| !name.is_empty()).collect();
            if p.body == 2 && body_names.len() < 2 {
                return Err("Custom body styles must have at least 2 entries".to_owned());
            }
            if count != i64::from(p.original.unit_count) || p.interchangeable != p.original.interchangeable || names != p.original.unit_names {
                args["unit_count"] = json!(count);
                args["units_interchangeable"] = json!(p.interchangeable);
                args["unit_names"] = json!(names);
            }
            if p.body != p.original.body || (p.body == 2 && body_names != p.original.body_names) {
                let style = ["single", "demorgan", "custom"][p.body];
                args["body_styles"] = json!(style);
                args["body_style_names"] = json!(body_names);
            }
        }
        calls.push(on(&symbol, "lib_symbol.set_properties", args));
        Ok(calls)
    }

    pub fn lib_properties_ok(&mut self) {
        let mut calls = match self.lib_properties_calls() {
            Ok(calls) => calls,
            Err(reason) => {
                props(self).status = Some((reason, true));
                return;
            }
        };
        if let Some(model) = props(self).sim.as_ref() {
            if let Some(error) = model.error.clone() {
                props(self).status = Some((error, true));
                return;
            }
            if model.dirty {
                match self.sim_model_call() {
                    Ok(call) => calls.insert(0, call),
                    Err(error) => {
                        props(self).status = Some((error, true));
                        return;
                    }
                }
            }
        }
        let (library, renamed) = {
            let p = props(self);
            (p.library.clone(), calls.iter().find(|call| call.command == "lib_symbol.rename").map(|call| call.args["new_name"].as_str().unwrap_or_default().to_owned()))
        };
        match self.apply_symbol_batch(calls) {
            Ok(()) => {
                if let Some(new_name) = renamed {
                    self.symbol_editor.open = Some(format!("{library}:{}", escape_string(&new_name, EscapeContext::LibId)));
                    self.refresh(crate::shell::BoardChange::None);
                }
                self.close_lib_properties();
            }
            Err(reason) => props(self).status = Some((reason, true)),
        }
    }
}
