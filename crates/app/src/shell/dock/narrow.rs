use super::{Frame, Layout, NARROW_WINDOW, Side, State, View, finish, has_content, layout_mut, layout_of, viewport};

impl Layout {
    pub(super) fn one_dock(&self, width: f32) -> bool {
        width < NARROW_WINDOW && !self.pinned
    }
}

pub(super) fn one_of(layout: &Layout, width: f32, want: (Option<f32>, Option<f32>), [sidebar, inspector]: [f32; 2]) -> [f32; 2] {
    if !layout.one_dock(width) || want != (None, None) || sidebar == 0.0 || inspector == 0.0 {
        [sidebar, inspector]
    } else if layout.raised || layout.checks {
        [0.0, inspector]
    } else {
        [sidebar, 0.0]
    }
}

pub(crate) fn tucked(s: &State) -> bool {
    matches!(s.ui.view, View::Board | View::Schematic) && layout_of(s).one_dock(s.ui.window_size[0]) && has_content(s, Side::Right) && Frame::of(s, s.ui.window_size).inspector == 0.0
}

pub(crate) fn toggle_pin(s: &mut State) {
    let previous = Frame::of(s, s.ui.window_size);
    let layout = layout_mut(s);
    layout.pinned = !layout.pinned;
    layout.sidebar |= layout.pinned;
    finish(s, previous);
}

pub(crate) fn narrow(s: &State) -> bool {
    s.ui.window_size[0] < NARROW_WINDOW
}

pub(super) fn sync_mirrors(s: &mut State) {
    let previous = Frame::of(s, s.ui.window_size);
    let mut changed = false;
    match s.ui.view {
        View::Board | View::Gerber if s.ui.layers_open != s.ui.seen_layers => {
            s.ui.seen_layers = s.ui.layers_open;
            let open = s.ui.layers_open;
            let layout = layout_mut(s);
            layout.sidebar = open;
            layout.raised &= !open;
            changed = true;
        }
        _ => {}
    }
    match s.ui.view {
        View::Schematic if s.ui.hierarchy_open != s.ui.seen_hierarchy => {
            s.ui.seen_hierarchy = s.ui.hierarchy_open;
            let open = s.ui.hierarchy_open;
            let layout = layout_mut(s);
            layout.sidebar = open;
            layout.raised &= !open;
            changed = true;
        }
        _ => {}
    }
    match s.ui.view {
        View::Footprint | View::Symbol if s.ui.library_tree_open != s.ui.seen_library => {
            s.ui.seen_library = s.ui.library_tree_open;
            layout_mut(s).sidebar = s.ui.library_tree_open;
            changed = true;
        }
        _ => {}
    }
    if s.ui.inspector_open != s.ui.seen_inspector {
        s.ui.seen_inspector = s.ui.inspector_open;
        let open = s.ui.inspector_open;
        let layout = layout_mut(s);
        layout.inspector = open;
        layout.raised = open;
        changed = true;
    }
    if s.ui.checks_open != s.ui.seen_checks {
        s.ui.seen_checks = s.ui.checks_open;
        layout_mut(s).checks = s.ui.checks_open;
        changed = true;
    }
    if changed {
        viewport::preserve(s, previous);
    }
}
