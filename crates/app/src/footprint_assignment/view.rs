// Port of KiCad 10.0.8 cvpcb/cvpcb_mainframe.cpp (the three panes of CVPCB_MAINFRAME::ReCreateHToolbar and the status bar) in Kelvin's look.

use std::borrow::Cow;

use rune::{Color, Cursor, El, FileDialogOptions, GrowthSpec, Key, KeyEvent, Tx, col, el, row, spacer, text};
use rune_kit::{Button, ButtonVariant, ControlSize, TextInput};

use super::{Ask, Assign, EquFiles, TITLE};
use crate::shell::State;
use crate::shell::PREVIEW;
use crate::shell::chrome::{Cut, group_label};
use crate::shell::dialog_shell;
use crate::theme::{Colors, motion, radius, space, text as ty};
use kelvin_app::canvas::CANVAS_MARK;

const WIDTH: f32 = 1240.0;
const COMPACT_W: f32 = 1100.0;
const HEIGHT: f32 = 760.0;
const TOOLBAR_H: f32 = 52.0;
const FILTER_H: f32 = 40.0;
const ROW_H: f32 = 28.0;
const LIBRARY_W: f32 = 220.0;
const SYMBOLS_W: f32 = 470.0;
const PREVIEW_H: f32 = 200.0;
const PREVIEW_COMPACT_H: f32 = 120.0;
const MANY_MATCHES: usize = 30;
const CAPTION_H: f32 = 36.0;
const STATUS_H: f32 = 24.0;
const NOTE_H: f32 = 24.0;
const TAB_H: f32 = 24.0;
const PREVIEW_CHROME: f32 = 16.0 + 16.0 + TAB_H + CAPTION_H + 0.5;
const REFERENCE_W: f32 = 64.0;
const VALUE_W: f32 = 116.0;

fn assign(s: &State) -> Option<&Assign> {
    s.assign.as_deref()
}

fn pill(c: &Colors, key: &str, label: &str, hint: &str, on: bool, press: impl Fn(&mut State) + 'static) -> El {
    let mark = el().w(14.0).h(14.0).radius(radius::CHECK).items_center().justify_center().border(1.0, if on { c.ink } else { c.ink_muted }).fill(if on { c.ink } else { Color::TRANSPARENT }).children(on.then(|| text("\u{2713}").font(ty::MICRO).color(c.raised)));
    row().key(format!("fp-pill-{key}"))
        .h(28.0)
        .px(10.0)
        .gap(6.0)
        .items_center()
        .help(hint.to_owned())
        .radius(radius::ROW)
        .cursor(Cursor::Pointer)
        .hover(c.hover).press(c.pressed)
        .motion(motion::FAST)
        .fill(if on { c.accent_wash } else { Color::TRANSPARENT })
        .role("button")
        .checked(on)
        .label(label.to_owned())
        .on_press(move |s: &mut State| press(s))
        .child(mark)
        .child(text(label.to_owned()).font(if on { ty::LABEL_STRONG } else { ty::LABEL }).color(if on { c.ink } else { c.ink_muted }))
}

fn button(a: &Assign, key: &'static str, title: &'static str, enabled: bool, press: fn(&mut State)) -> El {
    Button::new(title).variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).disabled(!enabled).on_press(press).build(&a.kit).key(key)
}

