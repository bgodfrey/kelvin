use crate::shell::chrome::Cut;
use std::path::PathBuf;

use kelvin_engine::project::user_settings_dir;
use rune::{Chord, Color, Cursor, El, FileDialogOptions, GrowthSpec, Key, KeyPlatform, TextEdit, Tx, col, edit_access, el, row, text, text_input};

use rune_kit::{Menu, MenuItem};

use super::super::keymap::editor::{Editor, Line, keycode_of};
use super::super::keymap::{Area, Binding, Keymap, Preset, differing, needs_fn};
use super::super::State;
use super::super::dialog_shell::{Action, Body, Footer, Primary, Spec, Width, dialog};
use crate::theme::{Colors, motion, radius, space, text as ty};
use crate::shell::feedback::Kind;

const WIDTH: f32 = 860.0;
const MAX_WIDTH: f32 = 1_100.0;
const HEIGHT: f32 = 760.0;
const ROW_H: f32 = space::ROW_H;
const ITEM_H: f32 = space::HEADER_H;
const KEY_W: f32 = 110.0;
const COMMAND_W: f32 = 218.0;
const CAPTURE: &str = "hotkey-capture";
const PAGE_LIST_H: f32 = 340.0;

fn on_page(s: &State) -> bool {
    s.preferences.as_ref().is_some_and(|p| p.hotkeys.is_some())
}

fn editor(s: &mut State) -> Option<&mut Editor> {
    if on_page(s) { s.preferences.as_mut().and_then(|p| p.hotkeys.as_mut()) } else { s.palette.hotkeys.as_mut() }
}

fn current(s: &State) -> Option<&Editor> {
    if on_page(s) { s.preferences.as_ref().and_then(|p| p.hotkeys.as_ref()) } else { s.palette.hotkeys.as_ref() }
}

fn filter_of(s: &mut State) -> &mut TextEdit {
    if on_page(s) {
        return &mut s.preferences.as_mut().and_then(|p| p.hotkeys.as_mut()).expect("the page holds the editor").filter;
    }
    match s.palette.hotkeys.as_mut() {
        Some(e) => &mut e.filter,
        None => &mut s.palette.spare,
    }
}

pub fn open(s: &mut State) {
    s.ui.palette_open = true;
    s.palette.form = None;
    let mut editor = Editor::new();
    editor.translations = s.translations.clone();
    editor.show_set(s.keymap.preset);
    s.palette.more = false;
    s.palette.hotkeys = Some(editor);
}

pub fn open_differs(s: &mut State) {
    open(s);
    if let Some(e) = editor(s) {
        e.differs = true;
        s.palette.saw_kicad_keys = true;
        crate::ledger::record(crate::ledger::Event::Reopened { from: "coming_from_kicad".to_owned() });
    }
}

fn user_file() -> Option<PathBuf> {
    user_settings_dir().map(|dir| dir.join("user.hotkeys"))
}

fn save(s: &mut State) {
    let Some(file) = user_file() else {
        s.say(Kind::Refusal { near: None }, "Not saved", "No user settings folder for KiCad's hotkeys.");
        return;
    };
    let result = std::fs::create_dir_all(file.parent().unwrap_or(&file)).and_then(|()| editor(s).map_or(Ok(()), |e| e.write(&file)));
    match result {
        Ok(()) => {
            s.palette.hotkeys = None;
            s.ui.palette_open = false;
            s.keymap = Keymap::new(s.keymap.preset);
            s.say(Kind::Info, "Hotkeys saved", file.display().to_string());
        }
        Err(error) => s.say(Kind::Refusal { near: None }, "Not saved", format!("{}: {error}", file.display())),
    }
}

fn import(_: &mut State, tx: &mut Tx) {
    let options = FileDialogOptions { title: "Import Hotkeys File:".into(), directory: user_settings_dir(), ..Default::default() }.filter("Hotkey file", &["hotkeys"]);
    tx.open_file(options, |s: &mut State, result, _| match (result, editor(s)) {
        (Ok(Some(path)), Some(e)) => e.import(&path),
        (Err(error), Some(e)) => e.notice = Some(error.to_string()),
        _ => {}
    });
}

