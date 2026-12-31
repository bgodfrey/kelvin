// Port of KiCad 10.0.8 eeschema/dialogs/dialog_symbol_fields_table.cpp (PreviewRefresh, GetCurrentBomFmtSettings, OnExport, SetUserBomFmtPresets, rebuildBomFmtPresetsWidget, onFmtChoice): the format, the preview and the file of the Export tab.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use kelvin_engine::atomic_file;
use kelvin_engine::core::{Call, Engine};
use kelvin_engine::settings::bom_settings::BomFmtPreset;
use kelvin_engine::settings::params::ParamValue;
use rune::TextEdit;
use serde_json::{Value, json};

use super::presets::Preset;
use super::{FieldsTable, TITLE, table};
use crate::shell::State;
use crate::shell::palette::form_export;
use crate::shell::feedback::Kind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Edit,
    Export,
}

pub struct Export {
    pub presets: Vec<Preset>,
    pub field: TextEdit,
    pub string: TextEdit,
    pub reference: TextEdit,
    pub range: TextEdit,
    pub keep_tabs: bool,
    pub keep_line_breaks: bool,
    pub output: TextEdit,
    pub preview: String,
    pub naming: Option<TextEdit>,
    pub preset_error: Option<String>,
    pub opened_with: Option<(Value, String)>,
}

impl Export {
    pub fn blank() -> Export {
        Export {
            presets: Vec::new(),
            field: TextEdit::new(""),
            string: TextEdit::new(""),
            reference: TextEdit::new(""),
            range: TextEdit::new(""),
            keep_tabs: false,
            keep_line_breaks: false,
            output: TextEdit::new(""),
            preview: String::new(),
            naming: None,
            preset_error: None,
            opened_with: None,
        }
    }

    pub fn format_json(&self, name: &str) -> Value {
        json!({
            "name": name,
            "field_delimiter": typed(&self.field.text),
            "string_delimiter": typed(&self.string.text),
            "ref_delimiter": typed(&self.reference.text),
            "ref_range_delimiter": typed(&self.range.text),
            "keep_tabs": self.keep_tabs,
            "keep_line_breaks": self.keep_line_breaks,
        })
    }

    pub fn current_preset(&self) -> Option<usize> {
        let mine = self.format_json("");
        let same = |value: &Value| ["field_delimiter", "string_delimiter", "ref_delimiter", "ref_range_delimiter", "keep_tabs", "keep_line_breaks"].iter().all(|key| value[*key] == mine[*key]);
        self.presets.iter().position(|preset| same(&preset.value))
    }

    fn fill(&mut self, format: &Value) {
        let text = |key: &str| TextEdit::new(shown(format[key].as_str().unwrap_or_default()));
        self.field = text("field_delimiter");
        self.string = text("string_delimiter");
        self.reference = text("ref_delimiter");
        self.range = text("ref_range_delimiter");
        self.keep_tabs = format["keep_tabs"].as_bool().unwrap_or(false);
        self.keep_line_breaks = format["keep_line_breaks"].as_bool().unwrap_or(false);
    }
}

fn shown(delimiter: &str) -> String {
    delimiter.replace('\t', "\\t")
}

fn with_extension(path: &str, extension: &str) -> String {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return trimmed.to_owned();
    }
    let start = trimmed.rfind(|ch| ch == '/' || ch == '\\').map_or(0, |slash| slash + 1);
    match trimmed[start..].find('.') {
        Some(dot) => format!("{}.{extension}", &trimmed[..start + dot]),
        None => format!("{trimmed}.{extension}"),
    }
}

fn typed(text: &str) -> String {
    text.replace("\\t", "\t")
}

fn listed(saved: &Value) -> Vec<Preset> {
    let mut presets: Vec<Preset> = BomFmtPreset::built_in_presets().iter().map(|p| Preset { name: p.name.clone(), read_only: true, value: p.to_json() }).collect();
    for value in saved["bom_fmt_presets"].as_array().into_iter().flatten() {
        let Some(name) = value["name"].as_str().filter(|name| !presets.iter().any(|p| p.name == *name)) else { continue };
        presets.push(Preset { name: name.to_owned(), read_only: false, value: value.clone() });
    }
    presets.sort_by(|a, b| a.name.cmp(&b.name));
    presets
}

impl FieldsTable {
    pub fn export_view(&self) -> (Value, String) {
        (self.export.format_json(""), self.export.output.text.clone())
    }
}

impl State {
    pub(super) fn fields_table_load_formats(&mut self) {
        let saved = self.engine.as_ref().and_then(|engine| engine.query("setup", &json!({ "page": "bom_presets" })).ok()).unwrap_or_default();
        let t = table(self);
        t.export.presets = listed(&saved);
        t.export.fill(&saved["bom_fmt_settings"]);
        t.export.output = TextEdit::new(saved["bom_export_filename"].as_str().unwrap_or("${PROJECTNAME}.csv"));
        t.export.opened_with = Some(t.export_view());
    }