fn move_cursor(s: &mut State, down: bool, symbols: bool) {
    let Some(a) = assign(s) else { return };
    if symbols {
        let next = if down { a.cursor + 1 } else { a.cursor.saturating_sub(1) };
        if next < a.model.netlist.components.len() {
            s.fp_select(next);
        }
    } else {
        let next = if down { a.chosen + 1 } else { a.chosen.saturating_sub(1) };
        if next < a.candidates.len() {
            s.fp_choose(next);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pane {
    Library,
    Symbols,
    Footprints,
}

pub fn pane_after(from: Pane, right: bool) -> Pane {
    let order = [Pane::Library, Pane::Symbols, Pane::Footprints];
    let at = order.iter().position(|pane| *pane == from).unwrap_or(0);
    order[if right { (at + 1) % order.len() } else { (at + order.len() - 1) % order.len() }]
}

pub fn pane_focus_key(a: &Assign, pane: Pane) -> Option<String> {
    match pane {
        Pane::Library if a.library.is_empty() => a.libraries.first().map(|(name, _)| format!("fp-library-{name}")),
        Pane::Library => Some(format!("fp-library-{}", a.library)),
        Pane::Symbols => Some(symbol_row_key(a, a.cursor)),
        Pane::Footprints => Some(candidate_row_key(a, a.chosen)),
    }
}

fn change_focus(s: &State, tx: &mut Tx, from: Pane, right: bool) {
    let Some(a) = assign(s) else { return };
    if let Some(key) = pane_focus_key(a, pane_after(from, right)) {
        tx.focus_when_shown(key, false);
    }
}

pub(crate) fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if ev.key == Key::Command('s') && s.assign.as_ref().is_some_and(|a| a.ask.is_none()) {
        tx.instant();
        s.fp_save(true);
        return true;
    }
    false
}

fn list_keys(s: &mut State, ev: &KeyEvent, tx: &mut Tx, symbols: bool) -> bool {
    if ev.key == Key::Tab {
        change_focus(s, tx, if symbols { Pane::Symbols } else { Pane::Footprints }, !ev.mods.shift);
        return true;
    }
    match ev.key {
        Key::Down | Key::Up => move_cursor(s, ev.key == Key::Down, symbols),
        Key::Enter => s.fp_assign(),
        Key::Delete => s.fp_delete(),
        Key::Command('z') => s.fp_undo(ev.mods.shift),
        _ => return false,
    }
    tx.instant();
    true
}

pub fn symbol_row_key(a: &Assign, index: usize) -> String {
    format!("fp-symbol-{index}-{}", a.model.netlist.components.get(index).map_or("", |component| component.reference.as_str()))
}

pub fn candidate_row_key(a: &Assign, index: usize) -> String {
    format!("fp-candidate-{index}-{}", a.candidates.get(index).map_or("", |row| row.id.as_str()))
}

fn symbol_line_key(s: &State, index: usize) -> Cow<'_, str> {
    assign(s).map_or(Cow::Borrowed(""), |a| Cow::Owned(symbol_row_key(a, index)))
}

fn symbol_line(s: &State, index: usize) -> El {
    let (Some(a), c) = (assign(s), &s.theme.c) else { return el() };
    let Some(component) = a.model.netlist.components.get(index) else { return el() };
    let on = index == a.cursor;
    let footprint = component.fpid.format();
    let missing = a.loading.is_none() && !footprint.is_empty() && a.missing(index);
    let (shown, ink) = if footprint.is_empty() { ("not assigned".to_owned(), c.ink_muted.alpha(0.7)) } else if missing { (footprint, c.error) } else { (footprint, c.ink_muted) };
    let changed = a.original.get(index).is_some_and(|original| *original != component.fpid.format());
    row().h(ROW_H)
        .px(12.0)
        .gap(8.0)
        .items_center()
        .radius(radius::ROW)
        .fill(if on { c.accent_wash } else { Color::TRANSPARENT })
        .cursor(Cursor::Pointer)
        .press(c.pressed)
        .focusable(true)
        .role("row")
        .checked(on)
        .label(format!("{} {} {}", component.reference, component.value, shown))
        .on_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| list_keys(s, ev, tx, true))
        .on_press(move |s: &mut State| s.fp_select(index))
        .child(el().w(8.0).h(8.0).radius(radius::FULL).fill(if changed { c.accent } else { Color::TRANSPARENT }))
        .child(Cut::Middle.text(component.reference.clone()).font(ty::LABEL_STRONG).color(c.ink).w(REFERENCE_W).shrink())
        .child(Cut::Middle.text(component.value.clone()).font(ty::LABEL).color(c.ink).w(VALUE_W).shrink())
        .child(Cut::Middle.text(shown).font(if changed { ty::LABEL_STRONG } else { ty::LABEL }).color(ink).min_w(0.0).grow(1.0))
}

fn candidate_line_key(s: &State, index: usize) -> Cow<'_, str> {
    assign(s).map_or(Cow::Borrowed(""), |a| Cow::Owned(candidate_row_key(a, index)))
}

