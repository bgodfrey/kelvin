use super::{Menu, Pick, Row, Target, board_tools, flyout_rows, grid_rows, reason_for_action, zoom_rows};
use crate::shell::keymap::Action;
use crate::shell::{State, View, tools};

fn action_row(s: &State, action: Action, running: Option<Action>) -> Row {
    Row::Item { label: s.action_name(action), keys: s.keymap.caps(action), pick: Pick::Run(Target::Command(action)), disabled: reason_for_action(s, action), checked: running.map(|on| on == action) }
}

pub(in crate::shell) fn open(s: &mut State, anchor: &'static str, mut rows: Vec<Row>) {
    if s.palette.menu.as_ref().is_some_and(|menu| menu.anchor == Some(anchor)) {
        s.palette.menu = None;
        return;
    }
    while rows.last() == Some(&Row::Separator) {
        rows.pop();
    }
    s.palette.menu = (!rows.is_empty()).then_some(Menu { at: [0.0, 0.0], rows, open: None, open_sub: None, clear: None, anchor: Some(anchor) });
}

pub(in crate::shell) fn toggle_viewer(s: &mut State, anchor: &'static str, first: &[Action], groups: &[(&'static str, &[Action])]) {
    let item = |&action: &Action| {
        let mut row = action_row(s, action, None);
        if let Row::Item { checked, disabled, .. } = &mut row {
            *checked = s.viewer3d_checked(action);
            if matches!(action, Action::V3dCaptureStill | Action::V3dCaptureTurntable) && s.viewer3d.capturing() {
                *disabled = Some("A capture is running");
            }
        }
        row
    };
    let mut rows: Vec<_> = first.iter().map(item).collect();
    if !rows.is_empty() && !groups.is_empty() {
        rows.push(Row::Separator);
    }
    rows.extend(groups.iter().map(|&(title, actions)| Row::Submenu { title, rows: actions.iter().map(item).collect() }));
    open(s, anchor, rows);
}

pub(in crate::shell) fn toggle_tools(s: &mut State, anchor: &'static str, actions: &[Action], running: Option<Action>) {
    let running = running.filter(|on| actions.contains(on));
    let rows = actions.iter().map(|&action| action_row(s, action, running)).collect();
    open(s, anchor, rows);
}

pub(in crate::shell) fn toggle_more(s: &mut State, anchor: &'static str, hidden: &[Action], running: Option<Action>, groups: &[(&'static str, &[&'static str])], plugins: &[(usize, String)]) {
    let running = running.filter(|on| hidden.contains(on));
    let mut rows: Vec<Row> = hidden.iter().map(|&action| action_row(s, action, running)).collect();
    if !rows.is_empty() {
        rows.push(Row::Separator);
    }
    rows.extend(flyout_rows(s, groups));
    if !plugins.is_empty() {
        rows.push(Row::Separator);
        rows.extend(plugins.iter().map(|(index, name)| Row::Item { label: name.clone(), keys: Vec::new(), pick: Pick::Run(Target::Plugin(*index)), disabled: None, checked: None }));
    }
    open(s, anchor, rows);
}

fn edit_grids(s: &State) -> Row {
    Row::Item { label: s.tr("Edit Grids...").to_owned(), keys: Vec::new(), pick: Pick::Run(Target::Command(Action::EditGrids)), disabled: None, checked: None }
}

pub(super) fn grid_actions(s: &State) -> Vec<Row> {
    let mut rows = Vec::new();
    if s.ui.view == crate::shell::View::Board {
        rows.push(action_row(s, Action::Command("kelvin.Board.snapToGrid"), None));
    }
    rows.push(edit_grids(s));
    rows
}

fn grid_menu(s: &State) -> Vec<Row> {
    let mut rows = grid_rows(s);
    rows.push(Row::Separator);
    rows.extend(grid_actions(s));
    rows
}

fn zoom_menu(s: &State) -> Vec<Row> {
    let mut rows = vec![action_row(s, Action::ZoomFitObjects, None), action_row(s, Action::ZoomFit, None)];
    if !s.shown_selection().is_empty() {
        rows.push(action_row(s, Action::ZoomSelection, None));
    }
    rows.push(Row::Separator);
    rows.push(action_row(s, Action::ZoomIn, None));
    rows.push(action_row(s, Action::ZoomOut, None));
    rows.push(Row::Submenu { title: "Zoom levels", rows: zoom_rows(s) });
    if s.ui.view == View::Board {
        rows.push(Row::Separator);
        rows.push(action_row(s, Action::Command("kelvin.View.rotate"), None));
        rows.push(action_row(s, Action::Command("kelvin.View.alignToEdge"), None));
        if s.canvases[crate::shell::BOARD].rotation_deg != 0.0 {
            rows.push(action_row(s, Action::Command("kelvin.View.resetRotation"), None));
        }
    }
    rows
}

pub(in crate::shell) fn toggle_grid(s: &mut State, anchor: &'static str) {
    let rows = grid_menu(s);
    open(s, anchor, rows);
}

pub(in crate::shell) fn toggle_zoom(s: &mut State, anchor: &'static str) {
    let rows = zoom_menu(s);
    open(s, anchor, rows);
}

pub(in crate::shell) fn toggle_view(s: &mut State, anchor: &'static str) {
    let mut rows = zoom_menu(s);
    rows.push(Row::Separator);
    rows.push(Row::Submenu { title: "Grid", rows: grid_menu(s) });
    open(s, anchor, rows);
}

pub(super) fn with_pad_route(s: &State, mut rows: Vec<Row>) -> Vec<Row> {
    let pad = board_tools::routable_pad(s).filter(|_| !tools::any_active(s));
    if s.tour.is_some() {
        return crate::shell::tour::search::pad_menu(s, pad);
    }
    let Some(pad) = pad else { return rows };
    let route = Row::Item { label: s.tr("Route").to_owned(), keys: s.keymap.caps(Action::RouteSingleTrack), pick: Pick::RoutePad(pad), disabled: reason_for_action(s, Action::RouteSingleTrack), checked: None };
    rows.splice(0..0, [route, Row::Separator]);
    while rows.last() == Some(&Row::Separator) {
        rows.pop();
    }
    rows
}

pub(super) fn choose(s: &mut State, tx: &rune::Tx, action: Action) {
    s.manager.shown = false;
    crate::shell::dock::run_by_key(s, tx.by_keys(), action);
}
