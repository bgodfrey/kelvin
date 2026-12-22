use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use super::*;

fn collect_paths(s: &State, path: &str, items: &'static [Item], out: &mut HashMap<Action, String>) {
    for item in items {
        match item {
            S(title, sub) => collect_paths(s, &format!("{path}{}{STEP}", s.tr(title)), sub, out),
            ViewAsPng => {
                out.entry(Action::FootprintExportView).or_insert_with(|| format!("{path}{}", s.tr("View as PNG...")));
            }
            _ => {
                let Some((name, label)) = label_of(item) else { continue };
                if name.is_empty() {
                    continue;
                }
                if let Some(Target::Command(action)) = target_of(s, name) {
                    out.entry(action).or_insert_with(|| format!("{path}{}", crate::shell::chrome::ellipsis(s.tr(label))));
                }
            }
        }
    }
}

thread_local! {
    static PATHS: RefCell<Option<(View, String, Rc<HashMap<Action, String>>)>> = const { RefCell::new(None) };
}

pub(in crate::shell::palette) fn path_of(s: &State, action: Action) -> Option<String> {
    let view = s.ui.view;
    let stamp = s.tr("Help").to_owned();
    PATHS.with_borrow_mut(|cell| {
        let stale = cell.as_ref().is_none_or(|(cached_view, cached_stamp, _)| *cached_view != view || *cached_stamp != stamp);
        if stale {
            let mut paths = HashMap::new();
            for menu in bar(s) {
                collect_paths(s, &format!("{}{STEP}", s.tr(menu.0)), menu.1, &mut paths);
            }
            *cell = Some((view, stamp, Rc::new(paths)));
        }
        cell.as_ref().and_then(|(_, _, paths)| paths.get(&action).cloned())
    })
}

#[cfg(test)]
pub(crate) fn bar_picks(s: &State) -> Vec<Pick> {
    fn walk_rows(rows: &[Row], out: &mut Vec<Pick>) {
        for row in rows {
            match row {
                Row::Item { pick, .. } => out.push(pick.clone()),
                Row::Submenu { rows, .. } => walk_rows(rows, out),
                Row::Separator | Row::Project(_) | Row::Heading(_) => {}
            }
        }
    }
    let mut out = Vec::new();
    walk_rows(&bar_rows(s), &mut out);
    out
}
