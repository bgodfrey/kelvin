use crate::shell::chrome::Cut;
use rune::{Align, Cursor, El, Side, col, el, icon, row, spacer, text, text_input};

use super::format::starts_with_number;
use rune_kit::glyphs;

use super::form::{Access, Alert, Form, Row};
use super::{Calculator, Menu, calc, report};
use crate::shell::State;
use crate::theme::{Colors, motion, radius, space, text as ty};

pub const LABEL_W: f32 = 196.0;
pub const INPUT_W: f32 = 116.0;
const WIDE_W: f32 = 200.0;
pub const UNIT_W: f32 = 72.0;
pub const SELECT_W: f32 = INPUT_W + 8.0 + UNIT_W;
const CONTROL_H: f32 = 24.0;

pub fn section(title: &str, c: &Colors) -> El {
    row().h(space::ROW_H).items_center().child(text(title.to_owned()).font(ty::LABEL_STRONG).color(c.ink))
}

pub fn label(text_: &str, tip: &str, strong: bool, c: &Colors) -> El {
    let e = Cut::Tail.text(text_.to_owned()).font(if strong { ty::LABEL_STRONG } else { ty::LABEL }).color(c.ink_muted).w(LABEL_W);
    if tip.is_empty() { e } else { e.help(tip.to_owned()) }
}

fn not_a_number(form: &Form, field: usize) -> bool {
    form.panel.fields[field].access == Access::Input && !form.disabled[field] && !starts_with_number(form.text(field))
}

fn alert_edge(form: &Form, field: usize, c: &Colors) -> (f32, rune::Color) {
    if not_a_number(form, field) {
        return (1.5, c.error);
    }
    match form.alerts[field] {
        Alert::None => (0.5, c.edge),
        Alert::Warning => (1.5, c.warning),
        Alert::Error => (1.5, c.error),
    }
}

fn state_words(form: &Form, field: usize) -> Option<&'static str> {
    if not_a_number(form, field) {
        return Some("Not a number");
    }
    match form.alerts[field] {
        Alert::None => None,
        Alert::Warning => Some("Check value"),
        Alert::Error => Some("Not valid"),
    }
}

fn state_note(form: &Form, field: usize, c: &Colors) -> Option<El> {
    let words = state_words(form, field)?;
    let (mark, color) = if not_a_number(form, field) || form.alerts[field] == Alert::Error {
        (el().size(8.0, 8.0).radius(radius::FULL).fill(c.error), c.error)
    } else {
        (el().size(7.0, 7.0).radius(radius::MARK).fill(c.warning).rotate(std::f32::consts::FRAC_PI_4), c.warning)
    };
    Some(row().key(format!("field-state-{field}")).gap(crate::theme::step::S1H).items_center().min_w(0.0).shrink().child(mark).child(Cut::Tail.text(words.to_owned()).font(ty::LABEL).color(color).min_w(0.0).shrink()))
}

fn field_name(form: &Form, field: usize) -> String {
    form.panel.fields[field].label.trim_end_matches(':').to_owned()
}

pub fn input(s: &State, form: &Form, field: usize) -> El {
    let c = &s.theme.c;
    text_input(&form.fields[field].edit, ty::FIGURE)
        .key(format!("field-{field}"))
        .label(match state_words(form, field) {
            Some(words) => format!("{}, {}", field_name(form, field), words.to_lowercase()),
            None => field_name(form, field),
        })
        .single_line()
        .w(INPUT_W)
        .h(CONTROL_H)
        .px(8.0)
        .py(4.0)
        .color(c.ink)
        .fill(c.well)
        .radius(radius::ROW)
        .border(alert_edge(form, field, c).0, alert_edge(form, field, c).1)
        .focus_ring(1.5, 0.0, c.accent)
        .caret(c.accent, c.text_selection)
        .on_edit(move |s: &mut State| &mut calc(s).current_mut().fields[field].edit)
        .on_input_change(move |s: &mut State, _| calc(s).edited(field))
}

pub fn output(s: &State, form: &Form, field: usize) -> El {
    let c = &s.theme.c;
    let value = form.text(field).to_owned();
    let unit = form.unit_label(field);
    let shown = if unit.is_empty() { value.clone() } else { format!("{value} {unit}") };
    let cell = row().key(format!("result-{field}"))
        .w(if form.panel.fields[field].wide { WIDE_W } else { INPUT_W })
        .h(CONTROL_H)
        .px(8.0)
        .items_center()
        .radius(radius::ROW)
        .border(if form.alerts[field] == Alert::None { 0.0 } else { 1.5 }, alert_edge(form, field, c).1)
        .child(text(&value).font(ty::FIGURE).color(c.ink).truncate().help_when_truncated(&value));
    if value.is_empty() {
        return cell;
    }
    cell.role("button")
        .label(format!("{}: {shown}. Press to copy", field_name(form, field)))
        .help("Copy the result")
        .cursor(Cursor::Pointer)
        .hover(c.hover)
        .press(c.pressed)
        .motion(motion::FAST)
        .on_press_tx(move |_: &mut State, tx| tx.copy(&shown))
}

