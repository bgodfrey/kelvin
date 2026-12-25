use rune::{Color, Cursor, El, col, el, icon, row, text};
use rune_kit::{Checkbox, Switch, glyphs};

use super::{FIELD_H, Field, Form, Input, TextEdit, changed, chip, parts, swatch_preview, three_state_next};
use crate::shell::State;
use crate::theme::{Colors, motion, radius, space, text as ty};

pub(super) fn choice_field(field: &Field, index: usize, chosen: Option<usize>, inline: Option<(usize, El)>, c: &Colors) -> El {
    let required = field.def.required || !field.choice_labels.is_empty();
    let name = field.def.name;
    let chips = field.choices().iter().enumerate().map(|(i, value)| {
        let label = super::super::form_names::choice(field, i, value);
        let chip = chip(format!("arg-{name}-{i}"), label, chosen == Some(i), c).on_press(move |s: &mut State| {
            if let Some(Input::Choice(chosen)) = s.palette.form.as_mut().map(|f| &mut f.fields[index].input) {
                *chosen = if *chosen == Some(i) && !required { None } else { Some(i) };
            }
            changed(s, name);
        });
        match &inline {
            Some((at, input)) if *at == i => row().gap(crate::theme::step::S1H).items_center().child(chip).child(input.clone()),
            _ => chip,
        }
    });
    row().role("radiogroup").label(&field.label).flex_wrap().gap(crate::theme::step::S1H).children(chips)
}

pub(super) fn paper_list(field: &Field, index: usize, chosen: Option<usize>, c: &Colors) -> El {
    let count = field.choices().len();
    let half = count.div_ceil(2);
    let item = |i: usize| {
        let value = &field.choices()[i];
        let label = super::super::form_names::choice(field, i, value);
        let (name, dims) = label.split_once(" (").map_or((label.as_str(), ""), |(name, dims)| (name, dims.trim_end_matches(')')));
        let on = chosen == Some(i);
        row().key(format!("arg-paper-{i}"))
            .h(space::ROW_H)
            .w(181.0)
            .px(8.0)
            .gap(crate::theme::step::S1H)
            .items_center()
            .radius(radius::ROW)
            .fill(if on { c.active } else { Color::TRANSPARENT })
            .hover(c.hover).press(c.pressed)
            .cursor(Cursor::Pointer)
            .focusable(true)
            .role("radio")
            .checked(on)
            .label(name)
            .motion(motion::FAST)
            .on_press(move |s: &mut State| {
                if let Some(Input::Choice(chosen)) = s.palette.form.as_mut().map(|f| &mut f.fields[index].input) {
                    *chosen = Some(i);
                }
                changed(s, "paper");
            })
            .child(el().w(16.0).children(on.then(|| icon(&glyphs::CHECK, 14.0).color(c.ink))))
            .child(crate::shell::chrome::Cut::Tail.text(name).font(if on { ty::LABEL_STRONG } else { ty::LABEL }).color(c.ink))
            .child(el().grow(1.0))
            .child(text(dims).font(ty::FIGURE).color(c.ink_muted))
    };
    col().key("arg-paper-list")
        .role("radiogroup")
        .label(&field.label)
        .gap(crate::theme::step::HALF)
        .children((0..half).map(|r| row().gap(8.0).child(item(r)).children((r + half < count).then(|| item(r + half)))))
}

fn toggle_flip(s: &mut State, index: usize, name: &'static str) {
    if let Some(Input::Toggle(on)) = s.palette.form.as_mut().map(|f| &mut f.fields[index].input) {
        *on = Some(!on.unwrap_or(false));
    }
    changed(s, name);
}

pub(super) fn toggle_field(field: &Field, index: usize, on: Option<bool>, kit: &rune_kit::Kit, c: &Colors) -> El {
    let lit = on == Some(true);
    let name = field.def.name;
    let control = row().key(format!("arg-{name}"))
        .h(28.0)
        .gap(8.0)
        .items_center()
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut State| toggle_flip(s, index, name))
        .child(Switch::new(lit).standard().label(&field.label).hide_label().on_toggle(move |s: &mut State| toggle_flip(s, index, name)).build(kit).key(format!("arg-{name}-switch")));
    match on {
        None => control.child(text("Default").font(ty::LABEL).color(c.ink_muted)),
        _ => control,
    }
}

fn three_state_cycle(s: &mut State, index: usize, name: &'static str) {
    if let Some(Input::Choice(chosen)) = s.palette.form.as_mut().map(|f| &mut f.fields[index].input) {
        *chosen = Some(three_state_next(*chosen));
    }
    changed(s, name);
}

pub(super) fn three_state_field(field: &Field, index: usize, chosen: Option<usize>, kit: &rune_kit::Kit, c: &Colors) -> El {
    let name = field.def.name;
    let state = chosen.unwrap_or(0);
    let words = field.choice_labels.get(state).cloned().unwrap_or_default();
    let boxed = match state {
        0 => Checkbox::new(false).indeterminate(true).icon(&glyphs::DASH),
        1 => Checkbox::new(true),
        _ => Checkbox::new(false),
    }
    .label(format!("{}: {words}", field.label))
    .hide_label()
    .on_toggle(move |s: &mut State| three_state_cycle(s, index, name))
    .build(kit)
    .key(format!("arg-{name}-box"));
    row().key(format!("arg-{name}"))
        .h(28.0)
        .gap(8.0)
        .items_center()
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut State| three_state_cycle(s, index, name))
        .child(boxed)
        .child(text(words).font(ty::LABEL).color(c.ink_muted))
}

