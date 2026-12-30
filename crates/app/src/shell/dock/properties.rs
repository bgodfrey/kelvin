use rune::{El, col, row, spacer, text};

use super::super::agentbar::chat;
use super::super::chrome::icon_button;
use super::super::keymap::Action;
use super::super::open::Opening;
use super::super::workspace::split;
use super::super::{State, View, checks, icons, inspector, layers_panel};
use super::{files, Layout, NARROW_WINDOW, Side, layout_of, set_open, via_of};
use crate::theme::{space, step, text as ty};

pub(super) fn takes_them(s: &State) -> bool {
    matches!(s.opening, Opening::Ready) && s.tour.is_none() && (!s.vcs.open || files::offered(s)) && !chat::shown(s)
}

fn column_is_taken(s: &State) -> bool {
    if layout_of(s).checks {
        s.xray_open() || s.versions_open()
    } else {
        let simulator = s.ui.view == View::Schematic && s.simulator.as_ref().is_some_and(|simulator| simulator.docked());
        simulator || s.native.panel.is_some() || s.native.assembly.is_some()
    }
}

pub(crate) fn docked(s: &State) -> bool {
    let edits = [View::Board, View::Schematic].into_iter().any(|view| if split::stored_both(s) { s.split.holds(view) } else { s.ui.view == view });
    edits && takes_them(s) && !column_is_taken(s)
}

pub(crate) fn can_give_way(s: &State) -> bool {
    !layout_of(s).checks && docked(s)
}

pub(crate) fn behind_checks(s: &State) -> bool {
    layout_of(s).checks && docked(s)
}

pub(super) fn fit(layout: &mut Layout, width: f32, min_canvas: f32, tabbed: bool, footprint: bool) {
    let properties = tabbed && !layout.checks;
    if properties {
        layout.inspector_w = layout.checks_w;
    }
    if (properties || footprint && width < NARROW_WINDOW) && layout.sidebar && layout.inspector && !layout.one_dock(width) {
        let room = width - min_canvas;
        layout.inspector_w = layout.inspector_w.min(room - layout.sidebar_w);
        layout.sidebar_w = layout.sidebar_w.min(room - super::INSPECTOR_MIN);
    }
}

pub(crate) fn show(s: &mut State) {
    if behind_checks(s) {
        set_open(s, Side::Right, true, via_of(s));
    }
}

pub(crate) fn reveal_refused(s: &mut State) {
    if s.ui.inspect.row.is_some() && s.ui.inspect.error.is_some() {
        show(s);
    }
}

fn tab(s: &State, label: &'static str, on: bool, choose: fn(&mut State)) -> El {
    layers_panel::tab_button(s, s.tr(label), on, move |s| {
        if !on {
            choose(s);
        }
    })
    .preserve_focus_on_press(true)
}

fn hide(s: &State, checks_shown: bool) -> El {
    let c = &s.theme.c;
    let (key, icon, label, action) = if checks_shown {
        ("checks-close", &rune_kit::glyphs::CLOSE, "Close Checks", Action::ToggleChecks)
    } else {
        ("inspector-hide", &icons::PANEL_HIDE, "Hide Inspector", Action::ToggleInspector)
    };
    icon_button(c, key.into(), icon, space::ICON_BUTTON, false)
        .label(label)
        .help(label)
        .help_keys(s.keymap.caps(action))
        .on_press_tx(move |s: &mut State, tx| {
            tx.instant();
            super::run_by_key(s, tx.by_keys(), action);
        })
}

fn pin(s: &State) -> El {
    let c = &s.theme.c;
    let pinned = layout_of(s).pinned;
    let label = if pinned { "Show one side panel at a time" } else { "Keep both side panels open" };
    icon_button(c, "dock-pin".into(), &icons::BOTH_PANELS, space::ICON_BUTTON, pinned)
        .label(label)
        .help(label)
        .checked(pinned)
        .preserve_focus_on_press(true)
        .on_press_tx(|s: &mut State, tx| {
            tx.instant();
            super::toggle_pin(s);
        })
}

fn properties(s: &State, height: f32) -> El {
    let c = &s.theme.c;
    if s.ui.view == View::Board3d {
        return row().px(space::DIALOG_PAD).pt(step::S3).child(text("Click the other pane to see its properties.").font(ty::LABEL).color(c.ink_muted).wrap());
    }
    if let Some(review) = crate::shell::agentbar::review_inspector(s) { return review; }
    if let Some(values) = crate::shell::tools::inplace::value_inspector(s) { return values; }
    match s.doc.selection.as_ref() {
        Some(selection) => inspector::details(s, selection, height),
        None => inspector::document(s),
    }
}

pub(super) fn column(s: &State, width: f32, height: f32) -> El {
    let checks_shown = layout_of(s).checks;
    let tab_name = if s.doc.agent.proposal.is_some() { "Review" } else { "Properties" };
    let tabs = row().key("right-tabs")
        .h(space::HEADER_H)
        .px(step::S2)
        .gap(step::HALF)
        .items_center()
        .child(tab(s, tab_name, !checks_shown, |s| set_open(s, Side::Right, true, via_of(s))))
        .child(tab(s, "Checks", checks_shown, |s| s.run(Action::ToggleChecks)))
        .child(spacer())
        .children((super::narrow(s) && !split::stored_both(s) && s.ui.window_size[0] >= 960.0).then(|| pin(s)))
        .child(hide(s, checks_shown));
    let room = height - space::HEADER_H;
    let body = if checks_shown { checks::right_panel(s, width, room) } else { properties(s, room) };
    col().h_full().min_h(0.0).child(tabs).child(col().grow(1.0).min_h(0.0).min_w(0.0).child(body))
}
