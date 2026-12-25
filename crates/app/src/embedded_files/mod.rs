// Port of KiCad 10.0.8 common/tool/embed_tool.cpp (EMBED_TOOL: AddFile, RemoveFile, GetFileList) and the extract action of common/tool/actions.cpp: the dialog that lists the embedded files of the board or the schematic and adds, removes and extracts them.

use crate::shell::feedback::Kind;

pub mod scenes;
mod view;

use std::path::{Path, PathBuf};

use kelvin_engine::core::Call;
use kelvin_engine::kiid::Kiid;
use rune_kit::Kit;
use serde_json::json;

pub use view::view;

use crate::shell::{State, View};
use crate::theme::kit;

pub const TITLE: &str = "Embedded Files";

#[derive(Clone, PartialEq, Eq)]
pub enum Target {
    Board,
    Schematic,
    Footprint(String),
    Symbol(String),
    BoardFootprint(Kiid),
}

#[derive(Clone)]
pub enum Op {
    Add(PathBuf),
    Remove(String),
}

pub struct EmbeddedFilesDialog {
    pub target: Target,
    pub selected: Option<String>,
    pub status: Option<(String, bool)>,
    pub kit: Kit,
    pub ops: Vec<Op>,
    pub fonts: Option<bool>,
    pub error: Option<String>,
}

impl EmbeddedFilesDialog {
    fn new(target: Target, kit: Kit) -> EmbeddedFilesDialog {
        EmbeddedFilesDialog { target, selected: None, status: None, kit, ops: Vec::new(), fonts: None, error: None }
    }
}

pub(crate) fn file_name(path: &Path) -> String {
    path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()
}

fn extension_label(name: &str) -> &'static str {
    match Path::new(name).extension().map(|extension| extension.to_string_lossy().to_uppercase()).as_deref() {
        Some("STP" | "STPZ" | "STEP" | "WRL" | "WRZ") => "3D model",
        Some("WOFF" | "WOFF2" | "TTF" | "OTF") => "Font",
        Some("PDF") => "Datasheet",
        Some("KICAD_WKS") => "Drawing sheet",
        _ => "Other",
    }
}

fn dialog(s: &mut State) -> &mut EmbeddedFilesDialog {
    s.embedded_files.as_mut().expect("the embedded files dialog is open")
}

impl Target {
    pub(crate) fn call(&self, verb: &str, mut args: serde_json::Value) -> Call {
        let command = match self {
            Target::Board => format!("board.{verb}_embedded_file"),
            Target::Schematic => format!("sch.{verb}_embedded_file"),
            Target::Footprint(document) => {
                args["document"] = json!(document);
                format!("footprint.{verb}_embedded_file")
            }
            Target::Symbol(lib_id) => {
                let (library, symbol) = lib_id.split_once(':').unwrap_or_default();
                args["library"] = json!(library);
                args["symbol"] = json!(symbol);
                format!("lib_symbol.{verb}_embedded_file")
            }
            Target::BoardFootprint(id) => {
                args["selection"] = json!([id.to_string()]);
                format!("board.{verb}_footprint_embedded_file")
            }
        };
        Call { command, args }
    }
}

fn type_label(name: &str) -> &'static str {
    match name {
        "Datasheet" => "Datasheet",
        "Font" => "Font",
        "Model" => "3D model",
        "Worksheet" => "Drawing sheet",
        _ => "Other",
    }
}

pub fn files_of(engine: &kelvin_engine::core::Engine, target: &Target) -> Vec<(String, &'static str)> {
    match target {
        Target::Footprint(document) => engine
            .design()
            .document(document)
            .ok()
            .map(|doc| engine.design().footprint(doc).embedded_files.values().map(|file| (file.name.clone(), type_label(&format!("{:?}", file.file_type)))).collect()),
        Target::Symbol(lib_id) => {
            let (library, symbol) = lib_id.split_once(':').unwrap_or_default();
            let held = engine.design().library(library).and_then(|doc| engine.design().lib(doc).symbol(symbol));
            held.map(|held| held.embedded_files.values().map(|file| (file.name.clone(), type_label(&format!("{:?}", file.file_type)))).collect())
        }
        Target::BoardFootprint(id) => engine.design().board.as_ref().and_then(|_| engine.design().pcb().footprints.iter().find(|footprint| footprint.uuid == *id)).map(|footprint| footprint.embedded_files.values().map(|file| (file.name.clone(), type_label(&format!("{:?}", file.file_type)))).collect()),
        Target::Board => engine.design().board.as_ref().map(|_| engine.design().pcb().embedded_files.values().map(|file| (file.name.clone(), type_label(&format!("{:?}", file.file_type)))).collect()),
        Target::Schematic => engine.design().schematic.as_ref().map(|schematic| schematic.embedded_files.values().map(|file| (file.name.clone(), type_label(&format!("{:?}", file.file_type)))).collect()),
    }
    .unwrap_or_default()
}

