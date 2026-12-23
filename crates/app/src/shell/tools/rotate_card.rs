use kelvin_engine::core::{Call, Draft, DraftMark};
use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use rune::{Color, Key, KeyEvent, Mods, TextEdit, Tx, edit_access, row, text, text_input};
use serde_json::{Value, json};

use super::super::chrome::{self, Cut, surface};
use super::super::feedback::Kind;
use super::super::keymap::Action;
use super::super::{State, View, bell, frame};
use super::edit_keys;
use crate::theme::{motion, radius, space, step, text as ty};

const CARD_W: f32 = 232.0;
const CARD_PAD: f32 = 6.0;
const FIELD_W: f32 = 76.0;
const GAP_FROM_SELECTION: f32 = 10.0;
const INPUT_KEY: &str = "rotate-angle";
const LIMIT: f64 = 1_000_000.0;

pub struct RotateCard {
    draft: Draft,
    mark: DraftMark,
    ids: Vec<String>,
    center: Option<Value>,
    command: &'static str,
    label: String,
    around: (V2, V2),
    input: TextEdit,
    invalid: bool,
    focus: bool,
}

#[derive(Debug, PartialEq)]
enum Typed {
    Empty,
    Angle(f64),
    Bad,
}

fn typed(text: &str) -> Typed {
    let trimmed = text.trim().trim_end_matches('\u{b0}').trim_end_matches("deg").trim();
    if matches!(trimmed, "" | "-" | "+" | "." | "-." | "+.") {
        return Typed::Empty;
    }
    match trimmed.replace(',', ".").parse::<f64>() {
        Ok(angle) if angle.is_finite() && angle.abs() <= LIMIT => Typed::Angle(angle),
        _ => Typed::Bad,
    }
}

fn rotate_call(command: &str, ids: &[String], center: Option<&Value>, angle: f64) -> Call {
    let mut args = json!({ "ids": ids, "angle": angle });
    if let Some(center) = center {
        args["center"] = center.clone();
    }
    Call { command: command.into(), args }
}

fn label_for(s: &State, ids: &[String]) -> String {
    let reference = match ids {
        [one] if s.ui.view == View::Board => Kiid::parse(one).and_then(|id| {
            s.engine.as_ref()?.design().pcb().footprints.iter().find(|footprint| footprint.uuid == id).map(|footprint| footprint.reference().to_owned())
        }),
        _ => None,
    };
    match (reference, ids.len()) {
        (Some(reference), _) if !reference.is_empty() => format!("Rotate {reference}"),
        (_, 1) => "Rotate 1 item".into(),
        (_, count) => format!("Rotate {count} items"),
    }
}

pub fn swallows(s: &mut State, action: Action) -> bool {
    if s.tools.rotate.is_none() {
        return false;
    }
    cancel(s);
    matches!(action, Action::Undo | Action::Redo | Action::Command("kelvin.Edit.rotateByAngle"))
}

pub fn open(s: &mut State) {
    if s.tools.rotate.is_some() {
        return;
    }
    if !matches!(s.ui.view, View::Board | View::Footprint) || s.away.is_some() {
        return;
    }
    if let Some(why) = s.board_lock() {
        return s.say(Kind::Refusal { near: None }, "Rotate by Angle", why);
    }
    let ids = edit_keys::ids(s);
    let Some(around) = s.selection_bounds().filter(|_| !ids.is_empty()) else { return };
    let center = edit_keys::center(s, ids.len());
    let command = if s.ui.view == View::Footprint { "footprint_item.rotate" } else { "board_item.rotate" };
    let label = label_for(s, &ids);
    let Some(engine) = s.engine.as_mut() else { return };
    let draft = match engine.begin_draft() {
        Ok(draft) => draft,
        Err(busy) => return s.say(Kind::Refusal { near: None }, "Rotate by Angle", busy.to_string()),
    };
    let mark = draft.mark();
    let mut input = TextEdit::new("0");
    input.set_selection(0, input.text.len());
    s.tools.rotate = Some(Box::new(RotateCard { draft, mark, ids, center, command, label, around, input, invalid: false, focus: true }));
}

