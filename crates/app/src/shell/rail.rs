use rune::{Color, Cursor, El, col, el, icon, row, spacer, text};

use super::chrome::{Weight, button_caps, caps, icon_button};
use super::frame::{self, Frame};
use super::history;
use super::hud;
use super::keymap::Action;
use super::view_strip::Corners;
use super::model::compact_length;
use super::status_flash::{Field, lit, mark, transient};
use super::{State, View, icons, mode_chip, tools, view_strip, viewer3d};
use crate::theme::{LayerPalette, motion, radius, space, step, text as ty};

const GAP: f32 = step::S4 + step::HALF;
const PAD_L: f32 = step::S4;
const PAD_R: f32 = step::S3;
const SWATCH: f32 = 8.0;
const TOOL_MIN_W: f32 = 160.0;
const TOOL_MAX_W: f32 = 320.0;
const ACTION_MAX_W: f32 = 280.0;
const GAUGE_W: f32 = 96.0;
const VIEWER_W: f32 = 240.0;
const UPDATE_W: f32 = 180.0;
const TRANSIENT_W: f32 = 120.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    Grid,
    Origin,
    Zoom,
    ZoomLabel,
    Cursor,
    Layer,
    Restored,
    Transient,
    Modes,
    Tool,
    Pattern,
    Jobs,
    JobsText,
    SchematicText,
    Page,
    Paper,
    Viewer3d,
    Keymap,
    Update,
    LastAction,
    Author,
    UndoCaps,
    Edited,
}

const DROP_ORDER: [Slot; 12] = [Slot::Tool, Slot::Update, Slot::Keymap, Slot::Author, Slot::UndoCaps, Slot::LastAction, Slot::Page, Slot::JobsText, Slot::Origin, Slot::ZoomLabel, Slot::Grid, Slot::Zoom];

fn fit(widths: &[(Slot, f32)], room: f32) -> Vec<Slot> {
    let mut kept: Vec<Slot> = widths.iter().map(|(slot, _)| *slot).collect();
    let width_of = |slot: Slot| widths.iter().find(|(s, _)| *s == slot).map_or(0.0, |(_, w)| *w);
    for drop in DROP_ORDER {
        if kept.iter().map(|s| width_of(*s)).sum::<f32>() <= room {
            break;
        }
        kept.retain(|s| *s != drop);
    }
    kept
}

fn est(words: &str) -> f32 {
    words.chars().count() as f32 * 6.2
}

fn est_mono(words: &str) -> f32 {
    words.chars().count() as f32 * 7.2
}

fn measured(key: &str, estimate: f32) -> f32 {
    rune::memo::layout(key).map_or(estimate, |rect| if rect[2] > 0.0 { rect[2] } else { estimate })
}

fn caps_w(caps: &[String]) -> f32 {
    caps.iter().map(|cap| est(cap) + step::S3).sum()
}

fn restriction(s: &State) -> Option<String> {
    let canvas = s.ui.view.canvas();
    let rows = tools::filter_rows_of_view(s);
    let filter = &s.tools.select.filter;
    let kinds: Vec<_> = rows.iter().filter(|kind| **kind != tools::filter::Row::Locked).collect();
    let on = kinds.iter().filter(|kind| !filter.is_off(canvas, ***kind)).count();
    (on < kinds.len()).then(|| format!("{on} of {} kinds", kinds.len()))
}

fn hidden_layer(s: &State) -> Option<String> {
    s.doc.layer(s.doc.active_layer).filter(|layer| !layer.visible).map(|layer| layer.name.clone())
}

fn active_mode(s: &State) -> Option<String> {
    use tools::Active;
    match s.tools.active.as_ref()? {
        Active::Move(m) if m.moves_with_wires() => Some("Move · wires follow".to_owned()),
        Active::SheetDraw(draw) => Some(s.action_name(draw.action())),
        Active::PlaceFootprint(_) | Active::Route(_) | Active::Measure(_) | Active::PointEdit(_) | Active::Probe | Active::Tune => None,
        _ => Some(tools::status(s)?.split(" · ").next()?.to_owned()),
    }
}

