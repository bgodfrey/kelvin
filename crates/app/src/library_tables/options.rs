// Port of KiCad 10.0.8 common/dialogs/dialog_plugin_options.cpp (the grid of option names and values, the list of option choices and Append Selected Option) with PCB_IO::GetLibraryOptions and SCH_IO_CADSTAR_ARCHIVE::GetLibraryOptions (the choices).

use std::collections::BTreeMap;

use kelvin_engine::library::TABLE_ROW_TYPE;
use kelvin_engine::project::library_table::{format_options, parse_options};
use rune::{Cursor, El, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, TextInput};

use super::{FORMAT, LibraryTables, NICKNAME, OPTIONS, TableKind, URI, panel};
use crate::shell::State;
use crate::shell::chrome::group_label;
use crate::theme::{Colors, motion, radius, space, text as ty};

type Choice = (&'static str, &'static str);

const FOOTPRINT_CHOICES: [Choice; 6] = [
    ("debug_level", "Enable debug logging for Footprint*() functions in this PCB_IO."),
    ("enable_transaction_logging", "Enable transaction logging. The mere presence of this option turns on the logging, no need to set a Value."),
    ("password", "Password for login to some special library server."),
    ("python_footprint_plugin", "Enter the python module which implements the PCB_IO::Footprint*() functions."),
    ("read_filter_regex", "Regular expression footprint name filter."),
    ("username", "User name for login to some special library server."),
];

const CADSTAR_CHOICES: [Choice; 2] = [
    ("csa", "Path to the CADSTAR schematic archive (*.csa) file related to this CADSTAR parts library. If none specified it is assumed to be 'symbol.csa' in the same folder."),
    ("fplib", "Name of the footprint library related to the symbols in this library. You should create a separate entry for the CADSTAR PCB Archive (*.cpa) file in the footprint library tables. If none specified, 'cadstarpcblib' is assumed."),
];

const INITIAL_HELP: &str = "Select an option to edit its value.";
const ROW_H: f32 = 36.0;
const SECTION_H: f32 = 248.0;

fn human_label(key: &str) -> String {
    match key {
        "csa" => "CSA archive file".to_owned(),
        "fplib" => "Footprint library".to_owned(),
        _ => {
            let mut words = key.split('_');
            let first = words.next().unwrap_or_default();
            let mut label = first.chars().next().map_or_else(String::new, |head| head.to_uppercase().collect::<String>() + &first[head.len_utf8()..]);
            for word in words {
                label.push(' ');
                label.push_str(word);
            }
            label
        }
    }
}

pub struct Options {
    pub row: usize,
    pub nickname: String,
    pub rows: Vec<[rune::TextEdit; 2]>,
    pub selected: Option<usize>,
    pub choices: &'static [Choice],
    pub choice: Option<usize>,
}

fn choices_of(kind: TableKind, format: &str) -> &'static [Choice] {
    match kind {
        TableKind::Footprint => &FOOTPRINT_CHOICES,
        TableKind::Symbol if format == "CADSTAR Schematic Archive" => &CADSTAR_CHOICES,
        TableKind::Symbol | TableKind::DesignBlock => &[],
    }
}

pub fn option_edit(s: &mut State, row: usize, column: usize) -> &mut rune::TextEdit {
    &mut panel(s).options.as_mut().expect("the options are open").rows[row][column]
}

impl State {
    pub fn library_tables_edit_options(&mut self) {
        let database = {
            let tables = panel(self);
            let selected = tables.selected.and_then(|row| tables.side()?.entries.get(row));
            selected.filter(|entry| tables.kind == TableKind::Symbol && entry.cells[FORMAT].text.trim() == "Database").map(|entry| {
                let table_dir = tables.side().and_then(|side| side.path.as_deref()?.parent()).unwrap_or(std::path::Path::new("")).to_owned();
                (entry.cells[URI].text.trim().to_owned(), table_dir)
            })
        };
        if let Some((uri, table_dir)) = database {
            let path = kelvin_engine::project::library_table::resolve_uri(&uri, &super::environment(self), &table_dir);
            self.open_database_settings(&path);
            return;
        }
        let tables = panel(self);
        flush(tables);
        let row = tables.selected.filter(|row| tables.side().is_some_and(|side| *row < side.entries.len()));
        let Some(row) = row else { return };
        load_at(tables, row);
    }

