// Port of KiCad 10.0.8 kicad/dialogs/dialog_template_selector.cpp and kicad/tools/kicad_manager_control.cpp
// (NewProject).

use std::path::{Path, PathBuf};

use kelvin_engine::core::{Call, Engine, project_op};
use kelvin_engine::fab::stackup::{PRESETS, Preset};
use kelvin_engine::project::create::{new_project_file, overwritten_files};
use kelvin_engine::project::env_vars::Environment;
use kelvin_engine::project::history::ManagerSettings;
use kelvin_engine::project::template::{ProjectTemplate, TemplateFolders};
use rune::{El, ScrollSpec, TextEdit, Tx, col, el, row, spacer, text, text_input};
use rune_kit::{Checkbox, Select, SelectAppearance};
use serde_json::{Value, json};

use super::{Pane, Prompt, Recent, suggest_folder};
use crate::shell::State;
use crate::shell::feedback::Kind;
use crate::shell::palette::form_export;
use crate::shell::chrome::{Cut, cut, face};
use crate::shell::home::shown;
use crate::shell::path_field::{PathKind, path_field};
use crate::theme::{Colors, radius, space, text as ty};

const FAB_W: f32 = 320.0;

pub fn load_templates(s: &mut State) {
    s.manager.template_folders = TemplateFolders::resolve(&Environment::from_process());
    super::template_list::load(s);
    suggest_folder(s);
    s.manager.form_error = None;
    s.manager.copy_from = None;
    s.manager.fab_menu_open = false;
    s.manager.copy_menu_open = false;
}

pub(super) fn fab_index(saved: &str) -> usize {
    if saved == "none" {
        return 0;
    }
    PRESETS.iter().position(|preset| preset.id == saved).map_or(1, |at| at + 1)
}

fn fab_preset(index: usize) -> Option<&'static Preset> {
    PRESETS.get(index.checked_sub(1)?)
}

fn remember_fab(preset: Option<&Preset>) {
    if !super::session() {
        return;
    }
    let mut settings = ManagerSettings::load();
    settings.settings.values.kelvin_new_project_fab = preset.map_or_else(|| "none".to_string(), |preset| preset.id.to_string());
    settings.save();
}

fn is_default_template(s: &State, template: &ProjectTemplate) -> bool {
    s.manager.template_folders.default.as_deref() == Some(template.base_path.as_path())
}

fn apply_setup(file: &Path, command: &str, args: Value) -> Result<bool, String> {
    let mut engine = Engine::open(file).map_err(|error| error.to_string())?;
    let applied = engine.apply_batch(&[Call { command: command.to_owned(), args }]).map_err(|error| error.to_string())?;
    engine.save().map_err(|error| error.to_string())?;
    Ok(applied.diff.modified.iter().any(|change| change.kind == "drc_rules"))
}

pub(super) fn create_files(file: &Path, template: &ProjectTemplate, approved: &[PathBuf], preset: Option<&Preset>, source: Option<Recent>) -> Result<(String, String), String> {
    let existing_board = file.with_extension("kicad_pcb").exists();
    if let Some(path) = overwritten_files(template, file).into_iter().find(|path| !approved.contains(path)) {
        return Err(format!("{} now exists. Choose Create again to review the files.", path.display()));
    }
    let args = json!({ "template": template.base_path, "path": file, "create_folder": false, "overwrite": !approved.is_empty() });
    project_op("project.from_template", &args).map_err(|error| error.to_string())?;
    if existing_board && (preset.is_some() || source.is_some()) {
        return Ok(("Project made".to_string(), "The board already existed. Kelvin skipped the fab rules and setup copy.".to_string()));
    }
    let mut title = "Project made".to_string();
    let mut sentences = Vec::new();
    let mut replace_rules = false;
    if let Some(preset) = preset {
        let args = json!({ "stackup": preset.id, "apply": true, "mode": "new" });
        match apply_setup(file, "fab.apply_house", args) {
            Ok(written) => {
                replace_rules = written;
                title = format!("Rules set from {}", preset.name);
                sentences.push("Change under Board Setup.".to_string());
            }
            Err(reason) => sentences.push(format!("The project was made, but Kelvin could not set the fab rules. {reason}")),
        }
    }
    if let Some(source) = source {
        let args = json!({ "from": source.file, "replace_rules": replace_rules });
        match apply_setup(file, "project.copy_setup", args) {
            Ok(_) => sentences.push(format!("Setup copied from {}.", source.name)),
            Err(reason) => sentences.push(format!("Kelvin could not copy the setup. {reason}")),
        }
    }
    Ok((title, sentences.join(" ")))
}

fn recent_label(recent: &[Recent], at: usize) -> String {
    let entry = &recent[at];
    let shared = recent.iter().filter(|other| other.name == entry.name).count() > 1;
    if shared {
        format!("{} ({})", entry.name, entry.folder)
    } else {
        entry.name.clone()
    }
}

pub(super) fn missing(s: &State) -> Option<&'static str> {
    match (s.manager.name.text.trim().is_empty(), s.manager.folder.text.trim().is_empty()) {
        (true, true) => Some("Enter a project name and choose a folder."),
        (true, false) => Some("Enter a project name."),
        (false, true) => Some("Choose a folder."),
        (false, false) => None,
    }
}

