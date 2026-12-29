mod title;

pub use title::{PaperPick, TitleDraft, TitleText};

use std::path::Path;

use kelvin_engine::drawing_sheet::{PageInfo, PageSizeType, TitleBlock};
use kelvin_engine::pcb::layer::Lset;
use rune::{Cursor, El, Key, col, edit_access, el, icon, row, text, text_input};

use super::super::chrome::{self, Cut, FieldState, choice_mark, face, field_state, group_label, panel, scrolled};
use super::super::keymap::Action;
use super::super::layers_panel::Tab;
use super::super::lens::Lens;
use super::super::model::{length, length_text};
use super::super::{State, View, dock, icons, parts};
use super::{HEAD_H, NAME_WIDTH, empty, members, plain};
use crate::theme::{radius, space, step, text as ty};

const STACKUP_HELP: &str = "Open the physical stackup in Board Setup.";

fn line(s: &State, label: &str, value: &str) -> El {
    let c = &s.theme.c;
    let name = Cut::Tail.text(s.tr(label)).font(ty::LABEL).color(c.ink_muted).w(NAME_WIDTH).max_lines(1);
    parts::field_row(name, el().grow(1.0).min_w(0.0).child(plain(value, c.read_only_ink)), false)
        .key(format!("document-{label}")).min_h(space::ROW_H).px(space::ROW_PAD).gap(space::ROW_PAD)
}

fn open(s: &State, key: &'static str, label: &'static str, action: Action) -> El {
    chrome::button(&s.theme.kit, key, label, chrome::Weight::Secondary).grow(1.0).on_press(move |s: &mut State| s.run(action))
}

