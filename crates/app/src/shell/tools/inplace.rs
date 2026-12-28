use kelvin_engine::core::Call;
use kelvin_engine::font::strings::{EscapeContext, escape_string};
use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::track::BoardTrack;
use kelvin_engine::sch::bounding_box::symbol_field_bbox;
use kelvin_engine::sch::screen::SchItem;
use rune::{El, Key, KeyEvent, TextEdit, Tx, col, edit_access, el, row, spacer, text, text_input};
use serde_json::{Value, json};

use super::super::chrome::{self, surface};
use super::super::feedback::Kind;
use super::super::keymap::Action;
use super::super::model::ItemAction;
use super::super::{State, View, dock, inspector};
use crate::theme::{motion, radius, space, text as ty};

const CARD_W: f32 = 260.0;
const CARD_H: f32 = 90.0;
const ERROR_H: f32 = 24.0;
const FIELD_KEY: &str = "inplace-input";
const MAIN_FIELDS: [&str; 3] = ["Reference", "Value", "Footprint"];

#[derive(Default)]
pub struct InPlace {
    card: Option<Box<Card>>,
    asked: Option<Vec<Kiid>>,
    pending: Option<&'static str>,
    typing: bool,
}

struct Card {
    target: Target,
    at: V2,
    above: bool,
    input: TextEdit,
    was: String,
    error: Option<String>,
    focus: bool,
}

enum Target {
    Field { id: Kiid, name: String },
    Label(Call),
}

fn sorted_selection(s: &State) -> Vec<Kiid> {
    let mut ids = s.shown_selection();
    ids.sort_by_key(ToString::to_string);
    ids
}

pub fn properties(s: &mut State, action: ItemAction) -> bool {
    let name = match action {
        ItemAction::TrackViaProperties => {
            let ids = s.shown_selection();
            let vias_only = s.board().is_some_and(|board| board.tracks.iter().filter(|t| ids.contains(&t.uuid())).all(|t| matches!(t, BoardTrack::Via(_))));
            if vias_only { "Diameter" } else { "Width" }
        }
        ItemAction::PadProperties => "Size X",
        ItemAction::FootprintProperties => "Position X",
        _ => return false,
    };
    let ids = sorted_selection(s);
    if s.tools.inplace.asked.as_ref() == Some(&ids) {
        s.tools.inplace.asked = None;
        return false;
    }
    s.tools.inplace.asked = Some(ids);
    s.tools.inplace.pending = Some(name);
    dock::set_open(s, dock::Side::Right, true, dock::Via::Key);
    true
}

pub fn menu_pick(s: &mut State, by_keys: bool, action: Action) {
    if action == Action::Properties {
        s.tools.inplace.asked = Some(sorted_selection(s));
    }
    dock::run_by_key(s, by_keys, action);
}

pub fn pressed_again(s: &mut State, tx: &mut Tx) -> bool {
    let dialog = s.doc.selection.as_ref().and_then(|selection| selection.actions.iter().copied().find(|a| matches!(a, ItemAction::TrackViaProperties | ItemAction::PadProperties | ItemAction::FootprintProperties)));
    let Some(action) = dialog.filter(|_| s.tools.inplace.asked.as_ref() == Some(&sorted_selection(s))) else { return false };
    s.cancel_edit(tx);
    s.tools.inplace.asked = None;
    s.item_action(action);
    true
}

fn field_row(s: &State, id: Kiid, name: &str) -> Option<(String, V2, bool)> {
    let row = crate::dialogs::sch::field_properties::selected_rows(s, id).into_iter().find(|row| row["name"].as_str() == Some(name))?;
    let at = |key: &str| row[key].as_i64().map(|nm| (nm / 100) as i32);
    let text = row["text"].as_str()?.to_owned();
    let drawn = beside_text(s, id, name, &text);
    let (point, above) = drawn.unwrap_or((V2::new(at("x")?, at("y")?), false));
    Some((text, point, above))
}

