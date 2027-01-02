// Port of KiCad 10.0.8 pcbnew/dialogs/panel_fp_properties_3d_model.cpp: the 3D Models page of Footprint Properties (the grid of models and the offset, rotation, scale and opacity of the selected one).

use kelvin_engine::core::Call;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::library::LibraryKind;
use kelvin_engine::pcb::model3d::resolver::{FilenameResolver, ModelOrigin};
use kelvin_engine::project::env_vars::Environment;
use kelvin_engine::pcb::footprint::{Footprint, Model3d};
use rune::{El, Key, TextEdit, Tx, col, el, row, spacer, text};
use rune_kit::{Button, ButtonVariant, Kit, Select, SelectAppearance, TextInput};
use serde_json::json;

use super::preview;
use crate::shell::State;
use crate::shell::chrome::{Cut, group_label};
use crate::shell::dialog_shell::{Action, Body, Footer, Primary, Spec, Width, dialog};
use crate::shell::palette::form::chip;
use crate::theme::{Colors, kit, radius, size as sizes, space, step, text as ty};

const TITLE: &str = "3D Models";
const WIDTH: f32 = 780.0;
const LABEL_W: f32 = 90.0;
const FIELD_W: f32 = 84.0;
const AXES: [&str; 3] = ["X", "Y", "Z"];

pub struct ModelRow {
    pub(crate) filename: TextEdit,
    pub(crate) show: bool,
    pub(crate) scale: [TextEdit; 3],
    rotation: [TextEdit; 3],
    offset: [TextEdit; 3],
    opacity: TextEdit,
}

pub struct ModelsPanel {
    pub(crate) kit: Kit,
    pub(super) footprint: Kiid,
    pub(super) document: Option<String>,
    reference: String,
    pub(crate) rows: Vec<ModelRow>,
    selected: usize,
    browse: Option<Browse>,
    pub(super) directory: String,
    directories_open: bool,
    pub(crate) select: Option<Box<super::select_model::SelectModel>>,
    pub(super) embeds: Vec<std::path::PathBuf>,
    pub(super) stand_in: Option<super::stand_ins::PanelStandIn>,
}

#[derive(Clone, Copy)]
pub(crate) enum Browse {
    Add,
    Replace(usize),
}

#[derive(Clone, Copy)]
enum Field {
    Scale(usize),
    Rotation(usize),
    Offset(usize),
    Opacity,
}

fn shown(value: f64) -> TextEdit {
    TextEdit::new(format!("{value}"))
}

fn triple(values: [f64; 3]) -> [TextEdit; 3] {
    values.map(shown)
}

impl ModelRow {
    fn new(model: &Model3d) -> ModelRow {
        ModelRow {
            filename: TextEdit::new(model.filename.clone()),
            show: model.show,
            scale: triple(model.scale),
            rotation: triple(model.rotation),
            offset: triple(model.offset),
            opacity: shown(model.opacity),
        }
    }

    fn field(&mut self, field: Field) -> &mut TextEdit {
        match field {
            Field::Scale(axis) => &mut self.scale[axis],
            Field::Rotation(axis) => &mut self.rotation[axis],
            Field::Offset(axis) => &mut self.offset[axis],
            Field::Opacity => &mut self.opacity,
        }
    }

    fn numbers(edits: &[TextEdit; 3]) -> Option<[f64; 3]> {
        let mut values = [0.0; 3];
        for (value, edit) in values.iter_mut().zip(edits) {
            *value = number(edit)?;
        }
        Some(values)
    }

    fn model(&self) -> Option<Model3d> {
        let opacity = number(&self.opacity).filter(|opacity| (0.0..=1.0).contains(opacity))?;
        Some(Model3d {
            filename: self.filename.text.clone(),
            offset: Self::numbers(&self.offset)?,
            scale: Self::numbers(&self.scale)?,
            rotation: Self::numbers(&self.rotation)?,
            opacity,
            show: self.show,
        })
    }
}

fn number(edit: &TextEdit) -> Option<f64> {
    edit.text.trim().parse::<f64>().ok().filter(|value| value.is_finite())
}

impl ModelsPanel {
    pub(super) fn models(&self) -> Option<Vec<Model3d>> {
        self.rows.iter().map(ModelRow::model).collect()
    }
}

fn panel(s: &mut State) -> &mut ModelsPanel {
    s.viewer3d.models_panel.as_mut().expect("the 3D Models panel is open")
}

