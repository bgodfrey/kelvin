// Port of KiCad 10.0.8 eeschema/symbol_viewer_frame.cpp (the library list, the symbol list, the two filters, the canvas, the unit and body style
// choices and the toolbar of SYMBOL_VIEWER_FRAME) in Kelvin's look.

use std::borrow::Cow;

use rune::{El, GrowthSpec, Key, KeyEvent, Tx, col, el, row, spacer, text};
use rune_kit::{Button, ButtonVariant, Checkbox, Select, SelectAppearance, TextInput};

use super::{TITLE, Viewer};
use crate::library_list::{self, Line, ROW_H};
use crate::shell::dialog_shell;
use crate::shell::{PREVIEW, State};
use crate::theme::{radius, space, text as ty};
use kelvin_app::canvas::CANVAS_MARK;

const WIDTH: f32 = 1240.0;
const HEIGHT: f32 = 760.0;
const TOOLBAR_H: f32 = 52.0;
const LIBRARY_W: f32 = 250.0;
const SYMBOL_W: f32 = 330.0;
const FILTER_H: f32 = 28.0;
const LIBRARY_FILTER: &str = "sv-library-filter";
const SYMBOL_FILTER: &str = "sv-symbol-filter";

fn viewer(s: &State) -> Option<&Viewer> {
    s.symbol_viewer.as_deref()
}

pub fn library_row_key(name: &str) -> String {
    format!("sv-library-{name}")
}

pub fn symbol_row_key(index: usize, name: &str) -> String {
    format!("sv-symbol-{index}-{name}")
}

fn library_keys(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    match ev.key {
        Key::Down | Key::Up => s.sv_step_library(ev.key == Key::Down),
        Key::Tab if !ev.mods.shift => {
            tx.focus_when_shown(SYMBOL_FILTER.to_owned(), false);
            tx.instant();
            return true;
        }
        _ => return false,
    }
    tx.instant();
    true
}

fn symbol_keys(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    match ev.key {
        Key::Down | Key::Up => s.sv_step_symbol(ev.key == Key::Down),
        Key::Enter if viewer(s).is_some_and(|v| v.symbol_index().is_some()) => s.sv_add_to_schematic(),
        Key::Tab if ev.mods.shift => {
            tx.focus_when_shown(LIBRARY_FILTER.to_owned(), false);
            tx.instant();
            return true;
        }
        _ => return false,
    }
    tx.instant();
    true
}

fn library_line_key(s: &State, index: usize) -> Cow<'_, str> {
    viewer(s).and_then(|v| v.libraries.get(index)).map_or(Cow::Borrowed(""), |entry| Cow::Owned(library_row_key(&entry.name)))
}

fn library_line(s: &State, index: usize) -> El {
    let (Some(v), c) = (viewer(s), &s.theme.c) else { return el() };
    let Some(entry) = v.libraries.get(index) else { return el() };
    let on = v.library == entry.name;
    let pick = entry.name.clone();
    let line = Line { name: &entry.name, label: format!("Library {}", entry.name), on, wash: c.selected_wash, keys: library_keys };
    library_list::line(c, line)
        .on_press(move |s: &mut State| s.sv_click_library(&pick))
        .children(entry.pinned.then(|| text("Pinned").font(ty::MICRO).color(c.ink_muted)))
}

fn symbol_line_key(s: &State, index: usize) -> Cow<'_, str> {
    viewer(s).and_then(|v| v.symbols.get(index)).map_or(Cow::Borrowed(""), |entry| Cow::Owned(symbol_row_key(index, &entry.name)))
}

fn symbol_line(s: &State, index: usize) -> El {
    let (Some(v), c) = (viewer(s), &s.theme.c) else { return el() };
    let Some(entry) = v.symbols.get(index) else { return el() };
    let on = v.symbol == entry.name;
    let pick = entry.name.clone();
    let add = entry.name.clone();
    let line = Line { name: &entry.name, label: format!("{}:{}", v.library, entry.name), on, wash: c.selected_wash, keys: symbol_keys };
    library_list::line(c, line)
        .on_press(move |s: &mut State| s.sv_click_symbol(&pick))
        .on_double_press(move |s: &mut State| {
            s.sv_click_symbol(&add);
            s.sv_add_to_schematic();
        })
        .child(text(entry.pins.to_string()).font(ty::FIGURE).color(c.ink).w(28.0).shrink())
}

