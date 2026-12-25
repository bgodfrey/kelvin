use std::path::{Path, PathBuf};

use kelvin_engine::fab::choice;
use kelvin_plugins::{ParamKind, Runtime, Scope};
use rune::{Color, Cursor, El, FileDialogOptions, Key, KeyEvent, ScrollSpec, Tx, col, el, row, spacer, text, text_input};
use rune_kit::glyphs;

use super::super::chrome::{self, Cut, Weight, cut};
use super::super::keymap::Action;
use super::super::{State, inspector, parts};
use super::params::{Consent, Field, abilities};
use crate::project_manager::files;
use crate::theme::{Colors, radius, space, step, text as ty};
use crate::shell::explain::{ErrorKind, describe, details, explain};

const NAME_W: f32 = 112.0;
const UNIT_W: f32 = 20.0;
const RUN: &str = "plugin-run";
const SHOW_FILES: &str = "plugin-show-files";
const WRITTEN: usize = 5;
const SEGMENT_PAD: f32 = 8.0;
const SEGMENT_GAP: f32 = 2.0;
const SEGMENT_CHARACTER: f32 = 6.5;
pub(super) const OUTCOME_H: f32 = 280.0;
const ASSEMBLY: &str = "ibom";

fn field_key(at: usize) -> String {
    format!("plugin-field{at}")
}

impl State {
    pub fn open_plugin(&mut self, id: &str, tx: &mut Tx) {
        if self.tour_closed() {
            return;
        }
        if id == ASSEMBLY && self.native.plugin(id).is_some_and(|plugin| plugin.scope == Scope::BuiltIn) {
            self.open_assembly(tx);
            return;
        }
        self.open_plugin_form(id, tx);
    }

    pub(super) fn open_plugin_form(&mut self, id: &str, tx: &mut Tx) {
        self.native.watch.iter().for_each(super::watch::Watch::wake);
        self.close_assembly();
        let fresh = self.native.panel.as_ref().filter(|panel| panel.id == id).is_none();
        let mut panel = super::Panel::of(&self.native, id, self.native.panel.as_ref().filter(|panel| panel.id == id));
        if fresh && id == "fab-bundle" {
            if let Some(house) = self
                .engine
                .as_ref()
                .and_then(|engine| engine.project.as_ref())
                .and_then(|project| choice::read(&project.file))
                .map(|remembered| remembered.house().name())
            {
                panel.remembered_house(house);
            }
        }
        let first = panel.fields.iter().position(|field| field.param.kind != ParamKind::Bool).or_else(|| (!panel.fields.is_empty()).then_some(0));
        let from_project = self.native.plugin(id).is_some_and(|plugin| plugin.scope == Scope::Project);
        let direct = panel.fields.is_empty() && panel.said.is_none() && !from_project;
        let asking = panel.consent.is_some();
        self.native.panel = Some(panel);
        self.ui.panels = true;
        match first {
            _ if asking => tx.focus_when_shown(SHOW_FILES, true),
            Some(at) => tx.focus_when_shown(field_key(at), true),
            None => tx.focus_when_shown(RUN, true),
        }
        if direct {
            self.run_panel_plugin();
        }
    }

    pub(super) fn close_plugin(&mut self) {
        self.cancel_plugin_run();
        self.native.panel = None;
    }

    fn pick_suggestion(&mut self, at: usize, chosen: String) {
        let Some(panel) = self.native.panel.as_mut() else { return };
        if let Some(field) = panel.fields.get_mut(at) {
            field.text = rune::TextEdit::new(chosen);
        }
        panel.listing = None;
    }

    fn flip_field(&mut self, at: usize) {
        if let Some(field) = self.native.panel.as_mut().and_then(|panel| panel.fields.get_mut(at)) {
            field.on = !field.on;
        }
    }

    fn choose_field(&mut self, at: usize, step: Option<isize>, choice: Option<String>) {
        let Some(field) = self.native.panel.as_mut().and_then(|panel| panel.fields.get_mut(at)) else { return };
        let choices = &field.param.choices;
        let next = choice.or_else(|| {
            let now = choices.iter().position(|choice| *choice == field.text.text)? as isize;
            choices.get((now + step?).rem_euclid(choices.len() as isize) as usize).cloned()
        });
        if let Some(next) = next {
            field.text = rune::TextEdit::new(next);
        }
    }