fn beside_text(s: &State, id: Kiid, name: &str, shown: &str) -> Option<(V2, bool)> {
    let symbol = s.sheets.as_ref()?.screen(s.schematic()?).items.iter().find_map(|item| match item {
        SchItem::Symbol(symbol) if symbol.uuid == id => Some(symbol),
        _ => None,
    })?;
    let field = symbol.fields.iter().find(|field| field.display_name() == name)?;
    let bbox = symbol_field_bbox(symbol, field, shown);
    let (a, b) = (bbox.origin(), bbox.end());
    let (top, bottom) = (a.y.min(b.y), a.y.max(b.y));
    let above = top / 2 + bottom / 2 < symbol.position.y;
    Some((V2::new(a.x.min(b.x), if above { top } else { bottom }), above))
}

pub fn field(s: &mut State, name: &str) {
    let found = match s.shown_selection().as_slice() {
        [one] => {
            let id = super::owner_of_field(s, *one).map_or(*one, |(owner, _)| owner);
            field_row(s, id, name).map(|row| (id, row))
        }
        _ => None,
    };
    match found {
        Some((id, (value, at, above))) if s.ui.view == View::Schematic => open(s, Target::Field { id, name: name.to_owned() }, (at, above), value),
        _ => crate::dialogs::sch::field_properties::open_field(s, name),
    }
}

pub fn label(s: &mut State, call: Call, at: V2) {
    commit(s);
    open(s, Target::Label(call), (at, false), String::new());
}

fn open(s: &mut State, target: Target, (at, above): (V2, bool), value: String) {
    let mut input = TextEdit::new(value.clone());
    input.set_selection(0, value.len());
    input.focused = true;
    s.tools.inplace.card = Some(Box::new(Card { target, at, above, input, was: value, error: None, focus: true }));
}

pub(super) fn new_label(s: &mut State, class: bool, mut args: serde_json::Map<String, Value>, [kind, document]: [String; 2], at: V2, tx: &mut Tx) {
    args.extend([("document".to_owned(), json!(document)), ("kind".to_owned(), json!(kind)), ("at".to_owned(), json!([i64::from(at.x) * 100, i64::from(at.y) * 100]))]);
    let call = Call { command: "label.add".into(), args: Value::Object(args) };
    if !class {
        return label(s, call, at);
    }
    label_form(s, &call, "");
    focus_form(s, tx);
}

fn label_form(s: &mut State, call: &Call, typed: &str) {
    crate::shell::palette::open_form(s, "label.add");
    s.ui.palette_open = true;
    let Some(form) = s.palette.form.as_mut() else { return };
    if let Some(values) = call.args.as_object() {
        super::sheet_draw::preset_recalled(form, values);
    }
    if let Some(at) = call.args["at"].as_array().and_then(|at| Some([at.first()?.as_i64()?, at.get(1)?.as_i64()?])) {
        form.preset_point("at", at);
    }
    if !typed.is_empty() {
        form.fill("text", typed);
    }
}

fn focus_form(s: &State, tx: &mut Tx) {
    if let Some(key) = s.palette.form.as_ref().and_then(crate::shell::palette::form::Form::first_focus) {
        tx.focus_when_shown(key, false);
    }
}

pub fn close(s: &mut State) {
    s.tools.inplace.card = None;
}

fn commit(s: &mut State) -> bool {
    let Some(card) = s.tools.inplace.card.as_ref() else { return true };
    let typed = card.input.text.clone();
    let escaped = escape_string(&typed, EscapeContext::QuotedStr);
    let call = match &card.target {
        Target::Field { .. } if typed == card.was => None,
        Target::Field { id, name } => Some(Call { command: "field.set".into(), args: json!({ "id": id.to_string(), "field": name, "text": escaped }) }),
        Target::Label(_) if typed.trim().is_empty() => return refuse(s, "Type the net name, or press Escape.".to_owned()),
        Target::Label(call) => {
            let mut call = call.clone();
            call.args["text"] = Value::String(typed);
            Some(call)
        }
    };
    let Some(call) = call else {
        close(s);
        return true;
    };
    let name = call.command.clone();
    let applied = s.engine_apply(call.clone());
    match applied {
        Err(why) => refuse(s, why),
        applied => {
            close(s);
            if name == "label.add" {
                super::remember_placed(s, &call);
                super::super::sheet_sync::placed(s);
            }
            s.say_applied(&[name.as_str()], applied);
            true
        }
    }
}

