use kelvin_engine::core::Call;
use kelvin_engine::font::strings::{EscapeContext, escape_string};
use kelvin_engine::geom::{V2, box2::Box2I};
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

mod names;
mod values;
pub use values::{available as values_available, edit as edit_values, inspector as value_inspector};

const CARD_W: f32 = 224.0;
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
    series: Option<values::Series>,
    names: names::Names,
    anchor: Anchor,
    input: TextEdit,
    was: String,
    error: Option<String>,
    focus: bool,
}

enum Target {
    Field { id: Kiid, name: String },
    Label(Call),
    BoardValue { id: Kiid, reference: String },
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

struct Anchor {
    bounds: Box2I,
    above: bool,
}

impl Anchor {
    fn point(at: V2, above: bool) -> Self {
        Self { bounds: Box2I::by_corners(at, at), above }
    }

    fn board(s: &State, id: Kiid, at: V2, above: bool) -> Self {
        use kelvin_engine::pcb::expr::item::ItemId;
        let Some(pcb) = s.pcb.as_ref() else { return Self::point(at, above) };
        let Some(ItemId::Footprint(i)) = s.engine.as_ref().and_then(|e| e.board_item(&id)) else { return Self::point(at, above) };
        let Some(f) = pcb.board().footprints.get(i as usize).filter(|fp| fp.uuid == id)
            .and_then(|fp| fp.fields.iter().position(|field| field.id == kelvin_engine::pcb::text::FieldId::Value))
        else { return Self::point(at, above) };
        let handles = pcb.handles(kelvin_render::pcb::ItemId::FpField(i as usize, f));
        match crate::shell::sheets::box_of(&s.canvases[crate::shell::BOARD].scene, handles) {
            Some((lo, hi)) => Self { bounds: Box2I::by_corners(lo, hi), above },
            None => Self::point(at, above),
        }
    }

    fn place(&self, canvas: &kelvin_app::canvas::Canvas, width: f32, height: f32) -> [f32; 2] {
        let [w, h] = canvas.viewport().map(|v| v as f32);
        let (a, b) = (self.bounds.origin(), self.bounds.end());
        let corners = [a, V2::new(a.x, b.y), V2::new(b.x, a.y), b].map(|p| canvas.screen_at([f64::from(p.x), f64::from(p.y)]).map(|v| v as f32));
        let min = |i: usize| corners.iter().map(|p| p[i]).fold(f32::INFINITY, f32::min);
        let max = |i: usize| corners.iter().map(|p| p[i]).fold(f32::NEG_INFINITY, f32::max);
        let (left, top, right, bottom) = (min(0), min(1), max(0), max(1));
        let edge = space::EDGE;
        let gap = space::ROW_PAD;
        let floor = (h - crate::shell::frame::ABOVE_PALETTE - height).max(edge);
        let limit = (w - width - edge).max(edge);
        let above = top - gap - height;
        let below = bottom + gap;
        let x = (left - gap).clamp(edge, limit);
        if above >= edge && (self.above || below > floor) { return [x, above.min(floor)]; }
        if below <= floor { return [x, below.max(edge)]; }
        let y = (top - gap).clamp(edge, floor);
        if right + gap <= limit { return [(right + gap).max(edge), y]; }
        if left - gap - width >= edge { return [(left - gap - width).min(limit), y]; }
        [x, if top > h - bottom { edge } else { floor }]
    }
}

fn field_row(s: &State, id: Kiid, name: &str) -> Option<(String, Anchor)> {
    let row = crate::dialogs::sch::field_properties::selected_rows(s, id).into_iter().find(|row| row["name"].as_str() == Some(name))?;
    let at = |key: &str| row[key].as_i64().map(|nm| (nm / 100) as i32);
    let text = row["text"].as_str()?.to_owned();
    let anchor = beside_text(s, id, name, &text).unwrap_or(Anchor::point(V2::new(at("x")?, at("y")?), false));
    Some((text, anchor))
}

fn beside_text(s: &State, id: Kiid, name: &str, shown: &str) -> Option<Anchor> {
    let symbol = s.sheets.as_ref()?.screen(s.schematic()?).items.iter().find_map(|item| match item {
        SchItem::Symbol(symbol) if symbol.uuid == id => Some(symbol),
        _ => None,
    })?;
    let field = symbol.fields.iter().find(|field| field.display_name() == name)?;
    let bounds = symbol_field_bbox(symbol, field, shown);
    Some(Anchor { above: bounds.center().y < symbol.position.y, bounds })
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
        Some((id, (value, anchor))) if s.ui.view == View::Schematic => open(s, Target::Field { id, name: name.to_owned() }, anchor, value),
        _ => crate::dialogs::sch::field_properties::open_field(s, name),
    }
}