fn unit_cell(s: &State, calculator: &Calculator, form: &Form, field: usize) -> El {
    let c = &s.theme.c;
    let spec = &form.panel.fields[field];
    if spec.units.labels().is_empty() {
        return text(form.unit_label(field)).font(ty::LABEL).color(c.ink_muted).w(UNIT_W);
    }
    let open = calculator.menu == Some(Menu::Unit(field));
    row().key(format!("unit-{field}"))
        .w(UNIT_W)
        .h(CONTROL_H)
        .px(8.0)
        .gap(4.0)
        .items_center()
        .radius(radius::ROW)
        .fill(if open { c.active } else { c.hover })
        .hover(c.active).press(c.pressed)
        .cursor(Cursor::Pointer)
        .motion(motion::FAST)
        .role("combobox")
        .label(format!("{} unit", spec.label.trim_end_matches(':')))
        .on_press(move |s: &mut State| calc(s).menu = Some(Menu::Unit(field)))
        .child(text(form.unit_label(field)).font(ty::LABEL).color(c.ink))
        .child(spacer())
        .child(icon(&glyphs::CHEVRON_DOWN, 12.0).color(c.ink_muted))
}

fn pick_button(s: &State, calculator: &Calculator, field: usize, title: &'static str) -> El {
    let c = &s.theme.c;
    let empty = calculator.pick_list(field).is_empty();
    let button = row().key(format!("pick-{field}"))
        .size(CONTROL_H, CONTROL_H)
        .center()
        .radius(radius::ROW)
        .fill(c.hover)
        .role("button")
        .label(title.to_owned())
        .help(title)
        .disabled(empty)
        .child(text("\u{2026}").font(ty::LABEL).color(c.ink));
    if empty {
        button
    } else {
        button
            .hover(c.active).press(c.pressed)
            .cursor(Cursor::Pointer)
            .motion(motion::FAST)
            .on_press(move |s: &mut State| calc(s).menu = Some(Menu::Pick(field)))
    }
}

pub fn radio(s: &State, form: &Form, choice: usize, option: usize) -> El {
    let c = &s.theme.c;
    let on = form.choices[choice] == option;
    el().key(format!("radio-{choice}-{option}"))
        .size(14.0, 14.0)
        .radius(radius::FULL)
        .border(1.0, if on { c.accent } else { c.ink_muted })
        .cursor(Cursor::Pointer)
        .role("radio")
        .label(format!("{} {}", form.panel.choices[choice].label, form.panel.choices[choice].options[option]))
        .on_press(move |s: &mut State| calc(s).choose(choice, option))
        .center()
        .child(el().size(8.0, 8.0).radius(radius::FULL).fill(if on { c.accent } else { rune::Color::TRANSPARENT }))
}

pub fn field_row(s: &State, calculator: &Calculator, form: &Form, field: usize, lead: Option<El>, picker: Option<&'static str>) -> El {
    let spec = &form.panel.fields[field];
    let c = &s.theme.c;
    let value = if spec.access == Access::Input && !form.disabled[field] { input(s, form, field) } else { output(s, form, field) };
    row().h(space::ROW_H)
        .gap(8.0)
        .items_center()
        .children(lead)
        .child(label(spec.label, spec.tip, form.master == Some(field), c))
        .child(value)
        .child(unit_cell(s, calculator, form, field))
        .children(picker.map(|title| pick_button(s, calculator, field, title)))
        .children(state_note(form, field, c))
}

pub fn choice_row(s: &State, calculator: &Calculator, form: &Form, choice: usize) -> El {
    let c = &s.theme.c;
    let spec = &form.panel.choices[choice];
    let open = calculator.menu == Some(Menu::Choice(choice));
    row().h(space::ROW_H)
        .gap(8.0)
        .items_center()
        .child(label(spec.label, spec.tip, false, c))
        .child(
            row().key(format!("choice-{choice}"))
                .min_w(SELECT_W)
                .h(CONTROL_H)
                .px(8.0)
                .gap(4.0)
                .items_center()
                .radius(radius::ROW)
                .fill(if open { c.active } else { c.hover })
                .hover(c.active).press(c.pressed)
                .cursor(Cursor::Pointer)
                .motion(motion::FAST)
                .role("combobox")
                .label(spec.label.trim_end_matches(':').to_owned())
                .on_press(move |s: &mut State| calc(s).menu = Some(Menu::Choice(choice)))
                .child(Cut::Tail.text(spec.options.get(form.choices[choice]).copied().unwrap_or("").to_owned()).font(ty::LABEL).color(c.ink))
                .child(spacer())
                .child(icon(&glyphs::CHEVRON_DOWN, 12.0).color(c.ink_muted)),
        )
}