fn chosen_file(s: &State) -> Option<PathBuf> {
    let name = s.manager.name.text.trim();
    let folder = s.manager.folder.text.trim();
    if name.is_empty() || folder.is_empty() {
        return None;
    }
    Some(new_project_file(&Path::new(folder).join(name), s.manager.new_folder))
}

pub fn create(s: &mut State, overwrite: bool) {
    let Some(template) = s.manager.template.and_then(|i| s.manager.templates.get(i)).cloned() else {
        s.manager.form_error = Some("Choose a template.".into());
        return;
    };
    let Some(file) = chosen_file(s) else { return };
    if kelvin_engine::flatpak::kept_private(Path::new(s.manager.folder.text.trim())) {
        s.manager.form_error = Some("Choose the folder with Browse. Flatpak would keep this one in Kelvin's private data.".into());
        return;
    }
    let approved = if overwrite {
        match s.manager.prompt.take() {
            Some(Prompt::Overwrite { project, files }) if project == file => files,
            _ => {
                s.manager.form_error = Some("The destination changed. Choose Create again to review the files.".into());
                return;
            }
        }
    } else {
        let files = overwritten_files(&template, &file);
        if !files.is_empty() {
            s.manager.prompt = Some(Prompt::Overwrite { project: file, files });
            return;
        }
        files
    };
    let choice = fab_preset(s.manager.fab_choice);
    let preset = choice.filter(|_| is_default_template(s, &template));
    let source = s.manager.copy_from.and_then(|at| s.manager.recent.get(at)).cloned();
    let target = file.clone();
    let base = template.base_path.clone();
    s.manager.prompt = None;
    s.manager.form_error = None;
    let work = move || create_files(&target, &template, &approved, preset, source);
    let started = form_export::off_the_frame(s, "Create project", file.clone(), work, move |s, result| {
        match result {
            Ok((title, detail)) => {
                remember_fab(choice);
                super::template_list::remember(s, &base);
                if chosen_file(s).as_ref() == Some(&file) {
                    s.manager.name = TextEdit::new("");
                    super::open(s, &file, false);
                }
                if !detail.is_empty() {
                    s.say(Kind::Info, title, detail);
                }
            }
            Err(error) => s.manager.form_error = Some(error),
        }
    });
    if let Err(error) = started {
        s.manager.form_error = Some(error);
    }
}

fn details(s: &State, c: &Colors) -> El {
    let Some(t) = s.manager.template.and_then(|i| s.manager.templates.get(i)) else {
        let words = if s.manager.templates.is_empty() {
            "No templates were found. Choose a folder of templates under Other folder, or check the template path in Configure paths."
        } else {
            "Choose a template from the list."
        };
        return col().child(text(words).font(ty::BODY).color(c.ink_muted).wrap());
    };
    let description = if t.description.is_empty() { "This template has no description.".to_owned() } else { t.description.clone() };
    col().gap(6.0)
        .child(text(&t.title).font(ty::BODY_STRONG).color(c.ink))
        .child(text(description).font(ty::LABEL).color(c.ink_muted).wrap())
        .child(cut(text(shown(&t.base_path)).font(ty::MICRO).color(c.ink_muted), t.base_path.display().to_string(), Cut::Middle))
}

pub(super) fn field(label: &str, input: El, c: &Colors) -> El {
    col().gap(6.0).child(text(label.to_owned()).font(ty::LABEL).color(c.ink_muted)).child(input)
}

pub(super) fn well(c: &Colors) -> El {
    row().h(space::CONTROL).px(10.0).items_center().radius(radius::ROW).fill(c.well).border(0.5, c.edge).focus_within_ring(1.0, -1.0, c.accent)
}

fn fab_row(s: &State, c: &Colors, layer: &mut Vec<El>) -> El {
    let labels: Vec<&str> = std::iter::once("Not decided").chain(PRESETS.iter().map(|preset| preset.name)).collect();
    let current = labels.get(s.manager.fab_choice).copied();
    let select = Select::new("new-project-fab", &labels)
        .appearance(SelectAppearance::Field)
        .current(current)
        .label("Fabricate with")
        .open(s.manager.fab_menu_open)
        .on_toggle(|s: &mut State| {
            s.manager.fab_menu_open = !s.manager.fab_menu_open;
            s.manager.copy_menu_open = false;
        })
        .on_close(|s: &mut State| s.manager.fab_menu_open = false)
        .on_choose(|s: &mut State, choice, _| {
            s.manager.fab_menu_open = false;
            s.manager.fab_choice = if choice == "Not decided" {
                0
            } else {
                PRESETS.iter().position(|preset| preset.name == choice).map_or(0, |at| at + 1)
            };
        })
        .build(&s.theme.kit, layer)
        .w_full()
        .max_w(FAB_W);
    let hint = s
        .manager
        .template
        .and_then(|i| s.manager.templates.get(i))
        .is_some_and(|template| !is_default_template(s, template));
    field("Fabricate with", select, c)
        .children(hint.then(|| text("Used with the default template").font(ty::LABEL).color(c.ink_muted)))
}

