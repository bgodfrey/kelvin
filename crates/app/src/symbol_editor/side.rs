// Port of KiCad 10.0.8 eeschema/symbol_edit_frame.cpp (the unit and body style choices of the toolbar),
// eeschema/lib_symbol.cpp (GetUnitDisplayName, GetBodyStyleDescription) and the field grid of
// eeschema/dialogs/dialog_lib_symbol_properties.cpp: the open symbol with its fields, properties and pins.

use rune::{Color, Cursor, El, GrowthSpec, Key, col, edit_access, el, row, text, text_input};

use super::{FieldRow, PinRow, field_key};
use crate::shell::chrome::{Cut, face, keycaps, panel};
use crate::shell::keymap::Action;
use crate::shell::layers_panel;
use crate::shell::State;
use crate::theme::{radius, space, text as ty};

pub(super) const NAME_WIDTH: f32 = 92.0;

fn title_text(s: &State, name: &str) -> String {
    let editor = &s.symbol_editor;
    if editor.schematic_symbol.is_none() {
        return name.to_owned();
    }
    let reference = s.schematic_copy_reference().unwrap_or_else(|| name.to_owned());
    format!("{}{reference} [from schematic]", if editor.edited { "*" } else { "" })
}

fn head(s: &State) -> El {
    let c = &s.theme.c;
    let editor = &s.symbol_editor;
    let lib_id = editor.open.as_deref().unwrap_or_default();
    let (library, name) = lib_id.split_once(':').unwrap_or(("", lib_id));
    let kind = [(!editor.parent.is_empty()).then(|| format!("derived from {}", editor.parent)), editor.power.map(str::to_owned)].into_iter().flatten().collect::<Vec<_>>().join(" \u{b7} ");
    let title = row()
        .gap(8.0)
        .items_center()
        .child(el().grow(1.0).min_w(0.0).child(Cut::Middle.text(title_text(s, name)).font(ty::BODY_STRONG).color(c.ink)));
    let place = [(editor.schematic_symbol.is_none()).then(|| library.to_owned()), (!kind.is_empty()).then_some(kind)].into_iter().flatten().collect::<Vec<_>>().join(" \u{b7} ");
    col().key("sym-head").px(12.0).pt(10.0).pb(4.0).gap(2.0).child(title).child(Cut::Middle.text(place).font(ty::LABEL).color(c.ink_muted)).child(super::units::view(s))
}

fn save(s: &State) -> Option<El> {
    let c = &s.theme.c;
    let editor = &s.symbol_editor;
    let library = editor.open.as_deref()?.split_once(':')?.0;
    editor.edited.then(|| {
        let label = if editor.schematic_symbol.is_some() { "Save to schematic".to_owned() } else { format!("Save library {library}") };
        crate::shell::chrome::button_caps(&s.theme.kit, c, "sym-save", &label, s.keymap.caps(Action::Save), crate::shell::chrome::Weight::Primary)
            .mx(12.0)
            .mt(4.0)
            .on_press(|s: &mut State| {
                if s.commit_symbol_field() {
                    s.run(Action::Save);
                }
            })
    })
}

fn selection(s: &State) -> Option<El> {
    let c = &s.theme.c;
    let shown = s.shown_selection();
    let title = match shown.as_slice() {
        [] => return None,
        [id] => s.symbol_editor.parts.iter().find(|p| p.id == *id).map(|p| p.label.clone()).unwrap_or_default(),
        many => format!("{} items selected", many.len()),
    };
    let locked = !s.symbol_editor.parent.is_empty() && s.symbol_editor.parts.iter().any(|part| part.field.is_none() && shown.contains(&part.id));
    let hint = |name: &'static str, action: Action| {
        let caps: Vec<String> = s.keymap.caps(action).into_iter().map(|cap| if cap == "Delete" { "Del".to_owned() } else { cap }).collect();
        row().gap(5.0).items_center().child(text(name).font(ty::LABEL).color(c.ink_muted)).child(keycaps(c, &caps, c.ink_muted, c.ink.alpha(0.05)))
    };
    Some(
        col().key("sym-selection")
            .mx(12.0)
            .mt(4.0)
            .px(10.0)
            .py(6.0)
            .gap(4.0)
            .radius(radius::ROW)
            .fill(c.accent_wash)
            .child(Cut::Tail.text(title).font(ty::LABEL_STRONG).color(c.ink))
            .children((!locked).then(|| row().gap(12.0).child(hint("Move", Action::Move)).child(hint("Rotate", Action::Rotate)).child(hint("Delete", Action::Delete)))),
    )
}

