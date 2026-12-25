// Port of KiCad 10.0.8 pcbnew/import_gfx/dialog_import_graphics.cpp (the file field with its Browse button, and the size of the imported items).

use std::path::{Path, PathBuf};

use kelvin_engine::core::Engine;
use kelvin_engine::pcb::item::Drawing;
use rune::{Color, Cursor, El, col, el, row, text};
use serde_json::{Value, json};

use super::form::{DIALOG_LABEL_W, FIELD_H, Form, Input, Outcome, dialog_label_w, text_field};
use super::hotkeys::button;
use super::super::State;
use super::super::chrome::{Cut, cut};
use super::super::home::shown;
use super::super::model::{field_length, length};
use crate::theme::{Colors, motion, radius, text as ty};

const RECENT_SHOWN: usize = 5;
const ENTRIES_SHOWN: usize = 200;
const LIST_H: f32 = 156.0;

pub struct ImportDraft {
    pub dir: PathBuf,
    pub active_layer: String,
    pub native: Option<(f64, f64)>,
    pub shapes: usize,
    pub texts: usize,
    pub measured: String,
    pub browse: Option<PathBuf>,
    pub extensions: &'static [&'static str],
    pub field: &'static str,
}

impl ImportDraft {
    pub fn new(dir: PathBuf, active_layer: String) -> ImportDraft {
        ImportDraft { dir, active_layer, native: None, shapes: 0, texts: 0, measured: String::new(), browse: None, extensions: &["svg", "dxf"], field: "file" }
    }

    pub fn for_sheet_files(dir: PathBuf) -> ImportDraft {
        ImportDraft { extensions: &["kicad_sch"], ..ImportDraft::new(dir, String::new()) }
    }

    pub fn for_netlist(dir: PathBuf) -> ImportDraft {
        ImportDraft { extensions: &["net", "xml"], field: "netlist", ..ImportDraft::new(dir, String::new()) }
    }

    pub fn for_command(s: &State, command: &str) -> Option<Box<ImportDraft>> {
        let extensions: &'static [&'static str] = match command {
            "board.add_microwave_polygon" => &[],
            "board.add_reference_image" => &["png", "jpg", "jpeg", "gif", "bmp"],
            _ => return None,
        };
        let dir = s.engine.as_ref().map(|engine| engine.design().dir.clone()).unwrap_or_default();
        Some(Box::new(ImportDraft { extensions, ..ImportDraft::new(dir, String::new()) }))
    }

    pub fn imports_graphics(&self) -> bool {
        self.extensions.contains(&"svg")
    }

    pub fn lists(&self, path: &Path) -> bool {
        self.extensions.is_empty() || path.extension().and_then(|extension| extension.to_str()).is_some_and(|extension| self.extensions.iter().any(|listed| extension.eq_ignore_ascii_case(listed)))
    }

    fn resolve(&self, file: &str) -> PathBuf {
        let path = Path::new(file.trim());
        if path.is_absolute() { path.to_path_buf() } else { self.dir.join(path) }
    }

    fn shown_path(&self, path: &Path) -> String {
        path.strip_prefix(&self.dir).unwrap_or(path).to_string_lossy().replace('\\', "/")
    }
}

fn text_of(form: &Form, name: &str) -> String {
    form.fields.iter().find(|field| field.def.name == name).and_then(|field| if let Input::Text(edit) = &field.input { Some(edit.text.clone()) } else { None }).unwrap_or_default()
}

fn scale_of(form: &Form) -> Option<f64> {
    form.values().get("scale").and_then(Value::as_f64).filter(|scale| *scale > 0.0)
}

fn refresh_size(form: &mut Form, skip: &str) {
    let Some((width, height)) = form.import.as_ref().and_then(|draft| draft.native) else {
        for name in ["width", "height"] {
            form.fill(name, "");
        }
        return;
    };
    let Some(scale) = scale_of(form) else { return };
    for (name, native) in [("width", width), ("height", height)] {
        if name != skip {
            let shown = trim(&field_length((native * scale).round() as i64, form.units));
            form.fill(name, &shown);
        }
    }
}