    pub fn options_choose(&mut self, choice: usize) {
        let Some(options) = panel(self).options.as_mut() else { return };
        let Some(&(name, _)) = options.choices.get(choice) else { return };
        options.choice = Some(choice);
        let at = options.rows.iter().position(|cells| cells[0].text.trim() == name).unwrap_or_else(|| {
            options.rows.push([rune::TextEdit::new(name), rune::TextEdit::new("")]);
            options.rows.len() - 1
        });
        options.selected = Some(at);
    }

    pub fn options_select(&mut self, row: usize) {
        if let Some(options) = panel(self).options.as_mut() {
            options.selected = Some(row);
            options.choice = options.choices.iter().position(|(name, _)| *name == options.rows[row][0].text.trim());
        }
    }

    pub fn options_add_row(&mut self) {
        if let Some(options) = panel(self).options.as_mut() {
            options.choice = None;
            options.rows.push([rune::TextEdit::new(""), rune::TextEdit::new("")]);
            options.selected = Some(options.rows.len() - 1);
        }
    }

    pub fn options_delete(&mut self) {
        let Some(options) = panel(self).options.as_mut() else { return };
        let Some(row) = options.selected.filter(|row| *row < options.rows.len()) else { return };
        options.rows.remove(row);
        options.choice = None;
        options.selected = (!options.rows.is_empty()).then(|| row.min(options.rows.len() - 1));
    }

    pub fn options_cancel(&mut self) {
        panel(self).options = None;
    }

}

pub fn flush(tables: &mut LibraryTables) {
    let Some(options) = tables.options.take() else { return };
    let mut properties = BTreeMap::new();
    for cells in &options.rows {
        let name = cells[0].text.trim();
        if !name.is_empty() {
            properties.insert(name.to_owned(), cells[1].text.trim().to_owned());
        }
    }
    let tab = tables.tab;
    if let Some(entry) = tables.sides[tab].as_mut().and_then(|side| side.entries.get_mut(options.row)) {
        let result = format_options(&properties);
        if entry.cells[OPTIONS].text != result {
            entry.cells[OPTIONS] = rune::TextEdit::new(result);
        }
    }
}

fn load_at(tables: &mut LibraryTables, row: usize) {
    let Some(entry) = tables.side().and_then(|side| side.entries.get(row)) else { return };
    let format = entry.cells[FORMAT].text.trim();
    if format == TABLE_ROW_TYPE {
        return;
    }
    let rows = parse_options(&entry.cells[OPTIONS].text).into_iter().map(|(name, value)| [rune::TextEdit::new(name), rune::TextEdit::new(value)]).collect();
    let choices = choices_of(tables.kind, &format);
    tables.options = Some(Options { row, nickname: entry.cells[NICKNAME].text.trim().to_owned(), rows, selected: None, choices, choice: None });
}

pub fn reload_selected(tables: &mut LibraryTables) {
    let Some(row) = tables.selected else { return };
    load_at(tables, row);
}

fn tool(p: &LibraryTables, key: &'static str, title: &'static str, enabled: bool, press: fn(&mut State)) -> El {
    Button::new(title).variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).disabled(!enabled).on_press(press).build(&p.kit).key(key)
}