impl State {
    pub fn open_embedded_files(&mut self) {
        let target = match (self.ui.view, self.engine.as_ref().map(|engine| (engine.design().board.is_some(), engine.design().schematic.is_some()))) {
            (View::Board, Some((true, _))) => Target::Board,
            (View::Schematic, Some((_, true))) => Target::Schematic,
            (View::Symbol, Some(_)) if self.symbol_editor.open.is_some() => Target::Symbol(self.symbol_editor.open.clone().unwrap_or_default()),
            (View::Footprint, Some(_)) if self.footprint_editor.open.is_some() => Target::Footprint(self.footprint_editor.open.clone().unwrap_or_default()),
            _ => {
                self.say(Kind::Refusal { near: None }, TITLE, "Open a board or a schematic first.");
                return;
            }
        };
        self.embedded_files = Some(Box::new(EmbeddedFilesDialog::new(target, kit(&self.theme.c))));
        self.ui.palette_open = false;
    }

    pub fn open_footprint_embedded_files(&mut self, ids: &[String]) {
        let Some(id) = ids.iter().find_map(|id| Kiid::parse(id)) else { return };
        self.embedded_files = Some(Box::new(EmbeddedFilesDialog::new(Target::BoardFootprint(id), kit(&self.theme.c))));
        self.palette.form = None;
        self.ui.palette_open = false;
    }

    pub fn open_document_embedded_files(&mut self) {
        let Some(document) = self.footprint_editor.open.clone() else { return };
        self.embedded_files = Some(Box::new(EmbeddedFilesDialog::new(Target::Footprint(document), kit(&self.theme.c))));
        self.kept_form = self.palette.form.take().map(Box::new);
        self.ui.palette_open = false;
    }

    pub fn close_embedded_files(&mut self) {
        self.embedded_files = None;
        self.restore_kept_form();
    }

    pub fn close_embedded_files_ok(&mut self) {
        let Some(dialog) = self.embedded_files.as_ref() else { return };
        let target = dialog.target.clone();
        let mut calls: Vec<Call> = dialog.ops.iter().map(|op| op_call(&target, op)).collect();
        calls.extend(dialog.fonts.filter(|embed| self.engine_embedded_fonts(&target) != Some(*embed)).and_then(|embed| embedded_fonts_call(&target, embed)));
        match self.engine_apply_all(&calls) {
            Ok(_) => {
                self.embedded_files = None;
                self.restore_kept_form();
            }
            Err(error) => {
                if let Some(dialog) = self.embedded_files.as_mut() {
                    dialog.error = Some(error);
                }
            }
        }
    }

    pub fn embedded_file_list(&self) -> Vec<(String, &'static str)> {
        let (Some(dialog), Some(engine)) = (self.embedded_files.as_ref(), self.engine.as_ref()) else { return Vec::new() };
        staged_files(files_of(engine, &dialog.target), &dialog.ops)
    }

    pub fn embedded_fonts(&self) -> Option<bool> {
        let dialog = self.embedded_files.as_ref()?;
        dialog.fonts.or_else(|| self.engine_embedded_fonts(&dialog.target))
    }

    fn engine_embedded_fonts(&self, target: &Target) -> Option<bool> {
        let engine = self.engine.as_ref()?;
        match target {
            Target::Board => engine.design().board.as_ref().map(|_| engine.design().pcb().embedded_fonts),
            Target::Schematic => engine.design().schematic.as_ref().map(|schematic| schematic.embedded_fonts),
            Target::Footprint(document) => engine.design().document(document).ok().map(|doc| engine.design().footprint(doc).embedded_fonts),
            Target::BoardFootprint(id) => engine.design().board.as_ref().and_then(|_| engine.design().pcb().footprints.iter().find(|footprint| footprint.uuid == *id)).map(|footprint| footprint.embedded_fonts),
            Target::Symbol(_) => None,
        }
    }