pub fn link_size(form: &mut Form, name: &str) {
    let Some((width, height)) = form.import.as_ref().and_then(|draft| draft.native) else { return };
    match name {
        "scale" => refresh_size(form, ""),
        "width" | "height" => {
            let native = if name == "width" { width } else { height };
            let Some(typed) = form.values().get(name).and_then(Value::as_i64).filter(|nm| *nm > 0) else { return };
            if native > 0.0 {
                form.fill_number("scale", typed as f64 / native);
                refresh_size(form, name);
            }
        }
        _ => {}
    }
}

pub fn measure(form: &mut Form, engine: &Engine) {
    if form.name != "board.import_graphics" {
        return;
    }
    let Some(draft) = form.import.as_ref() else { return };
    let mut args = form.call().args;
    args["scale"] = json!(1.0);
    if let Some(map) = args.as_object_mut() {
        map.remove("origin");
    }
    let key = if text_of(form, "file").trim().is_empty() { String::new() } else { args.to_string() };
    if draft.measured == key {
        return;
    }
    let found = if key.is_empty() { None } else { engine.import_graphics_preview(&args).ok() };
    let Some(draft) = form.import.as_mut() else { return };
    draft.measured = key;
    (draft.native, draft.shapes, draft.texts) = match found {
        Some(imported) => {
            let texts = imported.items.iter().filter(|item| matches!(item, Drawing::Text(_))).count();
            let micrometres = |nm: i64| (nm as f64 / 1000.0).round() * 1000.0;
            (Some((micrometres(imported.bounds.width()), micrometres(imported.bounds.height()))), imported.items.len() - texts, texts)
        }
        None => (None, 0, 0),
    };
    refresh_size(form, "");
}

pub fn remember_file(form: &mut Form) {
    let field = form.import.as_ref().map_or("file", |draft| draft.field);
    let file = text_of(form, field).trim().to_owned();
    if file.is_empty() {
        return;
    }
    let mut files: Vec<String> = text_of(form, "recent").lines().filter(|line| *line != file && !line.is_empty()).map(str::to_owned).collect();
    files.insert(0, file);
    files.truncate(RECENT_SHOWN);
    form.fill("recent", &files.join("\n"));
}

fn trim(number: &str) -> String {
    if number.contains('.') { number.trim_end_matches('0').trim_end_matches('.').to_owned() } else { number.to_owned() }
}

fn readout(form: &Form) -> Option<String> {
    let draft = form.import.as_ref()?;
    let (width, height) = draft.native?;
    let scale = scale_of(form)?;
    let units = form.units;
    let size = |nm: f64| length((nm * scale).round() as i64, units).0;
    let unit = units.short_name();
    let plural = |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    let mut held = vec![plural(draft.shapes, "shape", "shapes")];
    if draft.texts > 0 {
        held.push(plural(draft.texts, "text", "texts"));
    }
    Some(format!("{}, {} \u{d7} {} {unit} at scale {}", held.join(" and "), size(width), size(height), trim(&format!("{scale:.6}"))))
}

pub fn summary(form: &Form) -> String {
    let Some(draft) = form.import.as_ref() else { return String::new() };
    let sheet = form.name != "board.import_graphics";
    let items = match &form.outcome {
        Outcome::Preview(diff) if sheet => diff.added.len(),
        _ => draft.shapes + draft.texts,
    };
    let held = if sheet {
        format!("{items} {}", if items == 1 { "item" } else { "items" })
    } else if draft.texts == 0 {
        format!("{} {}", draft.shapes, if draft.shapes == 1 { "shape" } else { "shapes" })
    } else {
        format!("{items} items")
    };
    let grouped = form.values().get("group").and_then(Value::as_bool).unwrap_or(false) && items >= 2;
    let unit = form.units.short_name();
    let after = if form.values().get("placement").and_then(Value::as_str) == Some("position") {
        let base = format!("They land at X {} {unit}, Y {} {unit}.", text_of(form, "x").trim(), text_of(form, "y").trim());
        match (draft.native, scale_of(form), form.values().get("x").and_then(Value::as_i64), form.values().get("y").and_then(Value::as_i64)) {
            (Some((width, height)), Some(scale), Some(x), Some(y)) => {
                let at = |nm: f64| trim(&field_length(nm.round() as i64, form.units));
                format!("{base} Bounding box {} to {} {unit} by {} to {} {unit}.", at(x as f64), at(x as f64 + width * scale), at(y as f64), at(y as f64 + height * scale))
            }
            _ => base,
        }
    } else if sheet {
        "They land at the last point of the pointer on the sheet.".to_owned()
    } else {
        "They follow the pointer until you click.".to_owned()
    };
    format!("Imports {held}{}. {after}", if grouped { " in one group" } else { "" })
}