fn export(_: &mut State, tx: &mut Tx) {
    let options = FileDialogOptions { title: "Export Hotkeys File:".into(), file_name: Some("user.hotkeys".into()), ..Default::default() }.filter("Hotkey file", &["hotkeys"]);
    tx.save_file(options, |s: &mut State, result, _| {
        let Some(e) = editor(s) else { return };
        match result {
            Ok(Some(path)) => e.notice = Some(match e.write(&path) {
                Ok(()) => format!("Exported to {}.", path.display()),
                Err(error) => format!("{}: {error}", path.display()),
            }),
            Ok(None) => {}
            Err(error) => e.notice = Some(error.to_string()),
        }
    });
}

fn start_capture(s: &mut State, tx: &mut Tx, alternate: bool) {
    let Some(e) = editor(s) else { return };
    if e.differs { return; }
    let Some(at) = e.selected else { return };
    e.capture = Some((at, alternate));
    e.notice = None;
    tx.focus_when_shown(CAPTURE, false);
}

pub(in crate::shell) fn button(key: &str, label: &str, primary: bool, k: &rune_kit::Kit) -> El {
    super::super::chrome::button(k, key, label, super::super::chrome::Weight::of(primary))
}

pub(super) fn chip(key: &str, label: &str, on: bool, c: &Colors) -> El {
    el().key(key)
        .h(28.0)
        .px(crate::theme::step::S2H)
        .center()
        .radius(radius::ROW)
        .fill(if on { c.active } else { Color::TRANSPARENT })
        .hover(c.hover).press(c.pressed)
        .cursor(Cursor::Pointer)
        .focusable(true)
        .role("radio")
        .checked(on)
        .motion(motion::FAST)
        .child(text(label).font(ty::LABEL_STRONG).color(if on { c.ink } else { c.ink_muted }))
}

fn sets(current: Preset, c: &Colors) -> El {
    let chips = Preset::ALL.map(|p| {
        let label = p.name().trim_end_matches(" keys");
        chip(&format!("preset-{p:?}"), label, current == p, c).on_press(move |s: &mut State| {
            if !on_page(s) {
                s.choose_keymap(p);
            }
            if let Some(e) = editor(s) {
                e.show_set(p);
            }
        })
    });
    row().role("radiogroup").label("Shortcut set").gap(4.0).children(chips)
}

fn differs_chip(s: &State, c: &Colors) -> El {
    let differs = current(s).is_some_and(|e| e.differs);
    chip("preset-differs", "Differs from KiCad", differs, c).on_press(|s: &mut State| {
        if let Some(e) = editor(s) {
            e.differs = !e.differs;
        }
    })
}

fn head(titles: [&str; 3], c: &Colors) -> El {
    let word = |label: &str| text(label).font(ty::MICRO).color(c.ink_muted);
    let widths = [COMMAND_W, KEY_W, KEY_W];
    row().h(ROW_H).px(24.0).gap(12.0).items_center().children(titles.into_iter().zip(widths).map(|(title, width)| el().w(width).child(word(title))))
}

fn differs_head(c: &Colors) -> El {
    head(["Command", "Your key", "KiCad's"], c)
}

fn differs_note(s: &State, c: &Colors) -> El {
    let keys = s.keymap.caps(super::super::keymap::Action::SwitchKeymap).join(" ");
    let note = match s.keymap.preset {
        Preset::Kelvin => format!("Kelvin keeps KiCad's names. {keys} switches to KiCad's keys."),
        Preset::KiCad => "You use KiCad's keys. These are the ones Kelvin had to change.".to_owned(),
        Preset::Altium | Preset::Eagle => format!("Where {} differ from KiCad's.", s.keymap.preset.name()),
    };
    row().px(space::DIALOG_PAD)
        .py(crate::theme::step::S1H)
        .child(text(note).font(ty::LABEL).color(c.ink_muted))
}

