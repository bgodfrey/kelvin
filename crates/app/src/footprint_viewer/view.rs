// Port of KiCad 10.0.8 pcbnew/footprint_viewer_frame.cpp (the library list, the footprint list, the two filters, the
// canvas and the toolbar of FOOTPRINT_VIEWER_FRAME) in Kelvin's look.

use std::borrow::Cow;

use rune::{Color, Cursor, El, GrowthSpec, Key, KeyEvent, Tx, col, el, row, spacer, text};
use rune_kit::{Button, ButtonVariant, ControlSize, TextInput};

use super::{TITLE, Viewer};
use crate::library_list::{self, Line, ROW_H};
use crate::shell::dialog_shell;
use crate::shell::{PREVIEW, State};
use crate::theme::{Colors, motion, radius, space, text as ty};
use kelvin_app::canvas::CANVAS_MARK;

const WIDTH: f32 = 1240.0;
const HEIGHT: f32 = 760.0;
const TOOLBAR_H: f32 = 52.0;
const LIBRARY_W: f32 = 250.0;
const FOOTPRINT_W: f32 = 330.0;
const NARROW_LIBRARY_W: f32 = 200.0;
const NARROW_FOOTPRINT_W: f32 = 260.0;
const PREVIEW_PANE_W: f32 = super::PREVIEW_SIZE.0 as f32 + 32.0;
const WIDTH_SPEC: dialog_shell::Width = dialog_shell::Width::Wide { ideal: WIDTH, max: WIDTH * 1.4 };
const FILTER_H: f32 = 28.0;
const TAB_H: f32 = 24.0;
const LIBRARY_FILTER: &str = "fpv-library-filter";
const FOOTPRINT_FILTER: &str = "fpv-footprint-filter";

fn viewer(s: &State) -> Option<&Viewer> {
    s.footprint_viewer.as_deref()
}

pub fn library_row_key(name: &str) -> String {
    format!("fpv-library-{name}")
}

pub fn footprint_row_key(index: usize, name: &str) -> String {
    format!("fpv-footprint-{index}-{name}")
}

fn focus_after(_s: &State, tx: &mut Tx, key: Option<String>) {
    if let Some(key) = key {
        tx.focus_when_shown(key, false);
    }
}

fn library_keys(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    match ev.key {
        Key::Down | Key::Up => s.fpv_step_library(ev.key == Key::Down),
        Key::Tab if !ev.mods.shift => {
            focus_after(s, tx, Some(FOOTPRINT_FILTER.to_owned()));
            tx.instant();
            return true;
        }
        _ => return false,
    }
    tx.instant();
    true
}

