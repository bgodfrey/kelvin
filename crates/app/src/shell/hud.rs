use rune::{Cursor, El, LiveText, Shadow, el, icon, row, text};
use rune_kit::glyphs;

use super::keymap::Action;
use super::palette::menu::{Menu, Pick, Row};
use super::workspace::split;
use kelvin_engine::geom::V2;
use super::{State, View, icons};
use crate::theme::{Colors, motion, radius, space, step, text as ty};

type Segment = (Option<View>, &'static str, &'static str, f32, Action);

static SEGMENTS: [Segment; 7] = [
    (Some(View::Schematic), "Schematic", "Show the schematic in the Schematic Editor", 92.0, Action::ViewSchematic),
    (Some(View::Board), "Board", "Show the board in the PCB Editor", 64.0, Action::ViewBoard),
    (Some(View::Board3d), "3D", "Show the board in 3D", 64.0, Action::View3d),
    (None, "BOM", "Edit the bill of materials", 64.0, Action::ToggleBom),
    (Some(View::Gerber), "Gerber", "Show the Gerber Viewer", 68.0, Action::ViewGerber),
    (Some(View::Footprint), "Footprint", "Edit library footprints", 84.0, Action::FootprintEditor),
    (Some(View::Symbol), "Symbol", "Edit library symbols", 68.0, Action::SymbolEditor),
];

const PRIMARY: usize = 4;
const SEGMENT_H: f32 = space::ROW_H - 4.0;
const COLLAPSED_W: f32 = 104.0;
const SWITCH_ANCHOR: &str = "view-switch";

fn shows(s: &State, view: Option<View>) -> bool {
    !s.manager.shown && if s.bom_shown() { view.is_none() } else { view == Some(s.ui.view) }
}

fn shown_segments(s: &State) -> impl Iterator<Item = &'static Segment> + '_ {
    let touring = s.tour.is_some();
    SEGMENTS.iter().enumerate().filter(move |(index, segment)| if touring { *index < 2 } else { *index < PRIMARY || shows(s, segment.0) }).map(|(_, segment)| segment)
}

pub(super) fn switch_w(s: &State) -> f32 {
    shown_segments(s).map(|segment| segment.3).sum::<f32>() + 2.0 * step::HALF
}

pub(super) const fn collapsed_w() -> f32 {
    COLLAPSED_W
}

pub(super) fn view_rows(s: &State) -> Vec<Row> {
    SEGMENTS
        .iter()
        .map(|&(view, name, _, _, action)| Row::Item { label: name.to_owned(), keys: s.keymap.caps(action), pick: Pick::View(action), disabled: None, checked: Some(shows(s, view)) })
        .collect()
}

pub(super) fn editor_rows(s: &State) -> Vec<Row> {
    [("Gerber viewer", Action::ViewGerber, View::Gerber), ("Footprint editor", Action::FootprintEditor, View::Footprint), ("Symbol editor", Action::SymbolEditor, View::Symbol)]
        .into_iter()
        .map(|(label, action, view)| Row::Item { label: label.to_owned(), keys: s.keymap.caps(action), pick: Pick::View(action), disabled: None, checked: Some(!s.manager.shown && s.ui.view == view) })
        .collect()
}

fn toggle_views(s: &mut State) {
    if s.palette.menu.as_ref().is_some_and(|menu| menu.anchor == Some(SWITCH_ANCHOR)) {
        s.palette.menu = None;
        return;
    }
    s.palette.menu = Some(Menu { at: [0.0, 0.0], rows: view_rows(s), open: None, open_sub: None, clear: None, anchor: Some(SWITCH_ANCHOR) });
}

fn collapsed_switch(s: &State, width: f32) -> El {
    let c = &s.theme.c;
    let name = SEGMENTS.iter().find(|segment| shows(s, segment.0)).map_or("Views", |segment| segment.1);
    let open = s.palette.menu.as_ref().is_some_and(|menu| menu.anchor == Some(SWITCH_ANCHOR));
    row()
        .key(SWITCH_ANCHOR)
        .w(width)
        .h(space::ROW_H)
        .px(step::S2)
        .gap(step::S1H)
        .items_center()
        .justify_center()
        .radius(radius::SEGMENTED)
        .fill(if open { c.pressed } else { c.active })
        .hover(c.pressed)
        .press(c.pressed)
        .cursor(Cursor::Pointer)
        .motion(motion::FAST)
        .role("button")
        .label(format!("{name}, switch view"))
        .help("Switch view")
        .on_press_tx(|s: &mut State, tx| {
            tx.instant();
            toggle_views(s);
        })
        .child(text(name).font(ty::BODY_MEDIUM).color(c.ink))
        .child(icon(&icons::CHEVRON_DOWN, 12.0).color(c.ink_muted))
}

