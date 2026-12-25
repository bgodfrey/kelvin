// Port of KiCad 10.0.8 eeschema/dialogs/dialog_bom_base.cpp: the generator list, the Name and Command line fields and the Messages of the Bill of Materials dialog in Kelvin's look.

use rune::{Cursor, El, FileDialogOptions, ScrollSpec, Tx, col, row, spacer, text};
use rune_kit::{Button, ButtonVariant, ControlSize, TextArea, TextInput};

use super::help::{self, BLOCKS, Block};
use super::{BomDialog, DUPLICATE_SHEETS, Entry, TITLE};
use crate::shell::{List, State, chrome, explain};
use crate::shell::chrome::{Cut, cut, group_label};
use crate::shell::home::shown;
use crate::shell::dialog_shell;
use crate::theme::{Colors, radius, space, text as ty};

const WIDTH: f32 = 920.0;
const HEIGHT: f32 = 560.0;
const LIST_W: f32 = 280.0;
const ROW_H: f32 = space::ROW_H;

fn entry_row(d: &BomDialog, c: &Colors, index: usize, entry: &Entry) -> El {
    let on = d.selected == Some(index);
    let ink = if entry.missing { c.ink_muted } else { c.ink };
    row()
        .key(format!("bom-generator-{index}"))
        .h(ROW_H)
        .px(space::ROW_PAD)
        .radius(radius::ROW)
        .items_center()
        .cursor(Cursor::Pointer)
        .focusable(true)
        .role("row")
        .checked(on)
        .label(entry.label())
        .fill(if on { c.active } else { rune::Color::TRANSPARENT })
        .on_press(move |s: &mut State| s.bom_dialog_select(index))
        .child(Cut::Middle.text(entry.label()).font(if on { ty::LABEL_STRONG } else { ty::LABEL }).color(ink).min_w(0.0))
}

fn choose_generator(_: &mut State, tx: &mut Tx) {
    let options = FileDialogOptions { title: "Generator File".into(), ..FileDialogOptions::default() };
    tx.open_file(options, |s: &mut State, result: rune::FileDialogResult, _: &mut Tx| {
        if let Ok(Some(path)) = result {
            s.bom_dialog_choose(&path);
        }
    });
}

fn list(s: &State, d: &BomDialog, c: &Colors) -> El {
    let toolbar = row()
        .h(40.0)
        .px(12.0)
        .gap(8.0)
        .items_center()
        .child(Button::new("Add").variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).on_press_tx(choose_generator).build(&d.kit).key("bom-add"))
        .child(Button::new("Remove").variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).disabled(d.selected.is_none()).on_press(|s: &mut State| s.bom_dialog_remove()).build(&d.kit).key("bom-remove"));
    let rows = d.entries.iter().enumerate().map(|(index, entry)| entry_row(d, c, index, entry));
    let rows = chrome::glide(List::Files, chrome::hovered(s, List::Files), ROW_H, d.entries.len(), rows, c);
    col()
        .w(LIST_W)
        .shrink()
        .border_sides([0.0, 0.0, 0.5, 0.0], c.rule)
        .child(group_label(c, "Generators"))
        .child(toolbar)
        .child(col().key("bom-generators").grow(1.0).min_h(0.0).scroll(ScrollSpec { stick_bottom: false }).scroll_edge_fade(24.0).px(space::ROW_PAD).child(rows))
}

