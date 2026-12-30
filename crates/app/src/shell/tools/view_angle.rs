use kelvin_app::canvas::Canvas;
use kelvin_engine::geom::V2;
use kelvin_engine::pcb::item::Drawing;
use kelvin_engine::pcb::shape::{Shape as BoardShape, ShapeType};
use kelvin_engine::pcb::track::BoardTrack;
use kelvin_render::pcb::ItemId as Painted;
use rune::{Color, El, Key, KeyEvent, TextEdit, Tx, edit_access, row, text, text_input};

use super::super::chrome::{self, surface};
use super::super::feedback::Kind;
use super::super::{BOARD, State, View, bell};
use super::{board, rotate_card, screen_on};
use crate::theme::{motion, radius, space, step, text as ty};

const CARD_W: f32 = 208.0;
const CARD_PAD: f32 = 6.0;
const FIELD_W: f32 = 76.0;
const INPUT_KEY: &str = "view-angle";
const EDGE_SLOP_POINTS: f64 = 6.0;

pub(super) fn unmirrored_bounds(c: &Canvas, lo: V2, hi: V2) -> [f32; 4] {
    let corners = [lo, V2::new(hi.x, lo.y), hi, V2::new(lo.x, hi.y)].map(|corner| screen_on(c, corner));
    let [left, top] = corners.into_iter().fold([f32::INFINITY; 2], |a, b| [a[0].min(b[0]), a[1].min(b[1])]);
    let [right, bottom] = corners.into_iter().fold([f32::NEG_INFINITY; 2], |a, b| [a[0].max(b[0]), a[1].max(b[1])]);
    [left, top, right, bottom]
}

#[derive(Clone, Copy)]
pub(super) struct Reset {
    origin: [f64; 2],
    turned: [f64; 2],
    scale: f64,
    fitted: bool,
}

pub(super) struct ViewAngle {
    reset: Option<Reset>,
    input: TextEdit,
    before: super::super::view_events::Bookmark,
    pivot: [f64; 2],
    invalid: bool,
    focus: bool,
}

fn label(degrees: f64) -> String {
    let rounded = (degrees * 100.0).round() / 100.0;
    format!("{}\u{b0}", if rounded == 0.0 { 0.0 } else { rounded })
}

fn pivot(s: &State, use_pointer: bool) -> [f64; 2] {
    let canvas = &s.canvases[BOARD];
    let [width, height] = canvas.viewport();
    let inside = |[x, y]: [f64; 2]| x >= 0.0 && y >= 0.0 && x <= width && y <= height;
    let selected = s.selection_bounds().map(|(lo, hi)| canvas.screen_at([(f64::from(lo.x) + f64::from(hi.x)) / 2.0, (f64::from(lo.y) + f64::from(hi.y)) / 2.0]));
    let pointer = s.ui.pointer.or(s.ui.pointer_held).map(|point| point.map(f64::from));
    let floor = height - f64::from(super::super::frame::ABOVE_PALETTE + space::CONTROL);
    selected.filter(|&at| inside(at)).or_else(|| pointer.filter(|&at| use_pointer && inside(at) && at[1] < floor)).unwrap_or([width / 2.0, height / 2.0])
}

fn turn_to(s: &mut State, degrees: f64, pivot: [f64; 2]) {
    let flip = if s.appearance.flipped { -1.0 } else { 1.0 };
    let mirror = |[x, y]: [f64; 2]| [flip * x, y];
    let canvas = &mut s.canvases[BOARD];
    canvas.land();
    let center = mirror(canvas.center);
    let mut reset = if canvas.rotation_deg == 0.0 {
        Some(Reset { origin: center, turned: center, scale: canvas.points_per_nm, fitted: canvas.fitted })
    } else {
        s.tools.view_reset.filter(|home| home.turned == center && home.scale == canvas.points_per_nm)
    };
    canvas.rotate_to(degrees, pivot);
    if canvas.rotation_deg == 0.0 {
        if let Some(home) = reset.take() {
            canvas.center = mirror(home.origin);
            canvas.fitted = home.fitted;
        }
    } else if let Some(home) = &mut reset {
        home.turned = mirror(canvas.center);
    }
    s.tools.view_reset = reset;
}

pub fn open(s: &mut State) {
    if s.ui.view != View::Board || s.tools.view_angle.is_some() {
        return;
    }
    s.canvases[BOARD].land();
    s.canvases[BOARD].cancel_navigation();
    let pivot = pivot(s, true);
    let before = s.bookmark(BOARD);
    let mut input = TextEdit::new(label(s.canvases[BOARD].rotation_deg).trim_end_matches('\u{b0}'));
    input.set_selection(0, input.text.len());
    s.tools.view_angle = Some(Box::new(ViewAngle { input, before, reset: s.tools.view_reset, pivot, invalid: false, focus: true }));
}