fn candidate_line(s: &State, index: usize) -> El {
    let (Some(a), c) = (assign(s), &s.theme.c) else { return el() };
    let Some(candidate) = a.candidates.get(index) else { return el() };
    let on = index == a.chosen;
    row().h(ROW_H)
        .px(12.0)
        .gap(8.0)
        .items_center()
        .radius(radius::ROW)
        .fill(if on { c.accent_wash } else { Color::TRANSPARENT })
        .cursor(Cursor::Pointer)
        .press(c.pressed)
        .focusable(true)
        .role("row")
        .checked(on)
        .label(candidate.id.clone())
        .on_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| list_keys(s, ev, tx, false))
        .on_press(move |s: &mut State| s.fp_choose(index))
        .on_double_press(move |s: &mut State| {
            s.fp_choose(index);
            s.fp_assign();
        })
        .child(Cut::Middle.text(candidate.name.clone()).font(if on { ty::LABEL_STRONG } else { ty::LABEL }).color(c.ink).min_w(0.0).grow(1.0))
        .child(Cut::Middle.text(candidate.library.clone()).font(ty::LABEL).color(c.ink_muted).w(150.0).shrink())
        .child(text(candidate.pads.to_string()).font(ty::FIGURE).color(c.ink).w(28.0).shrink())
}

fn library_line(s: &State, a: &Assign, index: usize) -> El {
    let c = &s.theme.c;
    let (name, count) = &a.libraries[index];
    let on = a.library == *name;
    let pick = name.clone();
    row().key(format!("fp-library-{name}"))
        .h(ROW_H)
        .px(12.0)
        .gap(8.0)
        .items_center()
        .radius(radius::ROW)
        .fill(if on { c.accent_wash } else { Color::TRANSPARENT })
        .cursor(Cursor::Pointer)
        .hover(c.hover).press(c.pressed)
        .role("row")
        .checked(on)
        .label(format!("Library {name}"))
        .focusable(true)
        .on_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
            match ev.key {
                Key::Tab => change_focus(s, tx, Pane::Library, !ev.mods.shift),
                Key::Down | Key::Up => s.fp_step_library(ev.key == Key::Down),
                _ => return false,
            }
            tx.instant();
            true
        })
        .on_press(move |s: &mut State| s.fp_pick_library(&pick))
        .child(Cut::Middle.text(name.clone()).font(if on { ty::LABEL_STRONG } else { ty::LABEL }).color(c.ink).min_w(0.0).grow(1.0))
        .child(text(count.to_string()).font(ty::FIGURE).color(c.ink))
}

fn whole_rows(body: f32) -> f32 {
    (((body - space::ROW_H) / ROW_H).floor().max(1.0)) * ROW_H
}

fn libraries(s: &State, a: &Assign, body: f32) -> El {
    let c = &s.theme.c;
    let rows = (0..a.libraries.len()).map(|index| library_line(s, a, index));
    let waiting = a.loading.is_some().then(|| col().px(12.0).py(4.0).child(text("Libraries appear when they are loaded.").font(ty::LABEL).color(c.ink_muted).wrap()));
    col().w(LIBRARY_W)
        .shrink()
        .border_sides([0.0, 0.0, 0.0, 0.5], c.rule)
        .child(group_label(c, "Libraries"))
        .child(crate::shell::chrome::scrolled(col().h(whole_rows(body)).min_h(0.0).px(4.0)).children(rows).children(waiting))
}

fn symbols(s: &State, a: &Assign, body: f32) -> El {
    let c = &s.theme.c;
    let rows = col().key("fp-symbol-rows").growth(GrowthSpec::default()).virtual_rows(a.model.netlist.components.len(), ROW_H, symbol_line_key, symbol_line);
    col().w(SYMBOLS_W)
        .shrink()
        .border_sides([0.0, 0.0, 0.0, 0.5], c.rule)
        .child(group_label(c, &format!("Symbols \u{b7} {} without a footprint", a.unassigned())))
        .child(crate::shell::chrome::scrolled(col().h(whole_rows(body)).min_h(0.0).px(4.0)).child(rows))
}

