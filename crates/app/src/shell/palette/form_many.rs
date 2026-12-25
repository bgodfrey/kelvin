// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_plot.cpp (the layer list of DIALOG_PLOT, m_layerCheckListBox, with its Select all and Deselect all buttons): a field that holds a tick for each of its picks.

use kelvin_engine::pcb::layer::{Lset, PcbLayerId};
use kelvin_engine::pcb::plot::layers::seq_stackup_for_plotting;
use rune::{Color, Cursor, El, col, el, icon, row, text};
use rune_kit::{Checkbox, Kit, glyphs};

use super::super::State;
use super::form::{Field, Input, changed};
use crate::theme::{Colors, motion, radius, text as ty};

const ITEM_W: f32 = 148.0;

fn quick(key: String, label: &'static str, on: bool, c: &Colors) -> El {
    el().key(key)
        .h(24.0)
        .px(crate::theme::step::S2H)
        .center()
        .radius(radius::ROW)
        .fill(if on { c.active } else { Color::TRANSPARENT })
        .border(0.5, if on { c.edge } else { c.rule })
        .hover(c.hover)
        .press(c.pressed)
        .cursor(Cursor::Pointer)
        .focusable(true)
        .role("button")
        .motion(motion::FAST)
        .child(text(label).font(ty::LABEL_STRONG).color(if on { c.ink } else { c.ink_muted }))
}

fn item(key: String, label: &str, swatch: Option<Color>, on: bool, kit: &Kit, index: usize, name: &'static str, at: usize, c: &Colors) -> El {
    row().key(&key)
        .w(ITEM_W)
        .h(28.0)
        .px(crate::theme::step::S1H)
        .gap(8.0)
        .items_center()
        .radius(radius::ROW)
        .hover(c.hover)
        .press(c.pressed)
        .cursor(Cursor::Pointer)
        .motion(motion::FAST)
        .on_press(move |s: &mut State| flip(s, index, name, at))
        .child(Checkbox::new(on).label(label).hide_label().on_toggle(move |s: &mut State| flip(s, index, name, at)).build(kit).key(format!("{key}-box")))
        .child(el().size(8.0, 8.0).radius(radius::FULL).fill(swatch.unwrap_or(Color::TRANSPARENT)))
        .child(text(label).font(ty::LABEL).color(if on { c.ink } else { c.ink_muted }))
}

fn set_all(s: &mut State, index: usize, name: &'static str, on: impl Fn(&str) -> bool) {
    if let Some(form) = s.palette.form.as_mut() {
        let field = &mut form.fields[index];
        if let Input::Many(ticked) = &mut field.input {
            for (tick, pick) in ticked.iter_mut().zip(&field.picks) {
                *tick = on(&pick.value);
            }
        }
    }
    changed(s, name);
}

pub(super) fn is_fab_layer(value: &str) -> bool {
    value.ends_with(".Cu") || matches!(value, "Edge.Cuts" | "F.Mask" | "B.Mask" | "F.Paste" | "B.Paste" | "F.SilkS" | "B.SilkS")
}

pub fn select_fab_layers(s: &mut State, index: usize, name: &'static str) {
    set_all(s, index, name, is_fab_layer);
}

pub fn set_copper(s: &mut State, index: usize, name: &'static str, on: bool) {
    if let Some(form) = s.palette.form.as_mut() {
        let field = &mut form.fields[index];
        if let Input::Many(ticked) = &mut field.input {
            for (tick, pick) in ticked.iter_mut().zip(&field.picks) {
                if pick.value.ends_with(".Cu") {
                    *tick = on;
                }
            }
        }
    }
    changed(s, name);
}

pub fn arrange(field: &mut Field, order: &[String]) {
    let Input::Many(ticked) = &mut field.input else { return };
    let mut entries: Vec<_> = std::mem::take(&mut field.picks).into_iter().zip(ticked.drain(..)).collect();
    let mut sorted = Vec::with_capacity(entries.len());
    for value in order {
        if let Some(at) = entries.iter().position(|(pick, _)| pick.value == *value) {
            sorted.push(entries.remove(at));
        }
    }
    sorted.extend(entries);
    let (picks, marks): (Vec<_>, Vec<_>) = sorted.into_iter().unzip();
    field.picks = picks;
    *ticked = marks;
}

fn flip(s: &mut State, index: usize, name: &'static str, at: usize) {
    if let Some(Input::Many(ticked)) = s.palette.form.as_mut().map(|form| &mut form.fields[index].input) {
        ticked[at] = !ticked[at];
    }
    changed(s, name);
}

fn remember_order(s: &mut State, index: usize, name: &'static str) {
    if let Some(form) = s.palette.form.as_ref() {
        s.palette.list_orders.insert(name, form.fields[index].picks.iter().map(|pick| pick.value.clone()).collect());
    }
    changed(s, name);
}