    fn browse_field(&mut self, at: usize, tx: &mut Tx) {
        let Some(panel) = self.native.panel.as_ref() else { return };
        let Some(field) = panel.fields.get(at) else { return };
        let plugin = panel.id.clone();
        let name = field.param.name.clone();
        let directory = self.engine.as_ref().map(|engine| engine.design().dir.clone()).filter(|dir| !dir.as_os_str().is_empty());
        let mut options = FileDialogOptions { title: field.param.title(), directory, ..FileDialogOptions::default() };
        if !field.param.extensions.is_empty() {
            let extensions: Vec<&str> = field.param.extensions.iter().map(String::as_str).collect();
            options = options.filter(field.param.title(), &extensions);
        }
        let project = self.engine_nonce;
        tx.open_file(options, move |s: &mut State, result: rune::FileDialogResult, _: &mut Tx| {
            if s.engine_nonce != project {
                return;
            }
            if let Ok(Some(chosen)) = result {
                s.fill_field(&plugin, &name, &chosen);
            }
        });
    }

    fn fill_field(&mut self, plugin: &str, name: &str, chosen: &Path) {
        let Some(panel) = self.native.panel.as_mut().filter(|panel| panel.id == plugin) else { return };
        if let Some(field) = panel.fields.iter_mut().find(|field| field.param.name == name) {
            field.text = rune::TextEdit::new(chosen.display().to_string());
            panel.said = None;
        }
    }

    pub(super) fn choose_project_folder(&self, tx: &mut Tx, accept: impl FnOnce(&mut State, &Path, &mut Tx) + 'static) {
        let Some(engine) = &self.engine else { return };
        let project = self.engine_nonce;
        let root = engine.design().dir.clone();
        let options = FileDialogOptions { title: "Choose a folder in this project".into(), directory: Some(root.clone()), ..FileDialogOptions::default() };
        tx.open_folder(options, move |s: &mut State, result, tx| {
            if s.engine_nonce != project {
                return;
            }
            let chosen = match result {
                Ok(Some(path)) => path,
                Ok(None) => return,
                Err(_) => {
                    s.say(crate::shell::feedback::Kind::Refusal { near: None }, "Could not open the folder picker", "Try choosing the folder again.");
                    return;
                }
            };
            let Some(engine) = &s.engine else { return };
            let relative = chosen.strip_prefix(&root).ok().and_then(Path::to_str).map(|path| if path.is_empty() { "." } else { path });
            let Some(folder) = relative.filter(|path| path.trim() == *path && kelvin_plugins::inside(engine, "Output folder", path).is_ok()) else {
                s.say(crate::shell::feedback::Kind::Refusal { near: None }, "Cannot use this folder", "Choose a writable folder inside the project, outside its history and settings folders.");
                return;
            };
            accept(s, Path::new(folder), tx);
        });
    }

    fn choose_output_folder(&mut self, tx: &mut Tx) {
        let Some(panel) = &self.native.panel else { return };
        let plugin = panel.id.clone();
        self.choose_project_folder(tx, move |s, folder, tx| {
            if plugin == "panelizer" {
                let Some((board, _)) = s.engine.as_ref().and_then(|engine| engine.design().board.as_ref()) else { return };
                let name = s.native.panel.as_ref()
                    .and_then(|panel| panel.fields.iter().find(|field| field.param.name == "output"))
                    .and_then(|field| Path::new(field.text.text.trim()).file_name())
                    .map_or_else(|| format!("{}-panel.kicad_pcb", board.file_stem().unwrap_or_default().to_string_lossy()), |name| name.to_string_lossy().into_owned());
                s.fill_field(&plugin, "output", &folder.join(name));
            } else {
                s.fill_field(&plugin, "folder", folder);
            }
            tx.focus_when_shown(RUN, true);
        });
    }

    fn trust_and_run(&mut self) {
        let Some(dir) = self.native.panel.as_ref().and_then(|panel| self.native.plugin(&panel.id)).map(|plugin| plugin.dir.clone()) else { return };
        match kelvin_plugins::trust(&dir) {
            Ok(()) => {
                if let Some(panel) = self.native.panel.as_mut() {
                    panel.consent = None;
                }
                self.run_panel_plugin();
            }
            Err(failure) => self.say_error(explain(ErrorKind::Plugin, &failure.to_string(), None)),
        }
    }
}