fn row_of(s: &mut State, index: usize) -> &mut ModelRow {
    &mut panel(s).rows[index]
}

impl State {
    pub fn open_footprint_models(&mut self, ids: &[String]) {
        let Some(board) = self.engine.as_ref().and_then(|engine| engine.design().board.as_ref().map(|(_, board)| &**board)) else { return };
        let Some(footprint) = board.footprints.iter().find(|footprint| ids.iter().any(|id| *id == footprint.uuid.to_string())) else { return };
        let panel = ModelsPanel {
            kit: kit(&self.theme.c),
            footprint: footprint.uuid,
            document: None,
            reference: footprint.reference().to_owned(),
            rows: footprint.models.iter().map(ModelRow::new).collect(),
            selected: 0,
            browse: None,
            directory: String::new(),
            directories_open: false,
            select: None,
            embeds: Vec::new(),
            stand_in: None,
        };
        self.viewer3d.models_panel = Some(Box::new(panel));
        crate::shell::palette::change_form(self, |s| {
            s.palette.form = None;
            s.ui.palette_open = false;
        });
    }

    pub fn open_document_models(&mut self) {
        let Some(document) = self.footprint_editor.open.clone() else { return };
        let Some(footprint) = self.footprint_editor.board.as_ref().and_then(|board| board.footprints.first()) else { return };
        let panel = ModelsPanel {
            kit: kit(&self.theme.c),
            footprint: footprint.uuid,
            document: Some(document),
            reference: footprint.fpid.item.clone(),
            rows: footprint.models.iter().map(ModelRow::new).collect(),
            selected: 0,
            browse: None,
            directory: String::new(),
            directories_open: false,
            select: None,
            embeds: Vec::new(),
            stand_in: None,
        };
        self.viewer3d.models_panel = Some(Box::new(panel));
        self.kept_form = self.palette.form.take().map(Box::new);
        self.ui.palette_open = false;
    }

    fn models_preview_key(&self) -> Option<String> {
        self.viewer3d.models_panel.as_ref()?.models().map(|models| format!("models:{models:?}"))
    }

    fn models_panel_footprint(&self) -> Option<&Footprint> {
        let panel = self.viewer3d.models_panel.as_ref()?;
        let found = match &panel.document {
            Some(_) => self.footprint_editor.board.as_ref()?.footprints.first(),
            None => self.engine.as_ref()?.design().board.as_ref()?.1.footprints.iter().find(|footprint| footprint.uuid == panel.footprint),
        };
        found.map(|footprint| &**footprint)
    }

    pub(super) fn refresh_models_preview(&mut self) {
        self.refresh_panel_stand_in();
        let Some(panel) = self.viewer3d.models_panel.as_ref() else { return };
        if self.viewer3d.preview.building() {
            return;
        }
        let (key, models) = if panel.select.is_some() {
            let Some((key, model)) = self.select_model_preview_model() else { return };
            (key, vec![model])
        } else {
            let (Some(key), Some(models)) = (self.models_preview_key(), panel.models()) else { return };
            (key, models)
        };
        if self.viewer3d.preview.covers(&key) {
            return;
        }
        let models = models.into_iter().map(|mut model| {
            let pending = panel.embeds.iter().find(|path| model.filename == format!("kicad-embed://{}", crate::embedded_files::file_name(path)));
            if let Some(path) = pending {
                model.filename = path.to_string_lossy().into_owned();
            }
            model
        }).collect();
        let footprint = self.models_panel_footprint().cloned().map(|mut footprint| {
            footprint.models = models;
            Ok(footprint)
        });
        self.start_preview(&key, footprint);
    }

    pub fn close_footprint_models(&mut self) {
        self.viewer3d.models_panel = None;
        self.restore_kept_form();
    }

    pub fn footprint_models_ok(&mut self) {
        let Some(panel) = self.viewer3d.models_panel.take() else { return };
        let Some(models) = panel.models() else {
            self.viewer3d.models_panel = Some(panel);
            return;
        };
        let models: Vec<_> = models
            .iter()
            .map(|model| json!({ "filename": model.filename, "show": model.show, "scale": model.scale, "rotation": model.rotation, "offset": model.offset, "opacity": model.opacity }))
            .collect();
        let target = match &panel.document {
            Some(document) => crate::embedded_files::Target::Footprint(document.clone()),
            None => crate::embedded_files::Target::BoardFootprint(panel.footprint),
        };
        for path in &panel.embeds {
            self.engine_call(target.call("add", json!({ "file": path.to_string_lossy() })));
        }
        let call = match panel.document {
            Some(document) => Call { command: "footprint.set_properties".into(), args: json!({ "document": document, "models": models }) },
            None => Call { command: "board.set_footprint_models".into(), args: json!({ "selection": [panel.footprint.to_string()], "models": models }) },
        };
        self.engine_call(call);
        self.restore_kept_form();
    }