fn differs_list(s: &State, e: &Editor) -> El {
    let c = &s.theme.c;
    let filter = e.filter.text.trim().trim_start_matches('*').trim_start().to_lowercase();
    let mono = |t: String, c: &Colors| el().w(KEY_W).child(crate::shell::chrome::cut(text(t.clone()).font(ty::MONO).color(c.ink).max_lines(1), &t, crate::shell::chrome::Cut::Tail));
    let shown = |caps: &[String]| if caps.is_empty() { "None".to_owned() } else { caps.join("+") };
    let rows = differing(&s.keymap)
        .into_iter()
        .filter(|d| super::super::keymap::action_named(d.id).is_none_or(|action| crate::ai_switch::visible(s, action)))
        .filter(|d| filter.is_empty() || s.tr(&d.label).to_lowercase().contains(&filter))
        .map(|d| {
            let main = row()
                .h(ROW_H)
                .px(24.0)
                .gap(12.0)
                .items_center()
                .child(el().w(COMMAND_W).child(crate::shell::chrome::cut(text(s.tr(&d.label)).font(ty::BODY).color(c.ink).max_lines(1), s.tr(&d.label), crate::shell::chrome::Cut::Tail)))
                .child(mono(shown(&d.yours), c))
                .child(mono(shown(&d.kicads), c));
            col().key(format!("diff-{}", d.id))
                .child(main)
                .children((!d.reason.is_empty()).then(|| row().px(24.0).pb(8.0).child(text(d.reason).font(ty::LABEL).color(c.ink_muted))))
        })
        .collect::<Vec<_>>();
    crate::shell::chrome::scrolled(col().key("hotkey-differs").px(0.0).grow(1.0).min_h(0.0)).children(rows)
}

fn filter(s: &State, e: &Editor, layer: &mut Vec<El>) -> El {
    let c = &s.theme.c;
    let input = text_input(&e.filter, ty::BODY).color(c.ink)
        .key("hotkey-filter")
        .label("Filter")
        .single_line()
        .autofocus()
        .grow(1.0)
        .placeholder("Type filter text", c.ink_muted)
        .caret(c.accent, c.text_selection)
        .on_edit(edit_access(filter_of))
        .on_input_change(|s: &mut State, _| {
            if let Some(e) = editor(s) {
                e.update_shown_items();
            }
        })
        .on_input_key(|s: &mut State, ev, tx| match ev.key {
            Key::Enter => {
                start_capture(s, tx, false);
                true
            }
            Key::Down | Key::Up => {
                let Some(e) = editor(s) else { return false };
                step(e, if ev.key == Key::Down { 1 } else { -1 });
                tx.scroll_into_view(row_key(e.selected));
                true
            }
            _ => false,
        });
    let search = row().h(space::ROW_H).grow(1.0).min_w(0.0)
        .px(crate::theme::step::S2H)
        .items_center()
        .fill(c.well)
        .radius(radius::ROW)
        .border(0.5, c.edge)
        .focus_within_ring(1.0, -1.0, c.accent)
        .child(input);
    let modified = chip("hk-modified", "* Modified", e.filter.text.trim_start().starts_with('*'), c)
        .on_press(|s: &mut State| {
            if let Some(e) = editor(s) {
                let query = e.filter.text.trim_start();
                let next = match query.strip_prefix('*') {
                    Some(rest) => rest.trim_start().to_owned(),
                    None => format!("* {query}"),
                };
                e.filter = TextEdit::new(next);
                e.update_shown_items();
            }
        });
    row().items_center().gap(space::ROW_PAD).mx(space::DIALOG_PAD).child(search)
        .children((!e.differs).then(|| modified))
        .children((!e.differs).then(|| more(s, e, layer)))
}

fn step(e: &mut Editor, delta: isize) {
    let rows: Vec<(usize, usize)> = e.shown.iter().filter_map(|l| if let Line::Hotkey(i, j) = l { Some((*i, *j)) } else { None }).collect();
    if rows.is_empty() {
        return;
    }
    let at = e.selected.and_then(|s| rows.iter().position(|r| *r == s)).map_or(if delta > 0 { 0 } else { rows.len() - 1 }, |p| (p as isize + delta).clamp(0, rows.len() as isize - 1) as usize);
    e.selected = Some(rows[at]);
}

