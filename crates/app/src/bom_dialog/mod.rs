// Port of KiCad 10.0.8 eeschema/dialogs/dialog_bom.cpp (the list of generator scripts, their nickname and command line, and the run of a generator over the intermediate netlist).

use crate::shell::explain::{ErrorKind, explain};
use crate::shell::feedback::Kind;

mod help;
pub mod scenes;
mod view;

use std::path::{Path, PathBuf};

use kelvin_engine::core::{CommandError, DocId, Engine};
use kelvin_engine::sch::bom_plugins::{BomGenerator, execute, make_command_line, stock_plugins_path, user_plugins_path};
use kelvin_engine::settings::eeschema_settings::new_eeschema_settings;
use rune::TextEdit;
use rune_kit::Kit;
use serde_json::{Value, json};

pub use view::view;

use crate::dialogs::save_app_settings;
use crate::shell::State;
use crate::shell::explain::Explained;
use crate::shell::palette::form_export;
use crate::theme::kit;

pub const TITLE: &str = "Bill of Materials";
const MISSING: &str = "(file missing)";
const NOT_ANNOTATED: &str = "Generating BOM requires a fully annotated schematic.";
pub const DUPLICATE_SHEETS: &str = "Error: duplicate sheet names. Continue?";

pub struct Entry {
    pub generator: BomGenerator,
    pub missing: bool,
}

pub struct Adding {
    pub path: String,
    pub name: TextEdit,
}

pub struct BomDialog {
    pub entries: Vec<Entry>,
    pub selected: Option<usize>,
    pub name: TextEdit,
    pub command: TextEdit,
    pub messages: String,
    pub(crate) failure: Option<Explained>,
    pub adding: Option<Adding>,
    pub error: Option<String>,
    pub help: bool,
    pub asking: bool,
    pub needs_annotation: bool,
    pub kit: Kit,
}

impl Entry {
    pub(crate) fn from_setting(setting: &Value) -> Entry {
        let text = |key: &str| setting[key].as_str().unwrap_or_default().to_owned();
        let mut generator = BomGenerator::new(&text("path"));
        let missing = !generator.is_ok;
        generator.name = text("name");
        if !text("command").is_empty() {
            generator.command = text("command");
        }
        Entry { generator, missing }
    }

    pub fn label(&self) -> String {
        if self.missing { format!("{} {MISSING}", self.generator.name) } else { self.generator.name.clone() }
    }
}

fn panel(s: &mut State) -> &mut BomDialog {
    s.bom_dialog.as_mut().expect("the Bill of Materials dialog is open")
}

fn folder(path: Option<PathBuf>) -> String {
    path.map(|path| path.to_string_lossy().into_owned()).unwrap_or_default()
}

impl BomDialog {
    fn install(&mut self, plugins: &Value, active: &str) {
        self.entries = plugins.as_array().into_iter().flatten().map(Entry::from_setting).collect();
        self.selected = self.entries.iter().position(|entry| entry.label() == active);
        self.init_selected();
    }

    fn init_selected(&mut self) {
        self.failure = None;
        self.error = None;
        let Some(entry) = self.selected.and_then(|index| self.entries.get(index)) else {
            self.name = TextEdit::new("");
            self.command = TextEdit::new("");
            self.messages.clear();
            return;
        };
        let generator = &entry.generator;
        if entry.missing {
            let mut message = format!("The selected BOM generator script {} could not be found.", generator.file.to_string_lossy());
            if !generator.file.is_absolute() {
                message.push_str(&format!("\n\nSearched:\n\t{}\n\t{}", folder(user_plugins_path()), folder(stock_plugins_path())));
            }
            self.name = TextEdit::new("");
            self.command = TextEdit::new("");
            self.messages = message;
            return;
        }
        self.name = TextEdit::new(&generator.name);
        self.command = TextEdit::new(&generator.command);
        self.messages = generator.info.clone();
    }

    fn settings_json(&self) -> Value {
        Value::Array(
            self.entries
                .iter()
                .map(|entry| {
                    let generator = &entry.generator;
                    let stem = Path::new(&generator.stored_path).file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
                    let name = if generator.name.is_empty() { stem } else { generator.name.clone() };
                    json!({ "name": name, "path": generator.stored_path, "command": generator.command })
                })
                .collect(),
        )
    }
}

