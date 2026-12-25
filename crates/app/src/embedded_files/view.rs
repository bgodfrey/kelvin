// Port of KiCad 10.0.8 common/tool/embed_tool.cpp: the list of embedded files and the three actions in Kelvin's look.

use crate::shell::chrome::Cut;
use rune::{Cursor, El, FileDialogOptions, Tx, col, row, text};
use rune_kit::{Button, ButtonVariant, Checkbox, ControlSize};

use super::{EmbeddedFilesDialog, TITLE};
use crate::shell::State;
use crate::shell::dialog_shell::{Body, Footer, Primary, Spec, Width, dialog};
use crate::theme::{Colors, radius, text as ty};

const WIDTH: f32 = 520.0;
const TOOLBAR_H: f32 = 48.0;
const ROW_H: f32 = 32.0;
const LIST_H: f32 = 240.0;
const TYPE_W: f32 = 110.0;

fn add_file(_: &mut State, tx: &mut Tx) {
    let options = FileDialogOptions { title: "Select a file to embed".into(), ..FileDialogOptions::default() };
    tx.open_file(options, |s: &mut State, result: rune::FileDialogResult, _: &mut Tx| {
        if let Ok(Some(path)) = result {
            s.embedded_files_add(&path);
        }
    });
}

fn extract_file(s: &mut State, tx: &mut Tx) {
    let Some(name) = s.embedded_files.as_ref().and_then(|dialog| dialog.selected.clone()) else { return };
    let options = FileDialogOptions { title: "Extract embedded file".into(), file_name: Some(name), ..FileDialogOptions::default() };
    tx.save_file(options, |s: &mut State, result: rune::FileDialogResult, _: &mut Tx| {
        if let Ok(Some(path)) = result {
            s.embedded_files_extract(&path);
        }
    });
}

fn file_row(s: &State, c: &Colors, index: usize, name: String, kind: &'static str, on: bool) -> El {
    let chosen = name.clone();
    row().key(format!("embedded-file-{index}"))
        .h(ROW_H)
        .px(12.0)
        .gap(8.0)
        .items_center()
        .cursor(Cursor::Pointer)
        .focusable(true)
        .role("row")
        .checked(on)
        .label(name.clone())
        .fill(crate::shell::chrome::stripe(s, index, if on { c.accent_wash } else { rune::Color::TRANSPARENT }))
        .on_press(move |s: &mut State| s.embedded_files_select(&chosen))
        .child(Cut::Middle.text(name).font(ty::LABEL).color(c.ink).grow(1.0).min_w(0.0))
        .child(text(kind).font(ty::LABEL).color(c.ink_muted).w(TYPE_W))
}

fn toolbar(d: &EmbeddedFilesDialog, c: &Colors) -> El {
    let none = d.selected.is_none();
    row().h(TOOLBAR_H)
        .px(16.0)
        .gap(8.0)
        .items_center()
        .border_sides([0.0, 0.0, 0.5, 0.0], c.rule)
        .child(Button::new("Add File…").variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).on_press_tx(add_file).build(&d.kit).key("embedded-add"))
        .child(Button::new("Remove File").variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).disabled(none).on_press(|s: &mut State| s.embedded_files_remove()).build(&d.kit).key("embedded-remove"))
        .child(Button::new("Extract File…").variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).disabled(none).on_press_tx(extract_file).build(&d.kit).key("embedded-extract"))
}

pub fn view(s: &State, d: &EmbeddedFilesDialog, window: [f32; 2]) -> El {
    let c = &s.theme.c;
    let files = s.embedded_file_list();
    let empty = files.is_empty().then(|| text("No files are embedded. Add a file with Add File…").font(ty::LABEL).color(c.ink_muted).pin(Some(12.0), Some(8.0), None, None));
    let rows = files.into_iter().enumerate().map(|(index, (name, kind))| {
        let on = d.selected.as_deref() == Some(name.as_str());
        file_row(s, c, index, name, kind, on)
    });
    let list = crate::shell::chrome::scrolled(col().key("embedded-rows").h(LIST_H).mx(16.0).my(12.0).radius(radius::ROW).fill(c.well).border(0.5, c.edge).role("list").label(TITLE)).children(rows).children(empty);
    let fonts = s.embedded_fonts().map(|on| {
        row().h(TOOLBAR_H).px(16.0).items_center().child(Checkbox::new(on).label("Embed fonts").on_toggle(move |s: &mut State| s.embedded_files_set_fonts(!on)).build(&d.kit).key("embedded-fonts"))
    });
    let (summary, error) = match &d.status {
        Some((words, error)) => (Some(words.clone()), *error),
        None => (None, false),
    };
    let content = col()
        .w_full()
        .child(toolbar(d, c))
        .child(list)
        .children(fonts)
        .children(d.error.as_ref().map(|error| row().px(16.0).py(crate::theme::step::S1H).child(text(error.clone()).font(ty::LABEL).color(c.error).grow(1.0).min_w(0.0).max_lines(3))));
    let spec = Spec {
        key: "embedded-files",
        scrim: "embedded-files-scrim",
        content: "embedded-files-content",
        width: Width::Fixed(WIDTH),
        ..crate::dialogs::sheet_spec(TITLE, State::close_embedded_files)
    };
    let footer = Footer::Actions {
        summary,
        error,
        extra: Vec::new(),
        cancel: Some(("Cancel", State::close_embedded_files)),
        primary: Primary::Ready { key: "embedded-ok".to_owned(), label: "Apply changes".to_owned(), press: State::close_embedded_files_ok },
    };
    dialog(s, window, spec, Body::Scroll(content), footer)
}