fn choice_row(c: &Colors, options: &Options, index: usize) -> El {
    let on = options.choice == Some(index);
    let (key, _) = options.choices[index];
    let label = human_label(key);
    row().key(format!("options-choice-{index}"))
        .min_h(36.0)
        .px(10.0)
        .py(4.0)
        .items_center()
        .radius(radius::ROW)
        .fill(if on { c.accent_wash } else { rune::Color::TRANSPARENT })
        .hover(c.hover).press(c.pressed)
        .cursor(Cursor::Pointer)
        .focusable(true)
        .role("option")
        .checked(on)
        .label(format!("{label} ({key})"))
        .motion(motion::FAST)
        .child(col().min_w(0.0).child(crate::shell::chrome::Cut::Tail.text(label).font(ty::LABEL).color(if on { c.ink } else { c.ink_muted })).child(crate::shell::chrome::Cut::Tail.text(key).font(ty::MONO).color(c.ink_muted)))
        .on_press(move |s: &mut State| s.options_choose(index))
}

fn choices_pane(c: &Colors, options: &Options) -> El {
    let help = options.choice.and_then(|choice| options.choices.get(choice)).map_or(INITIAL_HELP, |choice| choice.1);
    let list = col().gap(2.0).children((0..options.choices.len()).map(|index| choice_row(c, options, index)));
    col().w(300.0)
        .shrink()
        .gap(8.0)
        .child(group_label(c, "Option Choices"))
        .child(crate::shell::chrome::scrolled(list.grow(1.0).min_h(0.0)))
        .child(text(help).font(ty::LABEL).color(c.ink_muted).wrap())
}

fn cell(p: &LibraryTables, options: &Options, row_index: usize, column: usize) -> El {
    TextInput::new(&options.rows[row_index][column])
        .width(None)
        .label(if column == 0 { "Option" } else { "Value" })
        .text_style(ty::LABEL)
        .height(28.0)
        .on_edit(move |s: &mut State| option_edit(s, row_index, column))
        .on_change(move |s: &mut State, _| s.options_select(row_index))
        .build(&p.kit)
        .key(format!("options-cell-{row_index}-{column}"))
        .grow(1.0)
        .min_w(0.0)
}

fn grid_pane(p: &LibraryTables, c: &Colors, options: &Options) -> El {
    let head = row().h(24.0).px(4.0).gap(8.0).items_center().child(text("Option").font(ty::MICRO).color(c.ink_muted).w(200.0).shrink()).child(text("Value").font(ty::MICRO).color(c.ink_muted).grow(1.0));
    let lines = (0..options.rows.len()).map(|index| {
        let on = options.selected == Some(index);
        row().key(format!("options-row-{index}")).h(ROW_H).px(4.0).gap(8.0).items_center().fill(if on { c.accent_wash } else { rune::Color::TRANSPARENT }).child(el().w(200.0).shrink().child(cell(p, options, index, 0))).child(cell(p, options, index, 1))
    });
    let buttons = row().gap(8.0).child(tool(p, "options-add", "Add Row", true, |s| s.options_add_row())).child(tool(p, "options-delete", "Delete Row", options.selected.is_some(), |s| s.options_delete()));
    col().grow(1.0).min_w(0.0).gap(6.0).child(head).child(crate::shell::chrome::scrolled(col().grow(1.0).min_h(0.0)).children(lines)).child(buttons)
}

pub fn section(p: &LibraryTables, c: &Colors) -> El {
    let options = p.options.as_ref().expect("the options section is open");
    let close = crate::shell::chrome::icon_button(c, "options-close".to_owned(), &rune_kit::glyphs::CLOSE, space::ICON_BUTTON, false).label("Close options").help("Close options without keeping them").on_press(State::options_cancel);
    let head = row().h(space::HEADER_H).items_center().child(group_label(c, &format!("Options for Library '{}'", options.nickname))).child(rune::spacer()).child(close);
    col().key("library-options-section")
        .h(SECTION_H)
        .shrink()
        .border_sides([0.0, 0.5, 0.0, 0.0], c.rule)
        .px(16.0)
        .py(8.0)
        .child(head)
        .child(row().w_full().grow(1.0).min_h(0.0).gap(16.0).children((!options.choices.is_empty()).then(|| choices_pane(c, options))).child(grid_pane(p, c, options)))
}