fn filter_input(v: &Viewer, key: &'static str, label: &'static str, library: bool) -> El {
    let input = if library { &v.library_filter } else { &v.symbol_filter };
    let field = TextInput::new(input)
        .width(None)
        .label(label)
        .placeholder(label)
        .text_style(ty::LABEL)
        .height(FILTER_H)
        .on_edit(move |s: &mut State| {
            let viewer = s.symbol_viewer.as_mut().expect("the viewer is open while its input shows");
            if library { &mut viewer.library_filter } else { &mut viewer.symbol_filter }
        })
        .on_change(move |s: &mut State, _| if library { s.sv_recreate_libraries() } else { s.sv_recreate_symbols() })
        .on_key(move |s: &mut State, ev: &KeyEvent, tx: &mut Tx| match (library, &ev.key) {
            (true, Key::Down | Key::Up | Key::Tab) => library_keys(s, ev, tx),
            (false, Key::Down | Key::Up | Key::Enter | Key::Tab) => symbol_keys(s, ev, tx),
            _ => false,
        })
        .build(&v.kit)
        .key(key);
    col().px(8.0).py(6.0).child(if library { field.autofocus() } else { field })
}

fn libraries(s: &State, v: &Viewer) -> El {
    let c = &s.theme.c;
    let rows = col().key("sv-library-rows").growth(GrowthSpec::default()).virtual_rows(v.libraries.len(), ROW_H, library_line_key, library_line);
    let empty = v.libraries.is_empty().then_some("No library matches the filter.");
    library_list::pane(c, "Libraries", LIBRARY_W, filter_input(v, LIBRARY_FILTER, "Filter libraries", true), rows, empty)
}

fn symbols(s: &State, v: &Viewer) -> El {
    let c = &s.theme.c;
    let rows = col().key("sv-symbol-rows").growth(GrowthSpec::default()).virtual_rows(v.symbols.len(), ROW_H, symbol_line_key, symbol_line);
    let empty = v.symbols.is_empty().then(|| {
        if v.library.is_empty() { "Choose a library." } else if v.symbol_filter.text.trim().is_empty() { "The library holds no symbol." } else { "No symbol matches the filter." }
    });
    library_list::pane(c, "Symbols", SYMBOL_W, filter_input(v, SYMBOL_FILTER, "Filter symbols", false), rows, empty)
}

fn preview(s: &State, v: &Viewer) -> El {
    let c = &s.theme.c;
    let note = v.preview_bounds.is_none().then(|| {
        let words = if v.symbols.is_empty() { "No symbol to show" } else { "Choose a symbol" };
        text(words).font(ty::LABEL).color(c.ink_muted).wrap()
    });
    let picture = v.preview_bounds.is_some().then(|| rune::effect(CANVAS_MARK + PREVIEW as u32).w_full().h_full());
    let well = el()
        .key("sv-preview")
        .w_full()
        .max_w(super::PREVIEW_SIZE.0 as f32)
        .h(super::PREVIEW_SIZE.1 as f32)
        .shrink()
        .min_h(0.0)
        .radius(radius::ROW)
        .fill(c.well)
        .clip_rounded(radius::ROW)
        .center()
        .children(picture)
        .children(note);
    let line = |label: &'static str, value: String| col().gap(1.0).child(text(label).font(ty::LABEL).color(c.ink_muted)).child(text(value).font(ty::LABEL).color(c.ink).wrap());
    let mut details = col().key("sv-detail").gap(8.0).w_full();
    if let (Some(entry), Some(lib_id)) = (v.current(), v.lib_id()) {
        let pins = format!("{} {}", entry.pins, if entry.pins == 1 { "pin" } else { "pins" });
        details = details.child(line("Name", entry.name.clone())).child(col().gap(1.0).child(text(format!("{lib_id} \u{b7} {pins}")).font(ty::LABEL).color(c.ink).wrap()));
        if !entry.parent.is_empty() {
            details = details.child(line("Parent", entry.parent.clone()));
        }
        if !entry.description.is_empty() {
            details = details.child(line("Description", entry.description.clone()));
        }
        if !entry.keywords.is_empty() {
            details = details.child(line("Keywords", entry.keywords.clone()));
        }
    }
    let details = crate::shell::chrome::scrolled(details.max_h(HEIGHT / 3.0).shrink().min_h(0.0));
    col().key("sv-preview-pane").grow(1.0).min_w(0.0).min_h(0.0).px(16.0).py(12.0).gap(10.0).child(well).child(details)
}

