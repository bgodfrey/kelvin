use rune::{El, col};
use serde_json::Value;

use super::super::chrome::icon_button;
use super::super::frame::Frame;
use super::super::keymap::Action;
use super::super::{State, View, hierarchy, icons, layers_panel};
use super::{Side, set_open, via_of};
use crate::theme::space;

const SETTING: &str = "files";

pub(crate) fn available(s: &State) -> bool {
    matches!(s.ui.view, View::Board | View::Schematic) && s.manager.files.is_some() && !s.manager.shown && !crate::embed::on()
}

pub(crate) fn offered(s: &State) -> bool {
    available(s) && s.tour.is_none()
}

pub(crate) fn chosen(s: &State) -> bool {
    (s.ui.files_tab || s.vcs.open) && offered(s)
}

pub(crate) fn shown(s: &State) -> bool {
    chosen(s) && Frame::of(s, s.ui.window_size).sidebar > 0.0
}

pub(crate) fn choose(s: &mut State, files: bool) {
    s.ui.files_tab = files;
    s.vcs.open = false;
    if files {
        if let Some(files) = s.manager.files.as_mut() {
            files.refresh();
        }
        s.vcs_refresh();
    }
    if let Some(dir) = kelvin_engine::project::user_settings_dir().filter(|_| !crate::dialogs::session_only()) {
        crate::update_notice::remember_in(&dir, "docks", SETTING, Value::Bool(files));
    }
}

pub(super) fn restore(s: &mut State, section: &serde_json::Map<String, Value>) {
    s.ui.files_tab = section.get(SETTING).and_then(Value::as_bool).unwrap_or(false);
}

pub(crate) fn toggle(s: &mut State) {
    if shown(s) && !s.vcs.open {
        return choose(s, false);
    }
    if available(s) {
        choose(s, true);
        reveal(s);
    }
}

pub(crate) fn hidden(s: &State) -> bool {
    chosen(s) && !shown(s)
}

pub(crate) fn reveal(s: &mut State) {
    if hidden(s) {
        let via = via_of(s);
        set_open(s, Side::Left, true, via);
    }
}

pub(crate) fn in_design(s: &mut State, open: bool, toggle: impl FnOnce(&mut State)) {
    let covered = shown(s);
    if chosen(s) {
        choose(s, false);
    }
    if !(covered && open) {
        toggle(s);
    }
}

pub(crate) fn tab(s: &State) -> Option<El> {
    offered(s).then(|| layers_panel::tab_button(s, s.tr("Files"), chosen(s), |s| choose(s, true)))
}

pub(crate) fn hide(s: &State) -> El {
    icon_button(&s.theme.c, "files-hide".into(), &icons::PANEL_HIDE, space::ROW_H, false)
        .label("Hide Files")
        .help("Hide Files")
        .help_keys(s.keymap.caps(Action::ToggleLeftDock))
        .on_press_tx(|s: &mut State, tx| super::run_by_key(s, tx.by_keys(), Action::ToggleLeftDock))
}

pub(super) fn pane(s: &State, room: f32) -> El {
    let header = match (s.ui.view, &s.sheets) {
        _ if s.bom_shown() => crate::fields_table::panel::header(s),
        (View::Schematic, Some(sheets)) => hierarchy::header(s, sheets, &s.theme.c),
        _ => layers_panel::header(s),
    };
    let pane = col().key("sidebar-files").h(room).min_h(0.0).min_w(0.0).child(header);
    if let Some(panel) = crate::vcs::view(s) {
        return pane.child(col().grow(1.0).min_h(0.0).min_w(0.0).child(panel));
    }
    let tree = s.manager.files.as_ref().map(|files| crate::project_manager::tree(s, files));
    pane.children(crate::vcs::above_tree(s)).child(col().grow(1.0).min_h(0.0).min_w(0.0).children(tree)).children(crate::vcs::below_tree(s))
}

pub(crate) fn scene(s: &mut State, view: View) {
    s.set_view(view);
    toggle(s);
}