fn row_key(at: Option<(usize, usize)>) -> String {
    at.map_or_else(|| "hk-none".to_owned(), |(i, j)| format!("hk-{i}-{j}"))
}

fn columns_head(c: &Colors) -> El {
    head(["Command (double-click to edit)", "Hotkey", "Alternate"], c).child(text("Description").font(ty::MICRO).color(c.ink_muted))
}

fn also_names(s: &State, id: &str) -> Vec<String> {
    let platform = KeyPlatform::current();
    let areas = [Area::Board, Area::Schematic, Area::Symbol, Area::Manager, Area::Gerber, Area::DrawingSheet, Area::Viewer3d];
    let mine: Vec<&Binding> = s.keymap.binds.iter().filter(|bind| bind.id == id).collect();
    let mut names: Vec<String> = Vec::new();
    for other in &s.keymap.binds {
        if other.id == id || !crate::ai_switch::visible(s, other.action) {
            continue;
        }
        let shared = mine.iter().any(|bind| {
            areas.iter().any(|area| bind.scope.applies(*area) && other.scope.applies(*area))
                && other.keys.chords_on(platform).iter().any(|chord| bind.keys.chords_on(platform).contains(chord))
        });
        if shared {
            let name = s.tr(&other.name).to_owned();
            if !names.contains(&name) {
                names.push(name);
            }
        }
    }
    names
}

fn needs_fn_note(s: &State, id: &str) -> bool {
    let platform = KeyPlatform::current();
    platform == KeyPlatform::Mac
        && s.keymap.binds.iter().filter(|bind| bind.id == id).flat_map(|bind| bind.keys.chords_on(platform).iter()).any(needs_fn)
}

fn line(s: &State, index: usize) -> El {
    let c = &s.theme.c;
    let Some(e) = current(s) else { return el() };
    match e.shown[index] {
        Line::Section(i) => row().h(ITEM_H).px(8.0).items_end().pb(4.0).child(text(e.section_name(i)).font(ty::MICRO).color(c.ink_muted)),
        Line::Simulator(k) => {
            let (_, label, spec) = crate::simulator::keys::SIMULATOR_KEYS[k];
            let caps = spec.parse::<Chord>().map_or_else(|_| String::new(), |chord| chord.label_on(KeyPlatform::current()));
            row().key(format!("simkeys-{k}"))
                .h(ITEM_H)
                .px(8.0)
                .gap(12.0)
                .items_center()
                .child(el().w(COMMAND_W).child(crate::shell::chrome::cut(text(label).font(ty::BODY).color(c.ink).max_lines(1), label, crate::shell::chrome::Cut::Tail)))
                .child(el().w(KEY_W).child(crate::shell::chrome::cut(text(caps.clone()).font(ty::MONO).color(c.ink).max_lines(1), &caps, crate::shell::chrome::Cut::Tail)))
                .child(el().w(KEY_W))
                .child(el().grow(1.0).min_w(0.0))
        }
        Line::Hotkey(i, j) => {
            let [label, key, alt, description] = e.columns((i, j));
            let on = e.selected == Some((i, j));
            let mono = |t: String| el().w(KEY_W).child(Cut::Tail.text(t).font(ty::MONO).color(c.ink).max_lines(1));
            let action_name = e.store.actions[e.store.get_sections()[i].hot_keys[j].actions[0]].action.name;
            let also = also_names(s, action_name);
            let also = (!also.is_empty()).then(|| format!("Also: {}", also.join(", ")));
            let description = [Some(description).filter(|text| !text.is_empty()), also].into_iter().flatten().collect::<Vec<_>>().join(" \u{00b7} ");
            let mut row = row().key(row_key(Some((i, j))))
                .h(ITEM_H)
                .px(8.0)
                .gap(12.0)
                .items_center()
                .radius(radius::SHEET_ROW)
                .fill(if on { c.active } else { Color::TRANSPARENT })
                .hover(c.hover).press(c.pressed)
                .cursor(Cursor::Pointer)
                .role("row")
                .label(label.clone())
                .on_press(move |s: &mut State| {
                    if let Some(e) = editor(s) {
                        e.selected = Some((i, j));
                    }
                })
                .on_double_press_tx(move |s: &mut State, tx| {
                    if let Some(e) = editor(s) {
                        e.selected = Some((i, j));
                    }
                    start_capture(s, tx, false);
                })
                .child(el().w(COMMAND_W).child(Cut::Tail.text(label).font(ty::BODY).color(c.ink).max_lines(1)))
                .child(mono(key))
                .child(mono(alt))
                .child(text(description.clone()).font(ty::LABEL).color(c.ink_muted).grow(1.0).min_w(0.0).wrap().max_lines(2).help_when_truncated(description));
            if needs_fn_note(s, action_name) {
                row = row.help("Needs the Fn key on a MacBook");
            }
            row
        }
    }
}