fn copy_row(s: &State, c: &Colors, layer: &mut Vec<El>) -> El {
    let mut labels: Vec<String> = vec!["None".to_string()];
    labels.extend((0..s.manager.recent.len()).map(|at| recent_label(&s.manager.recent, at)));
    let current = labels.get(s.manager.copy_from.map_or(0, |at| at + 1)).map(String::as_str);
    let options: Vec<&str> = labels.iter().map(String::as_str).collect();
    let select = Select::new("new-project-copy", &options)
        .appearance(SelectAppearance::Field)
        .current(current)
        .label("Copy setup from")
        .open(s.manager.copy_menu_open)
        .on_toggle(|s: &mut State| {
            s.manager.copy_menu_open = !s.manager.copy_menu_open;
            s.manager.fab_menu_open = false;
        })
        .on_close(|s: &mut State| s.manager.copy_menu_open = false)
        .on_choose(|s: &mut State, choice, _| {
            s.manager.copy_menu_open = false;
            s.manager.copy_from = if choice == "None" {
                None
            } else {
                (0..s.manager.recent.len()).find(|&at| recent_label(&s.manager.recent, at) == choice)
            };
        })
        .build(&s.theme.kit, layer)
        .w_full()
        .max_w(FAB_W);
    field("Copy setup from", select, c)
}

pub fn button(key: &str, label: &str, primary: bool, k: &rune_kit::Kit) -> El {
    crate::shell::chrome::button(k, key, label, crate::shell::chrome::Weight::of(primary))
}

fn create_button(ready: bool, k: &rune_kit::Kit) -> El {
    let shown = crate::shell::chrome::button_if(k, "create-project", "Create", crate::shell::chrome::Weight::Primary, ready);
    if ready { shown.on_press(|s: &mut State| create(s, false)) } else { shown }
}

fn folder_path(s: &mut State) -> &mut TextEdit {
    &mut s.manager.folder
}

fn browse_folder(s: &mut State, _tx: &mut Tx) {
    super::ask_folder(s);
}

fn location(s: &State, c: &Colors) -> El {
    let full = missing(s).map_or_else(|| chosen_file(s).map(|f| f.display().to_string()).unwrap_or_default(), str::to_owned);
    let displayed = shown(Path::new(&full));
    cut(text(displayed).font(ty::MICRO).color(c.ink_muted), &full, Cut::Head)
}

pub fn pane(s: &State, height: f32, layer: &mut Vec<El>) -> El {
    let c = &s.theme.c;
    let name = text_input(&s.manager.name, ty::BODY).color(c.ink)
        .key("project-name")
        .label("Project name")
        .single_line()
        .autofocus()
        .grow(1.0)
        .placeholder("Name, for example my-board", c.ink_muted)
        .caret(c.accent, c.text_selection)
        .on_edit(|s: &mut State| &mut s.manager.name)
        .on_input_change(|s: &mut State, _| s.manager.form_error = None)
        .on_input_key(|s: &mut State, ev, _| {
            let enter = ev.key == rune::Key::Enter;
            if enter {
                create(s, false);
            }
            enter
        });
    let folder = text_input(&s.manager.folder, ty::BODY).color(c.ink)
        .key("project-folder")
        .label("Folder")
        .single_line()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .caret(c.accent, c.text_selection)
        .on_edit(|s: &mut State| &mut s.manager.folder);
    let folder_field = path_field(c, "project-folder", folder, &s.manager.folder, PathKind::Folder, folder_path, browse_folder);
    let error = s.manager.form_error.clone().map(|e| text(e).font(ty::LABEL).color(c.error).wrap());
    let reason = missing(s).map(|why| text(why.to_owned()).font(ty::LABEL).color(c.ink_muted).wrap());
    let form = col()
        .key("new-form")
        .padding(20.0)
        .gap(space::ROW_PAD)
        .child(details(s, c))
        .child(el().h(0.5).fill(c.rule))
        .child(field("Project name", well(c).child(name), c))
        .child(field("Folder", folder_field, c))
        .child(Checkbox::new(s.manager.new_folder).label("Create a new folder for the project").on_toggle(|s: &mut State| s.manager.new_folder = !s.manager.new_folder).build(&s.theme.kit).key("new-folder"))
        .child(fab_row(s, c, layer))
        .child(copy_row(s, c, layer))
        .children(error)
        .children(reason)
        .child(
            row().gap(12.0)
                .items_center()
                .child(location(s, c).shrink().min_w(0.0))
                .child(spacer())
                .child(create_button(missing(s).is_none(), &s.theme.kit)),
        );
    let form = col().key("new-scroll").grow(1.0).shrink().min_w(0.0).child(form).scroll(ScrollSpec { stick_bottom: false }).scroll_edge_fade(24.0);
    face(row(), "pane-new").key("pane-new").h(height).child(super::template_list::column(s)).child(form)
}

pub fn select_template(s: &mut State, title: &str) {
    s.manager.pane = Pane::New;
    s.manager.template = s.manager.templates.iter().position(|t| t.title == title).or(s.manager.template);
}