fn footprint_keys(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    match ev.key {
        Key::Down | Key::Up => s.fpv_step_footprint(ev.key == Key::Down),
        Key::Enter => s.fpv_add_to_board(),
        Key::Tab if ev.mods.shift => {
            focus_after(s, tx, Some(LIBRARY_FILTER.to_owned()));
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
    let line = Line { name: &entry.name, label: format!("Library {}", entry.name), on, wash: c.accent_wash, keys: library_keys };
    library_list::line(c, line)
        .on_press(move |s: &mut State| s.fpv_click_library(&pick))
        .children(entry.pinned.then(|| text("Pinned").font(ty::MICRO).color(c.ink_muted)))
}

fn footprint_line_key(s: &State, index: usize) -> Cow<'_, str> {
    viewer(s).and_then(|v| v.footprints.get(index)).map_or(Cow::Borrowed(""), |entry| Cow::Owned(footprint_row_key(index, &entry.name)))
}

fn footprint_line(s: &State, index: usize) -> El {
    let (Some(v), c) = (viewer(s), &s.theme.c) else { return el() };
    let Some(entry) = v.footprints.get(index) else { return el() };
    let on = v.footprint == entry.name;
    let pick = entry.name.clone();
    let add = entry.name.clone();
    let line = Line { name: &entry.name, label: format!("{}:{}", v.library, entry.name), on, wash: c.accent_wash, keys: footprint_keys };
    library_list::line(c, line)
        .on_press(move |s: &mut State| s.fpv_click_footprint(&pick))
        .on_double_press(move |s: &mut State| {
            s.fpv_click_footprint(&add);
            s.fpv_add_to_board();
        })
        .child(text(entry.pads.to_string()).font(ty::FIGURE).color(c.ink).w(28.0).shrink())
}

fn filter_input(v: &Viewer, key: &'static str, label: &'static str, library: bool) -> El {
    let input = if library { &v.library_filter } else { &v.footprint_filter };
    let field = TextInput::new(input)
        .width(None)
        .label(label)
        .placeholder(label)
        .text_style(ty::LABEL)
        .height(FILTER_H)
        .on_edit(move |s: &mut State| {
            let viewer = s.footprint_viewer.as_mut().expect("the viewer is open while its input shows");
            if library { &mut viewer.library_filter } else { &mut viewer.footprint_filter }
        })
        .on_change(move |s: &mut State, _| if library { s.fpv_recreate_libraries() } else { s.fpv_recreate_footprints() })
        .on_key(move |s: &mut State, ev: &KeyEvent, tx: &mut Tx| match (library, &ev.key) {
            (true, Key::Down | Key::Up | Key::Tab) => library_keys(s, ev, tx),
            (false, Key::Down | Key::Up | Key::Enter | Key::Tab) => footprint_keys(s, ev, tx),
            _ => false,
        })
        .build(&v.kit)
        .key(key);
    col().px(8.0).py(6.0).child(if library { field.autofocus() } else { field })
}

fn libraries(s: &State, v: &Viewer, width: f32) -> El {
    let c = &s.theme.c;
    let rows = col().key("fpv-library-rows").growth(GrowthSpec::default()).virtual_rows(v.libraries.len(), ROW_H, library_line_key, library_line);
    let empty = v.libraries.is_empty().then_some("No library matches the filter.");
    library_list::pane(c, "Libraries", width, filter_input(v, LIBRARY_FILTER, "Filter libraries", true), rows, empty)
}

fn footprints(s: &State, v: &Viewer, width: f32) -> El {
    let c = &s.theme.c;
    let rows = col().key("fpv-footprint-rows").growth(GrowthSpec::default()).virtual_rows(v.footprints.len(), ROW_H, footprint_line_key, footprint_line);
    let empty = v.footprints.is_empty().then(|| {
        if v.library.is_empty() { "Choose a library." } else if v.footprint_filter.text.trim().is_empty() { "The library holds no footprint." } else { "No footprint matches the filter." }
    });
    library_list::pane(c, "Footprints", width, filter_input(v, FOOTPRINT_FILTER, "Filter footprints", false), rows, empty)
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
        .motion(motion::FAST)
        .cursor(Cursor::Pointer)
        .focusable(true)
        .role("tab")
        .checked(on)
        .on_press_tx(move |s: &mut State, tx| {
            tx.instant();
            s.fpv_show_3d(three);
        })
        .child(text(label).font(ty::LABEL_STRONG).color(if on { c.ink } else { c.ink_muted }))
}

fn zoom_button(key: &'static str, label: &'static str, hundred: bool, c: &Colors) -> El {
    row().key(key)
        .h(TAB_H)
        .px(8.0)
        .items_center()
        .radius(radius::ROW)
        .fill(Color::TRANSPARENT)
        .border(0.5, c.rule)
        .hover(c.hover).press(c.pressed)
        .motion(motion::FAST)
        .cursor(Cursor::Pointer)
        .focusable(true)
        .role("button")
        .label(label)
        .on_press_tx(move |s: &mut State, tx| {
            tx.instant();
            s.fpv_set_preview_zoom(hundred);
        })
        .child(text(label).font(ty::LABEL_STRONG).color(c.ink_muted))
}

fn preview(s: &State, v: &Viewer) -> El {
    let c = &s.theme.c;
    let lib_id = v.lib_id();
    let preview3d = &s.viewer3d.preview;
    let shows_model = v.tab3d && preview3d.built.is_some() && lib_id.as_deref() == Some(preview3d.lib_id.as_str());
    let note = (v.tab3d && !shows_model).then(|| {
        let words = match (&preview3d.failed, preview3d.building()) {
            (Some(message), _) => message.clone(),
            (None, true) => "Building the 3D view".to_owned(),
            (None, false) => "Choose a footprint to see it in 3D".to_owned(),
        };
        text(words).font(ty::LABEL).color(c.ink_muted).wrap()
    });
    let picture = if v.tab3d { shows_model.then(crate::shell::footprint_3d_slot) } else { v.drawn.then(|| rune::effect(CANVAS_MARK + PREVIEW as u32).w_full().h_full()) };
    let well = el()
        .key("fpv-preview")
        .w(super::PREVIEW_SIZE.0 as f32)
        .h(super::PREVIEW_SIZE.1 as f32)
        .radius(radius::ROW)
        .fill(c.well)
        .clip_rounded(radius::ROW)
        .center()
        .children(picture)
        .children(note);
    let tabs = row().gap(6.0).child(tab("fpv-tab-2d", "Footprint", !v.tab3d, false, c)).child(tab("fpv-tab-3d", "3D", v.tab3d, true, c)).child(spacer()).child(zoom_button("fpv-fit", "Fit", false, c)).child(zoom_button("fpv-100", "100%", true, c));
    let line = |label: &'static str, value: String| col().gap(1.0).child(text(label).font(ty::LABEL).color(c.ink_muted)).child(text(value).font(ty::LABEL).color(c.ink).wrap());
    let mut details = col().key("fpv-detail").gap(8.0).w(super::PREVIEW_SIZE.0 as f32);
    if let (Some(entry), Some(lib_id)) = (v.current(), lib_id) {
        let pads = format!("{} {}", entry.pads, if entry.pads == 1 { "pad" } else { "pads" });
        details = details.child(col().gap(1.0).child(text(entry.name.clone()).font(ty::LABEL_STRONG).color(c.ink).wrap()).child(text(format!("{lib_id} \u{b7} {pads}")).font(ty::LABEL).color(c.ink).wrap()));
        if !entry.description.is_empty() {
            details = details.child(line("Description", entry.description.clone()));
        }
        if !entry.keywords.is_empty() {
            details = details.child(line("Keywords", entry.keywords.clone()));
        }
    }
    col().key("fpv-preview-pane").grow(1.0).min_w(0.0).px(16.0).py(12.0).gap(10.0).child(tabs).child(well).child(details)
}

fn toolbar(s: &State, v: &Viewer) -> El {
    let c = &s.theme.c;
    let selected = v.footprint_index();
    let last = v.footprints.len().saturating_sub(1);
    let button = |key: &'static str, title: &'static str, enabled: bool, press: fn(&mut State)| Button::new(title).variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).disabled(!enabled).on_press(press).build(&v.kit).key(key);
    row().h(TOOLBAR_H)
        .px(16.0)
        .gap(6.0)
        .items_center()
        .border_sides([0.0, 0.0, 0.5, 0.0], c.rule)
        .child(button("fpv-previous", "Previous Footprint", selected.is_some_and(|at| at > 0), |s| s.fpv_step_footprint(false)))
        .child(button("fpv-next", "Next Footprint", selected.is_some_and(|at| at < last), |s| s.fpv_step_footprint(true)))
        .child(spacer())
        .child(Button::new("Add Footprint to Board").variant(ButtonVariant::Submit).disabled(v.footprint.is_empty()).on_press(|s: &mut State| s.fpv_add_to_board()).build(&v.kit).key("fpv-add"))
}