pub(super) fn switch(s: &State, width: f32) -> El {
    if width < switch_w(s) - 0.5 {
        return collapsed_switch(s, width);
    }
    let c = &s.theme.c;
    let other_half = (split::showing_both(s) && !s.bom_shown()).then(|| {
        let pair = *s.split;
        if pair.left == s.ui.view { pair.right } else { pair.left }
    });
    let mut x = 0.0;
    let mut indicator = None;
    let mut segments = Vec::new();
    for &(view, name, help, w, action) in shown_segments(s) {
        let on = shows(s, view);
        let ink = if on { c.ink } else { c.ink_muted };
        let face = text(name).font(ty::BODY_MEDIUM).color(ink).motion(motion::AT_ONCE);
        let dotted = other_half.is_some() && other_half == view;
        if on {
            indicator = Some((x, w));
        }
        x += w;
        let dot = dotted.then(|| el().key(format!("view-{name}-dot")).absolute((w - 4.0) / 2.0, SEGMENT_H - 6.0).size(4.0, 4.0).radius(radius::FULL).fill(c.ink.alpha(0.5)).a11y_hidden());
        segments.push(
            el().key(format!("view-{name}"))
                .size(w, SEGMENT_H)
                .center()
                .role("tab")
                .label(if dotted { format!("{name}, other half") } else { name.to_owned() })
                .focus_selected(on)
                .cursor(Cursor::Pointer)
                .help(help)
                .help_keys(s.keymap.caps(action))
                .on_press_tx(move |s: &mut State, tx| {
                    tx.instant();
                    s.manager.shown = false;
                    if s.tour.is_some() && view == Some(View::Board) && s.ui.view == View::Schematic {
                        s.tour_show_board(tx.by_keys());
                        tx.focus_when_shown("search", tx.by_keys());
                    } else if !(view.is_none() && s.bom_shown()) {
                        s.run(action);
                    }
                })
                .child(face)
                .children(if view == Some(View::Board) { super::tour::Cue::Board.mark(s) } else { None })
                .children(dot),
        );
    }
    let thumb = indicator.map(|(x, w)| {
        el().key("view-indicator")
            .pin(Some(x + 2.0), Some(2.0), None, None)
            .size(w, SEGMENT_H)
            .radius(radius::SEGMENT)
            .fill(c.overlay)
            .border(0.5, c.edge)
            .box_shadow(Shadow { y: 1.0, blur: 2.0, color: c.shadow.alpha(0.5), ..Shadow::default() })
            .motion(motion::AT_ONCE)
    });
    el().key(SWITCH_ANCHOR)
        .w(width)
        .padding(step::HALF)
        .radius(radius::SEGMENTED)
        .fill(c.active)
        .children(thumb)
        .child(row().role("tablist").label("Views").focus_group().children(segments))
}

pub fn search_trigger(s: &State) -> El {
    let c = &s.theme.c;
    let named = s.tour.is_some();
    let caps = s.keymap.caps(Action::Palette);
    let button = row().key("search").h(space::ROW_H).gap(step::S1H).items_center().justify_center();
    let button = if named { button.px(step::S2) } else { button.w(space::ROW_H) };
    button
        .radius(radius::CHIP)
        .role("button")
        .label("Search or run a command")
        .help("Search or run a command")
        .help_keys(s.keymap.caps(Action::Palette))
        .cursor(Cursor::Pointer)
        .hover(c.hover)
        .press(c.pressed)
        .motion(motion::FAST)
        .on_press_tx(|s: &mut State, tx| {
            tx.instant();
            s.run(Action::Palette);
        })
        .children(super::tour::Cue::Search.mark(s))
        .child(icon(&glyphs::SEARCH, 16.0).color(c.ink_muted))
        .children(named.then(|| text("Search").font(ty::BODY_MEDIUM).color(c.ink)))
        .children(named.then(|| super::chrome::keycaps(c, &caps, c.ink_muted, c.ink.alpha(0.06))))
}

pub(super) fn field(label: &str, value: String, c: &Colors) -> El {
    row().gap(crate::theme::step::S1H).items_center().child(text(label).font(ty::LABEL).color(c.ink_muted)).child(text(value).font(ty::FIGURE).color(c.ink))
}

pub(super) fn live(label: &str, sizing: &str, value: &LiveText, c: &Colors) -> El {
    row().gap(crate::theme::step::S1H)
        .items_center()
        .child(text(label).font(ty::LABEL).color(c.ink_muted))
        .child(text(sizing).live_text(value).font(ty::FIGURE).color(c.ink))
}

pub(super) fn cursor_sizing(s: &State) -> String {
    let unit = s.doc.cursor.units.short_name();
    let polar = match s.ui.view {
        View::Board => s.ui.pcbnew.editing_polar_coords,
        View::Footprint => s.ui.footprint_editor.editing_polar_coords,
        _ => false,
    };
    if polar {
        format!("X 00000.0000  Y 00000.0000  {unit}  r 00000.0000  theta -000.000°")
    } else if s.local_origin() != V2::ZERO {
        format!("X 00000.0000  Y 00000.0000  {unit}  dx 00000.0000  dy 00000.0000")
    } else {
        format!("X 00000.0000  Y 00000.0000  {unit}")
    }
}

pub(super) fn unsaved(s: &State) -> bool {
    s.doc.dirty || s.symbol_editor.edited || s.unsaved_work()
}