impl State {
    pub fn open_bom_dialog(&mut self) {
        if self.engine.as_ref().is_none_or(|engine| engine.design().schematic.is_none()) {
            self.say(Kind::Refusal { near: None }, TITLE, "Open a project with a schematic first.");
            return;
        }
        let mut dialog = BomDialog { entries: Vec::new(), selected: None, name: TextEdit::new(""), command: TextEdit::new(""), messages: String::new(), failure: None, adding: None, error: None, help: false, asking: false, needs_annotation: false, kit: kit(&self.theme.c) };
        dialog.install(&self.ui.eeschema.bom_plugins, &self.ui.eeschema.bom_selected_plugin);
        self.bom_dialog = Some(Box::new(dialog));
        self.ui.palette_open = false;
    }

    pub fn close_bom_dialog(&mut self) {
        let Some(dialog) = self.bom_dialog.take() else { return };
        self.ui.eeschema.bom_plugins = dialog.settings_json();
        self.ui.eeschema.bom_selected_plugin = dialog.selected.and_then(|index| dialog.entries.get(index)).map(Entry::label).unwrap_or_default();
        save_app_settings(new_eeschema_settings, &self.ui.eeschema);
    }

    pub fn bom_dialog_select(&mut self, index: usize) {
        let dialog = panel(self);
        dialog.selected = Some(index);
        dialog.init_selected();
    }

    pub fn bom_dialog_name_edited(&mut self) {
        let dialog = panel(self);
        let Some(index) = dialog.selected.filter(|_| !dialog.name.text.is_empty()) else { return };
        dialog.entries[index].generator.name = dialog.name.text.clone();
    }

    pub fn bom_dialog_command_edited(&mut self) {
        let dialog = panel(self);
        let Some(index) = dialog.selected else { return };
        dialog.entries[index].generator.command = dialog.command.text.clone();
    }

    pub fn bom_dialog_remove(&mut self) {
        let dialog = panel(self);
        let Some(index) = dialog.selected else { return };
        dialog.entries.remove(index);
        dialog.selected = (!dialog.entries.is_empty()).then(|| index.min(dialog.entries.len() - 1));
        dialog.init_selected();
    }

    pub fn bom_dialog_reset(&mut self) {
        let plugins = new_eeschema_settings().values.bom_plugins;
        panel(self).install(&plugins, "");
    }

    pub fn bom_dialog_choose(&mut self, path: &Path) {
        let name = path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
        let dialog = panel(self);
        dialog.error = None;
        dialog.adding = Some(Adding { path: path.to_string_lossy().into_owned(), name: TextEdit::new(&name) });
    }

    pub fn bom_dialog_cancel_add(&mut self) {
        let dialog = panel(self);
        dialog.adding = None;
        dialog.error = None;
    }

    pub fn bom_dialog_add(&mut self) {
        let dialog = panel(self);
        let Some(adding) = dialog.adding.take() else { return };
        let name = adding.name.text.trim().to_owned();
        if name.is_empty() {
            dialog.adding = Some(adding);
            return;
        }
        if dialog.entries.iter().any(|entry| entry.generator.name == name) {
            dialog.error = Some(format!("Nickname '{name}' already in use."));
            dialog.adding = Some(adding);
            return;
        }
        let mut generator = BomGenerator::new(&adding.path);
        if !generator.is_ok {
            dialog.error = Some(generator.info);
            dialog.adding = Some(adding);
            return;
        }
        dialog.error = None;
        generator.name = name;
        dialog.entries.push(Entry { generator, missing: false });
        dialog.selected = Some(dialog.entries.len() - 1);
        dialog.init_selected();
    }

    pub fn bom_dialog_annotate(&mut self) {
        self.close_bom_dialog();
        crate::dialogs::open(self, &crate::dialogs::sch::ANNOTATE);
    }

    pub fn bom_dialog_toggle_help(&mut self) {
        let dialog = panel(self);
        dialog.help = !dialog.help;
    }

    pub fn bom_dialog_continue(&mut self, go_on: bool) {
        let dialog = panel(self);
        dialog.asking = false;
        if go_on {
            self.bom_dialog_run(true);
        }
    }

    pub fn bom_dialog_generate(&mut self) {
        self.bom_dialog_run(false);
    }