    pub fn take_models_browse(&mut self, _tx: &mut Tx) -> bool {
        let Some(browse) = self.viewer3d.models_panel.as_mut().and_then(|panel| panel.browse.take()) else { return false };
        let directory = self.viewer3d.models_panel.as_ref().map(|panel| panel.directory.clone()).unwrap_or_default();
        self.open_select_model(browse, &directory);
        true
    }

    pub(crate) fn available_model_directories(&self) -> Vec<String> {
        let project_dir = self.engine.as_ref().and_then(|engine| engine.project.as_ref()).and_then(|project| project.path.parent().map(std::path::Path::to_path_buf));
        FilenameResolver::new(crate::library_tables::environment(self), project_dir.as_deref()).available_directories()
    }

    pub(crate) fn model_not_found(&self, filename: &str) -> Option<String> {
        let engine = self.engine.as_ref()?;
        let environment = engine.project.as_ref().map_or_else(Environment::from_process, |project| project.environment.clone());
        let project_dir = engine.project.as_ref().and_then(|project| project.path.parent().map(std::path::Path::to_path_buf));
        let resolver = FilenameResolver::new(environment, project_dir.as_deref());
        let library = self.models_panel_footprint().and_then(|footprint| engine.libraries().library_path(LibraryKind::Footprint, &footprint.fpid.library).ok());
        let origin = ModelOrigin { folder: library.map(|path| path.to_string_lossy().into_owned()).unwrap_or_default(), owner: None };
        let tried = resolver.expanded(filename.trim());
        (!filename.trim().is_empty() && !tried.starts_with("kicad-embed://") && resolver.resolve_for_load(filename.trim(), &origin).is_none()).then_some(tried)
    }

    pub(crate) fn shorten_model_path(&self, full_path: &str) -> String {
        let Some(engine) = self.engine.as_ref() else { return full_path.replace('\\', "/") };
        let environment = engine.project.as_ref().map_or_else(Environment::from_process, |project| project.environment.clone());
        let project_dir = engine.project.as_ref().and_then(|project| project.path.parent().map(std::path::Path::to_path_buf));
        let native = if cfg!(windows) { full_path.replace('/', "\\") } else { full_path.to_owned() };
        FilenameResolver::new(environment, project_dir.as_deref()).shorten_path(&native)
    }

    pub(crate) fn footprint_models_chosen(&mut self, browse: Browse, filename: &str) {
        let Some(panel) = self.viewer3d.models_panel.as_mut() else { return };
        match browse {
            Browse::Add => {
                panel.rows.push(ModelRow::new(&Model3d { filename: filename.to_owned(), offset: [0.0; 3], scale: [1.0; 3], rotation: [0.0; 3], opacity: 1.0, show: true }));
                panel.selected = panel.rows.len() - 1;
            }
            Browse::Replace(index) => {
                if let Some(row) = panel.rows.get_mut(index) {
                    row.filename = TextEdit::new(filename.to_owned());
                }
            }
        }
    }
}

fn input(p: &ModelsPanel, key: String, label: &'static str, edit: &TextEdit, width: Option<f32>, access: impl Fn(&mut State) -> &mut TextEdit + 'static) -> El {
    TextInput::new(edit).width(width).label(label).text_style(ty::LABEL).height(28.0).on_edit(access).build(&p.kit).key(key)
}

fn axis_line(c: &Colors) -> El {
    let line = row().key("models-axes").gap(step::S2).px(space::ROW_PAD).child(el().w(LABEL_W));
    line.children(AXES.map(|axis| row().w(FIELD_W).justify_center().child(text(axis).font(ty::LABEL).color(c.ink_muted))))
}