fn list(e: &Editor, c: &Colors) -> El {
    let count = e.shown.len();
    if count == 0 {
        return el().grow(1.0).center().child(text("No matching hotkeys").font(ty::LABEL).color(c.ink_muted));
    }
    let rows = col()
        .key("hotkey-rows").w_full()
        .growth(GrowthSpec::default())
        .virtual_rows(
            count,
            ITEM_H,
            |s: &State, i| {
                current(s).map_or_else(|| "hk-gone".into(), |e| match e.shown[i] {
                    Line::Section(k) => format!("hs-{k}").into(),
                    Line::Hotkey(k, j) => row_key(Some((k, j))).into(),
                    Line::Simulator(k) => format!("simkeys-{k}").into(),
                })
            },
            line,
        )
        .virtual_rows_version(&e.shown);
    crate::shell::chrome::scrolled(col().key("hotkey-list").w_full().px(8.0).grow(1.0).min_h(0.0)).child(rows)
}

fn more(s: &State, e: &Editor, layer: &mut Vec<El>) -> El {
    let k = &s.theme.kit;
    let trigger = button("hk-more", "More", false, k).on_press(|s: &mut State| s.palette.more = !s.palette.more);
    let action = |label: &str, f: fn(&mut Editor, (usize, usize))| {
        MenuItem::new(label).disabled(e.selected.is_none()).on_select(move |s: &mut State| {
            s.palette.more = false;
            if let Some(e) = editor(s) && let Some(at) = e.selected {
                f(e, at);
            }
        })
    };
    let capture = |label: &str, alternate| {
        MenuItem::new(label).disabled(e.selected.is_none()).on_select_tx(move |s: &mut State, tx| {
            s.palette.more = false;
            start_capture(s, tx, alternate);
        })
    };
    Menu::new("hk-more")
        .item(capture("Edit hotkey…", false))
        .item(capture("Edit alternate…", true))
        .item(action("Clear hotkey", |e, at| e.clear(at, false)))
        .item(action("Clear alternate", |e, at| e.clear(at, true)))
        .item(action("Undo selected change", Editor::undo_changes))
        .item(action("Reset selected command", Editor::restore_defaults))
        .item(MenuItem::new("Import hotkeys…").on_select_tx(|s: &mut State, tx| {
            s.palette.more = false;
            import(s, tx);
        }))
        .item(MenuItem::new("Export hotkeys…").on_select_tx(|s: &mut State, tx| {
            s.palette.more = false;
            export(s, tx);
        }))
        .trigger(trigger).open(s.palette.more).on_close(|s: &mut State| s.palette.more = false).build(k, layer)
}