fn input_key(s: &mut State, at: usize, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if s.agents.pending.is_some()
        && let Some(answer) = s.keymap.actions(ev, tx, s.area()).into_iter().find(|action| matches!(action, Action::AcceptProposal | Action::RejectProposal))
    {
        s.run(answer);
        return true;
    }
    if s.agents.run_card.is_some()
        && let Some(answer) = s.keymap.actions(ev, tx, s.area()).into_iter().find(|action| matches!(action, Action::KeepAgentRun | Action::UndoAgentRun))
    {
        s.run(answer);
        return true;
    }
    let suggested = s.plugin_suggestions(at);
    let running = s.native.running();
    let Some(panel) = s.native.panel.as_mut() else { return false };
    let listed = panel.listing == Some(at) && !suggested.is_empty();
    match ev.key {
        Key::Enter if listed && !ev.mods.cmd => {
            let chosen = suggested[panel.pick.min(suggested.len() - 1)].clone();
            s.pick_suggestion(at, chosen);
        }
        Key::Enter if !ev.mods.cmd => s.run_panel_plugin(),
        Key::Escape if listed => panel.listing = None,
        Key::Escape if running => s.cancel_plugin_run(),
        Key::Escape => {
            s.close_plugin();
            tx.focus("canvas0", false);
        }
        Key::Down if listed => panel.pick = (panel.pick + 1).min(suggested.len() - 1),
        Key::Up if listed => panel.pick = panel.pick.saturating_sub(1),
        Key::Up | Key::Down => {
            let field = &mut panel.fields[at];
            if matches!(field.param.kind, ParamKind::Net | ParamKind::Layer) {
                panel.listing = Some(at);
                panel.pick = 0;
                return true;
            }
            let Some(next) = super::super::number_step::step_field(&field.text.text, None, ev.key == Key::Up, ev.mods.shift) else { return false };
            field.text = rune::TextEdit::new(next);
        }
        Key::Tab => {
            panel.listing = None;
            return false;
        }
        _ => return false,
    }
    true
}

fn control_key(s: &mut State, at: usize, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let toggle = s.native.panel.as_ref().and_then(|panel| panel.fields.get(at)).is_some_and(|field| field.param.kind == ParamKind::Bool);
    match &ev.key {
        Key::Text(t) if t == " " && toggle => s.flip_field(at),
        Key::Text(t) if t == " " => s.choose_field(at, Some(1), None),
        Key::Left if !toggle => s.choose_field(at, Some(-1), None),
        Key::Right if !toggle => s.choose_field(at, Some(1), None),
        Key::Enter if !ev.mods.cmd => s.run_panel_plugin(),
        Key::Escape => {
            s.close_plugin();
            tx.focus("canvas0", false);
        }
        _ => return false,
    }
    true
}

fn input(at: usize, field: &Field, c: &Colors) -> El {
    let placeholder: &str = match field.param.kind {
        ParamKind::Ref => "Selection",
        ParamKind::Net => "Net name",
        ParamKind::Layer => "Layer name",
        _ => &field.param.zero,
    };
    let figure = matches!(field.param.kind, ParamKind::LengthMm | ParamKind::Int);
    let input = text_input(&field.text, if figure { ty::FIGURE } else { ty::MONO })
        .color(c.ink)
        .placeholder(placeholder, c.ink_muted)
        .key(field_key(at))
        .label(field.param.title())
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .px(space::ROW_PAD)
        .h(space::FIELD_H)
        .radius(radius::ROW)
        .fill(c.hover)
        .caret(c.accent, c.accent_wash)
        .on_edit(move |s: &mut State| &mut s.native.panel.as_mut().expect("the field is shown").fields[at].text)
        .on_input_change(move |s: &mut State, _| {
            if let Some(panel) = s.native.panel.as_mut() {
                panel.listing = Some(at);
                panel.pick = 0;
                panel.said = None;
            }
        })
        .on_input_key(move |s: &mut State, ev, tx| input_key(s, at, ev, tx));
    described(input, &field.param.description)
}

