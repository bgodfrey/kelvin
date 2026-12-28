// Port of KiCad 10.0.8 pcbnew/zone_manager/dialog_zone_manager.cpp (the list of the zones in priority order with the buttons to move a zone to the top, up, down and to the bottom).

use rune::{Cursor, El, col, el, row, text};

use super::form::{Form, Input, text_field};
use super::hotkeys::button;
use crate::dialogs::pcb::zone_manager::{self, Move};
use kelvin_app::canvas::CANVAS_MARK;

use crate::shell::{PREVIEW, State};
use crate::theme::{Colors, radius, text as ty};

const PREVIEW_H: f32 = zone_manager::PREVIEW_SIZE.1 as f32;

const MOVES: [(&str, &str, Move); 4] = [("zone-move-top", "Top", Move::Top), ("zone-move-up", "Up", Move::Up), ("zone-move-down", "Down", Move::Down), ("zone-move-bottom", "Bottom", Move::Bottom)];

fn zone_place(facts: &zone_manager::Facts, units: crate::shell::model::Units) -> String {
    use kelvin_engine::libeval::units::{EdaDataType, PCB_IU_SCALE};
    use kelvin_engine::properties::units::message_text_from_value;
    let area = message_text_from_value(&PCB_IU_SCALE, units.eda(), facts.area_mm2 * 1.0e12, false, EdaDataType::Area);
    let at = |mm: f64| crate::shell::model::length_text((mm * 1e6).round() as i64, units);
    format!("{area} {} at {}, {}", crate::shell::model::area_unit(units.eda()), at(facts.centre_mm.0), at(facts.centre_mm.1))
}

pub(super) fn toolbar(t: &crate::theme::Theme) -> El {
    let c = &t.c;
    col().gap(crate::theme::step::S1H).w_full()
        .child(text("Fill order · Higher priorities fill first. Other zones on the same layer fill around them.").font(ty::LABEL).color(c.ink_muted).wrap().w_full())
        .child(row().gap(crate::theme::step::S1H).children(MOVES.iter().map(|(key, label, movement)| {
            let movement = *movement;
            button(key, label, false, &t.kit).on_press(move |s: &mut State| zone_manager::move_selected(s, movement))
        })))
}

pub(super) fn preview(c: &Colors) -> El {
    row().key("zone-preview").w_full().h(PREVIEW_H).radius(radius::ROW).border(0.5, c.edge).child(rune::effect(CANVAS_MARK + PREVIEW as u32).w_full().h_full())
}

pub(super) fn zone_row(s: &State, form: &Form, index: usize, c: &Colors) -> El {
    let field = &form.fields[index];
    let selected = form.cursor == Some(index);
    let id = field.source.as_ref().map(|source| source.value.clone()).unwrap_or_default();
    let facts = zone_manager::facts(s, &id);
    let (name, net_label, layers, place) = match &facts {
        Some(facts) => (
            facts.name.clone(),
            if facts.net.is_empty() { "no net".to_owned() } else { facts.net.clone() },
            facts.layers.clone(),
            zone_place(facts, form.units),
        ),
        None => (String::new(), String::new(), Vec::new(), String::new()),
    };
    let draft = form.zone_names.get(&index).map(|(_, edit)| edit);
    let name = draft.map_or(name.as_str(), |edit| edit.text.as_str());
    let title = if let Some(edit) = draft.filter(|_| selected) {
        rune::text_input(edit, ty::LABEL).key(format!("zone-name-{index}")).label("Zone name")
            .single_line().placeholder("Unnamed zone", c.ink_muted).color(c.ink).caret(c.accent, c.text_selection)
            .fill(c.hover).radius(radius::ROW).px(crate::theme::space::ROW_PAD).h(crate::theme::space::FIELD_H).min_w(0.0).grow(1.0)
            .on_edit(move |s: &mut State| match s.palette.form.as_mut().and_then(|form| form.zone_names.get_mut(&index)) {
                Some((_, edit)) => edit,
                None => &mut s.palette.spare,
            })
            .on_input_change(|s: &mut State, _| {
                if let Some(form) = s.palette.form.as_mut() {
                    form.effect = true;
                }
            })
    } else {
        let name = if name.is_empty() { "Unnamed zone" } else { name };
        crate::shell::chrome::cut(text(name).font(ty::LABEL_STRONG).color(c.ink).shrink(), name, crate::shell::chrome::Cut::Tail)
    };
    let swatches = row().gap(4.0).items_center().flex_wrap().children(layers.iter().map(|(layer, color)| row().gap(4.0).items_center().child(el().size(10.0, 10.0).radius(radius::MARK).fill(*color).border(0.5, c.rule)).child(text(layer).font(ty::LABEL).color(c.ink))));
    let facts_col = col().gap(crate::theme::step::HALF).grow(1.0).min_w(0.0)
        .child(row().gap(8.0).items_center().child(title).child(text("·").font(ty::LABEL).color(c.ink_muted)).child(crate::shell::chrome::cut(text(&net_label).font(ty::LABEL).color(c.ink).shrink(), &net_label, crate::shell::chrome::Cut::Tail)).child(swatches))
        .child(row().gap(crate::theme::step::S2H).items_center().child(crate::shell::chrome::cut(text(&place).font(ty::LABEL).color(c.ink_muted).shrink(), &place, crate::shell::chrome::Cut::Tail)));
    let number = match &field.input {
        Input::Text(edit) => text_field(field, index, edit, form.units, c).w(64.0),
        _ => el(),
    };
    let spoken = format!("{}, {net_label}", if name.is_empty() { "Unnamed zone" } else { name });
    row().key(format!("zone-row-{index}"))
        .gap(12.0)
        .items_center()
        .w_full()
        .px(8.0)
        .py(crate::theme::step::S1H)
        .radius(radius::ROW)
        .fill(if selected { c.active } else { rune::Color::TRANSPARENT })
        .hover(c.hover).press(c.pressed)
        .cursor(Cursor::Pointer)
        .role("row")
        .label(spoken)
        .on_press(move |s: &mut State| zone_manager::select(s, index))
        .child(facts_col)
        .child(number)
}
