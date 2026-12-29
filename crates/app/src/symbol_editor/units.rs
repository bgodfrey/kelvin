use rune::{Cursor, El, col, el, row, spacer, text};

use super::item::{PanelPick, pick_cell};
use crate::shell::State;
use crate::shell::inspector::switch;
use crate::shell::keymap::Action;
use crate::theme::{motion, radius, space, step, text as ty};

const LABEL_W: f32 = 2.0 * space::FIELD_H;
const CHIPS_W: f32 = 200.0;
const LETTER_W: f32 = 7.0;

pub(super) fn unit_name(s: &State, unit: i32) -> String {
    let view = &s.symbol_editor.view;
    view.unit_display_names.get(&unit).cloned().unwrap_or_else(|| view.unit_display_name(unit))
}

impl State {
    pub(crate) fn show_symbol_unit(&mut self, unit: i32) {
        if (1..=self.symbol_editor.units).contains(&unit) && unit != self.symbol_editor.unit && self.commit_symbol_field() {
            self.symbol_editor.unit = unit;
            self.rebuild_symbol(false);
        }
    }

    pub(crate) fn show_symbol_body_style(&mut self, body_style: i32) {
        if (1..=self.symbol_editor.body_styles).contains(&body_style) && body_style != self.symbol_editor.body_style && self.commit_symbol_field() {
            self.symbol_editor.body_style = body_style;
            self.rebuild_symbol(false);
        }
    }
}

fn switcher(s: &State, key: &'static str, label: &'static str, names: &[String], shown: i32, pick: fn(i32) -> PanelPick) -> El {
    let c = &s.theme.c;
    let width: f32 = names.iter().map(|name| name.chars().count() as f32 * LETTER_W + 2.0 * space::ROW_PAD + step::HALF).sum();
    let line = row().h(space::ROW_H).gap(step::S1).items_center().child(el().w(LABEL_W).child(text(s.tr(label).to_owned()).font(ty::LABEL).color(c.ink_muted)));
    if width <= CHIPS_W {
        let chips = names.iter().zip(1..).map(|(name, at)| {
            let on = at == shown;
            el().key(format!("{key}-{at}"))
                .h(space::FIELD_H)
                .px(space::ROW_PAD)
                .center()
                .radius(radius::ROW)
                .fill(if on { c.active } else { rune::Color::TRANSPARENT })
                .hover(c.hover)
                .press(c.pressed)
                .cursor(Cursor::Pointer)
                .focusable(true)
                .role("radio")
                .checked(on)
                .label(format!("{label} {name}"))
                .on_press_tx(move |s: &mut State, tx| {
                    tx.instant();
                    s.panel_pick(pick(at));
                })
                .child(text(name.clone()).font(if on { ty::LABEL_STRONG } else { ty::LABEL }).color(if on { c.ink } else { c.ink_muted }))
        });
        return line.child(row().key(key).gap(step::HALF).items_center().children(chips));
    }
    let options = names.iter().zip(1..).map(|(name, at)| (name.clone(), pick(at), at == shown)).collect();
    let cell = pick_cell(s, key, label, Some(format!("{shown} of {}", names.len())), options);
    line.child(cell.grow(1.0).min_w(0.0))
}

fn synchronized(s: &State) -> El {
    let c = &s.theme.c;
    let on = s.synced_pins_on();
    let line = row().key("sym-synced")
        .h(space::ROW_H)
        .items_center()
        .role("switch")
        .checked(on)
        .label("Edit matching pins of all units")
        .child(text(s.tr("Edit matching pins of all units").to_owned()).font(ty::LABEL).color(c.ink_muted))
        .child(spacer())
        .child(switch(Some(on), c));
    if s.symbol_editor.units_locked {
        return line.disabled(true).opacity(motion::DISABLED_OPACITY).help("The units of this symbol are not interchangeable, so a pin is edited in its own unit only.");
    }
    line.hover(c.hover)
        .press(c.pressed)
        .cursor(Cursor::Pointer)
        .focusable(true)
        .help("A change of a pin also changes the pin at the same place in the other units.")
        .on_press(|s: &mut State| {
            if s.commit_symbol_field() {
                s.run(Action::SymbolSyncedPins);
            }
        })
}

pub(super) fn height(s: &State) -> f32 {
    let editor = &s.symbol_editor;
    let units = if editor.units > 1 { 1 + u8::from(editor.parent.is_empty()) } else { 0 };
    f32::from(units + u8::from(editor.body_styles > 1)) * space::ROW_H
}

pub(super) fn view(s: &State) -> El {
    let editor = &s.symbol_editor;
    let units: Vec<String> = (1..=editor.units).map(|unit| unit_name(s, unit)).collect();
    let styles: Vec<String> = (1..=editor.body_styles).map(|style| editor.view.body_style_description(style)).collect();
    col()
        .children((editor.units > 1).then(|| switcher(s, "sym-unit", "Unit", &units, editor.unit, PanelPick::Unit)))
        .children((editor.body_styles > 1).then(|| switcher(s, "sym-body", "Style", &styles, editor.body_style, PanelPick::BodyStyle)))
        .children((editor.units > 1 && editor.parent.is_empty()).then(|| synchronized(s)))
}