    fn bom_dialog_run(&mut self, duplicates_accepted: bool) {
        let command = panel(self).command.text.clone();
        let Some(engine) = self.engine.as_ref().filter(|engine| engine.design().schematic.is_some()) else { return };
        let intermediate = engine.design().file(DocId::Screen(0)).with_extension("xml");
        let schematic = engine.aside();
        let dialog = panel(self);
        dialog.error = None;
        dialog.asking = false;
        dialog.needs_annotation = false;
        dialog.failure = None;
        dialog.help = false;
        let before = std::mem::replace(&mut dialog.messages, "The generator runs.\n".to_owned());
        let work = move || generate(&schematic, &command, duplicates_accepted);
        if let Err(refusal) = form_export::off_the_frame(self, TITLE, intermediate, work, State::bom_dialog_generated) {
            let dialog = panel(self);
            dialog.messages = before;
            dialog.error = Some(refusal);
        }
    }

    fn bom_dialog_generated(&mut self, generated: Generated) {
        let Some(dialog) = self.bom_dialog.as_mut() else {
            match generated {
                Generated::Ran(_) => self.say(Kind::Info, TITLE, "The generator is done."),
                Generated::Failed(issue) => self.say_error(issue),
                Generated::Refused(reason) => self.say(Kind::Refusal { near: None }, TITLE, reason),
                Generated::DuplicateSheets => self.say(Kind::Refusal { near: None }, TITLE, "Nothing was written: two sheets share a name. Open the dialog and generate again."),
            }
            return;
        };
        dialog.error = None;
        match generated {
            Generated::Refused(reason) => {
                dialog.messages.clear();
                dialog.needs_annotation = reason == NOT_ANNOTATED;
                dialog.error = Some(reason);
            }
            Generated::DuplicateSheets => {
                dialog.messages.clear();
                dialog.asking = true;
            }
            Generated::Ran(messages) => dialog.messages = messages,
            Generated::Failed(issue) => {
                dialog.messages.clear();
                dialog.failure = Some(issue);
            }
        }
    }
}

enum Generated {
    Refused(String),
    DuplicateSheets,
    Ran(String),
    Failed(Explained),
}

fn generate(schematic: &Engine, command: &str, duplicates_accepted: bool) -> Generated {
    let reply = match schematic.query("sch.bom_netlist", &json!({})) {
        Ok(reply) => reply,
        Err(CommandError::Refused(reason)) => return Generated::Refused(reason),
        Err(other) => return Generated::Refused(explain(ErrorKind::Engine(&crate::shell::words::Names { components: &[], design: Some(schematic.design()) }, &other), &other.to_string(), None).cause),
    };
    if reply["duplicate_sheet_names"].as_bool() == Some(true) && !duplicates_accepted {
        return Generated::DuplicateSheets;
    }
    let base = PathBuf::from(reply["base"].as_str().unwrap_or_default());
    let intermediate = PathBuf::from(format!("{}.xml", base.to_string_lossy()));
    if let Err(error) = std::fs::write(&intermediate, reply["xml"].as_str().unwrap_or_default()) {
        return Generated::Failed(explain(ErrorKind::CannotWrite, &error.to_string(), Some(&intermediate)));
    }
    if command.is_empty() {
        return Generated::Ran(format!("Wrote {}.", intermediate.display()));
    }
    let project_dir = reply["project_dir"].as_str().unwrap_or_default().trim_end_matches(['/', '\\']);
    let line = make_command_line(command, &intermediate, &base, project_dir);
    let result = execute(&line);
    if result.code != 0 {
        let name = command.split_once("%O").map_or_else(|| "the bill of materials".to_owned(), |(_, tail)| {
            let suffix = tail.split(['"', '\'', ' ', '\t']).next().unwrap_or_default();
            format!("{}{suffix}", base.file_name().unwrap_or_default().to_string_lossy())
        });
        let cause = result.errors.iter().rev().find(|line| !line.trim().is_empty()).map_or_else(|| format!("the generator exited with code {}", result.code), |line| line.trim().trim_end_matches('.').to_owned());
        let raw = format!("{line}\nExit code {}\n{}\n{}", result.code, result.output.join("\n"), result.errors.join("\n"));
        let mut issue = explain(ErrorKind::Plugin, &raw, None);
        issue.cause = format!("Could not create {name}: {cause}. Check the command line or choose another generator.");
        return Generated::Failed(issue);
    }
    let mut messages = vec![line, "Done.".to_owned()];
    messages.extend(result.output);
    messages.extend(result.errors);
    Generated::Ran(messages.join("\n"))
}