fn prompt(e: &Editor, t: &crate::theme::Theme) -> El {
    let c = &t.c;
    let ((at, alternate), current) = match e.capture {
        Some((at, alternate)) => ((at, alternate), e.columns(at)[if alternate { 2 } else { 1 }].clone()),
        None => return el(),
    };
    let name = e.columns(at)[0].clone();
    let pair = |k: &str, v: String| row().gap(8.0).child(text(k).font(ty::LABEL).color(c.ink_muted)).child(text(v).font(ty::LABEL_STRONG).color(c.ink));
    col().key(CAPTURE)
        .gap(8.0)
        .padding(12.0)
        .radius(radius::ROW)
        .fill(c.well)
        .border(0.5, c.accent)
        .focusable(true)
        .no_focus_ring()
        .role("group")
        .label(if alternate { "Set alternate hotkey" } else { "Set hotkey" })
        .on_key(|s: &mut State, ev, tx| {
            let Some(e) = editor(s) else { return false };
            let Some((at, alternate)) = e.capture else { return false };
            if matches!(ev.key, Key::Modifier { .. }) {
                return true;
            }
            e.capture = None;
            if let Some(key) = keycode_of(ev) {
                e.edit_item(at, key, alternate);
            }
            tx.focus("hotkey-filter", false);
            true
        })
        .child(text("Press a new hotkey, or press Esc to cancel\u{2026}").font(ty::BODY).color(c.ink))
        .child(row().gap(24.0).child(pair("Command:", name)).child(pair("Current key:", current)))
        .child(row().child(button("hk-reset-key", "Clear assigned hotkey", false, &t.kit).on_press_tx(|s: &mut State, tx| {
            if let Some(e) = editor(s)
                && let Some((at, alternate)) = e.capture.take()
            {
                e.edit_item(at, 0, alternate);
            }
            tx.focus("hotkey-filter", false);
        })))
}

fn conflict(e: &Editor, t: &crate::theme::Theme) -> Option<El> {
    let c = &t.c;
    let conflict = e.conflict.as_ref()?;
    Some(
        row().key("hotkey-conflict")
            .w_full()
            .min_w(0.0)
            .gap(12.0)
            .padding(12.0)
            .items_center()
            .radius(radius::ROW)
            .fill(c.well)
            .border(0.5, c.warning)
            .role("alert")
            .label("Hotkey conflict")
            .child(text(conflict.message.clone()).font(ty::LABEL).color(c.ink).wrap().grow(1.0).shrink().min_w(0.0))
            .child(button("hk-conflict-no", "Keep the old binding", false, &t.kit).on_press(|s: &mut State| {
                if let Some(e) = editor(s) {
                    e.reject_conflict();
                }
            }))
            .child(button("hk-conflict-yes", "Keep both bindings", false, &t.kit).on_press(|s: &mut State| {
                if let Some(e) = editor(s) {
                    e.accept_conflict();
                }
            })),
    )
}

pub(crate) fn actions() -> Vec<Action> {
    let reset = |defaults: bool| {
        move |s: &mut State, _: &mut Tx| {
            if let Some(e) = editor(s) {
                e.reset_all(defaults);
            }
        }
    };
    vec![
        Action::new("hk-undo-all", "Undo Changes", reset(false)),
        Action::new("hk-reset-all", "Restore Defaults", reset(true)),
    ]
}

pub(crate) fn legend(e: &Editor) -> String {
    e.notice.clone().unwrap_or_else(|| "* changed from default".to_owned())
}

fn footer(e: &Editor) -> Footer {
    Footer::Actions {
        summary: Some(legend(e)),
        error: false,
        extra: actions(),
        cancel: Some(("Cancel", |s: &mut State| {
            s.palette.hotkeys = None;
            s.ui.palette_open = false;
        })),
        primary: Primary::Ready { key: "hk-save".to_owned(), label: "Save".to_owned(), press: save },
    }
}

fn escape(s: &mut State, ev: &rune::KeyEvent, tx: &mut Tx) -> bool {
    match ev.key {
        Key::Escape if current(s).is_some_and(|e| e.capture.is_some() || e.conflict.is_some()) => {
            if let Some(e) = editor(s) {
                e.capture = None;
                e.conflict = None;
            }
            tx.focus("hotkey-filter", false);
            true
        }
        _ => false,
    }
}