fn refuse(s: &mut State, why: String) -> bool {
    if let Some(card) = s.tools.inplace.card.as_mut() {
        card.error = Some(why);
        card.focus = true;
    }
    false
}

fn step(s: &mut State, forward: bool) {
    let Some(card) = s.tools.inplace.card.as_ref() else { return };
    let Target::Field { id, name } = &card.target else { return };
    let (id, count) = (*id, MAIN_FIELDS.len());
    let next = match MAIN_FIELDS.iter().position(|n| n == name) {
        Some(at) if forward => MAIN_FIELDS[(at + 1) % count],
        Some(at) => MAIN_FIELDS[(at + count - 1) % count],
        None => MAIN_FIELDS[0],
    };
    if commit(s)
        && let Some((value, at, above)) = field_row(s, id, next)
    {
        open(s, Target::Field { id, name: next.to_owned() }, (at, above), value);
    }
}

fn full_window(s: &mut State) {
    let Some(card) = s.tools.inplace.card.take() else { return };
    let typed = (card.input.text != card.was).then(|| card.input.text.clone());
    match card.target {
        Target::Field { id, name } => {
            s.set_selection([id].into_iter().collect());
            crate::dialogs::sch::field_properties::open_field(s, &name);
            if let (Some(typed), Some(form)) = (typed, s.palette.form.as_mut()) {
                form.fill("text", &typed);
            }
        }
        Target::Label(call) => label_form(s, &call, &card.input.text),
    }
}

fn choose_footprint(s: &mut State) {
    full_window(s);
    if s.palette.form.is_some() {
        crate::shell::chooser::open_for_field(s, "text");
    }
}

pub fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if s.tools.inplace.card.is_some() && ev.key == Key::Escape {
        tx.instant();
        close(s);
        return true;
    }
    false
}

fn input_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    tx.instant();
    match ev.key {
        Key::Enter if ev.mods.cmd => {
            full_window(s);
            focus_form(s, tx);
        }
        Key::Enter => {
            commit(s);
        }
        Key::Escape => close(s),
        Key::Tab => step(s, !ev.mods.shift),
        _ => return false,
    }
    true
}

pub fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let started = s.tools.inplace.pending.is_some();
    if let Some(name) = s.tools.inplace.pending.take() {
        s.show_inspector();
        s.begin_edit(name, tx);
        tx.focus_when_shown(inspector::FIELD, true);
        s.tools.inplace.typing = s.ui.inspect.row.is_some();
    } else if s.tools.inplace.typing && s.ui.inspect.row.is_none() {
        s.tools.inplace.typing = false;
        s.tools.inplace.asked = None;
    }
    let left = s.tools.inplace.card.as_ref().is_some_and(|card| match &card.target {
        Target::Field { id, .. } => s.ui.view != View::Schematic || !s.shown_selection().iter().any(|picked| picked == id || super::owner_of_field(s, *picked).is_some_and(|(owner, _)| owner == *id)),
        Target::Label(_) => s.ui.view != View::Schematic,
    });
    if left && !commit(s) {
        let refused = s.tools.inplace.card.take().filter(|card| !card.input.text.trim().is_empty());
        if let Some(Card { input, error: Some(why), .. }) = refused.map(|card| *card) {
            s.say(Kind::Refusal { near: None }, &format!("Not saved: {}", input.text), why);
        }
    }
    if let Some(card) = s.tools.inplace.card.as_mut()
        && std::mem::take(&mut card.focus)
    {
        tx.focus_when_shown(FIELD_KEY, true);
    }
    started || left
}