fn described(e: El, description: &str) -> El {
    if description.is_empty() { e } else { e.help(description.to_string()) }
}

fn segments(at: usize, field: &Field, c: &Colors) -> El {
    let parts = field.param.choices.iter().enumerate().map(|(index, choice)| {
        let on = *choice == field.text.text;
        let pick = choice.clone();
        row().key(format!("plugin-choice{at}-{index}"))
            .h(22.0)
            .px(SEGMENT_PAD)
            .items_center()
            .radius(radius::TIP)
            .fill(if on { c.active } else { Color::TRANSPARENT })
            .hover(c.hover)
            .press(c.pressed)
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut State| s.choose_field(at, None, Some(pick.clone())))
            .child(text(choice.clone()).font(ty::LABEL).color(if on { c.ink } else { c.ink_muted }))
    });
    row().key(field_key(at))
        .grow(1.0)
        .min_w(0.0)
        .flex_wrap()
        .gap(SEGMENT_GAP)
        .radius(radius::TIP)
        .focusable(true)
        .role("radiogroup")
        .label(format!("{}: {}", field.param.title(), field.text.text))
        .on_key(move |s: &mut State, ev, tx| control_key(s, at, ev, tx))
        .children(parts)
}

fn fits_beside(choices: &[String]) -> bool {
    let room = inspector::WIDTH - NAME_W - 4.0 * space::ROW_PAD;
    choices.iter().map(|choice| choice.chars().count() as f32 * SEGMENT_CHARACTER + 2.0 * SEGMENT_PAD + SEGMENT_GAP).sum::<f32>() <= room
}

fn field_row(at: usize, field: &Field, c: &Colors) -> El {
    let name = field.param.title();
    let label = |width: f32| text(name.clone()).font(ty::LABEL).color(c.ink_muted).w(width).shrink().max_lines(1).truncate().help_when_truncated(name.clone());
    let base = row().min_h(space::ROW_H).px(space::ROW_PAD).py(2.0).gap(8.0).items_center().radius(radius::ROW);
    match field.param.kind {
        ParamKind::Bool => described(base, &field.param.description)
            .key(field_key(at))
            .cursor(Cursor::Pointer)
            .hover(c.hover)
            .press(c.pressed)
            .focusable(true)
            .role("switch")
            .label(format!("{name}: {}", if field.on { "on" } else { "off" }))
            .on_press(move |s: &mut State| s.flip_field(at))
            .on_key(move |s: &mut State, ev, tx| control_key(s, at, ev, tx))
            .child(label(0.0).grow(1.0))
            .child(inspector::switch(Some(field.on), c)),
        ParamKind::Choice if fits_beside(&field.param.choices) => base.child(label(NAME_W)).child(segments(at, field, c).justify_end()),
        ParamKind::Choice => col().px(space::ROW_PAD).py(4.0).gap(4.0).child(row().child(label(0.0).grow(1.0))).child(row().ml(-SEGMENT_PAD).child(segments(at, field, c))),
        kind => {
            let unit = matches!(kind, ParamKind::LengthMm | ParamKind::Int).then(|| text(if kind == ParamKind::LengthMm { "mm" } else { "" }).font(ty::LABEL).color(c.ink_muted).w(UNIT_W));
            let browse = (kind == ParamKind::File).then(|| {
                chrome::icon_button(c, format!("plugin-browse{at}"), &glyphs::FOLDER, space::ROW_H, false)
                    .focusable(true)
                    .role("button")
                    .label(format!("Choose the {}", name.to_lowercase()))
                    .help("Choose a file")
                    .on_press_tx(move |s: &mut State, tx| s.browse_field(at, tx))
            });
            let control = row().grow(1.0).min_w(0.0).gap(step::S1H).items_center().child(input(at, field, c)).children(unit).children(browse);
            parts::field_row(label(NAME_W), control, false).min_h(space::ROW_H).gap(space::ROW_PAD).px(space::ROW_PAD)
        }
    }
}