fn picker_chip(key: String, label: &str, color: Option<Color>, on: bool, c: &Colors) -> El {
    let swatch = color.map(|color| el().size(10.0, 10.0).radius(radius::MARK).fill(color).border(0.5, c.rule));
    row().key(key)
        .h(24.0)
        .px(8.0)
        .gap(crate::theme::step::S1H)
        .items_center()
        .radius(radius::ROW)
        .fill(if on { c.active } else { Color::TRANSPARENT })
        .border(0.5, if on { c.edge } else { c.rule })
        .hover(c.hover)
        .press(c.pressed)
        .cursor(Cursor::Pointer)
        .focusable(true)
        .role("radio")
        .checked(on)
        .motion(motion::FAST)
        .children(swatch)
        .child(crate::shell::chrome::cut(text(label).font(ty::LABEL).color(if on { c.ink } else { c.ink_muted }).min_w(0.0).shrink(), label, crate::shell::chrome::Cut::Tail))
}

pub(super) fn open_picker(s: &mut State, index: usize) {
    if let Some(form) = s.palette.form.as_mut().filter(|form| form.picker != Some(index)) {
        form.picker = Some(index);
    }
}

pub(super) fn text_control(form: &Form, index: usize, edit: &TextEdit, c: &Colors) -> El {
    let field = &form.fields[index];
    let input = super::text_field(field, index, edit, form.units, c);
    if !field.has_picker() {
        return input;
    }
    let name = field.def.name;
    let needle = edit.text.trim().to_lowercase();
    let open = form.picker == Some(index);
    let references = form.dialog.is_some_and(|dialog| dialog.command == "board.find_footprint");
    let mut matching: Vec<_> = field.picks.iter().enumerate().filter(|(_, pick)| {
        if references { pick.value.to_lowercase().starts_with(&needle) } else { needle.is_empty() || pick.label.to_lowercase().contains(&needle) }
    }).collect();
    if references {
        matching.sort_by_key(|(_, pick)| !pick.value.eq_ignore_ascii_case(&needle));
    }
    let heading = (references && open).then(|| {
        let words = if needle.is_empty() { "Footprints".to_string() } else if matching.is_empty() { format!("No matches for {}", edit.text) } else { format!("Matches for {}", edit.text) };
        parts::section_heading(c, words)
    });
    let more = matching.len().saturating_sub(field.picks_shown);
    let set = move |value: String| {
        move |s: &mut State| {
            if let Some(form) = s.palette.form.as_mut() {
                form.picker = None;
                form.fields[index].set_text(&value);
            }
            changed(s, name);
        }
    };
    let empty = (!field.pick_empty.is_empty()).then(|| picker_chip(format!("pick-{name}-none"), field.pick_empty, None, edit.text.is_empty(), c).on_press(set(String::new())));
    let chips = matching.into_iter().take(field.picks_shown).map(|(at, pick)| {
        let selected = if field.by_label { field.selected_pick == Some(at) && edit.text == pick.label } else { edit.text == pick.value };
        picker_chip(format!("pick-{name}-{at}"), &pick.label, pick.color, selected, c).on_press(set(pick.value.clone()))
    });
    let tail = (more > 0).then(|| text(format!("{more} more: type to narrow")).font(ty::LABEL).color(c.ink));
    let toggle = row().key(format!("pick-toggle-{name}"))
        .size(FIELD_H, FIELD_H)
        .ml(-FIELD_H)
        .center()
        .radius(radius::ROW)
        .hover(c.hover).press(c.pressed)
        .cursor(Cursor::Pointer)
        .focusable(true)
        .role("button")
        .label("Show the choices")
        .child(crate::shell::chrome::choice_mark(c, open))
        .on_press(move |s: &mut State| {
            if let Some(form) = s.palette.form.as_mut() {
                form.picker = if form.picker == Some(index) { None } else { Some(index) };
            }
        });
    let browse = field.browse.then(|| {
        row().key(format!("pick-browse-{name}"))
            .h(FIELD_H)
            .px(crate::theme::step::S2H)
            .center()
            .radius(radius::ROW)
            .border(0.5, c.rule)
            .hover(c.hover).press(c.pressed)
            .cursor(Cursor::Pointer)
            .focusable(true)
            .role("button")
            .label("Browse for a file")
            .child(text("Browse…").font(ty::LABEL).color(c.ink))
            .on_press_tx(|s: &mut State, tx| crate::dialogs::page_settings::browse(&*s, tx))
    });
    let chips = open.then(|| {
        let list = if references { rune::col().w_full() } else { row().flex_wrap().items_center() };
        list.gap(crate::theme::step::S1H).children(heading).children(empty).children(chips).children(tail)
    });
    let preview = field.swatch.then(|| swatch_preview(name, index, &edit.text, c));
    col().gap(crate::theme::step::S1H).grow(1.0).min_w(0.0).child(row().gap(crate::theme::step::S1H).items_center().children(preview).child(input.grow(1.0).min_w(0.0)).child(toggle).children(browse)).children(chips)
}