    pub(super) fn fields_table_load_format_presets(&mut self) {
        let saved = self.engine.as_ref().and_then(|engine| engine.query("setup", &json!({ "page": "bom_presets" })).ok()).unwrap_or_default();
        table(self).export.presets = listed(&saved);
    }

    pub fn fields_table_tab(&mut self, tab: Tab) {
        if !self.fields_table_settle() {
            return;
        }
        let t = table(self);
        t.cell = None;
        t.tab = tab;
        t.status = None;
        match tab {
            Tab::Export => self.fields_table_preview(),
            Tab::Edit => self.fields_table_load(),
        }
    }

    fn fields_table_preview_args(&self) -> Option<Value> {
        let t = self.fields_table.as_ref().filter(|t| t.tab == Tab::Export)?;
        let mut preset = t.preset();
        preset["include_excluded_from_bom"] = json!(false);
        let mut args = t.query_args();
        args["preset"] = preset;
        args["format"] = t.export.format_json("");
        Some(args)
    }

    pub fn fields_table_preview(&mut self) {
        let Some(args) = self.fields_table_preview_args() else { return };
        let result = self.engine.as_ref().map(|engine| exported(engine, &args));
        let t = table(self);
        match result {
            Some(Ok(preview)) => t.export.preview = preview,
            Some(Err(error)) => t.refuse(error),
            None => {}
        }
    }

    pub fn fields_table_apply_format(&mut self, name: &str) {
        let t = table(self);
        let Some(preset) = t.export.presets.iter().find(|p| p.name == name).cloned() else { return };
        t.export.fill(&preset.value);
        let extension = if typed(&t.export.field.text) == "\t" { "tsv" } else { "csv" };
        let output = with_extension(&t.export.output.text, extension);
        t.export.output = TextEdit::new(output);
        t.status = None;
        self.fields_table_preview();
    }

    pub fn fields_table_format_begin(&mut self) {
        let t = table(self);
        t.export.preset_error = None;
        let name = t.export.current_preset().and_then(|at| t.export.presets.get(at)).filter(|p| !p.read_only).map(|p| p.name.clone()).unwrap_or_default();
        t.export.naming = Some(crate::cells::selected_edit(name));
    }

    pub fn fields_table_format_cancel(&mut self) {
        let t = table(self);
        t.export.naming = None;
        t.export.preset_error = None;
    }

    pub fn fields_table_format_save(&mut self) {
        let t = table(self);
        let Some(name) = t.export.naming.as_ref().map(|edit| edit.text.trim().to_owned()).filter(|name| !name.is_empty()) else { return };
        if t.export.presets.iter().any(|p| p.read_only && p.name == name) {
            let refusal = self.tr_as("Default presets cannot be modified. Use a different name.", "Default presets cannot be modified.\nPlease use a different name.").replace('\n', " ");
            table(self).export.preset_error = Some(refusal);
            return;
        }
        let replaced = t.export.presets.iter().any(|p| p.name == name);
        let mut list: Vec<Value> = t.export.presets.iter().filter(|p| !p.read_only && p.name != name).map(|p| p.value.clone()).collect();
        list.push(t.export.format_json(&name));
        list.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
        let text = self.tr_with(if replaced { "Format preset %s replaced." } else { "Format preset %s saved." }, &[&name]);
        self.fields_table_write_formats(list, text);
    }

    pub fn fields_table_format_delete(&mut self, name: &str) {
        let t = table(self);
        let Some(preset) = t.export.presets.iter().find(|p| p.name == name && !p.read_only).cloned() else { return };
        let list: Vec<Value> = t.export.presets.iter().filter(|p| !p.read_only && p.name != preset.name).map(|p| p.value.clone()).collect();
        let done = self.tr_with("Format preset %s deleted.", &[&preset.name]);
        self.fields_table_write_formats(list, done);
    }

    fn fields_table_write_formats(&mut self, list: Vec<Value>, done: String) {
        let result = self.engine_apply(Call { command: "bom_presets.set".into(), args: json!({ "bom_fmt_presets": list }) });
        match result {
            Ok(_) => {
                self.fields_table_load_format_presets();
                let t = table(self);
                t.export.naming = None;
                t.export.preset_error = None;
                t.say(done, true);
            }
            Err(error) => table(self).refuse(error),
        }
    }