fn selection_hint(s: &State, field: &Field, c: &Colors) -> Option<El> {
    if field.param.kind != ParamKind::Ref || !field.text.text.trim().is_empty() {
        return None;
    }
    let refs = s.selected_references();
    let said = match refs.len() {
        0 => "Select parts, or type references such as R1,C*".to_string(),
        count if count <= 4 => format!("Selected: {}", refs.join(", ")),
        count => format!("Selected: {}, and {} more", refs[..3].join(", "), count - 3),
    };
    Some(row().pl(space::ROW_PAD + NAME_W + 8.0).pr(space::ROW_PAD).pb(4.0).child(text(said).font(ty::MICRO).color(c.ink_muted).wrap().grow(1.0).min_w(0.0)))
}

fn suggestions(s: &State, at: usize, c: &Colors) -> Option<El> {
    let panel = s.native.panel.as_ref()?;
    if panel.listing != Some(at) {
        return None;
    }
    let found = s.plugin_suggestions(at);
    if found.is_empty() {
        return None;
    }
    let pick = panel.pick.min(found.len() - 1);
    let rows = found.into_iter().enumerate().map(|(index, name)| {
        let chosen = name.clone();
        row().key(format!("plugin-suggest{index}"))
            .h(24.0)
            .px(space::ROW_PAD)
            .items_center()
            .radius(radius::TIP)
            .fill(if index == pick { c.active } else { Color::TRANSPARENT })
            .hover(c.hover)
            .press(c.pressed)
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut State| s.pick_suggestion(at, chosen.clone()))
            .child(Cut::Middle.text(name).font(ty::MONO).color(c.ink))
    });
    Some(col().ml(space::ROW_PAD + NAME_W + 8.0).mr(space::ROW_PAD).mb(4.0).padding(2.0).radius(radius::ROW).fill(c.well).children(rows))
}

fn write_failure(s: &State, panel: &super::Panel, failure: &kelvin_plugins::Failure, open: bool) -> Option<El> {
    use crate::shell::explain::{ErrorKind, describe};

    let engine = s.engine.as_ref()?;
    if s.native.plugin(&panel.id)?.scope != Scope::BuiltIn {
        return None;
    }
    let value = |name: &str| panel.fields.iter().find(|field| field.param.name == name).map_or("", |field| field.text.text.trim());
    let project = || engine.design().dir.file_name().map_or_else(|| "Project folder".to_owned(), |name| name.to_string_lossy().into_owned());
    let (title, folder) = match panel.id.as_str() {
        "panelizer" => {
            let folder = Path::new(value("output")).parent().and_then(Path::file_name);
            ("Could not write the panel files", folder.map_or_else(project, |name| name.to_string_lossy().into_owned()))
        }
        "fab-bundle" => {
            let folder = value("folder");
            let name = if folder.is_empty() { value("house").to_ascii_lowercase() } else { Path::new(folder).file_name().map_or_else(project, |name| name.to_string_lossy().into_owned()) };
            ("Could not write the fabrication files", name)
        }
        _ => return None,
    };
    let mut issue = describe(ErrorKind::CannotWrite, &failure.to_string(), Some(Path::new(&folder)));
    issue.cause = match failure.error.as_str() {
        "bad arguments" if failure.cause.contains("under its own name") => format!("The panel in “{folder}” would overwrite a source board."),
        "the file exists" | "the file belongs to a design" | "the file holds something else" => format!("A file in “{folder}” already exists and cannot be replaced."),
        "bad output path" => format!("“{folder}” is not an allowed output folder. Choose a folder inside the project, outside its history and settings folders."),
        "the folder cannot be guarded" => format!("“{folder}” contains too many files or too much data to back up."),
        "cannot write the file" | "cannot replace the file" | "the fab export failed" => issue.cause,
        _ => return None,
    };
    Some(write_card(s, title, issue, open, |s| {
        if let Some(said) = s.native.panel.as_mut().and_then(|panel| panel.said.as_mut()) {
            said.details_open = !said.details_open;
        }
    }, State::choose_output_folder))
}