fn corner_chips(s: &State) -> Vec<El> {
    let c = &s.theme.c;
    let mut chips = mode_chip::chips(s);
    if let Some(note) = transient(s) {
        chips.push(note);
    } else if s.chooser.is_none() && let Some(mode) = active_mode(s) {
        chips.push(text(mode).key("status-tool").font(ty::LABEL_STRONG).color(c.ink)
            .px(step::S2).py(step::S1).fill(c.panel).radius(radius::ROW));
    }
    if let Some(words) = restriction(s) {
        chips.push(mode_chip::mode_chip(c, "Selection filter", &words).cursor(Cursor::Pointer).hover(c.active).press(c.pressed).on_press(|s: &mut State| s.run(Action::SelectionFilter)));
    }
    if s.ui.view == View::Board
        && let Some(name) = hidden_layer(s)
    {
        chips.push(mode_chip::mode_chip(c, &format!("{name} hidden"), "Show layers").cursor(Cursor::Pointer).hover(c.active).press(c.pressed).on_press(|s: &mut State| s.run(Action::ToggleLayers)));
    }
    if s.ui.view == View::Board
        && s.tools.active.is_none()
        && s.checks.fill.is_none()
        && s.board_lock().is_none()
        && !s.view_only()
        && s.engine.as_ref().is_some_and(|engine| !engine.dirty_zones().is_empty() && engine.stale_pours().next().is_some())
    {
        let fill = Action::Command("pcbnew.ZoneFiller.zoneFillAll");
        chips.push(button_caps(&s.theme.kit, c, "refill-zones", "Refill zones", s.keymap.caps(fill), Weight::Secondary)
            .help("Copper is out of date. Refill all zones.")
            .on_press(move |s: &mut State| s.run(fill)));
    }
    if s.tools.active.is_none() && !super::agentbar::occupies_palette(s) && chips.is_empty() {
        chips.extend(crate::update_notice::notice(s));
    }
    chips.extend(super::background_jobs::status_item(s, true));
    chips
}

fn notices(s: &State) -> El {
    col().key("notices").gap(space::BUTTON_GAP).items_end()
        .children(crate::update_notice::card(s))
        .children(crate::crash::card(s))
        .child(super::toasts::view(s))
}

pub(super) fn free_notices(s: &State, frame: &Frame) -> Option<El> {
    (!corners_shown(s, frame)).then(|| frame.pin_in_free(notices(s), None, Some(space::EDGE), Some(frame::ABOVE_PALETTE), None))
}

fn corners_shown(s: &State, frame: &Frame) -> bool {
    let drawn = match s.ui.view {
        View::Board => s.board_drawn(),
        View::Schematic => s.sheets.is_some(),
        _ => false,
    };
    view_strip::corners_shown(s, frame) && drawn && (!super::agentbar::occupies_palette(s) || frame.focus_rect(s)[2] >= 480.0)
}