fn counts<const N: usize>(s: &State, rows: [(&'static str, usize); N]) -> impl Iterator<Item = El> {
    rows.into_iter().map(|(label, count)| line(s, label, &count.to_string()))
}

fn link(s: &State, label: &'static str, value: &str, help: &'static str, press: impl Fn(&mut State) + 'static) -> El {
    let c = &s.theme.c;
    line(s, label, value)
        .child(icon(&icons::FORWARD, 14.0).color(c.ink_muted).a11y_hidden())
        .radius(radius::ROW)
        .hover(c.hover)
        .press(c.pressed)
        .cursor(Cursor::Pointer)
        .focusable(true)
        .role("button")
        .label(format!("{label}: {value}"))
        .help(help)
        .on_press(press)
}

fn title_input(s: &State, draft: &TitleDraft, label: &str) -> El {
    let c = &s.theme.c;
    text_input(&draft.text, ty::LABEL)
        .color(c.ink)
        .key(draft.property.input_key())
        .label(label.to_owned())
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .caret(c.accent, c.text_selection)
        .on_edit(edit_access(|s: &mut State| match s.title_draft.as_mut() {
            Some(draft) => &mut draft.text,
            None => &mut s.net_filter,
        }))
        .on_input_change(|s: &mut State, _| {
            if let Some(draft) = s.title_draft.as_mut() {
                draft.error = None;
            }
        })
        .on_input_key(|s: &mut State, ev, tx| {
            let Some(cell) = s.title_draft.as_ref().map(|draft| draft.property.cell_key()) else { return false };
            match ev.key {
                Key::Enter => {
                    tx.instant();
                    if s.commit_title_text() {
                        tx.focus_when_shown(cell, false);
                    }
                }
                Key::Tab => s.step_title_text(if ev.mods.shift { -1 } else { 1 }, tx),
                Key::Escape => {
                    s.title_draft = None;
                    tx.focus_when_shown(cell, false);
                }
                _ => return false,
            }
            true
        })
}

fn field(s: &State, label: &str, cell: El) -> El {
    let name = Cut::Tail.text(s.tr(label)).font(ty::LABEL).color(s.theme.c.ink_muted).w(NAME_WIDTH).max_lines(1);
    parts::field_row(name, cell.h(space::FIELD_H).px(space::ROW_PAD).gap(step::S1).items_center().radius(radius::ROW).grow(1.0).min_w(0.0), false)
        .min_h(space::ROW_H).px(space::ROW_PAD).gap(space::ROW_PAD)
}

fn title_line(s: &State, title: &TitleBlock, property: TitleText) -> El {
    let c = &s.theme.c;
    let label = s.tr(property.label());
    if let Some(draft) = s.shown_title_draft().filter(|draft| draft.property == property) {
        let cell = row().fill(c.well).border(1.0, if draft.error.is_some() { c.error } else { c.accent }).child(title_input(s, draft, label));
        let message = draft.error.clone().map(|error| text(error).font(ty::LABEL).color(c.error).wrap().px(space::ROW_PAD).pb(step::S1));
        return col().child(field(s, label, cell)).children(message);
    }
    let value = property.of(title);
    let shown = if value.is_empty() { text("(none)").font(ty::LABEL).color(c.ink_muted) } else { plain(value, c.ink) };
    let cell = field_state(row().key(property.cell_key()), c, FieldState::Editable)
        .cursor(Cursor::Text)
        .press(c.pressed)
        .focusable(true)
        .role("button")
        .label(format!("{label}: {value}"))
        .on_press_tx(move |s: &mut State, tx| s.begin_title_text(property, tx))
        .child(el().grow(1.0).min_w(0.0).child(shown));
    field(s, label, cell)
}

fn paper_line(s: &State, page: &PageInfo) -> El {
    let (c, units) = (&s.theme.c, s.doc.cursor.units);
    let nm = |mils: f64| (mils * 25_400.0).round() as i64;
    let paper = match page.page_type {
        PageSizeType::User => format!("{} \u{d7} {}", length(nm(page.width_mils), units).0, length_text(nm(page.height_mils), units)),
        standard => format!("{} {}", standard.name(), if page.portrait { "portrait" } else { "landscape" }),
    };
    let held = page.clone();
    let cell = field_state(row().key(title::PAPER), c, FieldState::Editable)
        .cursor(Cursor::Pointer)
        .press(c.pressed)
        .focusable(true)
        .role("button")
        .label(format!("Paper: {paper}"))
        .on_press(move |s: &mut State| title::paper_menu(s, &held))
        .child(el().grow(1.0).min_w(0.0).child(plain(&paper, c.ink)))
        .child(choice_mark(c, false));
    field(s, "Paper", cell)
}

fn title_block(s: &State, title: &TitleBlock, page: &PageInfo) -> El {
    col().key("document-title-block")
        .child(group_label(&s.theme.c, s.tr("Title block")))
        .children(TitleText::ALL.map(|property| title_line(s, title, property)))
        .child(paper_line(s, page))
}

fn board_stackup(s: &mut State) {
    s.run(Action::BoardSetup);
    if let Some(dialog) = s.setup.as_mut() {
        dialog.current = dialog.page_index("Physical Stackup");
    }
}

fn show_nets(s: &mut State) {
    s.appearance.tab = Tab::Nets;
    dock::set_open(s, dock::Side::Left, true, dock::via_of(s));
}

fn page(s: &State, name: &str, kind: &'static str, rows: El, actions: [El; 2]) -> El {
    let c = &s.theme.c;
    let heading = row().key("document-head").h(HEAD_H).px(space::DIALOG_PAD).gap(step::S2).items_center()
        .child(Cut::Middle.text(name.to_owned()).font(ty::BODY_STRONG).color(c.ink).min_w(0.0).shrink())
        .child(text(s.tr(kind).to_owned()).font(ty::LABEL).color(c.ink_muted));
    let actions = row().px(space::ROW_PAD).py(space::ROW_PAD).gap(step::S1H).children(actions);
    panel(c).key("inspector").w_full().grow(1.0).min_h(0.0)
        .child(face(col().h_full().min_h(0.0), "inspector-face").child(heading).child(scrolled(rows.w_full().px(space::ROW_PAD)).grow(1.0).min_h(0.0)).child(actions))
}

fn board(s: &State) -> Option<El> {
    let board = s.doc_board.as_deref()?;
    let (facts, unrouted) = s.pcb.as_deref().map(|pcb| (pcb.facts, pcb.edges.len())).or(s.board_facts)?;
    let units = s.doc.cursor.units;
    let name = Path::new(&board.file_name).file_stem().map_or_else(|| s.doc.project.clone(), |stem| stem.to_string_lossy().into_owned());
    let size = facts.size.map_or_else(|| "No board outline".to_owned(), |size| format!("{} \u{d7} {}", length(size.x.into(), units).0, length_text(size.y.into(), units)));
    let footprints = match facts.back {
        0 => facts.front.to_string(),
        back => format!("{} ({} front, {back} back)", facts.front + back, facts.front),
    };
    let unrouted = match unrouted {
        _ if s.connecting.is_some() || s.pcb.is_none() => line(s, "Unrouted", "\u{2026}"),
        0 => line(s, "Unrouted", "0").help("Every connection has its track."),
        count => link(s, "Unrouted", &count.to_string(), "Focus the nets that have a connection without a track. Press again to see the whole board.", |s| s.run(Action::Focus(Lens::UnroutedNets))),
    };
    let layers = board.enabled_layers.and(Lset::all_cu()).cu_stack().len();
    let rows = col()
        .child(line(s, "Size", &size))
        .child(link(s, "Thickness", &length_text(board.design.board_thickness.into(), units), STACKUP_HELP, board_stackup))
        .child(link(s, "Copper", &format!("{layers} {}", if layers == 1 { "layer" } else { "layers" }), STACKUP_HELP, board_stackup))
        .child(title_block(s, &board.title_block, &board.page))
        .child(group_label(&s.theme.c, s.tr("Contents")))
        .child(line(s, "Footprints", &footprints))
        .children(counts(s, [("Pads", facts.pads), ("Tracks", facts.tracks), ("Vias", facts.vias)]))
        .child(link(s, "Zones", &facts.zones.to_string(), "Open the zone manager.", |s| s.run(Action::ZoneManager)))
        .child(link(s, "Nets", &facts.nets.to_string(), "Show the nets in the sidebar.", show_nets))
        .child(unrouted);
    Some(page(s, &name, "Board", rows, [open(s, "board-setup", "Board Setup...", Action::BoardSetup), open(s, "board-statistics", "Statistics...", Action::BoardStatistics)]))
}

fn sheet(s: &State) -> Option<El> {
    let sheets = s.sheets.as_ref()?;
    let (entry, facts) = (sheets.entries.get(sheets.current)?, sheets.facts.get(sheets.current)?);
    let label = |title| group_label(&s.theme.c, s.tr(title));
    let file = facts.file.file_name().map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    let whole = sheets.entries.len() > 1;
    let symbols = |count: usize| link(s, "Symbols", &count.to_string(), "Open the table of symbol fields. Power symbols are not counted.", |s| s.run(Action::SymbolFieldsTable));
    let here = if whole { line(s, "Symbols", &facts.symbols.to_string()) } else { symbols(facts.symbols) };
    let rows = col()
        .child(line(s, "File", &file))
        .child(line(s, "Page", &entry.page))
        .child(title_block(s, &facts.title_block, &facts.page))
        .child(label("Contents"))
        .child(here)
        .children(counts(s, [("Wires", facts.wires), ("Buses", facts.buses), ("Labels", facts.labels), ("No connects", facts.no_connects), ("Subsheets", facts.subsheets)]))
        .children(whole.then(|| {
            col().key("document-whole").child(label("Whole schematic")).child(line(s, "Sheets", &sheets.entries.len().to_string())).child(symbols(sheets.facts.iter().map(|sheet| sheet.symbols).sum()))
        }));
    Some(page(s, &entry.name, "Sheet", rows, [open(s, "schematic-setup", "Schematic Setup...", Action::SchematicSetup), open(s, "page-settings", "Page Settings...", Action::PageSettings)]))
}

pub fn document(s: &State) -> El {
    let nothing_else_to_show = s.shown_selection().is_empty() && members::group(s).is_none() && s.vertex_pane.is_none();
    let shown = match s.ui.view {
        View::Board if nothing_else_to_show => board(s),
        View::Schematic if nothing_else_to_show => sheet(s),
        _ => None,
    };
    shown.unwrap_or_else(|| empty(s))
}