pub fn close(s: &mut State) {
    if s.tools.view_angle.as_ref().is_some_and(|card| !matches!(rotate_card::typed(&card.input.text), rotate_card::Typed::Angle(_))) {
        restore(s);
    } else {
        s.tools.view_angle = None;
    }
}

fn restore(s: &mut State) {
    let Some(card) = s.tools.view_angle.take() else { return };
    s.tools.view_reset = card.reset;
    s.restore_bookmark(BOARD, card.before);
}

pub fn reset(s: &mut State) {
    if s.ui.view != View::Board {
        return;
    }
    close(s);
    let pivot = pivot(s, false);
    turn_to(s, 0.0, pivot);
}

fn straight(shape: &BoardShape) -> Option<(V2, V2)> {
    (shape.base.shape == ShapeType::Segment).then_some((shape.base.start, shape.base.end))
}

fn segment_of(s: &State, item: Painted) -> Option<(V2, V2)> {
    let host = board::host(s)?;
    let drawn = |drawing: &Drawing| match drawing {
        Drawing::Shape(shape) => straight(shape),
        _ => None,
    };
    let (start, end) = match item {
        Painted::Track(i) => match host.board.tracks.get(i)? {
            BoardTrack::Track(track) if track.mid.is_none() => Some((track.start, track.end)),
            _ => None,
        },
        Painted::Drawing(i) => drawn(host.board.drawings.get(i)?),
        Painted::FpDrawing(f, i) => drawn(host.board.footprints.get(f)?.drawings.get(i)?),
        _ => None,
    }?;
    (start != end).then(|| (board::mirror(s, start), board::mirror(s, end)))
}

fn chosen_edge(s: &State) -> Option<(V2, V2)> {
    let host = board::host(s)?;
    if let [id] = s.shown_selection().iter().collect::<Vec<_>>()[..] {
        return host.pcb.painted(id).iter().find_map(|&item| segment_of(s, item));
    }
    if !s.selected.is_empty() {
        return None;
    }
    let canvas = &s.canvases[BOARD];
    let at = canvas.world_at(s.ui.pointer.or(s.ui.pointer_held)?.map(f64::from));
    let at = V2::new(at[0].round() as i32, at[1].round() as i32);
    board::under(s, at, EDGE_SLOP_POINTS / canvas.points_per_nm)
        .into_iter()
        .filter_map(|(handle, distance, _)| Some((segment_of(s, host.pcb.item_of(handle)?)?, distance)))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(segment, _)| segment)
}

pub fn align(s: &mut State) {
    if s.ui.view != View::Board {
        return;
    }
    close(s);
    let Some((start, end)) = chosen_edge(s) else {
        return s.say(Kind::Refusal { near: None }, "Align View to Edge", "Select a straight edge, line or track first.");
    };
    let canvas = &s.canvases[BOARD];
    let [across, down] = canvas.turn().apply([f64::from(end.x) - f64::from(start.x), f64::from(end.y) - f64::from(start.y)]);
    let off_level = (down.atan2(across).to_degrees() + 45.0).rem_euclid(90.0) - 45.0;
    let degrees = canvas.rotation_deg - off_level;
    let middle = canvas.screen_at([(f64::from(start.x) + f64::from(end.x)) / 2.0, (f64::from(start.y) + f64::from(end.y)) / 2.0]);
    let [width, height] = canvas.viewport();
    let seen = middle[0] >= 0.0 && middle[1] >= 0.0 && middle[0] <= width && middle[1] <= height;
    let pivot = if seen { middle } else { pivot(s, true) };
    turn_to(s, degrees, pivot);
}

fn preview(s: &mut State) {
    let Some(card) = s.tools.view_angle.as_mut() else { return };
    let read = rotate_card::typed(&card.input.text);
    card.invalid = read == rotate_card::Typed::Bad;
    let pivot = card.pivot;
    if let rotate_card::Typed::Angle(degrees) = read {
        turn_to(s, degrees, pivot);
    }
}

fn finish(s: &mut State, tx: &mut Tx, accept: bool) {
    if accept {
        let Some(card) = &mut s.tools.view_angle else { return };
        if !matches!(rotate_card::typed(&card.input.text), rotate_card::Typed::Angle(_)) {
            card.invalid = true;
            tx.focus_when_shown(INPUT_KEY, true);
            return bell::ring();
        }
        s.tools.view_angle = None;
    } else {
        restore(s);
    }
    tx.instant();
    if let Some(canvas) = super::super::canvas_key(s) {
        tx.focus(canvas, tx.focus_visible());
    }
}