fn leave(s: &mut State, card: Box<RotateCard>) -> Vec<kelvin_engine::core::ItemChange> {
    let Some(engine) = s.engine.as_mut().filter(|engine| engine.drafting()) else { return Vec::new() };
    let diff = engine.draft_diff(&card.draft);
    engine.abort_draft(card.draft);
    diff.modified.into_iter().chain(diff.added).chain(diff.removed).collect()
}

fn refresh_changes(s: &mut State, changes: Vec<kelvin_engine::core::ItemChange>) {
    if changes.is_empty() {
        return;
    }
    let diff = kelvin_engine::core::Diff { modified: changes, ..Default::default() };
    s.refresh_after(&diff);
}

pub fn cancel(s: &mut State) {
    let Some(card) = s.tools.rotate.take() else { return };
    let changes = leave(s, card);
    refresh_changes(s, changes);
}

fn close_to_canvas(s: &State, tx: &mut Tx) {
    if let Some(canvas) = super::super::canvas_key(s) {
        tx.focus(canvas, tx.focus_visible());
    }
}

fn preview(s: &mut State) {
    let Some(mut card) = s.tools.rotate.take() else { return };
    let read = typed(&card.input.text);
    card.invalid = read == Typed::Bad;
    let angle = match read {
        Typed::Angle(angle) => angle,
        Typed::Empty | Typed::Bad => 0.0,
    };
    let call = rotate_call(card.command, &card.ids, card.center.as_ref(), angle);
    let command = match s.engine_command(std::slice::from_ref(&call), false) {
        Ok(command) => command,
        Err(error) => {
            let changes = leave(s, card);
            refresh_changes(s, changes);
            return s.say(Kind::Refusal { near: None }, "Rotate by Angle", error);
        }
    };
    let Some(engine) = s.engine.as_mut().filter(|engine| engine.drafting()) else { return };
    let before = engine.draft_diff(&card.draft);
    engine.rewind_draft(&mut card.draft, card.mark.clone());
    let mut changes: Vec<_> = before.modified.into_iter().collect();
    if angle != 0.0 {
        engine.set_free_pads(command.free_pads);
        engine.set_autoplace_options(command.autoplace.0, command.autoplace.1);
        match engine.extend_draft(&mut card.draft, &command.sent) {
            Ok(applied) => changes.extend(applied.diff.modified),
            Err(error) => {
                let words = s.command_error_words(&error.command, &error.error);
                let undone = leave(s, card);
                refresh_changes(s, undone);
                return s.say(Kind::Refusal { near: None }, "Rotate by Angle", words);
            }
        }
    }
    changes.sort_by(|a, b| (&a.document, &a.id).cmp(&(&b.document, &b.id)));
    changes.dedup_by(|a, b| a.document == b.document && a.id == b.id);
    s.tools.rotate = Some(card);
    refresh_changes(s, changes);
}

fn commit(s: &mut State, tx: &mut Tx) {
    let Some(card) = s.tools.rotate.as_mut() else { return };
    let angle = match typed(&card.input.text) {
        Typed::Angle(angle) => angle,
        Typed::Empty => 0.0,
        Typed::Bad => {
            card.invalid = true;
            return bell::ring();
        }
    };
    let call = rotate_call(card.command, &card.ids, card.center.as_ref(), angle);
    let Some(card) = s.tools.rotate.take() else { return };
    let changes = leave(s, card);
    refresh_changes(s, changes);
    close_to_canvas(s, tx);
    if angle != 0.0 {
        s.engine_call(call);
    }
}

fn step(s: &mut State, up: bool, tens: bool) {
    let Some(card) = s.tools.rotate.as_mut() else { return };
    let current = if typed(&card.input.text) == Typed::Empty { "0".to_owned() } else { card.input.text.clone() };
    if let Some(next) = super::super::number_step::step_field(&current, Some("\u{b0}"), up, tens) {
        card.input = TextEdit::new(&next);
        let end = card.input.text.len();
        card.input.set_selection(end, end);
        preview(s);
    }
}

