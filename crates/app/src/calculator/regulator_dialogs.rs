// Port of KiCad 10.0.8 pcb_calculator/dialogs/dialog_regulator_form_base.cpp.

use crate::shell::chrome::Cut;
use rune::{Cursor, El, TextEdit, col, el, row, text, text_input};

use super::form::Form;
use super::panels::regulators::{CANCEL, OK};
use super::regulator_book::{Dialog, REMOVE_AT, RegulatorForm};
use super::{calc, report, widgets};
use crate::shell::State;
use crate::shell::dialog_shell::{self, Body, Footer, Primary, Spec, Width};
use crate::theme::{radius, space, text as ty};

const SHEET_W: f32 = 440.0;
const LABEL_W: f32 = 132.0;
const NAME_W: f32 = 240.0;
const VALUE_W: f32 = 76.0;
const CONTROL_H: f32 = 24.0;
const INVALID: &str = "Enter a name and three Vref values of at least 0.1 V. A 3 terminal regulator also needs whole-number Iadj values of at least 1.";

fn dialog_mut(s: &mut State) -> &mut RegulatorForm {
    match calc(s).current_mut().regulators.dialog.as_mut() {
        Some(Dialog::Regulator(dialog)) => dialog,
        _ => unreachable!("the regulator dialog is open while its fields exist"),
    }
}

fn entry(s: &State, edit: &TextEdit, key: String, width: f32, access: fn(&mut State) -> &mut TextEdit) -> El {
    let c = &s.theme.c;
    text_input(edit, ty::FIGURE)
        .key(&key)
        .label(key)
        .single_line()
        .w(width)
        .h(CONTROL_H)
        .px(8.0)
        .py(4.0)
        .color(c.ink)
        .fill(c.well)
        .radius(radius::ROW)
        .border(0.5, c.edge)
        .focus_ring(1.5, 0.0, c.accent)
        .caret(c.accent, c.text_selection)
        .on_edit(move |s: &mut State| access(s))
}

fn name_edit(s: &mut State) -> &mut TextEdit {
    &mut dialog_mut(s).name
}

fn vref_min(s: &mut State) -> &mut TextEdit {
    &mut dialog_mut(s).vref[0]
}

fn vref_typ(s: &mut State) -> &mut TextEdit {
    &mut dialog_mut(s).vref[1]
}

fn vref_max(s: &mut State) -> &mut TextEdit {
    &mut dialog_mut(s).vref[2]
}

fn iadj_typ(s: &mut State) -> &mut TextEdit {
    &mut dialog_mut(s).iadj[0]
}

fn iadj_max(s: &mut State) -> &mut TextEdit {
    &mut dialog_mut(s).iadj[1]
}

fn kind_option(s: &State, dialog: &RegulatorForm, option: usize, label: &str) -> El {
    let c = &s.theme.c;
    let on = dialog.kind == option;
    row().key(format!("regulator-kind-{option}"))
        .h(space::ROW_H)
        .gap(8.0)
        .items_center()
        .cursor(Cursor::Pointer)
        .role("radio")
        .label(label)
        .on_press(move |s: &mut State| dialog_mut(s).kind = option)
        .child(el().size(14.0, 14.0).radius(radius::FULL).border(1.0, if on { c.accent } else { c.ink_muted }).center().child(el().size(8.0, 8.0).radius(radius::FULL).fill(if on { c.accent } else { rune::Color::TRANSPARENT })))
        .child(text(label).font(ty::LABEL).color(c.ink))
}