pub(super) fn write_card(s: &State, title: &'static str, issue: crate::shell::explain::Explained, open: bool, toggle: fn(&mut State), choose: fn(&mut State, &mut Tx)) -> El {
    let c = &s.theme.c;
    let toggle = row().key("plugin-details")
        .gap(step::S1)
        .min_h(space::BUTTON_H)
        .items_center()
        .role("button")
        .label("Details")
        .expanded(open)
        .focusable(true)
        .cursor(Cursor::Pointer)
        .on_press(toggle)
        .child(chrome::disclosure(c, open))
        .child(text("Details").font(ty::LABEL).color(c.ink_muted));
    let choose = chrome::button(&s.theme.kit, "plugin-choose-folder", "Choose folder…", Weight::Secondary).on_press_tx(choose);
    col().key("plugin-write-failure")
        .role("alert")
        .min_w(0.0)
        .gap(step::S1)
        .child(text(title).font(ty::BODY_STRONG).color(c.ink).wrap())
        .child(text(issue.cause).font(ty::LABEL).color(c.ink).wrap_anywhere())
        .child(row().gap(space::BUTTON_GAP).flex_wrap().items_center().child(choose).child(toggle))
        .children(open.then(|| text(issue.details).font(ty::LABEL).color(c.ink_muted).wrap_anywhere()))
}

fn report(s: &State, c: &Colors) -> Option<El> {
    if s.agents.pending.as_ref().is_some_and(|pending| pending.session == 0) {
        return None;
    }
    let panel = s.native.panel.as_ref()?;
    let said = panel.said.as_ref()?;
    let block = col().w_full().min_w(0.0).px(space::DIALOG_PAD).py(step::S2).gap(step::S1).border_sides([0.5, 0.0, 0.0, 0.0], c.rule);
    let line = |words: String, ink: Color, font: rune::TextStyle| row().min_w(0.0).child(text(words).font(font).color(ink).wrap_anywhere().grow(1.0).min_w(0.0));
    if said.cancelled {
        return Some(block.child(line("Stopped. The design is as it was.".into(), c.ink_muted, ty::LABEL)));
    }
    if let Some(card) = said.failure.as_ref().and_then(|failure| write_failure(s, panel, failure, said.details_open)) {
        return Some(block.child(card));
    }
    let Some(failure) = &said.failure else {
        if said.summary.is_empty() && said.lines.is_empty() && said.files.is_empty() {
            return Some(block.child(line("The run finished with no changes.".into(), c.ink_muted, ty::LABEL)));
        }
        let picture = said.picture.as_ref().map(|picture| row().key("plugin-picture").pb(4.0).child(el().w_full().radius(radius::TIP).border(0.5, c.edge).pixels(picture).role("img").label("The result of the run")));
        return Some(block.children(said.summary.iter().map(|words| line(words.clone(), c.ink, ty::LABEL))).children(said.lines.iter().map(|words| line(words.clone(), c.ink_muted, ty::MONO))).children(written(&said.files, c)).children(picture));
    };
    let issue = describe(ErrorKind::Plugin, &failure.to_string(), None);
    let field = panel.fields.iter().find(|field| field.param.name == failure.target);
    let cause = if let Some(field) = field {
        format!("{}: {}. Check the value and run the plugin again.", field.param.title(), failure.cause)
    } else if failure.error == "plugin removed" {
        "The plugin folder is gone. Close this panel and refresh the plugin list.".to_owned()
    } else {
        issue.cause
    };
    Some(block.role("alert").child(line(issue.title, c.error, ty::LABEL_STRONG)).child(line(cause, c.ink, ty::LABEL)).child(details(&issue.details, c)))
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned())
}

fn link(key: String, words: String, target: PathBuf, c: &Colors) -> El {
    row().w_full()
        .key(key)
        .h(space::ROW_H)
        .px(space::ROW_PAD)
        .items_center()
        .radius(radius::ROW)
        .cursor(Cursor::Pointer)
        .hover(c.hover)
        .press(c.pressed)
        .focusable(true)
        .role("button")
        .help(target.display().to_string())
        .on_press(move |_: &mut State| files::launch(&target))
        .child(Cut::Middle.text(words).font(ty::LABEL).color(c.accent).min_w(0.0).shrink())
}