fn corners(s: &State, frame: &Frame) -> El {
    let c = &s.theme.c;
    if !corners_shown(s, frame) {
        return el().key("status-corners").size(0.0, 0.0);
    }
    let layout = view_strip::corners_for(s, frame.focus_rect(s)[2]);
    let compact = matches!(layout, Corners::Compact | Corners::Stacked);
    let value = compact_length(s.grid(), s.doc.cursor.units);
    let ground = if super::plan::view(s).is_some() { c.panel } else if compact { c.panel.alpha(0.94) } else { Color::TRANSPARENT };
    let chip = |key: &'static str, open: bool| {
        row().key(key).h(space::ROW_H).px(step::S2).gap(step::S1H).items_center().radius(radius::ROW).fill(if open { c.active } else { ground }).hover(c.hover).press(c.pressed).cursor(Cursor::Pointer).motion(motion::FAST).focusable(true).role("button")
    };
    let open = |anchor: &str| s.palette.menu.as_ref().is_some_and(|menu| menu.anchor == Some(anchor));
    let mut left: Vec<El> = Vec::new();
    let mut right: Vec<El> = Vec::new();
    if layout == Corners::Menu {
        left.push(icon_button(c, "status-view".into(), &icons::ZOOM_FIT, space::ICON_BUTTON, open("status-view")).label("Grid and zoom").help("Grid and zoom").on_press(|s: &mut State| super::palette::menu::toggle_view(s, "status-view")));
    } else {
        left.push(
            chip("status-grid", open("status-grid") || lit(s, Field::Grid))
                .label(format!("Grid {value}, choose grid"))
                .help("Grid")
                .on_press(|s: &mut State| super::palette::menu::toggle_grid(s, "status-grid"))
                .on_secondary_press(|s: &mut State, _, _| super::palette::menu::toggle_grid(s, "status-grid"))
                .children((!compact).then(|| text(s.tr("Grid")).font(ty::LABEL).color(c.ink_muted)))
                .child(text(value).font(ty::FIGURE).color(c.ink))
                .children((!compact).then(|| icon(&icons::CHEVRON_DOWN, 10.0).color(c.ink_muted))),
        );
        if layout == Corners::Cursor {
            left.push(text(hud::cursor_sizing(s)).live_text(&s.cursor).font(ty::MONO).color(c.ink_muted).key("rail-cursor"));
        }
        if layout != Corners::Compact {
            let fit = s.action_name(Action::ZoomFitObjects);
            right.push(icon_button(c, "status-fit".into(), &icons::ZOOM_FIT, space::ICON_BUTTON, false).label(&fit).help(fit).help_keys(s.keymap.caps(Action::ZoomFitObjects)).on_press(|s: &mut State| s.run(Action::ZoomFitObjects)));
        }
        right.push(
            chip("status-zoom", open("status-zoom"))
                .label("Zoom, choose level")
                .help("Zoom")
                .on_press(|s: &mut State| super::palette::menu::toggle_zoom(s, "status-zoom"))
                .on_secondary_press(|s: &mut State, _, _| super::palette::menu::toggle_zoom(s, "status-zoom"))
                .child(text("00000%").live_text(&s.zoom).font(ty::FIGURE).color(c.ink).key("rail-zoom"))
                .children((!compact).then(|| icon(&icons::CHEVRON_DOWN, 10.0).color(c.ink_muted))),
        );
    }
    let bar = row().key("status-bar").w_full().h(space::ROW_H).gap(step::S2).items_center().children(left).child(spacer()).children(right);
    let chips = corner_chips(s);
    let modes = (!chips.is_empty()).then(|| row().key("status-modes").w_full().gap(step::S2).items_center().child(spacer()).children(chips));
    let angle = tools::view_angle::view(s).map(|card| row().w_full().child(spacer()).child(card));
    let stack = col().key("status-corners")
        .w((frame.focus_rect(s)[2] - 2.0 * space::EDGE).max(0.0))
        .gap(space::BUTTON_GAP).child(row().w_full().justify_end().child(notices(s))).children(modes).children(angle).child(bar);
    let bottom = if layout == Corners::Stacked { frame::ABOVE_PALETTE } else { frame::PALETTE_BOTTOM + (space::CONTROL - space::ROW_H) / 2.0 };
    frame.pin_in_focus(s, stack, None, Some(space::EDGE), Some(bottom), Some(space::EDGE))
}