fn preview(s: &State, a: &Assign, well_h: f32) -> El {
    let c = &s.theme.c;
    let chosen = a.candidates.get(a.chosen);
    let preview3d = &s.viewer3d.preview;
    let shows_model = a.tab3d && preview3d.built.is_some() && chosen.is_some_and(|row| row.id == preview3d.lib_id);
    let note = (a.tab3d && !shows_model).then(|| {
        let words = match (&preview3d.failed, preview3d.building()) {
            (Some(message), _) => message.clone(),
            (None, true) => "Building the 3D view".to_owned(),
            (None, false) => "Choose a footprint to see it in 3D".to_owned(),
        };
        text(words).font(ty::LABEL).color(c.ink_muted).wrap()
    });
    let picture = if a.tab3d { shows_model.then(crate::shell::footprint_3d_slot) } else { a.drawn.then(|| rune::effect(CANVAS_MARK + PREVIEW as u32).w_full().h_full()) };
    let well = el().key("fp-preview").h(well_h).w(well_h * super::PREVIEW_SIZE.0 as f32 / super::PREVIEW_SIZE.1 as f32).radius(radius::ROW).fill(c.well).clip_rounded(radius::ROW).center().children(picture).children(note);
    let tabs = row().justify_center().gap(6.0).child(tab("fp-tab-2d", "Footprint", !a.tab3d, false, c)).child(tab("fp-tab-3d", "3D", a.tab3d, true, c));
    let caption = chosen.map(|row| {
        col().gap(2.0).child(Cut::Middle.text(row.id.clone()).font(ty::LABEL_STRONG).color(c.ink)).children((!row.description.is_empty()).then(|| Cut::Tail.text(row.description.clone()).font(ty::LABEL).color(c.ink_muted)))
    });
    col().key("fp-preview-pane").px(12.0).py(8.0).gap(8.0).border_sides([0.5, 0.0, 0.0, 0.0], c.rule).child(tabs).child(row().justify_center().child(well)).child(col().h(CAPTION_H).children(caption))
}

fn tab(key: &'static str, label: &'static str, on: bool, three: bool, c: &Colors) -> El {
    row().key(key)
        .h(TAB_H)
        .px(10.0)
        .items_center()
        .radius(radius::ROW)
        .fill(if on { c.active } else { Color::TRANSPARENT })
        .border(0.5, if on { c.edge } else { c.rule })
        .hover(c.hover).press(c.pressed)
        .cursor(Cursor::Pointer)
        .focusable(true)
        .role("tab")
        .checked(on)
        .on_press_tx(move |s: &mut State, tx| {
            tx.instant();
            s.fp_show_3d(three);
        })
        .child(text(label).font(ty::LABEL_STRONG).color(if on { c.ink } else { c.ink_muted }))
}

fn loading_pane(c: &Colors, a: &Assign) -> El {
    let track_w = 320.0;
    let fill = track_w * a.loading_fraction();
    col().key("fp-loading")
        .grow(1.0)
        .min_w(0.0)
        .child(group_label(c, "Footprints"))
        .child(filter_bar(c, a))
        .child(
            col().grow(1.0)
                .center()
                .gap(12.0)
                .px(24.0)
                .role("status")
                .label(a.loading_line())
                .child(text("Load Footprint Libraries").font(ty::BODY_STRONG).color(c.ink))
                .child(text(a.loading_line()).font(ty::LABEL).color(c.ink_muted))
                .child(el().w(track_w).h(4.0).radius(radius::FULL).fill(c.ink.alpha(0.1)).child(el().w(fill).h(4.0).radius(radius::FULL).fill(c.ink_muted)))
                .child(text("The symbols stay usable while the libraries load. Footprints appear here when the list is ready.").font(ty::LABEL).color(c.ink_muted).wrap().max_w(360.0)),
        )
}

fn small(a: &Assign, key: String, title: &'static str, enabled: bool, press: impl Fn(&mut State) + 'static) -> El {
    Button::new(title).variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).disabled(!enabled).on_press(press).build(&a.kit).key(key)
}