fn details(d: &BomDialog, c: &Colors) -> El {
    let disabled = d.selected.is_none();
    let unnamed = !disabled && d.name.text.trim().is_empty();
    let name = TextInput::new(&d.name).width(None).label("Name").text_style(ty::LABEL).height(space::ROW_H)
        .invalid(unnamed)
        .disabled(disabled)
        .on_edit(|s: &mut State| &mut s.bom_dialog.as_mut().expect("open").name)
        .on_change(|s: &mut State, _| s.bom_dialog_name_edited())
        .build(&d.kit).key("bom-name");
    let command = TextArea::new(&d.command).width(None).label("Command line").auto_grow(2, 5).wrap_anywhere()
        .disabled(disabled)
        .on_edit(|s: &mut State| &mut s.bom_dialog.as_mut().expect("open").command)
        .on_change(|s: &mut State, _| s.bom_dialog_command_edited())
        .build(&d.kit).key("bom-command");
    let log = col().key("bom-messages").grow(1.0).min_h(0.0).fill(c.well).radius(radius::ROW)
        .padding(space::ROW_PAD).scroll(ScrollSpec { stick_bottom: false }).scroll_edge_fade(24.0);
    let messages = match &d.failure {
        Some(issue) => log.child(text(issue.cause.clone()).font(ty::LABEL).color(c.error).wrap_anywhere())
            .child(explain::details(&issue.details, c)),
        None => log.child(text(d.messages.clone()).font(ty::LABEL).color(c.ink).wrap_anywhere()),
    };
    let label = |name: &'static str| text(name).font(ty::LABEL_STRONG).color(c.ink);
    col().grow(1.0).min_w(0.0).padding(crate::theme::step::S4).gap(crate::theme::step::S1H)
        .child(label("Name")).child(name)
        .children(unnamed.then(|| text("Enter a name. Until then the generator keeps its previous one.").role("alert").font(ty::LABEL).color(c.error).wrap()))
        .child(label("Command line")).child(command)
        .child(text("%I is the input XML file. %O is the output path without its extension.").font(ty::LABEL).color(c.ink_muted).wrap())
        .child(label("Messages")).child(messages)
}

fn block(c: &Colors, block: &Block) -> El {
    match block {
        Block::Heading(words) => text(*words).font(ty::BODY_STRONG).color(c.ink).wrap(),
        Block::Subheading(words) => text(*words).font(ty::LABEL_STRONG).color(c.ink).wrap(),
        Block::Paragraph(words) => text(*words).font(ty::LABEL).color(c.ink).wrap(),
        Block::Bullet(words) => row().gap(8.0).child(text("\u{2022}").font(ty::LABEL).color(c.ink_muted)).child(text(*words).font(ty::LABEL).color(c.ink).wrap().grow(1.0).min_w(0.0)),
        Block::Code(words) => row().fill(c.well).radius(radius::ROW).border(0.5, c.edge).px(8.0).py(6.0).child(text(*words).font(ty::FIGURE).color(c.ink).wrap().grow(1.0).min_w(0.0)),
    }
}

fn help_panel(c: &Colors) -> El {
    crate::shell::chrome::scrolled(col()
        .key("bom-help")
        .grow(1.0)
        .min_w(0.0)
        .px(16.0)
        .py(16.0)
        .gap(8.0)
        )
        .child(text(help::TITLE).font(ty::BODY_STRONG).color(c.ink_muted))
        .children(BLOCKS.iter().map(|item| block(c, item)))
}

fn asking(d: &BomDialog, c: &Colors) -> Option<El> {
    d.asking.then(|| {
        row()
            .key("bom-duplicate-sheets")
            .h(48.0)
            .px(16.0)
            .gap(12.0)
            .items_center()
            .border_sides([0.5, 0.0, 0.0, 0.0], c.rule)
            .child(text(DUPLICATE_SHEETS).font(ty::LABEL).color(c.ink))
            .child(spacer())
            .child(Button::new("Cancel").variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).on_press(|s: &mut State| s.bom_dialog_continue(false)).build(&d.kit).key("bom-duplicate-cancel"))
            .child(Button::new("Continue").variant(ButtonVariant::Submit).control_size(ControlSize::Regular).on_press(|s: &mut State| s.bom_dialog_continue(true)).build(&d.kit).key("bom-duplicate-continue"))
    })
}

