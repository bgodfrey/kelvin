// Port of KiCad 10.0.8 kicad/dialogs/dialog_edit_cfg.cpp: the filter and the grid Key and Value in Kelvin's look.

use crate::shell::chrome::Cut;
use kelvin_engine::project::advanced_entries::{ENTRIES, Kind};
use rune::{El, col, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, TextInput};

use super::{EditAdvancedConfig, TITLE, edit_of, filter_of};
use crate::shell::State;
use crate::shell::names::key_title;
use crate::shell::dialog_shell::{Body, Footer, Primary, Spec, Width, dialog};
use crate::theme::{Colors, space, text as ty};

const WIDTH: f32 = 760.0;
const HEIGHT: f32 = 560.0;
const FILTER_H: f32 = 44.0;
const HEAD_H: f32 = 30.0;
const ROW_H: f32 = 36.0;
const KEY_W: f32 = 396.0;
const VALUE_W: f32 = 200.0;
const RESET_W: f32 = 80.0;

fn value_cell(p: &EditAdvancedConfig, index: usize) -> El {
    if ENTRIES[index].kind == Kind::Bool {
        let shown = p.value_of(index).to_owned();
        return Button::new(shown).variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).on_press(move |s: &mut State| s.advanced_config_toggle(index)).build(&p.kit).key(format!("advanced-toggle-{index}"));
    }
    TextInput::new(&p.edits[index])
        .width(None)
        .label(key_title(ENTRIES[index].key).into_owned())
        .text_style(ty::MONO)
        .height(28.0)
        .on_edit(move |s: &mut State| edit_of(s, index))
        .build(&p.kit)
        .key(format!("advanced-value-{index}"))
}

fn line(p: &EditAdvancedConfig, c: &Colors, index: usize) -> El {
    let extant = p.extant(index);
    let entry = &ENTRIES[index];
    let kind = match entry.kind {
        Kind::Bool => "On/off",
        Kind::Int => "Integer",
        Kind::Double => "Decimal",
        Kind::Text => "Text",
    };
    let title = key_title(entry.key);
    let key = Cut::Middle.text(title.to_string()).font(if extant { ty::LABEL_STRONG } else { ty::LABEL }).color(if extant { c.ink } else { c.ink_muted }).min_w(0.0);
    let reset = extant.then(|| Button::new("Reset").variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).on_press(move |s: &mut State| s.advanced_config_reset(index)).build(&p.kit).key(format!("advanced-reset-{index}")).help("Reset to default"));
    row().key(format!("advanced-row-{index}"))
        .h(ROW_H)
        .px(12.0)
        .gap(8.0)
        .items_center()
        .child(row().w(KEY_W).shrink().gap(space::ROW_PAD).items_center().help(format!("{title} ({})", entry.key)).child(key.grow(1.0)).child(text(kind).font(ty::MICRO).color(c.ink_muted)))
        .child(row().w(VALUE_W).shrink().child(if entry.kind == Kind::Bool { value_cell(p, index) } else { value_cell(p, index).grow(1.0).min_w(0.0) }))
        .child(row().w(RESET_W).shrink().children(reset))
}

fn head_cell(c: &Colors, title: &'static str, width: f32) -> El {
    row().w(width).shrink().items_center().child(text(title).font(ty::MICRO).color(c.ink_muted))
}

fn cancel(s: &mut State) {
    s.edit_advanced_config = None;
}

pub fn view(s: &State, p: &EditAdvancedConfig, window: [f32; 2]) -> El {
    let c = &s.theme.c;
    let filter = row().h(FILTER_H).px(16.0).items_center().child(TextInput::new(&p.filter).width(None).label("Filter").placeholder("Filter").text_style(ty::LABEL).height(28.0).on_edit(filter_of).build(&p.kit).key("advanced-filter").grow(1.0).min_w(0.0));
    let head = row().h(HEAD_H).px(12.0).gap(8.0).items_center().border_sides([0.0, 0.0, 0.5, 0.0], c.rule).child(head_cell(c, "Setting", KEY_W)).child(head_cell(c, "Value", VALUE_W)).child(row().w(RESET_W).shrink());
    let shown = p.shown();
    let rows: Vec<El> = if shown.is_empty() { vec![text("No key matches the filter.").font(ty::LABEL).color(c.ink_muted).px(16.0).py(12.0)] } else { shown.into_iter().map(|index| line(p, c, index)).collect() };
    let content = col()
        .w_full()
        .h_full()
        .child(filter)
        .child(head)
        .child(crate::shell::chrome::scrolled(col().key("advanced-rows").grow(1.0).min_h(0.0)).children(rows));
    let spec = Spec {
        key: "edit-advanced-config",
        scrim: "edit-advanced-config-scrim",
        content: "advanced-config-content",
        width: Width::Fixed(WIDTH),
        height_hint: Some(HEIGHT - space::HEADER_H - space::DIALOG_FOOTER_H),
        ..crate::dialogs::sheet_spec(TITLE, cancel)
    };
    let footer = Footer::Actions {
        summary: None,
        error: false,
        extra: Vec::new(),
        cancel: Some(("Cancel", cancel)),
        primary: Primary::Ready { key: "advanced-ok".to_owned(), label: "Save configuration".to_owned(), press: State::advanced_config_ok },
    };
    dialog(s, window, spec, Body::Fill(content), footer)
}