fn browse_equ(_: &mut State, tx: &mut Tx) {
    let options = FileDialogOptions { title: "Footprint Association File".into(), ..FileDialogOptions::default() };
    tx.open_file(options, |s: &mut State, result: rune::FileDialogResult, _: &mut Tx| {
        if let Ok(Some(path)) = result {
            s.fp_equ_add_path(&path);
        }
    });
}

fn equ_pane(c: &Colors, a: &Assign, equ: &EquFiles) -> El {
    let last = equ.files.len().saturating_sub(1);
    let rows = equ.files.iter().enumerate().map(|(at, file)| {
        row().key(format!("fp-equ-row-{at}"))
            .h(ROW_H + 4.0)
            .px(12.0)
            .gap(6.0)
            .items_center()
            .child(Cut::Middle.text(file.clone()).font(ty::LABEL).color(c.ink).min_w(0.0).grow(1.0))
            .child(small(a, format!("fp-equ-edit-{at}"), "Edit", true, move |s: &mut State| s.fp_equ_edit(at)))
            .child(small(a, format!("fp-equ-up-{at}"), "Up", at > 0, move |s: &mut State| s.fp_equ_move(at, false)))
            .child(small(a, format!("fp-equ-down-{at}"), "Down", at < last, move |s: &mut State| s.fp_equ_move(at, true)))
            .child(small(a, format!("fp-equ-remove-{at}"), "Remove", true, move |s: &mut State| s.fp_equ_remove(at)))
    });
    let input = TextInput::new(&equ.input)
        .width(None)
        .label("Footprint association file")
        .placeholder("File name, for example ${KIPRJMOD}/my.equ")
        .text_style(ty::LABEL)
        .height(28.0)
        .on_edit(|s: &mut State| &mut s.assign.as_mut().expect("the tool is open while its input shows").equ.as_mut().expect("the pane is open while its input shows").input)
        .on_key(|s: &mut State, ev: &KeyEvent, _: &mut Tx| {
            let add = ev.key == Key::Enter;
            if add {
                s.fp_equ_add();
            }
            add
        })
        .build(&a.kit)
        .key("fp-equ-input")
        .autofocus();
    let table = equ.substitutions.iter().map(|(name, value)| {
        row().h(ROW_H).px(12.0).gap(12.0).items_center().child(text(name.clone()).font(ty::LABEL).color(c.ink).w(190.0)).child(Cut::Tail.text(value.clone()).font(ty::LABEL).color(c.ink_muted).min_w(0.0).grow(1.0))
    });
    let empty = equ.files.is_empty().then(|| text("The project names no association file.").font(ty::LABEL).color(c.ink_muted));
    col().key("fp-equ-pane")
        .grow(1.0)
        .min_w(0.0)
        .child(group_label(c, "Footprint association files"))
        .child(col().px(12.0).pb(8.0).gap(4.0).child(text("Files are read in this order. ${KIPRJMOD} is the project folder.").font(ty::LABEL).color(c.ink_muted).wrap()).children(empty))
        .child(crate::shell::chrome::scrolled(col().grow(1.0).min_h(0.0).px(4.0)).children(rows))
        .child(group_label(c, "Available path substitutions"))
        .child(col().pb(8.0).children(table))
        .child(
            row().px(12.0)
                .py(8.0)
                .gap(6.0)
                .items_center()
                .border_sides([0.5, 0.0, 0.0, 0.0], c.rule)
                .child(el().grow(1.0).min_w(0.0).child(input))
                .child(Button::new("Browse…").variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).on_press_tx(browse_equ).build(&a.kit).key("fp-equ-browse"))
                .child(small(a, "fp-equ-add".to_owned(), "Add", !equ.input.text.trim().is_empty(), |s: &mut State| s.fp_equ_add())),
        )
}