fn answer_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    match ev.key {
        Key::Enter => {
            tx.instant();
            commit(s, tx);
            true
        }
        Key::Escape => {
            tx.instant();
            cancel(s);
            close_to_canvas(s, tx);
            true
        }
        Key::Up | Key::Down => {
            tx.instant();
            step(s, ev.key == Key::Up, ev.mods.shift);
            true
        }
        _ => false,
    }
}

pub fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    s.tools.rotate.is_some() && ev.key == Key::Escape && answer_key(s, ev, tx)
}

pub fn poll(s: &mut State, tx: &mut Tx) {
    if let Some(card) = s.tools.rotate.as_mut()
        && std::mem::take(&mut card.focus)
    {
        tx.focus_when_shown(INPUT_KEY, true);
    }
}

fn origin(s: &State, card: &RotateCard) -> [f32; 2] {
    let canvas = super::editor(s).canvas();
    let viewport = s.canvases[canvas].viewport();
    let [left, top] = frame::canvas_origin(s, canvas);
    let [x, y, width, height] = super::screen_bounds(s, card.around.0, card.around.1);
    let height_of_card = space::FIELD_H + 2.0 * CARD_PAD;
    let floor = viewport[1] as f32 - frame::ABOVE_PALETTE - height_of_card;
    let below = y + height + GAP_FROM_SELECTION;
    let above = y - GAP_FROM_SELECTION - height_of_card;
    let at_y = if below <= floor { below } else if above >= space::EDGE { above } else { floor };
    let at_x = (x + width / 2.0 - CARD_W / 2.0).clamp(space::EDGE, (viewport[0] as f32 - CARD_W - space::EDGE).max(space::EDGE));
    [left + at_x, top + at_y.max(space::EDGE)]
}

pub fn view(s: &State) -> Option<rune::El> {
    let card = s.tools.rotate.as_ref()?;
    if !matches!(s.ui.view, View::Board | View::Footprint) {
        return None;
    }
    let c = &s.theme.c;
    let [x, y] = origin(s, card);
    let input = text_input(&card.input, ty::BODY)
        .color(c.ink)
        .key(INPUT_KEY)
        .label("Rotate by angle, degrees counterclockwise")
        .invalid(card.invalid)
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .caret(c.accent, c.accent_wash)
        .on_edit(edit_access(|s: &mut State| match s.tools.rotate.as_mut() {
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
    let enter = chrome::keycaps(c, &["\u{21b5}".to_owned()], c.ink_muted, Color::TRANSPARENT);
    Some(
        surface(c)
            .key("rotate-card")
            .pin(Some(x), Some(y), None, None)
            .w(CARD_W)
            .padding(CARD_PAD)
            .role("group")
            .label("Rotate by angle")
            .transition(motion::at_once())
            .child(
                row()
                    .gap(8.0)
                    .items_center()
                    .px(step::HALF)
                    .child(Cut::Tail.text(if card.invalid { "Type a number of degrees".into() } else { card.label.clone() }).font(ty::LABEL).color(if card.invalid { c.error } else { c.ink }).grow(1.0).min_w(0.0))
                    .child(field)
                    .child(enter),
            ),
    )
}

pub fn scene(s: &mut State, reference: &str, angle: &str) {
    s.set_view(View::Board);
    let found = s.engine.as_ref().and_then(|engine| engine.design().board.as_ref()).and_then(|(_, board)| board.footprints.iter().find(|footprint| footprint.reference() == reference).map(|footprint| footprint.uuid));
    let Some(id) = found else { return };
    s.set_selection(std::iter::once(id).collect());
    s.zoom_to_selection(false);
    open(s);
    if let Some(card) = s.tools.rotate.as_mut() {
        card.input = TextEdit::new(angle);
    }
    preview(s);
    s.finish_board_rebuild();
}

#[cfg(test)]
pub(super) fn type_into(s: &mut State, text: &str) {
    if let Some(card) = s.tools.rotate.as_mut() {
        card.input = TextEdit::new(text);
    }
    preview(s);
}

#[cfg(test)]
pub(super) fn press(s: &mut State, key: Key) {
    let mut tx = Tx::default();
    answer_key(s, &KeyEvent { key, mods: Mods::default() }, &mut tx);
}