fn recent(form: &Form) -> Vec<String> {
    let Some(draft) = form.import.as_ref() else { return Vec::new() };
    text_of(form, "recent").lines().filter(|line| !line.is_empty() && draft.resolve(line).is_file()).map(str::to_owned).collect()
}

fn with_form(s: &mut State, act: impl FnOnce(&mut Form)) {
    if let Some(form) = s.palette.form.as_mut() {
        act(form);
    }
}

fn choose(s: &mut State, file: String) {
    with_form(s, |form| {
        let field = form.import.as_ref().map_or("file", |draft| draft.field);
        form.fill(field, &file);
        if let Some(draft) = form.import.as_mut() {
            draft.browse = None;
        }
    });
    super::form::check(s);
}

pub fn show_browse(form: &mut Form) {
    let Some(draft) = form.import.as_mut() else { return };
    draft.browse = Some(draft.dir.clone());
}

fn toggle_browse(s: &mut State) {
    with_form(s, |form| {
        let Some(field) = form.import.as_ref().map(|draft| draft.field) else { return };
        let file = text_of(form, field);
        let Some(draft) = form.import.as_mut() else { return };
        draft.browse = match draft.browse {
            Some(_) => None,
            None => Some(draft.resolve(&file).parent().filter(|dir| dir.is_dir() && !file.trim().is_empty()).map_or_else(|| draft.dir.clone(), Path::to_path_buf)),
        };
    });
}

fn open_folder(s: &mut State, dir: PathBuf) {
    with_form(s, |form| {
        if let Some(draft) = form.import.as_mut() {
            draft.browse = Some(dir);
        }
    });
}

fn entries(dir: &Path, draft: &ImportDraft) -> Option<Vec<(PathBuf, bool)>> {
    let mut found: Vec<(PathBuf, bool)> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .filter(|entry| !entry.file_name().to_string_lossy().starts_with('.'))
        .filter_map(|entry| {
            let path = entry.path();
            let folder = path.is_dir();
            (folder || draft.lists(&path)).then_some((path, folder))
        })
        .collect();
    found.sort_by_key(|(path, folder)| (!*folder, path.file_name().map(|name| name.to_string_lossy().to_lowercase())));
    found.truncate(ENTRIES_SHOWN);
    Some(found)
}

fn entry_row(key: String, label: String, folder: bool, c: &Colors) -> El {
    let spoken = if folder { format!("Open folder {}", label.trim_end_matches('/')) } else { format!("Choose {label}") };
    row().key(key)
        .role("button")
        .label(spoken)
        .h(26.0)
        .px(8.0)
        .gap(8.0)
        .items_center()
        .radius(radius::ROW)
        .hover(c.hover)
        .press(c.pressed)
        .cursor(Cursor::Pointer)
        .focusable(true)
        .motion(motion::FAST)
        .child(cut(text(&label).font(ty::LABEL).color(if folder { c.ink_muted } else { c.ink }), &label, Cut::Middle).grow(1.0).min_w(0.0))
}