fn triple_line(p: &ModelsPanel, c: &Colors, label: &'static str, unit: &'static str, selected: usize, edits: &[TextEdit; 3], field: fn(usize) -> Field) -> El {
    let mut line = row().gap(8.0).items_center().px(space::ROW_PAD).min_h(32.0).child(row().w(LABEL_W).items_center().child(text(label).font(ty::LABEL).color(c.ink)));
    for (axis, edit) in edits.iter().enumerate() {
        let name = AXES[axis];
        line = line.child(input(p, format!("models-{label}-{name}"), name, edit, Some(FIELD_W), move |s: &mut State| row_of(s, selected).field(field(axis))));
    }
    line.child(text(unit).font(ty::LABEL).color(c.ink_muted))
}

fn model_line(p: &ModelsPanel, c: &Colors, index: usize) -> El {
    let model = &p.rows[index];
    let name = format!("Model {}", index + 1);
    let select = chip(format!("models-select-{index}"), name, index == p.selected, c).on_press(move |s: &mut State| panel(s).selected = index);
    let show = chip(format!("models-show-{index}"), "Show".to_owned(), model.show, c).on_press(move |s: &mut State| {
        let row = row_of(s, index);
        row.show = !row.show;
    });
    let browse = Button::new("Select").variant(ButtonVariant::Neutral).on_press(move |s: &mut State| panel(s).browse = Some(Browse::Replace(index))).build(&p.kit).key(format!("models-browse-{index}"));
    let remove = Button::new("Remove").variant(ButtonVariant::Neutral).on_press(move |s: &mut State| {
        let panel = panel(s);
        panel.rows.remove(index);
        panel.selected = panel.selected.min(panel.rows.len().saturating_sub(1));
    }).build(&p.kit).key(format!("models-remove-{index}"));
    row()
        .gap(8.0)
        .items_center()
        .px(space::ROW_PAD)
        .min_h(32.0)
        .child(select)
        .child(input(p, format!("models-filename-{index}"), "Filename", &model.filename, None, move |s: &mut State| &mut row_of(s, index).filename).grow(1.0).min_w(0.0))
        .child(show)
        .child(browse)
        .child(remove)
}

const PREVIEW_H: f32 = 220.0;

fn preview_well(s: &State, c: &Colors) -> El {
    let preview = &s.viewer3d.preview;
    let shows = s.models_preview_key().is_some_and(|key| preview.lib_id == key && preview.built.is_some());
    let note = (!shows).then(|| {
        let words = match (&preview.failed, s.models_preview_key().is_some()) {
            (Some(message), _) => message.clone(),
            (None, true) => "Building the 3D view".to_owned(),
            (None, false) => "A value of a model is not a number: the preview waits for it.".to_owned(),
        };
        text(words).font(ty::LABEL).color(c.ink_muted).wrap()
    });
    el().key("models-preview")
        .h(PREVIEW_H)
        .mx(space::ROW_PAD)
        .radius(radius::ROW)
        .fill(c.well)
        .clip_rounded(radius::ROW)
        .center()
        .children(shows.then(preview::slot))
        .children(note)
}

fn directories_line(s: &State, p: &ModelsPanel, c: &Colors, layer: &mut Vec<El>) -> El {
    let directories = s.available_model_directories();
    let names: Vec<&str> = directories.iter().map(String::as_str).collect();
    let current = names.iter().copied().find(|name| *name == p.directory);
    let choice = Select::new("models-directories", &names)
        .appearance(SelectAppearance::Field)
        .width(440.0)
        .paths()
        .current(current)
        .label("Available paths")
        .open(p.directories_open)
        .on_toggle(|s: &mut State| panel(s).directories_open = !panel(s).directories_open)
        .on_close(|s: &mut State| panel(s).directories_open = false)
        .on_choose(|s: &mut State, chosen, _| {
            let panel = panel(s);
            panel.directory = chosen.to_owned();
            panel.directories_open = false;
        })
        .build(&p.kit, layer);
    row()
        .px(space::ROW_PAD)
        .gap(8.0)
        .items_center()
        .child(row().w(LABEL_W).items_center().child(text("Available paths").font(ty::LABEL).color(c.ink)))
        .child(choice)
        .child(spacer())
        .child(Button::new("Configure Paths…").variant(ButtonVariant::Neutral).on_press(|s: &mut State| s.open_configure_paths()).build(&p.kit).key("models-configure-paths"))
}