fn footprints(s: &State, a: &Assign, body: f32) -> El {
    let c = &s.theme.c;
    if let Some(equ) = a.equ.as_ref() {
        return equ_pane(c, a, equ);
    }
    let rows = col().key("fp-candidate-rows").growth(GrowthSpec::default()).virtual_rows(a.candidates.len(), ROW_H, candidate_line_key, candidate_line);
    let note = (a.total > a.candidates.len()).then(|| text(format!("The first {} of {} footprints are listed; narrow the search.", a.candidates.len(), a.total)).font(ty::LABEL).color(c.ink));
    if a.loading.is_some() {
        return loading_pane(c, a);
    }
    let note_h = if note.is_some() { NOTE_H } else { 0.0 };
    let available = body - space::ROW_H - FILTER_H - STATUS_H - note_h - PREVIEW_CHROME;
    let preview_h = if a.total > MANY_MATCHES { PREVIEW_COMPACT_H } else { PREVIEW_H };
    let list_h = (((available - preview_h) / ROW_H).floor().max(1.0)) * ROW_H;
    col().grow(1.0)
        .min_w(0.0)
        .child(group_label(c, "Footprints"))
        .child(filter_bar(c, a))
        .child(col().h(STATUS_H).px(12.0).child(Cut::Tail.text(a.status.clone()).font(ty::LABEL).color(c.ink_muted)))
        .child(crate::shell::chrome::scrolled(col().h(list_h).min_h(0.0).px(4.0)).child(rows))
        .children(note.map(|note| col().h(NOTE_H).px(12.0).child(note)))
        .child(preview(s, a, (available - list_h).max(preview_h)))
}

fn filter_bar(c: &Colors, a: &Assign) -> El {
    let search = TextInput::new(&a.search)
        .width(None)
        .label("Search footprints")
        .placeholder("Search footprints")
        .text_style(ty::LABEL)
        .height(28.0)
        .on_edit(|s: &mut State| &mut s.assign.as_mut().expect("the tool is open while its input shows").search)
        .on_change(|s: &mut State, _| s.fp_refresh(false))
        .on_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| match ev.key {
            Key::Down | Key::Up | Key::Enter | Key::Command(_) => list_keys(s, ev, tx, false),
            _ => false,
        })
        .build(&a.kit)
        .key("fp-search")
        .autofocus()
        .grow(1.0)
        .min_w(0.0);
    row().h(FILTER_H)
        .px(12.0)
        .gap(6.0)
        .items_center()
        .child(search)
        .child(pill(c, "filters", "Symbol filters", "Show only the footprints that the symbol's footprint filters allow", a.filters.by_footprint_filters, |s| s.fp_toggle_filter(0)))
        .child(pill(c, "pins", "Pin count", "Show only the footprints that have as many pads as the symbol has pins", a.filters.by_pin_count, |s| s.fp_toggle_filter(1)))
        .child(pill(c, "library", "Library", "Show only the footprints of the selected library", a.filters.by_library, |s| s.fp_toggle_filter(2)))
}

fn toolbar(s: &State, a: &Assign, compact: bool, layer: &mut Vec<El>) -> El {
    let c = &s.theme.c;
    let bar = row().h(TOOLBAR_H)
        .px(16.0)
        .gap(6.0)
        .items_center()
        .border_sides([0.0, 0.0, 0.5, 0.0], c.rule)
        .child(button(a, "fp-assign", "Assign", !a.candidates.is_empty() && a.loading.is_none(), |s| s.fp_assign()))
        .child(button(a, "fp-auto", "Auto Assign", a.loading.is_none(), |s| s.fp_auto()))
        .child(button(a, "fp-undo", "Undo", a.model.can_undo(), |s| {
            s.fp_undo(false);
        }))
        .child(button(a, "fp-redo", "Redo", a.model.can_redo(), |s| {
            s.fp_undo(true);
        }))
        .child(el().w(0.5).h(20.0).mx(6.0).fill(c.rule))
        .child(button(a, "fp-previous", "Previous Unassigned", a.unassigned() > 0, |s| s.fp_step_unassigned(false)))
        .child(button(a, "fp-next", "Next Unassigned", a.unassigned() > 0, |s| s.fp_step_unassigned(true)));
    let equ = if a.equ.is_some() { "Footprints" } else { "Equivalence Files" };
    let assigned = a.model.netlist.components.len() - a.unassigned();
    let remove_all = format!("Remove all {assigned} assignments");
    if compact {
        let remove = dialog_shell::Action::new("fp-delete-all", remove_all, |s: &mut State, _tx| s.fp_ask_delete_all()).danger();
        let actions = vec![
            dialog_shell::Action::new("fp-equ", equ, |s: &mut State, _tx| s.fp_equ_toggle()),
            dialog_shell::Action::new("fp-delete", "Delete Assignment", |s: &mut State, _tx| s.fp_delete()),
            if assigned == 0 { remove.disabled("No footprint is assigned yet.") } else { remove },
        ];
        return bar.child(spacer()).child(crate::dialogs::overflow_menu(s, "fp-more", actions, layer));
    }
    bar.child(button(a, "fp-equ", equ, true, |s| s.fp_equ_toggle()))
        .child(spacer())
        .child(button(a, "fp-delete", "Delete Assignment", true, |s| s.fp_delete()))
        .child(Button::new(remove_all).variant(ButtonVariant::Danger).control_size(ControlSize::Regular).disabled(assigned == 0).on_press(|s: &mut State| s.fp_ask_delete_all()).build(&a.kit).key("fp-delete-all"))
}