pub fn view(s: &State, frame: &Frame) -> El {
    if frame.rail <= 0.0 {
        return corners(s, frame);
    }
    let c = &s.theme.c;
    let canvas = !s.manager.shown;
    let grid_value = compact_length(s.grid(), s.doc.cursor.units);
    let origin = canvas.then(|| s.display_origin_name()).flatten();
    let grid_label = s.tr("Grid");
    let zoom_label = s.tr("Zoom");
    let board = canvas && s.ui.view == View::Board && !s.doc.layers.is_empty();
    let active = s.doc.layer(s.doc.active_layer).map(|l| format!("Active layer: {}", l.name)).unwrap_or_default();
    let drawn = canvas && match s.ui.view {
        View::Board => s.board_drawn(),
        View::Schematic => s.sheets.is_some(),
        View::Gerber => s.gerbview.loaded() > 0,
        View::Board3d => s.viewer3d.built.is_some(),
        View::Footprint => s.footprint_editor.pcb.is_some(),
        View::Symbol => s.symbol_editor.drawn,
    };
    let show_grid = canvas && s.ui.view != View::Board3d;
    let gerber = drawn && s.ui.view == View::Gerber;
    let measure = s.gerbview.measure.as_ref().filter(|_| gerber).map(|m| m.readout(s.doc.cursor.units));
    let restored = s.gerber_restore_notice().filter(|_| gerber);
    let palette = s.gerber_palette();
    let colors = (gerber && matches!(palette, LayerPalette::KiCad | LayerPalette::KiCadClassic))
        .then(|| format!("Layer colors: {}", palette.name()));
    let show_cursor = drawn && s.ui.view != View::Board3d && measure.is_none();
    let job = s.background_jobs.front();
    let tool_slot = if super::tools::pattern_preview_shown(s) { Slot::Pattern } else { Slot::Tool };
    let tool_words = super::tools::status(s);
    let tool_words = match &tool_words {
        Some(words) if tool_slot == Slot::Pattern || super::tools::hint::view(s).is_some() => super::tools::hint::name(s).or_else(|| Some(words.clone())),
        other => other.clone(),
    };
    let sheet_text = (s.ui.view == View::Schematic).then(|| s.sheets.as_ref().and_then(|sheets| sheets.status_text.clone())).flatten();
    let page_slot = if gerber { Slot::Paper } else { Slot::Page };
    let page = match (s.ui.view, &s.sheets) {
        (View::Gerber, _) if gerber && s.gerbview.page_sheet => Some(super::gerbview::page_label(s.gerbview.page_size)),
        (View::Schematic, Some(sheets)) if canvas => Some(format!("Page {} of {}", sheets.entries[sheets.current].page, sheets.entries.len())),
        _ => None,
    };
    let viewer = viewer3d::status(s);
    let show_keymap = s.keymap.preset != super::keymap::Preset::Kelvin;
    let update = crate::update_notice::notice(s);
    let last = if s.ui.view == View::Board3d { None } else { history::last_action(s) };
    let undo_caps: Vec<String> = if last.is_some() { s.keymap.caps(Action::Undo) } else { Vec::new() };
    let saved = if hud::unsaved(s) { "Edited" } else { "Saved" };
    let mut widths: Vec<(Slot, f32)> = Vec::new();
    if show_grid {
        widths.push((Slot::Grid, measured("status-grid", est(grid_label) + step::S1H + est(&grid_value))));
    }
    if drawn {
        widths.push((Slot::Zoom, est("00000%")));
        widths.push((Slot::ZoomLabel, est(zoom_label) + step::S1H));
    }
    if let Some(words) = &colors {
        widths.push((Slot::Layer, est(words) + step::S3 * 2.0 + step::S1));
    }
    if let Some(words) = restored {
        widths.push((Slot::Restored, est(words) + step::S3));
    }
    if let Some(words) = &measure {
        widths.push((Slot::Cursor, est_mono(words)));
    }
    if let Some(name) = origin {
        widths.push((Slot::Origin, measured("rail-origin", est("Origin") + step::S1H + est(name))));
    }
    if show_cursor {
        widths.push((Slot::Cursor, measured("rail-cursor", est_mono(&hud::cursor_sizing(s)))));
    }
    if board {
        widths.push((Slot::Layer, measured("status-layer", SWATCH + step::S2 + est(&active))));
    }
    if transient(s).is_some() {
        widths.push((Slot::Transient, measured("status-note", TRANSIENT_W)));
    }
    let modes = if canvas { s.active_modes() } else { Vec::new() };
    if !modes.is_empty() {
        widths.push((Slot::Modes, modes.iter().map(|(name, exit)| est(name) + est(exit) + step::S4 + GAP).sum::<f32>() - GAP));
    }
    if let Some(words) = &tool_words {
        widths.push((tool_slot, est(words).min(TOOL_MIN_W)));
    }
    if let Some(job) = &job {
        widths.push((Slot::JobsText, est(&job.status).min(240.0) + step::S2));
        widths.push((Slot::Jobs, GAUGE_W + step::S2));
    }
    if let Some(words) = &sheet_text {
        widths.push((Slot::SchematicText, est(words)));
    }
    if let Some(words) = &page {
        widths.push((page_slot, measured("rail-page", est(words))));
    }
    if viewer.is_some() {
        widths.push((Slot::Viewer3d, VIEWER_W));
    }
    if show_keymap {
        widths.push((Slot::Keymap, measured("status-keymap", est(s.keymap.preset.name()) + step::S3)));
    }
    if update.is_some() {
        widths.push((Slot::Update, measured("status-update", UPDATE_W)));
    }
    if let Some((label, author)) = &last {
        widths.push((Slot::LastAction, est(label).min(ACTION_MAX_W)));
        widths.push((Slot::Author, est(author)));
        widths.push((Slot::UndoCaps, caps_w(&undo_caps)));
    }
    if s.engine.is_some() && s.ui.view != View::Board3d {
        widths.push((Slot::Edited, measured("rail-edited", est(saved))));
    }
    widths.iter_mut().for_each(|(_, w)| *w += GAP);
    let room = frame.free()[2] - PAD_L - PAD_R + GAP;
    let kept = fit(&widths, room);
    let has = |slot: Slot| kept.contains(&slot);
    let mut items: Vec<El> = Vec::new();
    if show_grid && has(Slot::Grid) {
        items.push(
            mark(hud::field(grid_label, grid_value, c), lit(s, Field::Grid), c)
                .key("status-grid")
                .role("button").label("Edit grids").help("Edit grids in Preferences")
                .focusable(true).cursor(Cursor::Pointer).hover(c.hover).press(c.pressed)
                .on_press(State::edit_grids)
                .on_secondary_press(|s: &mut State, at, _| super::palette::menu::open_grid_menu(s, [at.x, at.y])),
        );
    }
    if drawn && has(Slot::Zoom) {
        if has(Slot::ZoomLabel) {
            items.push(hud::live(zoom_label, "00000%", &s.zoom, c).key("rail-zoom"));
        } else {
            items.push(text("00000%").live_text(&s.zoom).font(ty::FIGURE).color(c.ink).key("rail-zoom"));
        }
    }
    if let Some(words) = colors {
        items.push(
            row().key("gerber-layer-colors").h(space::RAIL_H - step::S1).px(step::S1H)
                .items_center().radius(radius::ROW).fill(c.active).hover(c.hover).press(c.pressed)
                .cursor(Cursor::Pointer).focusable(true)
                .role("button").label(format!("{words}. Use Kelvin colors")).help("Use Kelvin layer colors")
                .on_press(|s: &mut State| s.set_layer_palette(LayerPalette::Kelvin))
                .gap(step::S1)
                .child(text(words).font(ty::LABEL_STRONG).color(c.ink))
                .child(rune::icon(&rune_kit::glyphs::CLOSE, step::S3).color(c.ink_muted)),
        );
    }
    if let Some(words) = restored {
        items.push(mark(text(words).font(ty::LABEL_STRONG).color(c.ink), true, c)
            .key("gerber-restored").transition(motion::fade(motion::FAST, motion::FAST_EXIT)));
    }
    if let Some(words) = measure {
        items.push(text(words).font(ty::MONO).color(c.ink).key("gerber-measure-deltas"));
    }
    if let Some(name) = origin.filter(|_| has(Slot::Origin)) {
        items.push(hud::field("Origin", name.to_owned(), c).key("rail-origin").help("Change in Preferences · PCB Editor · Origin & Axes"));
    }
    if show_cursor && has(Slot::Cursor) {
        items.push(text(hud::cursor_sizing(s)).live_text(&s.cursor).font(ty::MONO).color(c.ink).key("rail-cursor"));
    }
    if board && has(Slot::Layer) {
        let layer = row().gap(step::S2)
            .items_center()
            .child(el().size(SWATCH, SWATCH).radius(radius::MARK).fill(s.layer_color(s.doc.active_layer)).motion(motion::AT_ONCE))
            .child(text(active).font(ty::LABEL).color(c.ink));
        items.push(mark(layer, lit(s, Field::Layer), c).key("status-layer")
            .cursor(Cursor::Pointer).role("button").focusable(true).label("Choose routing layers")
            .on_press(|s: &mut State| s.run(Action::RouteLayerPair)));
    }
    if has(Slot::Transient) {
        if let Some(note) = transient(s) {
            items.push(note);
        }
    }
    if let Some(words) = tool_words && has(tool_slot) {
        items.push(crate::shell::chrome::cut(text(&words).font(ty::LABEL).color(c.ink_muted), &words, crate::shell::chrome::Cut::Tail).max_w(TOOL_MAX_W).min_w(0.0).shrink().key("rail-tool"));
    }
    items.push(spacer());
    if canvas {
        items.extend(super::mode_chip::chips(s));
    }
    if job.is_some() {
        if let Some(item) = super::background_jobs::status_item(s, has(Slot::JobsText)) {
            items.push(item);
        }
    }
    if let Some(words) = sheet_text && has(Slot::SchematicText) {
        items.push(text(words).font(ty::LABEL).color(c.ink_muted));
    }
    if let Some(words) = page && has(page_slot) {
        items.push(text(words).font(ty::LABEL).color(c.ink_muted).key("rail-page"));
    }
    if let Some(viewer) = viewer && has(Slot::Viewer3d) {
        items.push(viewer);
    }
    if show_keymap && has(Slot::Keymap) {
        items.push(
            row().key("status-keymap")
                .px(step::S1H)
                .h(space::RAIL_H - step::S1)
                .items_center()
                .radius(radius::ROW)
                .hover(c.hover).press(c.pressed)
                .cursor(Cursor::Pointer)
                .role("button")
                .label(s.keymap.preset.name())
                .help(s.action_name(Action::SwitchKeymap))
                .help_keys(s.keymap.caps(Action::SwitchKeymap))
                .on_press(|s: &mut State| s.run(Action::SwitchKeymap))
                .child(text(s.keymap.preset.name()).font(ty::LABEL).color(c.ink_muted)),
        );
    }
    if let Some(update) = update && has(Slot::Update) {
        items.push(update);
    }
    if let Some((label, author)) = &last && has(Slot::LastAction) {
        let shown_label = super::feedback::caption_override(s).map_or_else(|| label.clone(), str::to_owned);
        let lit = super::feedback::caption_lit(s);
        let mut slot = row().key("rail-last")
            .gap(step::S2)
            .h(space::RAIL_H - step::S1)
            .px(step::S1H)
            .items_center()
            .radius(radius::ROW)
            .fill(if lit { c.accent_wash } else { rune::Color::TRANSPARENT })
            .hover(c.hover)
            .press(c.pressed)
            .motion(motion::FAST)
            .cursor(Cursor::Pointer)
            .role("button")
            .label(format!("History: {label}"))
            .help(format!("{label} {author} \u{b7} {}", undo_caps.join("+")))
            .on_press(|s: &mut State| {
                s.ui.feedback.history_open = !s.ui.feedback.history_open;
            })
            .child(crate::shell::chrome::cut(text(&shown_label).font(ty::LABEL).color(c.ink), &shown_label, crate::shell::chrome::Cut::Tail).max_w(ACTION_MAX_W));
        if has(Slot::Author) {
            slot = slot.child(text(author).font(ty::LABEL).color(c.ink_muted));
        }
        if has(Slot::UndoCaps) {
            slot = slot.child(caps(c, &undo_caps));
        }
        items.push(slot);
    }
    if s.engine.is_some() && has(Slot::Edited) {
        let saved_lit = super::feedback::saved_lit(s);
        items.push(mark(text(saved).font(ty::LABEL).color(c.ink_muted), saved_lit, c).key("rail-edited"));
    }
    row().key("rail")
        .h(space::RAIL_H)
        .pl(PAD_L)
        .pr(PAD_R)
        .gap(GAP)
        .items_center()
        .fill(c.panel)
        .border_sides([0.5, 0.0, 0.0, 0.0], c.rule)
        .children(items)
        .pin(Some(frame.sidebar), None, Some(frame.inspector), Some(0.0))
}