    pub fn fields_table_export(&mut self) {
        let t = table(self);
        let pattern = t.export.output.text.trim().to_owned();
        if pattern.is_empty() {
            self.fields_table_refuse("No output file specified in Export tab.", &[]);
            return;
        }
        let Some(root) = self.engine.as_ref().and_then(|engine| engine.design().schematic.as_ref().map(|_| engine.design().file(kelvin_engine::core::DocId::Screen(0)).to_path_buf())) else { return };
        let directory = root.parent().unwrap_or(Path::new(""));
        let overrides = BTreeMap::from([("KIPRJMOD".to_owned(), directory.to_string_lossy().into_owned())]);
        let mut variables = kelvin_engine::jobs::project_path_variables(&root, &overrides);
        if let (Some(engine), Some(sheets)) = (self.engine.as_ref(), self.sheets.as_ref()) {
            let schematic = engine.design().schematic();
            let block = &schematic.screens[schematic.hierarchy[sheets.current].screen].screen.title_block;
            variables.extend([("TITLE", &block.title), ("ISSUE_DATE", &block.date), ("REVISION", &block.revision), ("COMPANY", &block.company)].map(|(name, value)| (name.to_owned(), value.clone())));
            variables.extend(block.comments.iter().enumerate().map(|(at, comment)| (format!("COMMENT{}", at + 1), comment.clone())));
        }
        let path = resolved(&kelvin_engine::jobs::expand_path_variables(&pattern, &variables), directory);
        let args = self.fields_table_preview_args();
        let shown = table(self).export.preview.clone();
        let Some(engine) = self.engine.as_ref().map(Engine::aside) else { return };
        table(self).status = None;
        let target = path.clone();
        let work = move || write_bom(&engine, args, shown, &target);
        let file = path.clone();
        let then = move |s: &mut State, written: Result<(), Unwritten>| {
            if written.is_ok() {
                crate::usage::counted(s, crate::usage::Counter::Exports);
            }
            let done = match written {
                Ok(()) => Ok(s.tr_with("Wrote BOM output to '%s'", &[&file.display().to_string()])),
                Err(Unwritten::Folder(path)) => Err(s.tr_with("Could not open/create path '%s'.", &[&path])),
                Err(Unwritten::File(path)) => Err(s.tr_with("Could not create BOM output '%s'.", &[&path])),
                Err(Unwritten::Engine(error)) => Err(error),
            };
            match (s.fields_table.as_mut(), done) {
                (Some(t), Ok(message)) => t.say(message, false),
                (Some(t), Err(message)) => t.refuse(message),
                (None, Ok(message) | Err(message)) => s.say(Kind::Info, "Export BOM", message),
            }
        };
        if let Err(refusal) = form_export::off_the_frame(self, "Export BOM", path, work, then) {
            table(self).refuse(refusal);
        }
    }

    pub(super) fn fields_table_persist_export(&mut self) {
        if self.engine.as_ref().is_some_and(|engine| engine.project.is_none()) {
            return;
        }
        let Some(t) = self.fields_table.as_ref() else { return };
        let view = t.export_view();
        if t.export.opened_with.as_ref().is_none_or(|opened| *opened == view) {
            return;
        }
        let args = json!({ "bom_fmt_settings": view.0.clone(), "bom_export_filename": view.1.clone() });
        match self.engine_apply(Call { command: "bom_presets.set".into(), args }) {
            Ok(_) => table(self).export.opened_with = Some(view),
            Err(error) => self.say(Kind::Refusal { near: None }, TITLE, error),
        }
    }

    pub fn fields_table_browse(&mut self, tx: &mut rune::Tx) {
        let Some(directory) = self.engine.as_ref().map(|engine| engine.design().dir.clone()) else { return };
        let typed = table(self).export.output.text.trim().to_owned();
        let named = PathBuf::from(&typed);
        let name = named.file_name().map(|name| name.to_string_lossy().into_owned()).filter(|name| !name.contains("${"));
        let options = rune::FileDialogOptions {
            title: self.tr("Bill of Materials Output File").into(),
            directory: named.parent().filter(|parent| parent.is_absolute()).map(Path::to_path_buf).or_else(|| Some(directory.clone())),
            file_name: Some(name.unwrap_or_else(|| "bom.csv".to_owned())),
            ..rune::FileDialogOptions::default()
        }
        .filter("CSV and TSV files", &["csv", "tsv"]);
        tx.save_file(options, move |s: &mut State, result: rune::FileDialogResult, _: &mut rune::Tx| {
            let Some(t) = s.fields_table.as_mut() else { return };
            match result {
                Ok(Some(file)) => t.export.output = TextEdit::new(file.strip_prefix(&directory).unwrap_or(&file).to_string_lossy().into_owned()),
                Ok(None) => {}
                Err(error) => t.refuse(error.to_string()),
            }
        });
    }
}

fn exported(engine: &Engine, args: &Value) -> Result<String, String> {
    let result = engine.query("symbol.fields_table", args).map_err(|error| error.to_string())?;
    Ok(result["export"].as_str().unwrap_or_default().to_owned())
}

enum Unwritten {
    Folder(String),
    File(String),
    Engine(String),
}

fn write_bom(engine: &Engine, args: Option<Value>, shown: String, path: &Path) -> Result<(), Unwritten> {
    let text = match args {
        Some(args) => exported(engine, &args).map_err(Unwritten::Engine)?,
        None => shown,
    };
    if let Some(directory) = path.parent().filter(|directory| !directory.as_os_str().is_empty())
        && std::fs::create_dir_all(directory).is_err()
    {
        return Err(Unwritten::Folder(directory.display().to_string()));
    }
    atomic_file::write(path, text.as_bytes()).map_err(|_| Unwritten::File(path.display().to_string()))
}

fn resolved(path: &str, base: &Path) -> PathBuf {
    let path = Path::new(path);
    if path.is_absolute() { path.to_path_buf() } else { base.join(path) }
}