pub fn shift(s: &mut State, index: usize, name: &'static str, at: usize, up: bool) {
    if let Some(form) = s.palette.form.as_mut() {
        let field = &mut form.fields[index];
        let Some(to) = (if up { at.checked_sub(1) } else { Some(at + 1) }).filter(|to| *to < field.picks.len()) else { return };
        field.picks.swap(at, to);
        if let Input::Many(ticked) = &mut field.input {
            ticked.swap(at, to);
        }
    }
    remember_order(s, index, name);
}

pub fn stackup_order(s: &mut State, index: usize, name: &'static str) {
    if let Some(form) = s.palette.form.as_mut() {
        let field = &mut form.fields[index];
        let layers: Vec<PcbLayerId> = field.picks.iter().filter_map(|pick| PcbLayerId::name_to_layer(&pick.value)).collect();
        let order: Vec<String> = seq_stackup_for_plotting(Lset::of(&layers)).iter().map(|layer| layer.name()).collect();
        arrange(field, &order);
    }
    remember_order(s, index, name);
}

fn arrow(key: String, glyph: &'static rune::Icon, help: &'static str, enabled: bool, c: &Colors) -> El {
    el().key(key)
        .size(24.0, 24.0)
        .center()
        .radius(radius::ROW)
        .hover(c.hover)
        .press(c.pressed)
        .cursor(Cursor::Pointer)
        .focusable(true)
        .role("button")
        .label(help)
        .help(help)
        .motion(motion::FAST)
        .child(icon(glyph, 14.0).color(if enabled { c.ink_muted } else { c.rule }))
}

pub fn many_field(field: &Field, index: usize, ticked: &[bool], kit: &Kit, c: &Colors) -> El {
    let name = field.def.name;
    let count = ticked.iter().filter(|on| **on).count();
    let has_copper = field.picks.iter().any(|pick| pick.value.ends_with(".Cu"));
    let all = count == ticked.len() && count > 0;
    let none = count == 0;
    let copper_only = has_copper && count > 0 && field.picks.iter().zip(ticked).all(|(pick, on)| *on == pick.value.ends_with(".Cu"));
    let fab = field.layer_commands.then(|| field.picks.iter().zip(ticked).all(|(pick, on)| *on == is_fab_layer(&pick.value)) && count > 0);
    let quick_row = row()
        .gap(crate::theme::step::S1H)
        .items_center()
        .child(quick(format!("arg-{name}-all"), "All", all, c).on_press(move |s: &mut State| set_all(s, index, name, |_| true)))
        .children(fab.map(|on| quick(format!("arg-{name}-fab"), "Fab layers", on, c).on_press(move |s: &mut State| select_fab_layers(s, index, name))))
        .children((has_copper && field.layer_commands).then(|| quick(format!("arg-{name}-add-copper"), "Add copper", false, c).on_press(move |s: &mut State| set_copper(s, index, name, true))))
        .children((has_copper && field.layer_commands).then(|| quick(format!("arg-{name}-drop-copper"), "Drop copper", false, c).on_press(move |s: &mut State| set_copper(s, index, name, false))))
        .children((has_copper && !field.movable && !field.layer_commands).then(|| quick(format!("arg-{name}-copper"), "Copper", copper_only, c).on_press(move |s: &mut State| set_all(s, index, name, |value| value.ends_with(".Cu")))))
        .child(quick(format!("arg-{name}-none"), "None", none, c).on_press(move |s: &mut State| set_all(s, index, name, |_| false)))
        .children(field.movable.then(|| quick(format!("arg-{name}-stackup"), "Stackup order", false, c).on_press(move |s: &mut State| stackup_order(s, index, name))))
        .child(el().grow(1.0))
        .child(text(format!("{count} of {}", ticked.len())).font(ty::FIGURE).color(if none && field.def.required { c.warning } else { c.ink }));
    if field.movable {
        let last = field.picks.len().saturating_sub(1);
        let rows = field.picks.iter().zip(ticked).enumerate().map(|(i, (pick, on))| {
            row().items_center().gap(crate::theme::step::HALF).child(item(format!("arg-{name}-{i}"), &pick.label, pick.color, *on, kit, index, name, i, c))
            .child(arrow(format!("arg-{name}-up-{i}"), &glyphs::CHEVRON_UP, "Move up", i > 0, c).on_press(move |s: &mut State| shift(s, index, name, i, true)))
            .child(arrow(format!("arg-{name}-down-{i}"), &glyphs::CHEVRON_DOWN, "Move down", i < last, c).on_press(move |s: &mut State| shift(s, index, name, i, false)))
        });
        return col().role("group").label(&field.label).gap(8.0).w_full().child(quick_row).child(crate::shell::chrome::scrolled(col().key(format!("arg-{name}-list")).max_h(196.0)).children(rows));
    }
    let items = field.picks.iter().zip(ticked).enumerate().map(|(i, (pick, on))| {
        item(format!("arg-{name}-{i}"), &pick.label, pick.color, *on, kit, index, name, i, c)
    });
    col().role("group").label(&field.label).gap(8.0).w_full().child(quick_row).child(row().flex_wrap().gap(crate::theme::step::HALF).children(items))
}