    pub fn embedded_files_set_fonts(&mut self, embed: bool) {
        dialog(self).fonts = Some(embed);
    }

    pub fn embedded_files_select(&mut self, name: &str) {
        dialog(self).selected = Some(name.to_owned());
    }

    pub fn embedded_files_add(&mut self, path: &Path) {
        let files = self.embedded_file_list();
        let dialog = dialog(self);
        dialog.error = None;
        dialog.selected = Some(stage_add(&mut dialog.ops, &files, path));
    }

    pub fn embedded_files_remove(&mut self) {
        let Some(name) = dialog(self).selected.take() else { return };
        let dialog = dialog(self);
        dialog.error = None;
        stage_remove(&mut dialog.ops, name);
    }

    pub fn embedded_files_extract(&mut self, path: &Path) {
        let Some(name) = dialog(self).selected.clone() else { return };
        let (Some(engine), Some(dialog)) = (self.engine.as_ref(), self.embedded_files.as_mut()) else { return };
        dialog.status = Some(extract_status(engine, &dialog.target, &dialog.ops, &name, path));
    }
}

fn embedded_fonts_call(target: &Target, embed: bool) -> Option<Call> {
    let (command, args) = match target {
        Target::Board => ("board.set_embedded_fonts", json!({ "embed": embed })),
        Target::Schematic => ("sch.set_embedded_fonts", json!({ "embed": embed })),
        Target::Footprint(document) => ("footprint.set_embedded_fonts", json!({ "document": document, "embed": embed })),
        Target::BoardFootprint(id) => ("board.set_footprint_embedded_fonts", json!({ "selection": [id.to_string()], "embed": embed })),
        Target::Symbol(_) => return None,
    };
    Some(Call { command: command.to_owned(), args })
}

pub(crate) fn op_call(target: &Target, op: &Op) -> Call {
    match op {
        Op::Add(path) => target.call("add", json!({ "file": path.to_string_lossy() })),
        Op::Remove(name) => target.call("remove", json!({ "name": name })),
    }
}

pub(crate) fn staged_files(mut files: Vec<(String, &'static str)>, ops: &[Op]) -> Vec<(String, &'static str)> {
    for op in ops {
        match op {
            Op::Remove(name) => files.retain(|(held, _)| held != name),
            Op::Add(path) => {
                let name = file_name(path);
                if !files.iter().any(|(held, _)| *held == name) {
                    files.push((name.clone(), extension_label(&name)));
                }
            }
        }
    }
    files
}

pub(crate) fn stage_add(ops: &mut Vec<Op>, files: &[(String, &'static str)], path: &Path) -> String {
    let name = file_name(path);
    if !files.iter().any(|(held, _)| *held == name) {
        ops.push(Op::Add(path.to_path_buf()));
    }
    name
}

pub(crate) fn stage_remove(ops: &mut Vec<Op>, name: String) {
    match ops.iter().rposition(|op| matches!(op, Op::Add(path) if file_name(path) == name)) {
        Some(at) => {
            ops.remove(at);
        }
        None => ops.push(Op::Remove(name)),
    }
}

pub(crate) fn extract_status(engine: &kelvin_engine::core::Engine, target: &Target, ops: &[Op], name: &str, path: &Path) -> (String, bool) {
    let staged = ops.iter().rev().find_map(|op| match op {
        Op::Add(source) if file_name(source) == name => Some(source.clone()),
        _ => None,
    });
    let result = if let Some(source) = staged {
        std::fs::copy(&source, path).map(|_| ()).map_err(|error| format!("Could not write '{}': {error}", path.display()))
    } else {
        match target {
            Target::Board => engine.extract_board_embedded_file(name, path),
            Target::Schematic => engine.extract_schematic_embedded_file(name, path),
            Target::Footprint(document) => engine.extract_footprint_embedded_file(document, name, path),
            Target::BoardFootprint(id) => engine.extract_board_footprint_embedded_file(*id, name, path),
            Target::Symbol(lib_id) => {
                let (library, symbol) = lib_id.split_once(':').unwrap_or_default();
                engine.extract_symbol_embedded_file(library, symbol, name, path)
            }
        }
    };
    match result {
        Ok(()) => (format!("Extracted '{name}' to '{}'", path.display()), false),
        Err(error) => (error, true),
    }
}