pub fn view(s: &State, window: [f32; 2]) -> Option<El> {
    let p = s.viewer3d.models_panel.as_ref().filter(|panel| panel.select.is_none())?;
    let c = &s.theme.c;
    let mut layer = Vec::new();
    let directories = directories_line(s, p, c, &mut layer);
    let list = if p.rows.is_empty() {
        col().px(space::ROW_PAD).child(text("This footprint has no 3D model.").font(ty::LABEL).color(c.ink_muted))
    } else {
        col().gap(4.0).children((0..p.rows.len()).map(|index| {
            let tried = s.model_not_found(&p.rows[index].filename.text);
            col().child(model_line(p, c, index)).children(tried.map(|tried| {
                row()
                    .key(format!("models-missing-{index}"))
                    .gap(8.0)
                    .items_center()
                    .px(space::ROW_PAD)
                    .child(el().size(sizes::STATUS_DOT, sizes::STATUS_DOT).radius(radius::FULL).fill(c.warning))
                    .child(Cut::Head.text(format!("Not found: {tried}")).font(ty::LABEL).color(c.ink).shrink())
                    .help(tried)
            }))
        }))
    };
    let in_view = s.viewer3d.shown_parts().synthesized();
    let synthesized = p.stand_in.as_ref().and_then(|stand_in| stand_in.found).map(|(package, height_estimated)| {
        let line = |words: String| Cut::Tail.text(words).font(ty::LABEL).color(c.ink_muted).shrink();
        let marked = row()
            .gap(8.0)
            .items_center()
            .child(el().size(sizes::STATUS_DOT, sizes::STATUS_DOT).radius(radius::FULL).fill(c.warning))
            .child(line(match in_view {
                true => format!("No model loads, so the 3D view shows a synthesized {package}."),
                false => format!("No model loads. Studio exports use a synthesized {package}."),
            }));
        let estimated = height_estimated.then(|| row().pl(16.0).child(line("Its height is estimated. Check it before a mechanical fit.".to_owned())));
        col().key("models-stand-in").gap(2.0).px(space::ROW_PAD).child(marked).children(estimated)
    });
    let models = col().gap(4.0).child(group_label(c, "3D models")).child(list).children(synthesized);
    let detail = p.rows.get(p.selected).map(|model| {
        let selected = p.selected;
        col()
            .gap(4.0)
            .child(group_label(c, "Offset, rotation and scale of the selected model"))
            .child(axis_line(c))
            .child(triple_line(p, c, "Scale", "", selected, &model.scale, Field::Scale))
            .child(triple_line(p, c, "Rotation", "deg", selected, &model.rotation, Field::Rotation))
            .child(triple_line(p, c, "Offset", "mm", selected, &model.offset, Field::Offset))
            .child(
                row()
                    .gap(8.0)
                    .items_center()
                    .px(space::ROW_PAD)
                    .min_h(32.0)
                    .child(row().w(LABEL_W).items_center().child(text("Opacity").font(ty::LABEL).color(c.ink)))
                    .child(input(p, "models-opacity".to_owned(), "Opacity", &model.opacity, Some(FIELD_W), move |s: &mut State| row_of(s, selected).field(Field::Opacity)))
                    .child(text("0 to 1").font(ty::LABEL).color(c.ink_muted)),
            )
    });
    let valid = p.models().is_some();
    let content = col().w_full().py(8.0).gap(12.0).child(preview_well(s, c)).child(directories).child(models).children(detail);
    let spec = Spec {
        key: "models",
        scrim: "models-scrim",
        content: "models-content",
        width: Width::Fixed(WIDTH),
        ..crate::dialogs::sheet_spec(format!("{TITLE} of {}", p.reference), State::close_footprint_models)
    };
    let primary = if valid {
        Primary::Ready { key: "models-ok".to_owned(), label: "Save model choices".to_owned(), press: State::footprint_models_ok }
    } else {
        Primary::Blocked { key: "models-ok".to_owned(), label: "Save model choices".to_owned(), reason: "Enter numbers only; opacity is 0 to 1.".to_owned() }
    };
    let footer = Footer::Actions {
        summary: None,
        error: false,
        extra: vec![Action::new("models-add", "Add 3D model", |s: &mut State, _| panel(s).browse = Some(Browse::Add))],
        cancel: Some(("Cancel", State::close_footprint_models)),
        primary,
    };
    Some(dialog(s, window, spec, Body::Scroll(content), footer).children(layer).on_key(|s: &mut State, ev, tx| {
        let ok = ev.key == Key::Enter && s.viewer3d.models_panel.as_ref().is_some_and(|panel| panel.models().is_some());
        if ok {
            tx.instant();
            s.footprint_models_ok();
        }
        ok
    }))
}