fn answer_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    match ev.key {
        Key::Enter => finish(s, tx, true),
        Key::Escape => finish(s, tx, false),
        Key::Up | Key::Down => {
            let Some(card) = s.tools.view_angle.as_mut() else { return true };
            if let Some(next) = super::super::number_step::step_field(&card.input.text, Some("\u{b0}"), ev.key == Key::Up, ev.mods.shift) {
                card.input = TextEdit::new(&next);
                let end = card.input.text.len();
                card.input.set_selection(end, end);
                preview(s);
            }
            tx.instant();
            return true;
        }
        _ => return false,
    }
    true
}

pub fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    s.tools.view_angle.is_some() && ev.key == Key::Escape && answer_key(s, ev, tx)
}

pub fn poll(s: &mut State, tx: &mut Tx) {
    if let Some(card) = s.tools.view_angle.as_mut()
        && std::mem::take(&mut card.focus)
    {
        tx.focus_when_shown(INPUT_KEY, true);
    }
}

fn indicator(s: &State) -> Option<El> {
    let degrees = s.canvases[BOARD].rotation_deg;
    if degrees == 0.0 {
        return None;
    }
    let c = &s.theme.c;
    let chip = |key: &'static str, label: String| {
        row().key(key).h(space::ROW_H).px(step::S2).items_center().radius(radius::ROW).hover(c.hover).press(c.pressed).cursor(rune::Cursor::Pointer).motion(motion::FAST).focusable(true).role("button").label(label)
    };
    let shown = label(degrees);
    let angle = chip("status-angle", format!("View turned {shown}, change the angle"))
        .help("View angle").on_press(open).child(text(shown).font(ty::FIGURE).color(c.ink));
    let reset = chip("status-angle-reset", "Reset view rotation".to_owned())
        .help("Reset view rotation").on_press(reset).child(text(s.tr("Reset")).font(ty::LABEL).color(c.ink));
    Some(surface(c).key("view-orientation").padding(step::HALF).child(row().items_center().child(angle).child(reset)))
}

pub fn view(s: &State) -> Option<El> {
    if s.ui.view != View::Board {
        return None;
    }
    let Some(card) = &s.tools.view_angle else { return indicator(s) };
    let c = &s.theme.c;
    let input = text_input(&card.input, ty::BODY)
        .color(c.ink)
        .key(INPUT_KEY)
        .label("View angle, degrees clockwise")
        .invalid(card.invalid)
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .caret(c.accent, c.text_selection)
        .on_edit(edit_access(|s: &mut State| match s.tools.view_angle.as_mut() {
            Some(card) => &mut card.input,
            None => &mut s.palette.spare,
        }))
        .on_input_change(|s: &mut State, _| preview(s))
        .on_input_key(answer_key);
    let field = row()
        .h(space::FIELD_H)
        .w(FIELD_W)
        .px(8.0)
        .gap(step::S1H)
        .items_center()
        .fill(c.hover)
        .radius(radius::ROW)
        .border(if card.invalid { 1.0 } else { 0.5 }, if card.invalid { c.error } else { Color::TRANSPARENT })
        .focus_within_ring(1.0, -1.0, if card.invalid { c.error } else { c.accent })
        .child(input)
        .child(text("\u{b0}").font(ty::LABEL).color(c.ink_muted));
    let enter = row().key("view-angle-apply").role("button").label("Apply view angle")
        .help("Apply view angle").focusable(true).cursor(rune::Cursor::Pointer)
        .size(space::FIELD_H, space::FIELD_H).items_center().justify_center()
        .radius(radius::ROW).hover(c.hover).press(c.pressed)
        .on_press_tx(|s: &mut State, tx| finish(s, tx, true))
        .child(chrome::keycaps(c, &["\u{21b5}".to_owned()], c.ink_muted, Color::TRANSPARENT));
    let said = if card.invalid { "Type degrees" } else { "View angle" };
    Some(
        surface(c)
            .key("view-angle-card")
            .w(CARD_W)
            .padding(CARD_PAD)
            .role("group")
            .label("View angle")
            .transition(motion::at_once())
            .child(row().gap(8.0).items_center().px(step::HALF).child(text(said).font(ty::LABEL).color(if card.invalid { c.error } else { c.ink }).grow(1.0).min_w(0.0)).child(field).child(enter)),
    )
}

pub fn scene(s: &mut State, angle: f64) {
    s.set_view(View::Board);
    s.fit(View::Board, false);
    open(s);
    if let Some(card) = s.tools.view_angle.as_mut() {
        card.input = TextEdit::new(label(angle).trim_end_matches('\u{b0}'));
    }
    preview(s);
}
