// Port of KiCad 10.0.8 include/html_message_box.h (HTML_MESSAGE_BOX): the Syntax Help window in Kelvin's look.

use rune::{El, Tx, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, glyphs};

use super::{Document, Line, Span, SyntaxHelp};
use crate::shell::State;
use crate::shell::chrome;
use crate::shell::dialog_shell::{Body, Footer, Primary, Spec, Width, dialog};
use crate::shell::parts;
use crate::theme::{Colors, radius, space, text as ty};

const WIDTH: f32 = 760.0;
const HEIGHT: f32 = 640.0;
pub(crate) const PANE_W: f32 = 440.0;

pub fn width(base: f32, open: bool) -> Width {
    Width::Fixed(if open { base + PANE_W } else { base })
}
const PANE_MARKUP_W: f32 = 170.0;
const MARKUP_W: f32 = 330.0;
const ROW_H: f32 = 22.0;
const BULLET: &str = "\u{2022}";

fn span(c: &Colors, item: &Span) -> El {
    match item {
        Span::T(words) => text(*words).font(ty::MONO).color(c.ink).wrap_anywhere(),
        Span::It(words) => text(*words).font(ty::MONO).color(c.ink_muted).wrap_anywhere(),
        Span::Sup(words) => col().h(ROW_H).child(text(*words).font(ty::SCRIPT).color(c.ink)),
        Span::Sub(words) => col().h(ROW_H).pt(7.0).child(text(*words).font(ty::SCRIPT).color(c.ink)),
        Span::Over(words) => row().border_sides([1.0, 0.0, 0.0, 0.0], c.ink).child(text(*words).font(ty::MONO).color(c.ink)),
    }
}

fn copy_button(k: &Kit, index: usize, words: &str) -> El {
    let copied = words.to_owned();
    Button::new("Copy")
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Regular)
        .on_press_tx(move |_: &mut State, tx: &mut Tx| tx.copy(copied.clone()))
        .build(k)
        .key(format!("syntax-copy-{index}"))
}

fn line(c: &Colors, k: &Kit, item: &Line, index: usize, markup_w: f32) -> El {
    match item {
        Line::Header(markup, result) => row().h(28.0).items_center().child(text(*markup).font(ty::LABEL_STRONG).color(c.ink).w(markup_w)).child(text(*result).font(ty::LABEL_STRONG).color(c.ink)),
        Line::Row(markup, result) => row().min_h(ROW_H).items_center().child(text(*markup).font(ty::MONO).color(c.ink).w(markup_w).wrap_anywhere()).child(row().items_center().flex_wrap().grow(1.0).min_w(0.0).children(result.iter().map(|item| span(c, item)))).child(copy_button(k, index, markup)),
        Line::Gap => el().h(10.0),
        Line::Note(words) => text(*words).font(ty::LABEL).color(c.ink_muted).wrap(),
        Line::Paragraph(label, words) => col().gap(2.0).child(text(*label).font(ty::LABEL_STRONG).color(c.ink)).children((!words.is_empty()).then(|| text(*words).font(ty::LABEL).color(c.ink).wrap())),
        Line::Heading(words) => text(*words).font(ty::BODY_STRONG).color(c.ink).pt(8.0),
        Line::Bullet(words) => row().gap(8.0).child(text(BULLET).font(ty::LABEL).color(c.ink_muted)).child(text(*words).font(ty::LABEL).color(c.ink).wrap().grow(1.0).min_w(0.0)),
        Line::Code(block) => row().items_start().gap(8.0).child(col().grow(1.0).min_w(0.0).fill(c.well).radius(radius::ROW).border(0.5, c.edge).px(10.0).py(8.0).children(block.lines().map(|code| text(code).font(ty::MONO).color(c.ink).wrap()))).child(copy_button(k, index, block)),
        Line::Quote(words) => row().px(14.0).child(text(*words).font(ty::LABEL).color(c.ink).wrap().grow(1.0).min_w(0.0)),
        Line::Text(words) => text(*words).font(ty::LABEL).color(c.ink).wrap(),
        Line::Item(words) => row().gap(8.0).child(text("\u{2022}").font(ty::LABEL).color(c.ink_muted)).child(text(*words).font(ty::MONO).color(c.ink).wrap().grow(1.0).min_w(0.0)),
    }
}

pub fn pane(s: &State, document: Document, close: fn(&mut State)) -> El {
    let c = &s.theme.c;
    let k = &s.theme.kit;
    let body = crate::shell::chrome::scrolled(col().key("syntax-pane-body").w_full().px(16.0).py(12.0).gap(4.0).min_h(0.0).grow(1.0)).children(document.lines().iter().enumerate().map(|(index, item)| line(c, k, item, index, PANE_MARKUP_W)));
    let button = chrome::icon_button(c, "syntax-pane-close".to_owned(), &glyphs::CLOSE, space::ICON_BUTTON, false).label("Close syntax help").help("Close syntax help (Esc)").on_press(close);
    let title = crate::shell::chrome::Cut::Tail.text(document.title()).font(ty::BODY_STRONG).color(c.ink);
    col().key("syntax-pane").w(PANE_W).h_full().border_sides([0.0, 0.0, 0.0, 0.5], c.rule).child(parts::header_bar(c, title, button)).child(body)
}

pub fn view(s: &State, p: &SyntaxHelp, window: [f32; 2]) -> El {
    let c = &s.theme.c;
    let body = crate::shell::chrome::scrolled(col().key("syntax-help-body").w_full().grow(1.0).min_h(0.0).px(16.0).py(12.0).gap(4.0)).children(p.document.lines().iter().enumerate().map(|(index, item)| line(c, &p.kit, item, index, MARKUP_W)));
    let spec = Spec {
        key: "syntax-help",
        scrim: "syntax-help-scrim",
        content: "syntax-help-content",
        role: "dialog",
        title: p.document.title().to_owned(),
        subject: None,
        width: Width::Fixed(WIDTH),
        height_hint: Some(HEIGHT - space::HEADER_H - space::DIALOG_FOOTER_H),
        top: None,
        click_outside: false,
        close: Some(State::close_syntax_help),
    };
    let footer = Footer::Actions {
        summary: None,
        error: false,
        extra: Vec::new(),
        cancel: None,
        primary: Primary::Ready { key: "syntax-help-close".to_owned(), label: "Close".to_owned(), press: State::close_syntax_help },
    };
    dialog(s, window, spec, Body::Fill(body), footer)
}