fn written(found: &[PathBuf], c: &Colors) -> Option<El> {
    let folder = found.first()?.parent()?.to_path_buf();
    let names = found.iter().take(WRITTEN).map(|path| { let name = file_name(path); row().child(cut(text(name.clone()).font(ty::MONO).color(c.ink), &name, Cut::Middle)) });
    let more = found.len().saturating_sub(WRITTEN);
    let openable = found.iter().find(|path| path.extension().is_some_and(|extension| extension == "html")).or_else(|| found.iter().find(|path| path.extension().is_some_and(|extension| extension == "png")));
    let open = openable.map(|path| link("plugin-open-file".into(), format!("Open {}", file_name(path)), path.clone(), c));
    Some(
        col().key("plugin-written")
            .gap(2.0)
            .pt(4.0)
            .child(row().child(text(if found.len() == 1 { "Wrote 1 file".to_string() } else { format!("Wrote {} files", found.len()) }).font(ty::LABEL_STRONG).color(c.ink)))
            .children(names)
            .children((more > 0).then(|| row().child(text(format!("and {more} more")).font(ty::LABEL).color(c.ink_muted))))
            .child(col().pt(4.0).ml(-space::ROW_PAD).items_start().children(open).child(link("plugin-open-folder".into(), "Open folder".into(), folder, c))),
    )
}

fn consent_text(name: &str, id: &str, consent: &Consent, c: &Colors) -> El {
    let line = |words: String, ink: Color, font: rune::TextStyle| row().min_w(0.0).child(text(words).font(font).color(ink).wrap_anywhere().grow(1.0).min_w(0.0));
    let asks = consent.asks.iter().map(|ask| line((*ask).to_string(), c.ink, ty::LABEL).pl(space::ROW_PAD));
    col()
        .key("plugin-consent")
        .px(12.0)
        .py(8.0)
        .gap(step::HALF)
        .border_sides([0.5, 0.0, 0.0, 0.0], c.rule)
        .child(line(format!("{name} ({id}) came with the project. It asks to:"), c.ink, ty::LABEL_STRONG).pb(4.0))
        .children(asks)
        .children(consent.python.then(|| line("Python is not sandboxed. It can do anything you can.".to_string(), c.ink, ty::LABEL).pt(4.0)))
        .children(consent.changed.then(|| line("Its files changed since you trusted it.".to_string(), c.warning, ty::LABEL).pt(4.0)))
}

fn consent_footer(s: &State, folder: PathBuf, c: &Colors) -> El {
    let trust = chrome::button(&s.theme.kit, "plugin-trust", "Trust and run", Weight::Primary).on_press(|s: &mut State| s.trust_and_run());
    row().px(8.0)
        .py(8.0)
        .gap(8.0)
        .items_center()
        .border_sides([0.5, 0.0, 0.0, 0.0], c.rule)
        .child(col().grow(1.0).min_w(0.0).child(link(SHOW_FILES.into(), "Show files".into(), folder, c)))
        .child(trust)
}

fn footer(s: &State, known: bool, c: &Colors) -> El {
    let foot = row().px(8.0).py(8.0).gap(8.0).items_center().border_sides([0.5, 0.0, 0.0, 0.0], c.rule);
    let status = |words: String| row().pl(4.0).child(text(words).font(ty::FIGURE).color(c.ink_muted));
    if let Some(elapsed) = s.plugin_elapsed() {
        let cancel = chrome::button_caps(&s.theme.kit, c, RUN, "Cancel", vec!["Esc".into()], Weight::Secondary).on_press(|s: &mut State| s.cancel_plugin_run());
        if s.native.run.as_ref().is_some_and(|run| run.stopping()) {
            return foot.child(status("Stopping".into())).child(spacer()).child(cancel);
        }
        return foot.child(status(format!("Running {elapsed:.1} s"))).child(spacer()).child(cancel);
    }
    let waiting = s.agents.pending.is_some();
    let run = chrome::button_caps_if(&s.theme.kit, c, RUN, "Run", vec!["Enter".into()], Weight::Primary, known && !waiting).on_press(|s: &mut State| s.run_panel_plugin());
    foot.children(waiting.then(|| status("Review the proposal first".into()))).child(spacer()).child(run)
}

