// Port of KiCad 10.0.8 eeschema/symbol_edit_frame.cpp (the unit and body style choices of the toolbar),
// eeschema/lib_symbol.cpp (GetUnitDisplayName, GetBodyStyleDescription) and the field grid of
// eeschema/dialogs/dialog_lib_symbol_properties.cpp: the open symbol with its fields, properties and pins.

use rune::{Color, Cursor, El, GrowthSpec, Key, col, edit_access, el, icon, row, text, text_input};
use rune_kit::glyphs;

use super::{FILTER, FieldRow, PinRow, field_key};
use crate::shell::chrome::{Cut, face, keycaps, panel};
use crate::shell::keymap::Action;
use crate::shell::State;
use crate::theme::{radius, space, text as ty};

const NAME_WIDTH: f32 = 92.0;

fn stepper(s: &State, key: &'static str, label: String, count: i32, shown: i32, help: &'static str, keys: [&'static str; 2], step: fn(&mut State, i32)) -> El {
    let c = &s.theme.c;
    let arrow = |key: String, turn: f32, by: i32, key_name: &'static str| {
        el().key(key)
            .size(space::CONTROL, space::CONTROL)
            .center()
            .radius(radius::ROW)
            .cursor(Cursor::Pointer)
            .hover(c.hover).press(c.pressed)
            .help(help)
            .help_keys([key_name])
            .on_press(move |s: &mut State| step(s, by))
            .child(icon(&glyphs::CHEVRON_DOWN, 14.0).color(c.ink_muted).rotate(turn))
    };
    row().key(key)
        .h(space::CONTROL)
        .items_center()
        .child(arrow(format!("{key}-prev"), std::f32::consts::FRAC_PI_2, -1, keys[0]))
        .child(el().grow(1.0).min_w(0.0).child(Cut::Tail.text(label).font(ty::LABEL).color(c.ink)))
        .child(text(format!("{shown} of {count}")).font(ty::FIGURE).color(c.ink))
        .child(arrow(format!("{key}-next"), -std::f32::consts::FRAC_PI_2, 1, keys[1]))
}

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
    let view = &editor.view;
    let unit = match view.unit_display_names.get(&editor.unit) {
        Some(name) => name.clone(),
        None => format!("Unit {}", view.unit_display_name(editor.unit)),
    };
    let steppers = [
        (editor.units > 1).then(|| stepper(s, "sym-unit", unit, editor.units, editor.unit, "Show another unit", ["PageUp", "PageDown"], State::step_symbol_unit)),
        (editor.body_styles > 1).then(|| stepper(s, "sym-body", view.body_style_description(editor.body_style), editor.body_styles, editor.body_style, "Show another body style", ["", ""], State::step_symbol_body_style)),
    ];
    let head = col().key("sym-head").px(12.0).pt(10.0).pb(4.0).gap(2.0).child(title).child(Cut::Middle.text(place).font(ty::LABEL).color(c.ink_muted));
    steppers.into_iter().flatten().fold(head, |head, stepper| head.child(stepper.mx(-8.0)))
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
    let single_shape = matches!(shown.as_slice(), [id] if s.symbol_editor.parts.iter().any(|p| p.id == *id && p.shape));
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
            .child(row().gap(12.0).child(hint("Move", Action::Move)).child(hint("Rotate", Action::Rotate)).child(hint("Delete", Action::Delete)))
            .children(single_shape.then(|| hint("Properties", Action::Properties))),
    )
}

fn field_input(s: &State, name: &str) -> El {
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
                if s.commit_symbol_field() {
                    tx.focus_when_shown(FILTER, false);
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
    let picked = s.selected.contains(&super::parts::field_id(&field.name));
    let base = row().key(format!("sym-field:{}", field.name)).h(space::ROW_H).px(12.0).gap(8.0).items_center().fill(if picked { c.accent_wash } else { Color::TRANSPARENT }).child(label);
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
    let unit = if editor.units > 1 { format!(" of unit {}", editor.view.unit_display_name(editor.unit)) } else { String::new() };
    let title = format!("{count} {}{unit}", if count == 1 { "pin" } else { "pins" });
    let steppers = f32::from(u8::from(editor.units > 1) + u8::from(editor.body_styles > 1));
    let rows = visible_fields(s).count() + usize::from(editor.fields.iter().any(|field| field.text.is_empty()));
    let used = 60.0 + steppers * space::CONTROL + (rows + 2 + 4 + 2) as f32 * space::ROW_H + 8.0 + if editor.edited { 40.0 } else { 0.0 } + if s.selected.is_empty() { 0.0 } else { 60.0 };
    let height = (room - used).max(3.0 * space::ROW_H).min(count.max(1) as f32 * space::ROW_H + 4.0);
    let list = if count == 0 {
        col().px(12.0).py(4.0).child(text("This unit and body style have no pins.").font(ty::LABEL).color(c.ink_muted).wrap())
    } else {
        let rows = col().key("sym-pins").growth(GrowthSpec::default()).virtual_rows(count, space::ROW_H, |s: &State, i| format!("sym-pin:{}", s.symbol_editor.pin_rows.get(i).map_or(i.to_string(), |p| format!("{}:{i}", p.number))).into(), pin_row);
        crate::shell::chrome::scrolled(col().px(4.0).child(rows).max_h(height))
    };
    col().key("sym-pin-list").child(label(c, &title)).child(list).child(action(s, "sym-edit-pins", "Edit pins\u{2026}", "lib_symbol.pin_table"))
}

pub fn side(s: &State, room: f32) -> El {
    if s.symbol_editor.open.is_none() {
        return col();
    }
    let body = face(col(), "sym-side-face").pb(8.0).child(head(s)).children(save(s)).children(selection(s)).child(fields(s)).child(properties(s)).child(pins(s, room));
    panel(&s.theme.c).key("sym-side").w_full().h_full().child(body)
}

fn label(c: &crate::theme::Colors, title: &str) -> El {
    row().h(space::ROW_H).px(12.0).items_center().child(text(title.to_owned()).font(ty::MICRO).color(c.ink_muted))
}
