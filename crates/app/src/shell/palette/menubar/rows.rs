// Port of KiCad 10.0.8 pcbnew/menubar_pcb_editor.cpp, pcbnew/menubar_footprint_editor.cpp, eeschema/menubar.cpp and eeschema/symbol_editor/menubar_symbol_editor.cpp, with EDA_BASE_FRAME::AddStandardHelpMenu.

use super::*;

pub(super) fn item_row(s: &State, label: String, target: Target, checked: Option<bool>) -> Row {
    let keys = match target {
        Target::Command(action) => s.keymap.caps(action),
        Target::Menu(name) if s.keymap.preset == Preset::KiCad => kicad_caps(name),
        _ => Vec::new(),
    };
    Row::Item { label, keys, disabled: disabled(s, &target), pick: Pick::Run(target), checked }
}

pub(super) fn menu_rows(s: &State, items: &'static [Item]) -> Vec<Row> {
    let mut rows = Vec::new();
    for item in items {
        match *item {
            Sep if !matches!(rows.last(), None | Some(Row::Separator)) => rows.push(Row::Separator),
            Sep => {}
            S(title, sub) => {
                let sub = menu_rows(s, sub);
                if !sub.is_empty() {
                    rows.push(Row::Submenu { title, rows: sub });
                }
            }
            Language => rows.push(language_rows(s)),
            Layouts => rows.extend(super::super::super::layouts::submenu(s)),
            Plugins => {
                for (entry, _) in crate::shell::plugin_runner::ordered(&s.plugins.entries, &s.ui.pcbnew.action_plugins) {
                    rows.push(item_row(s, entry.name, Target::Plugin(entry.index), None));
                }
            }
            ViewAsPng => rows.push(item_row(s, s.tr("View as PNG...").to_owned(), Target::Command(Action::FootprintExportView), None)),
            _ => {
                let Some((name, label)) = label_of(item) else { continue };
                if !shown(s, name) {
                    continue;
                }
                let target = target_of(s, name).unwrap_or(Target::Menu(name));
                let checked = match target {
                    Target::Command(action) if CHECKS.contains(&name) => checked(s, action),
                    Target::Command(action) => split::paired(s, action),
                    _ => None,
                };
                rows.push(item_row(s, s.tr(label).to_owned(), target, checked));
            }
        }
    }
    if rows.last() == Some(&Row::Separator) {
        rows.pop();
    }
    rows
}

fn picks_of(rows: &[Row], out: &mut Vec<Pick>) {
    for row in rows {
        match row {
            Row::Item { pick, .. } => out.push(pick.clone()),
            Row::Submenu { rows, .. } => picks_of(rows, out),
            Row::Separator | Row::Project(_) | Row::Heading(_) => {}
        }
    }
}

pub fn bar_rows(s: &State) -> Vec<Row> {
    let mut rows: Vec<Row> = crate::shell::plan::in_the_view_menu(s, bar(s).iter().map(|menu| Row::Submenu { title: menu.0, rows: menu_rows(s, menu.1) }).filter(|row| !matches!(row, Row::Submenu { rows, .. } if rows.is_empty())).collect());
    let mut elsewhere = Vec::new();
    picks_of(&rows, &mut elsewhere);
    let selection = super::super::menu::selection_rows(s, &elsewhere);
    if !selection.is_empty() {
        let edit = rows.iter().position(|row| matches!(row, Row::Submenu { title: "Edit", .. })).map_or(rows.len(), |at| at + 1);
        rows.insert(edit, Row::Submenu { title: super::super::menu::SELECTION_MENU, rows: selection });
    }
    rows
}