pub fn page(s: &State, e: &Editor, layer: &mut Vec<El>) -> El {
    let t = &s.theme;
    col().key("hotkeys-page")
        .w_full()
        .gap(crate::theme::step::S1H)
        .on_key(escape)
        .child(row().px(space::DIALOG_PAD).gap(8.0).items_center().child(text("Shortcut set").font(ty::LABEL).color(t.c.ink_muted).grow(1.0)).child(sets(e.set.as_ref().map_or(s.keymap.preset, |set| set.preset), &t.c)))
        .child(filter(s, e, layer))
        .child(columns_head(&t.c))
        .child(col().h(PAGE_LIST_H).child(list(e, &t.c)))
        .children((e.capture.is_some()).then(|| prompt(e, t)).or_else(|| conflict(e, t)))
}

pub fn view(s: &State, e: &Editor, window: [f32; 2]) -> El {
    let c = &s.theme.c;
    let preset_note = match s.keymap.preset {
        Preset::KiCad => "KiCad's hotkeys, kept in KiCad's user.hotkeys. The KiCad keys preset uses them.",
        Preset::Kelvin => "KiCad's hotkeys, kept in KiCad's user.hotkeys. They apply when the KiCad keys preset is on.",
        Preset::Altium | Preset::Eagle => "Your own changes stay on top. A comma means one key, then the next.",
    };
    let mut layer = Vec::new();
    let middle = e.capture.is_some().then(|| prompt(e, &s.theme)).or_else(|| conflict(e, &s.theme));
    let content = col().key("hotkeys")
        .w_full()
        .h_full()
        .child(row().px(space::DIALOG_PAD).py(8.0).gap(8.0).items_center().child(text(preset_note).font(ty::LABEL).color(c.ink_muted).grow(1.0).min_w(0.0)).child(sets(s.keymap.preset, c)).child(differs_chip(s, c)))
        .child(filter(s, e, &mut layer))
        .children(e.differs.then_some(differs_note(s, c)))
        .child(if e.differs { differs_head(c) } else { columns_head(c) }.mt(crate::theme::step::S1H))
        .child(if e.differs { differs_list(s, e) } else { list(e, c) })
        .children(middle.map(|content| el().px(space::DIALOG_PAD).py(space::ROW_PAD).child(content)));
    let spec = Spec {
        key: "palette",
        scrim: "palette-scrim",
        content: "hotkey-dialog",
        role: "dialog",
        title: "Hotkey List".to_owned(),
        subject: None,
        width: Width::Wide { ideal: WIDTH, max: MAX_WIDTH },
        height_hint: Some(HEIGHT),
        top: None,
        click_outside: true,
        close: Some(super::dismiss),
    };
    dialog(s, window, spec, Body::Fill(content), footer(e)).children(layer).on_key(escape)
}

pub fn scene(s: &mut State) {
    open(s);
    if let Some(e) = editor(s) {
        e.filter = TextEdit::new("zoom");
        e.update_shown_items();
        e.selected = e.shown.iter().find_map(|l| if let Line::Hotkey(i, j) = l { Some((*i, *j)) } else { None });
    }
}

pub fn scene_conflict(s: &mut State) {
    scene(s);
    if let Some(e) = editor(s)
        && let Some(at) = e.selected
    {
        e.edit_item(at, kelvin_engine::action::hotkeys_basic::MD_CTRL + 'S' as i32, false);
    }
}

pub fn scene_capture(s: &mut State) {
    scene(s);
    if let Some(e) = editor(s) {
        e.capture = e.selected.map(|at| (at, false));
    }
}

pub fn scene_differs(s: &mut State) {
    open_differs(s);
}

pub fn scene_changed(s: &mut State) {
    scene(s);
    if let Some(e) = editor(s)
        && let Some(at) = e.selected
    {
        e.edit_item(at, kelvin_engine::action::hotkeys_basic::key_code_from_key_name("Shift+F9"), false);
    }
}