pub fn view(s: &State, window: [f32; 2]) -> El {
    let Some(v) = viewer(s) else { return el() };
    let dialog_w = dialog_shell::fit(window, &WIDTH_SPEC, space::HEADER_H, space::DIALOG_FOOTER_H).0;
    let narrow = dialog_w < LIBRARY_W + FOOTPRINT_W + PREVIEW_PANE_W;
    let (library_w, footprint_w) = if narrow { (NARROW_LIBRARY_W, NARROW_FOOTPRINT_W) } else { (LIBRARY_W, FOOTPRINT_W) };
    let pane = if narrow {
        col().key("fpv-preview-scroll").w((dialog_w - library_w - footprint_w).max(240.0)).shrink().min_w(0.0).scroll_x().scroll_edge_fade(24.0).child(preview(s, v).w(PREVIEW_PANE_W))
    } else {
        preview(s, v)
    };
    let content = col()
        .w_full()
        .h_full()
        .min_h(0.0)
        .child(toolbar(s, v))
        .child(row().grow(1.0).min_h(0.0).child(libraries(s, v, library_w)).child(footprints(s, v, footprint_w)).child(pane));
    let spec = dialog_shell::Spec {
        key: "footprint-viewer",
        scrim: "footprint-viewer-scrim",
        content: "footprint-viewer-content",
        subject: if v.library.is_empty() { None } else { Some(v.lib_id().unwrap_or_else(|| v.library.clone())) },
        width: WIDTH_SPEC,
        height_hint: Some(HEIGHT - space::HEADER_H - space::DIALOG_FOOTER_H),
        ..crate::dialogs::sheet_spec(TITLE, State::fpv_close)
    };
    let summary = match (v.library.is_empty(), v.footprints.len()) {
        (true, _) => "Read only \u{b7} no library".to_owned(),
        (false, 1) => "Read only \u{b7} 1 footprint".to_owned(),
        (false, count) => format!("Read only \u{b7} {count} footprints"),
    };
    let footer = dialog_shell::Footer::Actions {
        summary: Some(summary),
        error: false,
        extra: Vec::new(),
        cancel: None,
        primary: dialog_shell::Primary::Ready { key: "fpv-close".to_owned(), label: "Close".to_owned(), press: State::fpv_close },
    };
    dialog_shell::dialog(s, window, spec, dialog_shell::Body::Fill(content), footer)
}