pub fn view(s: &State, window: [f32; 2]) -> El {
    let Some(a) = assign(s) else { return el() };
    let width = dialog_shell::Width::Wide { ideal: WIDTH, max: WIDTH * 1.4 };
    let (dialog_w, body_max) = dialog_shell::fit(window, &width, space::HEADER_H, space::DIALOG_FOOTER_H);
    let body_h = (HEIGHT - space::HEADER_H - space::DIALOG_FOOTER_H).min(body_max);
    let body = body_h - TOOLBAR_H;
    let mut layer = Vec::new();
    let content = col()
        .w_full()
        .h_full()
        .min_h(0.0)
        .child(toolbar(s, a, dialog_w < COMPACT_W, &mut layer))
        .child(row().grow(1.0).min_h(0.0).child(libraries(s, a, body)).child(symbols(s, a, body)).child(footprints(s, a, body)));
    let spec = dialog_shell::Spec {
        key: "footprint-assignment",
        scrim: "footprint-assignment-scrim",
        content: "footprint-assignment-content",
        width,
        height_hint: Some(HEIGHT - space::HEADER_H - space::DIALOG_FOOTER_H),
        ..crate::dialogs::sheet_spec(TITLE, State::fp_close)
    };
    let assigned = a.model.netlist.components.len() - a.unassigned();
    let line = match (a.ask, &a.message) {
        (Some(Ask::DeleteAll), _) => format!("Remove all {assigned} assignments?"),
        (Some(Ask::Discard), _) => format!("Discard {} changed assignments?", a.changes()),
        (None, Some(message)) => message.clone(),
        (None, None) => format!("{} symbols, {} changed \u{b7} Save writes the schematic and its file", a.model.netlist.components.len(), a.changes()),
    };
    let footer = match a.ask {
        Some(Ask::DeleteAll) => dialog_shell::Footer::Actions {
            summary: Some(line),
            error: false,
            extra: vec![dialog_shell::Action::new("fp-confirm-delete-all", format!("Remove all {assigned} assignments"), |s: &mut State, _tx| s.fp_delete_all()).danger()],
            cancel: Some(("Keep", State::fp_keep_editing)),
            primary: dialog_shell::Primary::None,
        },
        Some(Ask::Discard) => dialog_shell::Footer::Actions {
            summary: Some(line),
            error: false,
            extra: vec![dialog_shell::Action::new("fp-discard", "Discard", |s: &mut State, _tx| s.fp_discard()).danger()],
            cancel: Some(("Keep Editing", State::fp_keep_editing)),
            primary: dialog_shell::Primary::None,
        },
        None => dialog_shell::Footer::Actions {
            summary: Some(line),
            error: false,
            extra: Vec::new(),
            cancel: Some(("Cancel", State::fp_close)),
            primary: dialog_shell::Primary::Ready { key: "fp-save".to_owned(), label: "Save to Schematic".to_owned(), press: |s| { s.fp_save(true); } },
        },
    };
    dialog_shell::dialog(s, window, spec, dialog_shell::Body::Fill(content), footer).children(layer)
}
