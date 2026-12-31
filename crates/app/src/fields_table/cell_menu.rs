// Port of KiCad 10.0.8 common/grid_tricks.cpp (showPopupMenu, doPopupSelection) and eeschema/dialogs/dialog_symbol_fields_table.cpp (FIELDS_EDITOR_GRID_TRICKS::showPopupMenu): the menu of a cell of the table.

use rune::Tx;

use super::{CellTool, Place, table};
use crate::shell::chrome::ellipsis;
use crate::shell::keymap::Action;
use crate::shell::palette::menu::{Menu, Pick, Row};
use crate::shell::{State, View};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellPick {
    Edit,
    Cut,
    Copy,
    Paste,
    Clear,
    Tool,
    Expand(bool),
    Locate,
    HideColumn,
}

fn item(label: &str, keys: Vec<String>, off: Option<&'static str>, pick: CellPick) -> Row {
    Row::Item { label: ellipsis(label), keys, pick: Pick::Cell(pick), disabled: off, checked: None }
}

impl State {
    pub fn fields_table_cell_menu(&mut self, row: usize, column: usize, at: [f32; 2], tx: &mut Tx) {
        self.fields_table_commit(super::Step::Stay, tx);
        let t = table(self);
        if t.cell.is_some() {
            return;
        }
        if !t.in_range(row, column) {
            self.fields_table_activate(row, column, tx);
        }
        let t = self.fields_table.as_ref().expect("the fields table is open");
        let (rows, columns) = t.range();
        let one = rows.start() == rows.end() && columns.len() == 1;
        let fixed = (!t.range_editable()).then_some("These cells cannot be changed here.");
        let place = t.rows[row].place;
        let name = self.heading_in("Hide Column %s", &t.columns[column]);
        let tool = t.tool_at(row, column).filter(|_| one);
        let caps = |action: Action| self.keymap.caps(action);
        let s = &*self;
        let mut menu = Vec::new();
        if one {
            menu.push(item(s.tr("Edit"), Vec::new(), fixed, CellPick::Edit));
        }
        match tool {
            Some(CellTool::Footprint) => menu.push(item(s.tr("Choose Footprint..."), Vec::new(), None, CellPick::Tool)),
            Some(CellTool::Document) => menu.push(item(s.tr("Open Document"), Vec::new(), None, CellPick::Tool)),
            None => {}
        }
        if !menu.is_empty() {
            menu.push(Row::Separator);
        }
        menu.push(item(s.tr("Cut"), caps(Action::Cut), fixed, CellPick::Cut));
        menu.push(item(s.tr("Copy"), caps(Action::Copy), None, CellPick::Copy));
        menu.push(item(s.tr("Paste"), caps(Action::Paste), fixed, CellPick::Paste));
        menu.push(item(s.tr("Clear"), caps(Action::Delete), fixed, CellPick::Clear));
        menu.push(Row::Separator);
        match place {
            Place::Collapsed => menu.push(item(s.tr("Expand Group"), Vec::new(), None, CellPick::Expand(true))),
            Place::Expanded => menu.push(item(s.tr("Collapse Group"), Vec::new(), None, CellPick::Expand(false))),
            Place::Single | Place::Child => {}
        }
        menu.push(item(s.tr(if s.ui.view == View::Board { "Show on Board" } else { "Show in Schematic" }), Vec::new(), None, CellPick::Locate));
        menu.push(item(&s.tr_with("Hide Column %s", &[name]), Vec::new(), None, CellPick::HideColumn));
        self.palette.menu = Some(Menu { at, rows: menu, open: None, open_sub: None, clear: None, anchor: None });
    }

    pub fn fields_table_cell_pick(&mut self, pick: CellPick, tx: &mut Tx) {
        let Some(t) = self.fields_table.as_ref() else { return };
        let (row, column) = t.active;
        match pick {
            CellPick::Edit => self.fields_table_enter(tx),
            CellPick::Cut => self.fields_table_copy(true, tx),
            CellPick::Copy => self.fields_table_copy(false, tx),
            CellPick::Paste => tx.read_clipboard(|s: &mut State, content, _| s.fields_table_paste_content(content)),
            CellPick::Clear => self.fields_table_clear(),
            CellPick::Tool => self.fields_table_cell_tool(),
            CellPick::Expand(open) => self.fields_table_expand(row, open),
            CellPick::Locate => self.fields_table_locate(),
            CellPick::HideColumn => self.fields_table_toggle(column, false),
        }
    }
}