pub(super) fn field_input(s: &State, name: &str) -> El {
    let c = &s.theme.c;
    text_input(&s.symbol_editor.field_text, ty::BODY).color(c.ink)
        .key(field_key(name))
        .label(format!("{name} field"))
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .caret(c.accent, c.text_selection)
        .on_edit(edit_access(|s: &mut State| &mut s.symbol_editor.field_text))
        .on_input_key(|s: &mut State, ev, tx| match ev.key {
            Key::Enter => {
                tx.instant();
                let after = s.symbol_edit_focus();
                if s.commit_symbol_field() {
                    tx.focus_when_shown(after, false);
                }
                true
            }
            Key::Tab => {
                s.step_symbol_field(if ev.mods.shift { -1 } else { 1 }, tx);
                true
            }
            Key::Escape => {
                s.cancel_symbol_field(tx);
                true
            }
            _ => false,
        })
}

fn field_row(s: &State, field: &FieldRow) -> El {
    let c = &s.theme.c;
    let editing = s.symbol_editor.edit.as_ref().filter(|edit| edit.name == field.name);
    let label = el().w(NAME_WIDTH).child(Cut::Middle.text(field.name.clone()).font(ty::LABEL).color(c.ink_muted));
    let base = row().key(format!("sym-field:{}", field.name)).h(space::ROW_H).px(12.0).gap(8.0).items_center().child(label);
    let Some(edit) = editing else {
        let name = field.name.clone();
        let shown = if field.text.is_empty() { text("(none)").font(ty::LABEL).color(c.ink_muted).help("This field is empty.") } else { Cut::Middle.text(&field.text).font(ty::LABEL).color(if field.visible { c.ink } else { c.ink_muted }) };
        return base
            .cursor(Cursor::Text)
            .hover(c.hover).press(c.pressed)
            .help(if field.text.is_empty() { format!("Edit {}", field.name) } else { field.text.clone() })
            .on_press_tx(move |s: &mut State, tx| s.begin_symbol_field_edit(&name, tx))
            .child(el().grow(1.0).min_w(0.0).child(shown))
            .children((!field.visible).then(|| text("hidden").font(ty::FIGURE).color(c.ink_muted)));
    };
    let line = base.fill(c.well).mx(6.0).px(6.0).radius(radius::ROW).border(1.0, c.accent.alpha(0.7)).child(field_input(s, &field.name));
    match &edit.error {
        Some(message) => col().key(format!("sym-field-edit:{}", field.name)).child(line).child(text(message.clone()).font(ty::LABEL).color(c.error).wrap().px(12.0).pb(4.0)),
        None => line,
    }
}

fn action(s: &State, key: &'static str, label: &'static str, command: &'static str) -> El {
    let c = &s.theme.c;
    row().key(key)
        .h(space::ROW_H)
        .px(12.0)
        .items_center()
        .cursor(Cursor::Pointer)
        .hover(c.hover).press(c.pressed)
        .on_press_tx(move |s: &mut State, tx| match command {
            "lib_symbol.pin_table" => s.open_pin_table(),
            "lib_symbol.set_properties" => s.open_lib_properties(),
            _ => s.open_symbol_form(command, tx),
        })
        .child(text(label).font(ty::LABEL).color(c.ink))
}

fn visible_fields(s: &State) -> impl Iterator<Item = &FieldRow> {
    s.symbol_editor.fields.iter().filter(move |field| s.ui.show_empty_fields || !field.text.is_empty()
        || s.symbol_editor.edit.as_ref().is_some_and(|edit| edit.name == field.name))
}

fn fields(s: &State) -> El {
    let c = &s.theme.c;
    let editor = &s.symbol_editor;
    let label = row().h(space::ROW_H).px(12.0).items_center().child(el().grow(1.0).child(text("Fields").font(ty::MICRO).color(c.ink_muted))).children(editor.edit.is_none().then(|| keycaps(c, &["Tab".to_owned()], c.ink_muted, c.ink.alpha(0.05)).help("Edit the fields from the keyboard")));
    let toggle = editor.fields.iter().any(|field| field.text.is_empty()).then(|| crate::shell::inspector::empty_fields(s));
    col().key("sym-fields").child(label).children(visible_fields(s).map(|field| field_row(s, field))).children(toggle)
        .child(action(s, "sym-add-field", "Add field\u{2026}", "lib_field.set"))
}

fn properties(s: &State) -> El {
    let c = &s.theme.c;
    let editor = &s.symbol_editor;
    let line = |key: &'static str, name: &'static str, value: &str| {
        let shown = if value.is_empty() { text("(none)").font(ty::LABEL).color(c.ink_muted) } else { Cut::Middle.text(value).font(ty::LABEL).color(c.ink) };
        row().key(key).h(space::ROW_H).px(12.0).gap(8.0).items_center().help(value.to_owned()).child(el().w(NAME_WIDTH).child(text(name).font(ty::LABEL).color(c.ink_muted))).child(el().grow(1.0).min_w(0.0).child(shown))
    };
    col().key("sym-properties")
        .child(label(c, "Properties"))
        .child(line("sym-keywords", "Keywords", &editor.keywords))
        .child(line("sym-filters", "Footprint filters", &editor.filters))
        .child(action(s, "sym-edit-properties", "Edit properties\u{2026}", "lib_symbol.set_properties"))
}