fn regulator_body(s: &State, dialog: &RegulatorForm) -> El {
    let c = &s.theme.c;
    let line = |label: &str| row().h(space::ROW_H + 4.0).gap(8.0).items_center().child(widgets::label(label, "", false, c).w(LABEL_W));
    let name = if dialog.editing {
        row().w(NAME_W).h(CONTROL_H).px(8.0).items_center().child(Cut::Middle.text(&dialog.name.text).font(ty::FIGURE).color(c.ink))
    } else {
        row().child(entry(s, &dialog.name, "regulator-name".to_owned(), NAME_W, name_edit))
    };
    let vref = line("Vref (min/typ/max):")
        .child(entry(s, &dialog.vref[0], "regulator-vref-min".to_owned(), VALUE_W, vref_min))
        .child(entry(s, &dialog.vref[1], "regulator-vref-typ".to_owned(), VALUE_W, vref_typ))
        .child(entry(s, &dialog.vref[2], "regulator-vref-max".to_owned(), VALUE_W, vref_max))
        .child(text("Volt").font(ty::LABEL).color(c.ink_muted));
    let iadj = (dialog.kind == 1).then(|| {
        line("Iadj (typ/max):")
            .child(entry(s, &dialog.iadj[0], "regulator-iadj-typ".to_owned(), VALUE_W, iadj_typ))
            .child(entry(s, &dialog.iadj[1], "regulator-iadj-max".to_owned(), VALUE_W, iadj_max))
            .child(text("uA").font(ty::LABEL).color(c.ink_muted))
    });
    col().gap(4.0)
        .child(line("Name:").child(name))
        .child(vref)
        .child(line("Type:").child(col().child(kind_option(s, dialog, 0, "Standard Type")).child(kind_option(s, dialog, 1, "3 Terminal Type"))))
        .children(iadj)
        .children(dialog.invalid.then(|| text(INVALID).font(ty::LABEL).color(c.warning).wrap().py(6.0)))
}

fn remove_body(s: &State, form: &Form) -> El {
    let c = &s.theme.c;
    crate::shell::chrome::scrolled(col().gap(2.0).max_h(280.0)).children(form.regulators.list.list.iter().enumerate().map(|(index, item)| {
        row().key(format!("regulator-remove-{index}"))
            .h(space::ROW_H)
            .px(10.0)
            .items_center()
            .radius(radius::ROW)
            .hover(c.hover).press(c.pressed)
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut State| report(calc(s).pressed(REMOVE_AT + index), s))
            .child(Cut::Middle.text(&item.name).font(ty::LABEL).color(c.ink))
    }))
}

fn replace_body(s: &State) -> El {
    let c = &s.theme.c;
    text("Do you want to load this file and replace current regulator list?").font(ty::LABEL).color(c.ink).wrap()
}


fn cancel(s: &mut State) {
    report(calc(s).pressed(CANCEL), s);
}

fn confirm_regulator(s: &mut State) {
    report(calc(s).pressed(OK), s);
}

pub fn view(s: &State, form: &Form, window: [f32; 2]) -> Option<El> {
    let dialog = form.regulators.dialog.as_ref()?;
    let (title, body, confirm) = match dialog {
        Dialog::Regulator(dialog) => (if dialog.editing { "Edit Regulator" } else { "Add Regulator" }, regulator_body(s, dialog), true),
        Dialog::Remove => ("Remove Regulator", remove_body(s, form), false),
        Dialog::Replace => ("Load Data File", replace_body(s), true),
    };
    let content = col().w_full().padding(radius::SHEET_INSET + 8.0).gap(12.0).child(body);
    let spec = Spec {
        key: "regulator-dialog",
        scrim: "regulator-scrim",
        content: "regulator-dialog-content",
        role: "dialog",
        title: title.to_owned(),
        subject: None,
        width: Width::Fixed(SHEET_W),
        height_hint: None,
        top: None,
        click_outside: true,
        close: Some(cancel),
    };
    let primary = if confirm {
        Primary::Ready { key: "regulator-ok".to_owned(), label: if matches!(dialog, Dialog::Replace) { "Load data file" } else { "Save regulator" }.to_owned(), press: confirm_regulator }
    } else {
        Primary::None
    };
    let footer = Footer::Actions {
        summary: None,
        error: false,
        extra: Vec::new(),
        cancel: Some(("Cancel", cancel)),
        primary,
    };
    Some(dialog_shell::dialog(s, window, spec, Body::Scroll(content), footer))
}
