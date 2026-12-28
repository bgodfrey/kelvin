use rune::{Cursor, El, Key, TextEdit, col, el, row, text, text_input};

use crate::shell::State;
use crate::theme::{Colors, radius, text as ty};

pub struct NamedSave {
    pub key: &'static str,
    pub noun: &'static str,
    pub label: &'static str,
    pub save: fn(&mut State),
    pub edit: fn(&mut State) -> &mut TextEdit,
    pub caption: fn(El, String) -> El,
}

pub fn save_row(c: &Colors, edit: &TextEdit, exists: impl FnOnce(&str) -> bool, of: &'static NamedSave) -> El {
    let name = edit.text.trim().to_owned();
    let exists = exists(&name);
    let label = match (name.is_empty(), exists) {
        (true, _) => format!("Save {}", of.noun),
        (false, true) => format!("Overwrite {name}"),
        (false, false) => format!("Save {name}"),
    };
    let input = text_input(edit, ty::LABEL).color(c.ink)
        .key(format!("{}-name", of.key))
        .label(of.label)
        .placeholder(of.label, c.ink_muted.alpha(0.7))
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .px(8.0)
        .py(4.0)
        .radius(radius::KEYCAP)
        .fill(c.well)
        .border(0.5, c.edge)
        .caret(c.accent, c.text_selection)
        .on_edit(of.edit)
        .on_input_key(move |s: &mut State, ev, _| match ev.key {
            Key::Enter => {
                (of.save)(s);
                true
            }
            _ => false,
        });
    col().gap(4.0)
        .px(8.0)
        .pb(4.0)
        .child(row().h(28.0).child(input))
        .child(
            el().key(format!("{}-save", of.key))
                .h(28.0)
                .px(12.0)
                .center()
                .radius(radius::TIP)
                .fill(c.well)
                .border(0.5, c.edge)
                .hover(c.hover)
                .press(c.pressed)
                .cursor(Cursor::Pointer)
                .role("button")
                .label(label.clone())
                .on_press(of.save)
                .child((of.caption)(text(label.clone()).font(ty::LABEL_STRONG).color(if name.is_empty() { c.ink_muted } else { c.ink }), label)),
        )
}