pub(in crate::shell) fn view(s: &State) -> Option<El> {
    let panel = s.native.panel.as_ref()?;
    let c = &s.theme.c;
    let plugin = s.native.plugin(&panel.id);
    let (name, kind, description) = match plugin {
        Some(plugin) => {
            let language = if plugin.manifest.runtime == Runtime::Python { "Python" } else { "JavaScript" };
            let kind = match plugin.scope {
                Scope::BuiltIn => "Built into Kelvin".to_string(),
                Scope::Project if panel.consent.is_none() => format!("Project plugin, {language}. {}", abilities(plugin)),
                Scope::Project => format!("Project plugin \u{b7} {language}"),
                Scope::User => format!("User plugin \u{b7} {language}"),
            };
            (plugin.manifest.name.clone(), kind, plugin.manifest.description.clone())
        }
        None => (panel.id.clone(), "Plugin".to_string(), String::new()),
    };
    let title = col().min_w(0.0).shrink().child(text(name.clone()).font(ty::BODY_STRONG).color(c.ink).truncate().help_when_truncated(name.clone())).child(text(kind.clone()).font(ty::LABEL).color(c.ink_muted).truncate().help_when_truncated(kind));
    let close = chrome::icon_button(c, "plugin-close".into(), &glyphs::CLOSE, space::ICON_BUTTON, false)
        .focusable(true)
        .role("button")
        .label("Close plugin")
        .help("Close plugin")
        .on_press(|s: &mut State| s.close_plugin());
    let head = parts::header_bar(c, title, close);
    let about = (!description.is_empty()).then(|| row().px(space::DIALOG_PAD).py(step::S2).child(text(description).font(ty::LABEL).color(c.ink_muted).wrap().grow(1.0).min_w(0.0)));
    let consent = panel.consent.as_ref().zip(plugin);
    let fields = (!panel.fields.is_empty() && consent.is_none()).then(|| {
        col().px(space::ROW_PAD)
            .py(step::S1)
            .border_sides([0.5, 0.0, 0.0, 0.0], c.rule)
            .children(panel.fields.iter().enumerate().map(|(at, field)| col().key(format!("plugin-row{at}")).child(field_row(at, field, c)).children(selection_hint(s, field, c)).children(suggestions(s, at, c))))
    });
    let body = col()
        .key("plugin-body")
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .scroll_edge_fade(24.0)
        .children(about)
        .children(consent.map(|(consent, plugin)| consent_text(&name, &plugin.manifest.id, consent, c)))
        .children(fields);
    let outcome = report(s, c)
        .or_else(|| super::preview::block(s, c))
        .map(|outcome| col().key("plugin-outcome").max_h(OUTCOME_H).scroll(ScrollSpec { stick_bottom: false }).scroll_edge_fade(24.0).child(outcome));
    Some(
        chrome::panel(c)
            .key("plugin")
            .w_full()
            .h_full()
            .min_h(0.0)
            .role("region")
            .label(format!("Plugin {name}"))
            .child(head)
            .child(body)
            .children(outcome)
            .child(match consent {
                Some((_, plugin)) => consent_footer(s, plugin.dir.clone(), c),
                None => footer(s, plugin.is_some(), c),
            }),
    )
}

#[test]
fn a_pending_folder_choice_cannot_change_the_next_project() {
    use super::{Panel, tests::opened};
    let (mut first, _) = opened("picker-first", "return 1");
    let (mut second, _) = opened("picker-second", "return 1");
    let old = first.engine.as_ref().unwrap().design().dir.clone();
    let current = second.engine.as_ref().unwrap().design().dir.clone();
    first.native.panel = Some(Panel::of(&first.native, "panelizer", None));
    second.native.panel = Some(Panel::of(&second.native, "panelizer", None));
    let output = |s: &State| s.native.panel.as_ref().unwrap().fields.iter().find(|f| f.param.name == "output").unwrap().text.text.clone();
    let mut rt = rune::Runtime::new(first, |_, _| rune::el(), (100.0, 100.0), rune::Env::default());
    rt.frame(0.0);
    rt.update(|s, tx| s.choose_output_folder(tx));
    rt.update(|s, _| *s = second);
    rt.resolve_file_dialog(Some(old)).unwrap();
    rt.frame(0.1);
    rt.update(|s, tx| {
        assert_eq!(output(s), "");
        s.choose_output_folder(tx);
    });
    rt.resolve_file_dialog(Some(current)).unwrap();
    rt.frame(0.1);
    rt.update(|s, _| assert_eq!(Path::new(&output(s)), Path::new(".").join("t-panel.kicad_pcb")));
}