pub(super) fn board_value(s: &mut State, point: [f32; 2]) -> bool {
    use kelvin_engine::pcb::text::FieldId;
    use kelvin_render::pcb::ItemId;
    if s.ui.view != View::Board || s.tools.select.clarify.is_some() || s.tools.active.is_some() { return false; }
    let Some(host) = super::board::host(s) else { return false };
    let mut parts = std::collections::BTreeSet::new();
    let at = super::world(s, point);
    for (handle, ..) in super::board::under(s, at, 2.0 * super::per_point(s)) {
        if let Some(ItemId::FpField(i, f)) = host.pcb.item_of(handle)
            && let Some(part) = host.board.footprints.get(i)
            && part.fields.get(f).is_some_and(|field| field.id == FieldId::Value && field.text.base.visible)
        {
            parts.insert(i);
        }
    }
    if parts.len() != 1 { return false; }
    let part = &host.board.footprints[*parts.first().expect("one hit")];
    if part.locked { return false; }
    let (id, reference, value) = (part.uuid, part.reference().to_owned(), part.value().to_owned());
    if !commit(s) { return true; }
    s.set_selection([id].into_iter().collect());
    open(s, Target::BoardValue { id, reference }, Anchor::board(s, id, at, true), value);
    true
}

pub fn label(s: &mut State, call: Call, at: V2) {
    if commit(s) { open(s, Target::Label(call), Anchor::point(at, false), String::new()); }
}

