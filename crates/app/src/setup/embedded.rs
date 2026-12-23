// Port of KiCad 10.0.8 common/dialogs/panel_embedded_files.cpp (the list of embedded files, the Embed fonts check box and the buttons; Kelvin opens the file actions of the Embedded Files dialog).

use crate::shell::chrome::Cut;
use kelvin_engine::core::Engine;
use kelvin_engine::core::Call;
use rune::{Cursor, El, FileDialogOptions, Tx, col, row, text};
use rune_kit::{Button, ButtonVariant, Checkbox, ControlSize, Kit};
use serde_json::{Value, json};

use super::{Body, Kind, body_mut};
use crate::embedded_files::{Op, Target, extract_status, files_of, op_call, stage_add, stage_remove, staged_files};
use crate::shell::State;
use crate::theme::{radius, text as ty};

const LIST_W: f32 = 420.0;
const ROW_H: f32 = 28.0;
const LIST_H: f32 = 200.0;
const TYPE_W: f32 = 110.0;

pub struct Draft {
    embed_fonts: bool,
    ops: Vec<Op>,
    selected: Option<String>,
    status: Option<(String, bool)>,
}

fn draft(s: &mut State) -> &mut Draft {
    match body_mut(s) {
        Body::Embedded(d) => d,
        _ => unreachable!("the current page is Embedded Files"),
    }
}

fn target(kind: Kind) -> Target {
    match kind {
        Kind::Board => Target::Board,
        Kind::Schematic => Target::Schematic,
    }
}

pub fn value(engine: &Engine, kind: Kind) -> Value {
    let embed = match kind {
        Kind::Board => engine.design().board.as_ref().is_some_and(|_| engine.design().pcb().embedded_fonts),
        Kind::Schematic => engine.design().schematic.as_ref().is_some_and(|schematic| schematic.embedded_fonts),
    };
    json!({ "embed": embed })
}

impl Draft {
    pub fn load(value: &Value) -> Draft {
        Draft { embed_fonts: value["embed"].as_bool().unwrap_or(false), ops: Vec::new(), selected: None, status: None }
    }

    pub fn args(&self) -> Value {
        json!({ "embed": self.embed_fonts })
    }

    pub(super) fn has_file_changes(&self) -> bool {
        !self.ops.is_empty()
    }

    pub fn op_calls(&self, kind: Kind) -> Vec<Call> {
        self.ops.iter().map(|op| op_call(&target(kind), op)).collect()
    }

    pub fn view(&self, s: &State, k: &Kit, kind: Kind) -> El {
        let c = &s.theme.c;
        let files = self.files(s, kind);
        let none = files.is_empty();
        let rows = files.into_iter().enumerate().map(|(index, (name, label))| {
            let on = self.selected.as_deref() == Some(name.as_str());
            let chosen = name.clone();
            row()
                .key(format!("setup-embedded-file-{index}"))
                .h(ROW_H)
                .px(12.0)
                .items_center()
                .gap(8.0)
                .cursor(Cursor::Pointer)
                .focusable(true)
                .role("row")
                .checked(on)
                .label(name.clone())
                .fill(if on { c.accent_wash } else { rune::Color::TRANSPARENT })
                .on_press(move |s: &mut State| draft(s).selected = Some(chosen.clone()))
                .child(Cut::Middle.text(name).font(ty::LABEL).color(c.ink).grow(1.0).min_w(0.0))
                .child(text(label).font(ty::LABEL).color(c.ink_muted).w(TYPE_W))
        });
        let empty = none.then(|| text("No files are embedded. Add a file with Add File\u{2026}").font(ty::LABEL).color(c.ink_muted).px(12.0).py(6.0));
        let list = crate::shell::chrome::scrolled(col().key("setup-embedded-files").w(LIST_W).max_h(LIST_H).radius(radius::ROW).fill(c.well).border(0.5, c.edge).role("list").label("Embedded Files")).children(rows).children(empty);
        let button = |label: &str| Button::new(label.to_owned()).variant(ButtonVariant::Neutral).control_size(ControlSize::Regular);
        let none_selected = self.selected.is_none();
        let add = button("Add File…").variant(if none { ButtonVariant::Submit } else { ButtonVariant::Neutral })
            .on_press_tx(move |s: &mut State, tx: &mut Tx| add_file(s, tx, kind)).build(k).key("setup-embedded-add");
        let actions = row().gap(8.0).child(add)
            .children((!none).then(|| button("Remove File").disabled(none_selected).on_press(remove_file).build(k).key("setup-embedded-remove")))
            .children((!none).then(|| button("Extract File…").disabled(none_selected).on_press_tx(extract_file).build(k).key("setup-embedded-extract")));
        let fonts = Checkbox::new(self.embed_fonts).label("Embed fonts").on_toggle(|s: &mut State| draft(s).embed_fonts = !draft(s).embed_fonts).build(k).key("setup-embed-fonts");
        let (message, ink) = match &self.status {
            Some((message, error)) => (message.clone(), if *error { c.error } else { c.ink }),
            None => (String::new(), c.ink_muted),
        };
        let content = col().gap(12.0);
        let content = if none { content.child(list).child(actions) } else { content.child(actions).child(list) };
        content.child(fonts).child(text(message).font(ty::LABEL).color(ink).wrap())
    }

    fn files(&self, s: &State, kind: Kind) -> Vec<(String, &'static str)> {
        let held = s.engine.as_ref().map(|engine| files_of(engine, &target(kind))).unwrap_or_default();
        staged_files(held, &self.ops)
    }
}

fn add_file(_: &mut State, tx: &mut Tx, kind: Kind) {
    let options = FileDialogOptions { title: "Select a file to embed".into(), ..FileDialogOptions::default() };
    tx.open_file(options, move |s: &mut State, result: rune::FileDialogResult, _: &mut Tx| {
        if let Ok(Some(path)) = result {
            s.setup_embedded_add(kind, &path);
        }
    });
}

fn extract_file(s: &mut State, tx: &mut Tx) {
    let Some(name) = draft(s).selected.clone() else { return };
    let options = FileDialogOptions { title: "Extract embedded file".into(), file_name: Some(name), ..FileDialogOptions::default() };
    tx.save_file(options, |s: &mut State, result: rune::FileDialogResult, _: &mut Tx| {
        if let Ok(Some(path)) = result {
            s.setup_embedded_extract(&path);
        }
    });
}

pub fn remove_file(s: &mut State) {
    let Some(name) = draft(s).selected.take() else { return };
    stage_remove(&mut draft(s).ops, name);
}

fn draft_ref(s: &State) -> &Draft {
    match super::body(s) {
        Body::Embedded(d) => d,
        _ => unreachable!("the current page is Embedded Files"),
    }
}

impl State {
    pub fn setup_embedded_add(&mut self, kind: Kind, path: &std::path::Path) {
        let files = draft_ref(self).files(self, kind);
        let draft = draft(self);
        draft.selected = Some(stage_add(&mut draft.ops, &files, path));
    }

    pub fn setup_embedded_extract(&mut self, path: &std::path::Path) {
        let Some(name) = draft_ref(self).selected.clone() else { return };
        let Some(kind) = self.setup.as_ref().map(|d| d.kind) else { return };
        let status = self.engine.as_ref().map(|engine| extract_status(engine, &target(kind), &draft_ref(self).ops, &name, path));
        draft(self).status = status;
    }
}

pub fn select(s: &mut State, name: &str) {
    draft(s).selected = Some(name.to_owned());
}
