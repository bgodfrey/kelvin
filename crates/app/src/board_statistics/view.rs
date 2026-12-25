// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_board_statistics_base.cpp: the options, the report and the file of the dialog in Kelvin's look.

use std::borrow::Cow;

use rune::{El, GrowthSpec, col, el, row, text};
use rune_kit::{Button, ButtonVariant, Checkbox, ControlSize, TextInput};

use super::{BoardStatistics, Options, TITLE};
use crate::shell::State;
use crate::shell::chrome::{Cut, group_label};
use crate::shell::dialog_shell::{Body, Footer, Primary, Spec, Width, dialog};
use crate::theme::{Colors, radius, space, text as ty};

const WIDTH: f32 = 980.0;
const HEIGHT: f32 = 660.0;
const TOOLBAR_H: f32 = 52.0;
const SIDE_W: f32 = 260.0;
const ROW_H: f32 = 28.0;
const LINE_H: f32 = 18.0;

fn option(p: &BoardStatistics, c: &Colors, name: &'static str, key: &'static str, on: bool, flip: fn(&mut Options)) -> El {
    let check = Checkbox::new(on).on_toggle(move |s: &mut State| s.board_statistics_option(flip)).build(&p.kit).key(key).label(name);
    row().min_h(ROW_H).px(space::ROW_PAD).gap(8.0).items_center().child(check).child(text(name).font(ty::LABEL).color(c.ink).grow(1.0).min_w(0.0))
}

fn side(p: &BoardStatistics, c: &Colors) -> El {
    let o = p.options;
    col().w(SIDE_W)
        .border_sides([0.0, 0.5, 0.0, 0.0], c.rule)
        .child(group_label(c, "Options"))
        .child(option(p, c, "Exclude footprints with no pads", "statistics-no-pads", o.exclude_footprints_without_pads, |o| o.exclude_footprints_without_pads = !o.exclude_footprints_without_pads))
        .child(option(p, c, "Subtract holes from board area", "statistics-holes-board", o.subtract_holes_from_board, |o| o.subtract_holes_from_board = !o.subtract_holes_from_board))
        .child(option(p, c, "Subtract holes from copper areas", "statistics-holes-copper", o.subtract_holes_from_copper, |o| o.subtract_holes_from_copper = !o.subtract_holes_from_copper))
}

fn line_key(_s: &State, i: usize) -> Cow<'_, str> {
    Cow::Owned(format!("statistics-line-{i}"))
}

fn line(s: &State, i: usize) -> El {
    let Some(p) = s.board_statistics.as_ref() else { return el() };
    let line = p.report.lines().nth(i).unwrap_or_default();
    row().h(LINE_H).px(12.0).items_center().child(Cut::Tail.text(line.to_owned()).font(ty::MONO).color(s.theme.c.ink).grow(1.0).min_w(0.0))
}

fn body(p: &BoardStatistics, c: &Colors) -> El {
    let output = TextInput::new(&p.output)
        .width(None)
        .label("Report file")
        .text_style(ty::LABEL)
        .height(ROW_H + 4.0)
        .on_edit(|s: &mut State| &mut s.board_statistics.as_mut().expect("open").output)
        .on_submit(|s: &mut State, _| s.board_statistics_write())
        .build(&p.kit)
        .key("statistics-output");
    let write = Button::new("Generate Report File").variant(ButtonVariant::Submit).control_size(ControlSize::Regular).on_press(|s: &mut State| s.board_statistics_write()).build(&p.kit).key("statistics-write").default_button();
    let toolbar = row().h(TOOLBAR_H).px(16.0).gap(12.0).items_center().border_sides([0.0, 0.0, 0.5, 0.0], c.rule).child(text("Report file").font(ty::LABEL).color(c.ink_muted)).child(output.grow(1.0).min_w(0.0)).child(write);
    let lines = p.report.lines().count();
    let rows = col().key("statistics-rows").growth(GrowthSpec::default()).virtual_rows(lines, LINE_H, line_key, line);
    let report = col().grow(1.0).min_h(0.0).mx(12.0).my(12.0).radius(radius::ROW).fill(c.well).border(0.5, c.edge).py(6.0).role("log").label("Board statistics report").child(crate::shell::chrome::scrolled(col().grow(1.0).min_h(0.0)).child(rows));
    col().grow(1.0).min_w(0.0).min_h(0.0).h_full().child(toolbar).child(report)
}

pub fn view(s: &State, p: &BoardStatistics, window: [f32; 2]) -> El {
    let c = &s.theme.c;
    let content = row().w_full().h_full().min_h(0.0).child(side(p, c).h_full()).child(body(p, c));
    let spec = Spec {
        key: "board-statistics",
        scrim: "board-statistics-scrim",
        content: "board-statistics-content",
        width: Width::Fixed(WIDTH),
        height_hint: Some(HEIGHT - space::HEADER_H - space::DIALOG_FOOTER_H),
        ..crate::dialogs::sheet_spec(TITLE, State::close_board_statistics)
    };
    let (summary, error) = match &p.status {
        Some((words, error)) => (Some(words.clone()), *error),
        None => (None, false),
    };
    let footer = Footer::Actions {
        summary,
        error,
        extra: Vec::new(),
        cancel: None,
        primary: Primary::Ready { key: "statistics-close".to_owned(), label: "Close".to_owned(), press: State::close_board_statistics },
    };
    dialog(s, window, spec, Body::Fill(content), footer)
}