fn open(s: &mut State, target: Target, anchor: Anchor, value: String) {
    if s.refused_view_only("Editing is off") {
        return;
    }
    let mut input = TextEdit::new(value.clone());
    input.set_selection(0, value.len());
    input.focused = true;
    let names = if matches!(target, Target::Label(_)) { names::Names::load(s) } else { names::Names::default() };
    s.tools.inplace.card = Some(Box::new(Card { target, series: None, names, anchor, input, was: value, error: None, focus: true }));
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

pub(in crate::shell) fn editing(s: &State) -> bool {
    s.tools.inplace.card.is_some() || s.tools.inplace.pending.is_some()
}

pub fn close(s: &mut State) {
    s.tools.inplace.card = None;
}

fn commit(s: &mut State) -> bool {
    let Some(card) = s.tools.inplace.card.as_ref() else { return true };
    let typed = card.input.text.clone();
    let board_edit = match &card.target {
        Target::BoardValue { id, reference } => Some((reference.clone(), s.doc.components.iter().any(|component| component.footprint_id == Some(*id) && !component.symbols.is_empty()))),
        _ => None,
    };
    let escaped = escape_string(&typed, EscapeContext::QuotedStr);
    let call = match &card.target {
        Target::Field { .. } | Target::BoardValue { .. } if typed == card.was => None,
        Target::BoardValue { id, .. } => {
            let current = s.board().and_then(|board| board.footprints.iter().find(|part| part.uuid == *id));
            if current.is_none_or(|part| part.value() != card.was || part.locked) {
                return refuse(s, "The footprint changed. Check its value before trying again.".to_owned());
            }
            Some(Call { command: "field.set".into(), args: json!({ "id": id.to_string(), "field": "Value", "text": typed }) })
        }
        Target::Field { id, name } => {
            if field_row(s, *id, name).is_none_or(|(text, ..)| text != card.was) {
                return refuse(s, "This field changed. Check its value before trying again.".to_owned());
            }
            Some(Call { command: "field.set".into(), args: json!({ "id": id.to_string(), "field": name, "text": escaped }) })
        }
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
            if let Some((reference, linked)) = board_edit && let Ok(Some(_)) = applied {
                let value = call.args["text"].as_str().unwrap_or_default();
                let detail = if linked { "Board updated. The schematic is unchanged." } else { "Board value updated." };
                let title = if value.is_empty() { format!("{reference} value cleared") } else { format!("{reference} · {value}") };
                s.say(Kind::HiddenEdit { undo: true }, title, detail);
            } else {
                s.say_applied(&[name.as_str()], applied);
            }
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
    if card.series.is_some() { return values::advance(s, forward); }
    let Target::Field { id, name } = &card.target else { return };
    let (id, count) = (*id, MAIN_FIELDS.len());
    let next = match MAIN_FIELDS.iter().position(|n| n == name) {
        Some(at) if forward => MAIN_FIELDS[(at + 1) % count],
        Some(at) => MAIN_FIELDS[(at + count - 1) % count],
        None => MAIN_FIELDS[0],
    };
    if commit(s)
        && let Some((value, anchor)) = field_row(s, id, next)
    {
        open(s, Target::Field { id, name: next.to_owned() }, anchor, value);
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
        Target::BoardValue { id, .. } => {
            s.tools.inplace.card = Some(card);
            if commit(s) {
                s.set_selection([id].into_iter().collect());
                s.show_inspector();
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
    if ev.key == Key::Escape && s.tools.inplace.card.as_ref().is_some_and(|card| !card.input.is_composing()) {
        tx.instant();
        close(s);
        return true;
    }
    false
}

fn input_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if s.tools.inplace.card.as_ref().is_some_and(|card| card.input.is_composing()) { return false; }
    tx.instant();
    if names::key(s, ev) { return true; }
    match ev.key {
        Key::Enter if ev.mods.cmd => {
            full_window(s);
            focus_form(s, tx);
        }
        Key::Enter => {
            commit(s);
        }
        Key::Escape => close(s),
        Key::Tab if s.tools.inplace.card.as_ref().is_some_and(|c| c.series.is_none() && matches!(c.target, Target::BoardValue { .. })) => { commit(s); }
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
        Target::BoardValue { id, .. } => s.ui.view != View::Board || !s.selected.contains(id),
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
        if let Some(series) = &card.series { tx.scroll_into_view_in("value-order", format!("edit-value-{}", series.index)); }
    }
    started || left
}

pub fn view(s: &State) -> Option<El> {
    let card = s.tools.inplace.card.as_ref()?;
    let c = &s.theme.c;
    let (title, footprint) = match &card.target {
        Target::Field { name, .. } => (name.as_str(), name == "Footprint"),
        Target::BoardValue { reference, .. } => (reference.as_str(), false),
        Target::Label(_) => ("Net label", false),
    };
    let title = card.series.as_ref().map(values::Series::title).unwrap_or_else(|| match &card.target {
        Target::BoardValue { .. } => format!("{title} value"),
        _ => title.to_owned(),
    });
    let invalid = card.error.is_some();
    let names = card.names.matching(&card.input);
    let canvas = super::editor(s).canvas();
    let [viewport_w, _] = s.canvases[canvas].viewport();
    let preferred = if card.series.is_some() { 280.0 } else if footprint { 268.0 } else { CARD_W };
    let width = (card.input.text.chars().count() as f32 * 7.5 + 48.0).clamp(preferred, 460.0)
        .min((viewport_w as f32 - 2.0 * space::EDGE).max(1.0));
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
                card.names.pointed = None;
            }
        })
        .on_input_key(input_key);
    let field = row().h(space::FIELD_H).px(8.0).items_center().fill(c.hover).radius(radius::ROW).focus_within_ring(1.0, -1.0, c.accent).child(input);
    let actions = if let Some(series) = &card.series {
        series.actions(s)
    } else { row()
        .gap(space::BUTTON_GAP)
        .items_center()
        .children(footprint.then(|| chrome::button(&s.theme.kit, "inplace-choose", "Choose\u{2026}", chrome::Weight::Secondary).on_press(choose_footprint)))
        .child(spacer())
        .child(chrome::button(&s.theme.kit, "inplace-all", "All properties", chrome::Weight::Secondary).on_press(full_window)) };
    let panel = surface(c)
        .key("inplace-card")
        .w(width)
        .padding(space::ROW_PAD)
        .transition(motion::fade(motion::FAST, motion::FAST_EXIT))
        .child(text(title.to_owned()).font(ty::LABEL).color(c.ink_muted))
        .child(el().h(4.0))
        .child(field)
        .children(names::rows(s, card, &names))
        .children(card.error.as_ref().map(|why| col().py(4.0).child(text(why.clone()).font(ty::LABEL).color(c.error).w_full().wrap())))
        .child(el().h(6.0))
        .child(actions);
    let [left, top] = crate::shell::frame::canvas_origin(s, canvas);
    let tall = CARD_H + names.len() as f32 * space::ROW_H + if invalid { ERROR_H } else { 0.0 };
    let [x, y] = card.anchor.place(&s.canvases[canvas], width, tall);
    Some(panel.pin(Some(left + x), Some(top + y), None, None))
}

pub fn scene(s: &mut State, kind: &str) {
    if matches!(kind, "track" | "via" | "pad" | "footprint") {
        super::super::inspector::scene(s, kind, false);
        s.run(Action::Properties);
        return;
    }
    if kind == "board-values" { s.set_view(View::Board); return values::scene(s); }
    s.set_view(View::Schematic);
    if kind == "values" { return values::scene(s); }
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