fn choice(v: &Viewer, key: &'static str, label: &'static str, labels: &[String], current: i32, open: bool, layer: &mut Vec<El>, on_toggle: fn(&mut State), on_choose: fn(&mut State, &str)) -> El {
    let names: Vec<&str> = labels.iter().map(String::as_str).collect();
    let shown = names.get((current - 1).max(0) as usize).copied();
    Select::new(key, &names)
        .appearance(SelectAppearance::Field)
        .width(170.0)
        .current(shown)
        .label(label)
        .disabled(names.is_empty())
        .open(open)
        .on_toggle(on_toggle)
        .on_close(move |s: &mut State| {
            let viewer = s.symbol_viewer.as_mut().expect("the viewer is open while its choice shows");
            viewer.unit_menu = false;
            viewer.body_style_menu = false;
        })
        .on_choose(move |s: &mut State, chosen, _| on_choose(s, chosen))
        .build(&v.kit, layer)
}

fn toolbar(s: &State, v: &Viewer, layer: &mut Vec<El>) -> El {
    let c = &s.theme.c;
    let units = choice(v, "sv-unit", "Unit", &v.unit_labels, v.unit, v.unit_menu, layer, |s| {
        let viewer = s.symbol_viewer.as_mut().expect("the viewer is open while its choice shows");
        viewer.unit_menu = !viewer.unit_menu;
    }, State::sv_choose_unit);
    let bodies = choice(v, "sv-body-style", "Body style", &v.body_style_labels, v.body_style, v.body_style_menu, layer, |s| {
        let viewer = s.symbol_viewer.as_mut().expect("the viewer is open while its choice shows");
        viewer.body_style_menu = !viewer.body_style_menu;
    }, State::sv_choose_body_style);
    let electrical = Checkbox::new(s.ui.eeschema.lib_view_show_pin_electrical_type).label("Pin electrical types").on_toggle(|s: &mut State| s.sv_toggle_electrical_types()).build(&v.kit).key("sv-electrical-types");
    row().h(TOOLBAR_H)
        .px(16.0)
        .gap(10.0)
        .items_center()
        .border_sides([0.0, 0.0, 0.5, 0.0], c.rule)
        .child(text("Unit").font(ty::LABEL).color(c.ink_muted))
        .child(units)
        .child(text("Body style").font(ty::LABEL).color(c.ink_muted))
        .child(bodies)
        .child(electrical)
        .child(spacer())
        .child(Button::new("Add Symbol to Schematic").variant(ButtonVariant::Submit).disabled(v.symbol.is_empty()).on_press(|s: &mut State| s.sv_add_to_schematic()).build(&v.kit).key("sv-add"))
}

pub fn view(s: &State, window: [f32; 2]) -> El {
    let Some(v) = viewer(s) else { return el() };
    let mut layer = Vec::new();
    let tools = toolbar(s, v, &mut layer);
    let content = col()
        .w_full()
        .h_full()
        .min_h(0.0)
        .child(tools)
        .child(row().grow(1.0).min_h(0.0).child(libraries(s, v)).child(symbols(s, v)).child(preview(s, v)));
    let spec = dialog_shell::Spec {
        key: "symbol-viewer",
        scrim: "symbol-viewer-scrim",
        content: "symbol-viewer-content",
        subject: Some(if v.library_path.is_empty() { "[no library selected]".to_owned() } else { v.library_path.clone() }),
        width: dialog_shell::Width::Wide { ideal: WIDTH, max: WIDTH * 1.4 },
        height_hint: Some(HEIGHT - space::HEADER_H - space::DIALOG_FOOTER_H),
        ..crate::dialogs::sheet_spec(TITLE, State::sv_close)
    };
    let summary = match (v.library.is_empty(), v.symbols.len()) {
        (true, _) => "Read only \u{b7} no library".to_owned(),
        (false, 1) => "Read only \u{b7} 1 symbol".to_owned(),
        (false, count) => format!("Read only \u{b7} {count} symbols"),
    };
    let footer = dialog_shell::Footer::Actions {
        summary: Some(summary),
        error: false,
        extra: Vec::new(),
        cancel: None,
        primary: dialog_shell::Primary::Ready { key: "sv-close".to_owned(), label: "Close".to_owned(), press: State::sv_close },
    };
    dialog_shell::dialog(s, window, spec, dialog_shell::Body::Fill(content), footer).children(layer)
}
