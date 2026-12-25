// Port of KiCad 10.0.8 common/lib_tree_model_adapter.cpp (UpdateSearchString: the rows of the tree under its filter).

use kelvin_engine::library::LibraryKind;
use rune::{El, Key, col, edit_access, text};

use super::FILTER;
use crate::library_tree::{self, Marks, Parts, Tree};
use crate::shell::keymap::Action;
use crate::shell::{List, State};
use crate::theme::{radius, space, text as ty};

static SYMBOLS: Tree = Tree {
    kind: LibraryKind::Symbol,
    prefix: "sym",
    noun: "symbol",
    list: List::Symbols,
    manage: Action::ManageSymbolLibraries,
    rows: |s| &s.symbol_editor.rows,
    line: tree_row,
    toggle: State::toggle_symbol_library,
    open: |s, lib_id| s.open_library_symbol(lib_id, false),
    file: |s, nickname, _| s.symbol_library_file(nickname),
    clear_filter: State::clear_symbol_filter,
};

fn tree_row(s: &State, at: usize) -> El {
    let editor = &s.symbol_editor;
    let marks = Marks { expanded: &editor.expanded, pinned: &editor.pinned, open: editor.open.as_deref() };
    library_tree::line(s, &SYMBOLS, at, marks, |nickname| editor.failed.iter().any(|(failed, _)| failed == nickname))
}

fn filter_field(s: &State) -> El {
    let c = &s.theme.c;
    let input = library_tree::filter_input(&s.symbol_editor.filter, FILTER, "Filter symbols", c)
        .on_edit(edit_access(|s: &mut State| &mut s.symbol_editor.filter))
        .on_input_change(|s: &mut State, _| s.symbol_filter_changed())
        .on_input_key(|s: &mut State, ev, tx| match ev.key {
            Key::Down | Key::Up => {
                s.step_symbol_cursor(if ev.key == Key::Down { 1 } else { -1 }, tx);
                true
            }
            Key::Enter => {
                tx.instant();
                s.activate_symbol_row();
                true
            }
            Key::PageDown | Key::PageUp => {
                s.step_symbol_unit(if ev.key == Key::PageDown { 1 } else { -1 });
                true
            }
            Key::Tab => {
                s.step_symbol_field(if ev.mods.shift { -1 } else { 1 }, tx);
                true
            }
            Key::Escape => s.clear_symbol_filter(),
            _ => false,
        });
    library_tree::filter_box(&SYMBOLS, input, c)
}

fn failure(s: &State) -> Option<El> {
    let c = &s.theme.c;
    let (nickname, cause) = s.symbol_editor.failed.last()?;
    Some(
        col().key("sym-failed")
            .mx(8.0)
            .px(12.0)
            .py(6.0)
            .gap(2.0)
            .radius(radius::ROW)
            .fill(c.well)
            .child(text(format!("{nickname} did not load")).font(ty::LABEL_STRONG).color(c.ink))
            .child(text(format!("{cause}. Fix its path in the symbol library table, then press its row to try again.")).font(ty::LABEL).color(c.ink).wrap()),
    )
}

pub fn panel(s: &State, room: f32) -> El {
    let editor = &s.symbol_editor;
    let notice = failure(s);
    let parts = Parts {
        title: "Symbol libraries",
        controls: Vec::new(),
        filter_text: &editor.filter.text,
        filter: filter_field(s),
        room: room - 2.0 * space::CONTROL - 16.0 - if notice.is_some() { 112.0 } else { 0.0 },
        notice,
        card: None,
        cursor: editor.keyed.then_some(editor.cursor),
    };
    library_tree::panel(s, &SYMBOLS, parts)
}