fn browse_panel(form: &Form, dir: &Path, c: &Colors) -> El {
    let mut rows: Vec<El> = Vec::new();
    if let Some(parent) = dir.parent() {
        let parent = parent.to_path_buf();
        rows.push(entry_row("import-up".into(), "\u{2191} Up one folder".into(), true, c).label("Up one folder").on_press(move |s: &mut State| open_folder(s, parent.clone())));
    }
    let kinds = if form.import.as_ref().is_some_and(|draft| draft.imports_graphics()) { "SVG or DXF" } else { "schematic" };
    match form.import.as_ref().and_then(|draft| entries(dir, draft)) {
        None => rows.push(el().h(26.0).px(8.0).items_center().child(text("This folder cannot be read.").font(ty::LABEL).color(c.error))),
        Some(found) if found.is_empty() => rows.push(el().h(26.0).px(8.0).items_center().child(text(format!("No folders and no {kinds} files here.")).font(ty::LABEL).color(c.ink_muted))),
        Some(found) => {
            let shown = |path: &Path| form.import.as_ref().map_or_else(|| path.to_string_lossy().into_owned(), |draft| draft.shown_path(path));
            for (at, (path, folder)) in found.into_iter().enumerate() {
                let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
                if folder {
                    rows.push(entry_row(format!("import-entry-{at}"), format!("{name}/"), true, c).on_press(move |s: &mut State| open_folder(s, path.clone())));
                } else {
                    let file = shown(&path);
                    rows.push(entry_row(format!("import-entry-{at}"), name, false, c).on_press(move |s: &mut State| choose(s, file.clone())));
                }
            }
        }
    }
    col().key("import-browse-panel")
        .w_full()
        .gap(4.0)
        .child(cut(text(shown(dir)).font(ty::LABEL).color(c.ink_muted), dir.display().to_string(), Cut::Middle))
        .child(crate::shell::chrome::scrolled(col().key("import-browse-list").w_full().h(LIST_H).px(4.0).py(4.0).fill(c.well).radius(radius::ROW).border(0.5, c.edge)).children(rows))
}

fn recent_chip(at: usize, file: &str, c: &Colors) -> El {
    let name = Path::new(file).file_name().map_or_else(|| file.to_owned(), |name| name.to_string_lossy().into_owned());
    let file = file.to_owned();
    el().key(format!("import-recent-{at}"))
        .h(24.0)
        .px(8.0)
        .center()
        .radius(radius::ROW)
        .border(0.5, c.rule)
        .hover(c.hover)
        .press(c.pressed)
        .cursor(Cursor::Pointer)
        .focusable(true)
        .role("button")
        .label(format!("Recent file {name}"))
        .help(&file)
        .fill(Color::TRANSPARENT)
        .motion(motion::FAST)
        .on_press(move |s: &mut State| choose(s, file.clone()))
        .child(text(name).font(ty::LABEL).color(c.ink_muted))
}

pub fn file_row(form: &Form, index: usize, t: &crate::theme::Theme) -> Option<El> {
    let c = &t.c;
    let draft = form.import.as_ref()?;
    let field = &form.fields[index];
    let Input::Text(edit) = &field.input else { return None };
    if field.def.name != draft.field {
        return None;
    }
    let browse = button("import-browse", if draft.browse.is_some() { "Close" } else { "Browse\u{2026}" }, false, &t.kit).on_press(toggle_browse);
    let input = row().gap(8.0).items_center().w_full().child(text_field(field, index, edit, form.units, c).grow(1.0).min_w(0.0)).child(browse);
    let status = match (&field.error, readout(form)) {
        (Some(error), _) => Some(text(error).font(ty::LABEL).color(c.error).wrap()),
        (None, Some(held)) => Some(text(held).font(ty::LABEL).color(c.ink_muted).wrap()),
        (None, None) => None,
    };
    let files = recent(form);
    let recents = (!files.is_empty()).then(|| {
        row().gap(crate::theme::step::S1H).items_center().flex_wrap().child(text("Recent").font(ty::LABEL).color(c.ink_muted)).children(files.iter().enumerate().map(|(at, file)| recent_chip(at, file, c)))
    });
    let body = col().gap(crate::theme::step::S1H).grow(1.0).min_w(0.0).child(input).children(status).children(recents).children(draft.browse.as_ref().map(|dir| browse_panel(form, dir, c)));
    if form.dialog.is_none() {
        let head = row()
            .gap(crate::theme::step::S1H)
            .items_center()
            .child(text(&field.label).font(ty::LABEL_STRONG).color(c.ink))
            .children(field.def.required.then(|| text("required").font(ty::LABEL).color(c.ink_muted)));
        return Some(col().key("field-file").gap(crate::theme::step::S1H).w_full().child(head).child(body));
    }
    let label_w = form.dialog.map_or(DIALOG_LABEL_W, |dialog| dialog_label_w(dialog, form));
    let label = row().w(label_w).h(FIELD_H).items_center().help(field.def.description).child(text(&field.label).font(ty::LABEL).color(c.ink).w_full().wrap());
    Some(col().key("field-file").w_full().child(row().gap(12.0).items_start().child(label).child(body)))
}