fn adding(d: &BomDialog, c: &Colors) -> Option<El> {
    let adding = d.adding.as_ref()?;
    let empty = adding.name.text.trim().is_empty();
    let problem = if empty { Some("Enter a nickname.".to_owned()) } else { d.error.clone().filter(|error| !error.is_empty()) };
    let input = TextInput::new(&adding.name).width(Some(260.0)).label("Generator nickname").text_style(ty::LABEL).height(28.0).invalid(problem.is_some()).on_edit(|s: &mut State| &mut s.bom_dialog.as_mut().expect("open").adding.as_mut().expect("adding").name).build(&d.kit).key("bom-add-name");
    Some(
        row()
            .h(48.0)
            .px(16.0)
            .gap(12.0)
            .items_center()
            .border_sides([0.5, 0.0, 0.0, 0.0], c.rule)
            .child(text("Generator nickname:").font(ty::LABEL).color(c.ink))
            .child(row().fill(c.well).radius(radius::ROW).border(0.5, c.edge).child(input))
            .children(problem.map(|message| text(message.clone()).key("bom-add-problem").role("alert").font(ty::LABEL).color(c.error).truncate().help_when_truncated(message).min_w(0.0).shrink()))
            .child(cut(text(shown(std::path::Path::new(&adding.path))).font(ty::MICRO).color(c.ink_muted), &adding.path, Cut::Middle).min_w(0.0).shrink())
            .child(spacer())
            .child(Button::new("Cancel").variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).on_press(|s: &mut State| s.bom_dialog_cancel_add()).build(&d.kit).key("bom-add-cancel"))
            .child(Button::new("Add generator").variant(ButtonVariant::Submit).control_size(ControlSize::Regular).disabled(empty).on_press(|s: &mut State| s.bom_dialog_add()).build(&d.kit).key("bom-add-ok")),
    )
}

pub fn view(s: &State, d: &BomDialog, window: [f32; 2]) -> El {
    let c = &s.theme.c;
    let content = col()
        .w_full()
        .h_full()
        .min_h(0.0)
        .child(row().grow(1.0).min_h(0.0).border_sides([0.5, 0.0, 0.0, 0.0], c.rule).child(list(s, d, c)).child(if d.help { help_panel(c) } else { details(d, c) }))
        .children(asking(d, c))
        .children(adding(d, c));
    let spec = dialog_shell::Spec {
        key: "bom-dialog",
        scrim: "bom-dialog-scrim",
        content: "bom-dialog-content",
        width: dialog_shell::Width::Fixed(WIDTH),
        height_hint: Some(HEIGHT - space::HEADER_H - space::DIALOG_FOOTER_H),
        ..crate::dialogs::sheet_spec(TITLE, State::close_bom_dialog)
    };
    let ready = d.selected.and_then(|index| d.entries.get(index)).is_some_and(|entry| !entry.missing);
    let shown_error = d.error.clone().filter(|error| !error.is_empty() && d.adding.is_none());
    let (summary, primary) = if ready {
        (
            shown_error.clone(),
            dialog_shell::Primary::Ready { key: "bom-generate".to_owned(), label: "Generate".to_owned(), press: State::bom_dialog_generate },
        )
    } else {
        let missing = d.selected.and_then(|index| d.entries.get(index)).is_some_and(|entry| entry.missing);
        let reason = shown_error
            .unwrap_or_else(|| if missing { "The selected generator is missing.".to_owned() } else { "Select a generator first.".to_owned() });
        (None, dialog_shell::Primary::Blocked { key: "bom-generate".to_owned(), label: "Generate".to_owned(), reason })
    };
    let mut extra = vec![
        dialog_shell::Action::new("bom-reset", "Reset to Defaults", |s: &mut State, _tx| s.bom_dialog_reset()),
        dialog_shell::Action::new("bom-help-toggle", if d.help { "Hide help" } else { "Help" }, |s: &mut State, _tx| s.bom_dialog_toggle_help()),
    ];
    if d.needs_annotation {
        extra.push(dialog_shell::Action::new("bom-annotate", "Annotate\u{2026}", |s: &mut State, _tx| s.bom_dialog_annotate()));
    }
    let footer = dialog_shell::Footer::Actions {
        summary,
        error: true,
        extra,
        cancel: Some(("Close", State::close_bom_dialog)),
        primary,
    };
    dialog_shell::dialog(s, window, spec, dialog_shell::Body::Fill(content), footer)
}