fn pin_row(s: &State, i: usize) -> El {
    let c = &s.theme.c;
    let Some(PinRow { id, number, name, kind }) = s.symbol_editor.pin_rows.get(i) else { return el() };
    let (id, picked) = (*id, s.selected.contains(id));
    row().key(format!("sym-pin:{i}"))
        .h(space::ROW_H)
        .px(8.0)
        .gap(8.0)
        .items_center()
        .radius(radius::ROW)
        .fill(if picked { c.accent_wash } else { Color::TRANSPARENT })
        .hover(c.hover).press(c.pressed)
        .cursor(Cursor::Pointer)
        .help("Select this pin on the drawing")
        .on_press(move |s: &mut State| s.select_symbol_part(id))
        .child(el().w(s.symbol_editor.number_width).child(Cut::Middle.text(number.clone()).font(ty::FIGURE).color(c.ink_muted)))
        .child(el().grow(1.0).min_w(0.0).child(if name.is_empty() { text("\u{2014}").font(ty::LABEL).color(c.ink_muted) } else { Cut::Middle.text(name.clone()).font(ty::LABEL).color(c.ink) }))
        .child(el().shrink().child(text(kind.clone()).font(ty::LABEL).color(c.ink_muted).help(format!("Electrical type: {kind}"))))
}

fn pins(s: &State, room: f32) -> El {
    let c = &s.theme.c;
    let editor = &s.symbol_editor;
    let count = editor.pin_rows.len();
    let unit = if editor.units > 1 { format!(" of unit {}", super::units::unit_name(s, editor.unit)) } else { String::new() };
    let title = format!("{count} {}{unit}", if count == 1 { "pin" } else { "pins" });
    let used = 60.0 + space::CONTROL + super::units::height(s) + 2.0 * space::ROW_H + 8.0 + if editor.edited { 40.0 } else { 0.0 };
    let height = (room - used).max(3.0 * space::ROW_H).min(count.max(1) as f32 * space::ROW_H + 4.0);
    let list = if count == 0 {
        col().px(12.0).py(4.0).child(text("This unit and body style have no pins.").font(ty::LABEL).color(c.ink_muted).wrap())
    } else {
        let rows = col().key("sym-pins").growth(GrowthSpec::default()).virtual_rows(count, space::ROW_H, |s: &State, i| format!("sym-pin:{}", s.symbol_editor.pin_rows.get(i).map_or(i.to_string(), |p| format!("{}:{i}", p.number))).into(), pin_row);
        crate::shell::chrome::scrolled(col().px(4.0).child(rows).max_h(height))
    };
    col().key("sym-pin-list").child(label(c, &title)).child(list).child(action(s, "sym-edit-pins", "Edit pins\u{2026}", "lib_symbol.pin_table"))
}

fn tab(s: &State, label: &'static str, pins: bool) -> El {
    layers_panel::tab_button(s, s.tr(label), s.symbol_editor.pins_shown == pins, move |s| {
        if s.commit_symbol_field() {
            s.symbol_editor.pins_shown = pins;
        }
    })
}

fn page(s: &State) -> El {
    let shown = s.shown_selection();
    let part = |id| s.symbol_editor.parts.iter().find(|part| part.id == id);
    let body = match shown.as_slice() {
        [] => col().child(fields(s)).child(properties(s)),
        [id] => match part(*id).and_then(|part| part.field.as_deref()) {
            Some(name) => col().key("sym-fields").pt(crate::theme::step::S1).children(s.symbol_editor.fields.iter().find(|field| field.name == name).map(|field| field_row(s, field))).child(super::item::view(s, *id)),
            None => super::item::view(s, *id),
        },
        _ => col(),
    };
    col().children(selection(s)).child(body)
}

pub fn side(s: &State, room: f32) -> El {
    if s.symbol_editor.open.is_none() {
        return col();
    }
    let tabs = row().h(space::CONTROL).px(4.0).items_center().gap(crate::theme::step::HALF).child(tab(s, "Properties", false)).child(tab(s, "Pins", true));
    let body = if s.symbol_editor.pins_shown { pins(s, room) } else { crate::shell::chrome::scrolled(page(s).pb(8.0)).grow(1.0).min_h(0.0) };
    let body = face(col().h_full().min_h(0.0), "sym-side-face").child(tabs).child(head(s)).children(save(s)).child(body);
    panel(&s.theme.c).key("sym-side").w_full().h_full().child(body)
}

fn label(c: &crate::theme::Colors, title: &str) -> El {
    row().h(space::ROW_H).px(12.0).items_center().child(text(title.to_owned()).font(ty::MICRO).color(c.ink_muted))
}