fn check_row(s: &State, form: &Form, choice: usize) -> El {
    let c = &s.theme.c;
    let spec = &form.panel.choices[choice];
    let on = form.choices[choice] == 1;
    row().h(space::ROW_H)
        .gap(8.0)
        .items_center()
        .child(label(spec.label, spec.tip, false, c))
        .child(
            el().key(format!("check-{choice}"))
                .size(14.0, 14.0)
                .radius(radius::CHECK)
                .border(1.0, if on { c.accent } else { c.ink_muted })
                .cursor(Cursor::Pointer)
                .role("checkbox")
                .label(spec.label.trim_end_matches(':').to_owned())
                .on_press(move |s: &mut State| {
                    let next = 1 - calc(s).current().choices[choice];
                    calc(s).choose(choice, next);
                })
                .center()
                .child(el().size(8.0, 8.0).radius(radius::MARK).fill(if on { c.accent } else { rune::Color::TRANSPARENT })),
        )
}

pub fn button(s: &State, label: &str, id: usize) -> El {
    crate::shell::chrome::button(&s.theme.kit, format!("button-{id}"), label, crate::shell::chrome::Weight::Secondary).on_press(move |s: &mut State| report(calc(s).pressed(id), s))
}

pub fn copy_button(s: &State, label: &str, content: String) -> El {
    let c = &s.theme.c;
    row().key("button-copy")
        .h(space::ROW_H + 4.0)
        .px(crate::theme::step::S3H)
        .center()
        .radius(radius::ROW)
        .fill(c.hover)
        .hover(c.active)
        .press(c.pressed)
        .cursor(Cursor::Pointer)
        .motion(motion::FAST)
        .role("button")
        .on_press_tx(move |_: &mut State, tx| tx.copy(&content))
        .child(text(label.to_owned()).font(ty::LABEL_STRONG).color(c.ink))
}

pub fn rows(s: &State, calculator: &Calculator, form: &Form, list: &'static [Row]) -> El {
    let c = &s.theme.c;
    let mut column = col().gap(crate::theme::step::HALF).w_full();
    for item in list {
        column = column.child(match item {
            Row::Section(title) => section(title, c),
            Row::Field(field) => field_row(s, calculator, form, *field, None, None),
            Row::Radio { field, choice, option } => field_row(s, calculator, form, *field, Some(radio(s, form, *choice, *option)), None),
            Row::Choice(choice) => choice_row(s, calculator, form, *choice),
            Row::Check(choice) => check_row(s, form, *choice),
            Row::Pick { field, title, .. } => field_row(s, calculator, form, *field, None, Some(*title)),
            Row::Button { label, id } => row().child(button(s, label, *id)),
            Row::Note(note) => {
                let message = note(form);
                if message.is_empty() { el() } else { text(message).font(ty::LABEL).color(c.warning).wrap().py(crate::theme::step::S1H) }
            }
            Row::Text(source) => col().gap(8.0).children(super::help::paragraphs(&source(form)).into_iter().map(|p| text(p).font(ty::LABEL).color(c.ink_muted).wrap())),
            Row::Help(source) => col().gap(8.0).children(super::help::paragraphs(&source()).into_iter().map(|p| text(p).font(ty::LABEL).color(c.ink_muted).wrap())),
            Row::Gap => el().h(space::ROW_PAD),
        });
    }
    column
}

pub fn menu(s: &State, calculator: &Calculator, form: &Form, open: Menu) -> El {
    let c = &s.theme.c;
    let (anchor, width, items, current): (String, f32, Vec<String>, Option<usize>) = match open {
        Menu::Unit(field) => (
            format!("unit-{field}"),
            UNIT_W,
            form.panel.fields[field].units.labels().iter().map(|l| (*l).to_owned()).collect(),
            Some(form.fields[field].unit),
        ),
        Menu::Choice(choice) => (format!("choice-{choice}"), SELECT_W, form.panel.choices[choice].options.iter().map(|o| (*o).to_owned()).collect(), Some(form.choices[choice])),
        Menu::Regulator => ("regulator-select".to_owned(), SELECT_W, form.regulators.list.get_reg_list(), form.regulators.selected_index()),
        Menu::Pick(field) => {
            let list = calculator.pick_list(field);
            (format!("pick-{field}"), UNIT_W, list.iter().map(|entry| entry.replace('\t', "   ")).collect(), None)
        }
    };
    let rows = items.into_iter().enumerate().map(|(index, item)| {
        let on = current == Some(index);
        row().key(format!("menu-{index}"))
            .h(space::ROW_H)
            .px(crate::theme::step::S2H)
            .items_center()
            .radius(radius::ROW)
            .fill(if on { c.accent_wash } else { rune::Color::TRANSPARENT })
            .hover(c.hover).press(c.pressed)
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut State| report(calc(s).picked(open, index), s))
            .child(Cut::Tail.text(item).font(ty::LABEL).color(c.ink))
    });
    crate::shell::chrome::scrolled(col().key("calculator-menu")
        .min_w(width)
        .max_h(320.0)
        .padding(4.0)
        .fill(c.overlay)
        .radius(radius::SHEET_ROW + 2.0)
        .border(0.5, c.edge)
        .shadow(8.0, 24.0, c.shadow)
        .role("listbox")
        )
        .children(rows)
        .modal(true, |s: &mut State| calc(s).menu = None)
        .anchored(anchor, Side::Bottom, Align::Start, 4.0)
}