pub fn view(s: &State) -> Option<El> {
    let card = s.tools.inplace.card.as_ref()?;
    let c = &s.theme.c;
    let (title, footprint) = match &card.target {
        Target::Field { name, .. } => (name.as_str(), name == "Footprint"),
        Target::Label(_) => ("Net label", false),
    };
    let invalid = card.error.is_some();
    let input = text_input(&card.input, ty::BODY)
        .color(c.ink)
        .key(FIELD_KEY)
        .label(title.to_owned())
        .invalid(invalid)
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .caret(c.accent, c.text_selection)
        .on_edit(edit_access(|s: &mut State| match s.tools.inplace.card.as_mut() {
            Some(card) => &mut card.input,
            None => &mut s.palette.spare,
        }))
        .on_input_change(|s: &mut State, _| {
            if let Some(card) = s.tools.inplace.card.as_mut() {
                card.error = None;
            }
        })
        .on_input_key(input_key);
    let field = row().h(space::FIELD_H).px(8.0).items_center().fill(c.hover).radius(radius::ROW).focus_within_ring(1.0, -1.0, c.accent).child(input);
    let actions = row()
        .gap(space::BUTTON_GAP)
        .items_center()
        .children(footprint.then(|| chrome::button(&s.theme.kit, "inplace-choose", "Choose\u{2026}", chrome::Weight::Secondary).on_press(choose_footprint)))
        .child(spacer())
        .child(chrome::button(&s.theme.kit, "inplace-all", "All properties", chrome::Weight::Secondary).on_press(full_window));
    let panel = surface(c)
        .key("inplace-card")
        .w(CARD_W)
        .padding(space::ROW_PAD)
        .transition(motion::fade(motion::FAST, motion::FAST_EXIT))
        .child(text(title.to_owned()).font(ty::LABEL).color(c.ink_muted))
        .child(el().h(4.0))
        .child(field)
        .children(card.error.as_ref().map(|why| col().py(4.0).child(text(why.clone()).font(ty::LABEL).color(c.error).w_full().wrap())))
        .child(el().h(6.0))
        .child(actions);
    let canvas = super::editor(s).canvas();
    let [at_x, at_y] = super::screen(s, card.at);
    let [viewport_w, viewport_h] = s.canvases[canvas].viewport();
    let [left, top] = crate::shell::frame::canvas_origin(s, canvas);
    let tall = if invalid { CARD_H + ERROR_H } else { CARD_H };
    let floor = viewport_h as f32 - crate::shell::frame::ABOVE_PALETTE - tall;
    let x = left + (at_x - 8.0).min(viewport_w as f32 - CARD_W - space::EDGE).max(space::EDGE);
    let beside = if card.above && at_y - 8.0 - tall >= space::EDGE { at_y - 8.0 - tall } else { at_y + 8.0 };
    let y = top + beside.min(floor).max(space::EDGE);
    Some(panel.pin(Some(x), Some(y), None, None))
}

pub fn scene(s: &mut State, kind: &str) {
    if matches!(kind, "track" | "via" | "pad" | "footprint") {
        super::super::inspector::scene(s, kind, false);
        s.run(Action::Properties);
        return;
    }
    s.set_view(View::Schematic);
    if kind == "label" {
        let at = V2::new(1_500_000, 1_000_000);
        let document = crate::shell::palette::form::sheet_of(s).0;
        let call = Call { command: "label.add".into(), args: json!({ "document": document, "kind": "label", "at": [i64::from(at.x) * 100, i64::from(at.y) * 100] }) };
        label(s, call, at);
        return;
    }
    let symbol = s.schematic().zip(s.sheets.as_ref()).and_then(|(schematic, sheets)| {
        sheets.screen(schematic).items.iter().find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol.uuid),
            _ => None,
        })
    });
    s.set_selection(symbol.into_iter().collect());
    field(s, if kind == "footprint-field" { "Footprint" } else { "Value" });
}
