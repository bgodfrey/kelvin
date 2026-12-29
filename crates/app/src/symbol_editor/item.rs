use kelvin_engine::core::symbol_edit::orientation_name;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::sch::common::{FillType, HAlign, VAlign};
use kelvin_engine::sch::field::Field;
use kelvin_engine::sch::lib_symbol::{LibItem, Pin};
use kelvin_engine::sch::shape::Shape;
use kelvin_engine::sch::{pin_shape_token, pin_type_token};
use rune::{Cursor, El, TextEdit, Tx, col, el, icon, row, text};
use rune_kit::glyphs;
use serde_json::{Value, json};

use super::side::{NAME_WIDTH, field_input};
use super::{FieldEdit, field_key};
use crate::dialogs::sch::field_properties::color_text;
use crate::dialogs::sch::lib_shape_properties::{FILL_LABELS, FILLS, STYLE_LABELS, STYLES, fill_token};
use crate::dialogs::sch::pin_properties::{ORIENTATION_LABELS, ORIENTATIONS, SHAPE_LABELS, SHAPES, TYPE_LABELS, TYPES};
use crate::shell::State;
use crate::shell::chrome::{Cut, FieldState, Weight, button, field_state};
use crate::shell::inspector::switch;
use crate::shell::feedback::Kind;
use crate::shell::keymap::Action;
use crate::shell::model::{Units, field_length, length_nm};
use crate::shell::palette::menu::{Pick, Row};
use crate::theme::{radius, space, step, text as ty};

const NM_PER_IU: i64 = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemText {
    PinName,
    PinNumber,
    PinX,
    PinY,
    PinLength,
    PinNameSize,
    PinNumberSize,
    LineWidth,
    LineColor,
    FillColor,
    TextX,
    TextY,
    TextSize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ItemEdit {
    id: Kiid,
    property: ItemText,
    units: Units,
    initial: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemChoice {
    PinType,
    PinShape,
    PinOrientation,
    LineStyle,
    Fill,
    TextOrientation,
    TextAcross,
    TextUpright,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelPick {
    Item(Kiid, ItemChoice, &'static str),
    ItemUnit(Kiid, i32),
    ItemBodyStyle(Kiid, i32),
    Unit(i32),
    BodyStyle(i32),
}

fn pick_rows(s: &mut State, key: &'static str, options: &[(String, PanelPick, bool)]) {
    let rows = options.iter().map(|(label, pick, on)| Row::Item { label: s.tr(label).to_owned(), keys: Vec::new(), pick: Pick::SymbolPanel(*pick), disabled: None, checked: Some(*on) }).collect();
    crate::shell::palette::menu::toggle_rows(s, key, rows);
}

enum Shown {
    Pin(Box<Pin>),
    Shape(Box<Shape>),
    Field(Box<Field>),
}

impl Shown {
    fn command(&self) -> &'static str {
        match self {
            Shown::Pin(_) => "lib_pin.set",
            Shown::Shape(_) => "lib_shape.set",
            Shown::Field(_) => "lib_field.set",
        }
    }

    fn target(&self, id: Kiid, mut args: Value) -> Value {
        match self {
            Shown::Field(field) => args["field"] = json!(field.display_name()),
            _ => args["id"] = json!(id.to_string()),
        }
        args
    }

    fn place(&self) -> (i32, i32) {
        match self {
            Shown::Pin(pin) => (pin.unit, pin.body_style),
            Shown::Shape(shape) => (shape.unit, shape.body_style),
            Shown::Field(_) => (0, 0),
        }
    }

    fn texts(&self) -> Vec<ItemText> {
        match self {
            Shown::Field(_) => vec![ItemText::TextX, ItemText::TextY, ItemText::TextSize],
            Shown::Pin(_) => vec![ItemText::PinName, ItemText::PinNumber, ItemText::PinX, ItemText::PinY, ItemText::PinLength, ItemText::PinNameSize, ItemText::PinNumberSize],
            Shown::Shape(shape) if shape.fill.kind == FillType::Color => vec![ItemText::LineWidth, ItemText::LineColor, ItemText::FillColor],
            Shown::Shape(_) => vec![ItemText::LineWidth, ItemText::LineColor],
        }
    }
}

impl ItemText {
    fn parts(self) -> (&'static str, &'static str) {
        match self {
            ItemText::PinName => ("name", "Pin name"),
            ItemText::PinNumber => ("number", "Pin number"),
            ItemText::PinX => ("x", "X position"),
            ItemText::PinY => ("y", "Y position"),
            ItemText::PinLength => ("length", "Pin length"),
            ItemText::PinNameSize => ("name_size", "Name text size"),
            ItemText::PinNumberSize => ("number_size", "Number text size"),
            ItemText::LineWidth => ("stroke_width", "Line width"),
            ItemText::LineColor => ("line_color", "Line color"),
            ItemText::FillColor => ("fill_color", "Fill color"),
            ItemText::TextX => ("x", "X position"),
            ItemText::TextY => ("y", "Y position"),
            ItemText::TextSize => ("size", "Text size"),
        }
    }

    fn is_length(self) -> bool {
        !matches!(self, ItemText::PinName | ItemText::PinNumber | ItemText::LineColor | ItemText::FillColor)
    }

    fn edit_name(self) -> String {
        format!("item:{}", self.parts().0)
    }

    fn shown(self, item: &Shown, units: Units) -> String {
        let length = |iu: i32| field_length(i64::from(iu) * NM_PER_IU, units);
        match (self, item) {
            (ItemText::PinName, Shown::Pin(pin)) => pin.name.clone(),
            (ItemText::PinNumber, Shown::Pin(pin)) => pin.number.clone(),
            (ItemText::PinX, Shown::Pin(pin)) => length(pin.position.x),
            (ItemText::PinY, Shown::Pin(pin)) => length(pin.position.y),
            (ItemText::PinLength, Shown::Pin(pin)) => length(pin.length),
            (ItemText::PinNameSize, Shown::Pin(pin)) => length(pin.name_text_size),
            (ItemText::PinNumberSize, Shown::Pin(pin)) => length(pin.number_text_size),
            (ItemText::LineWidth, Shown::Shape(shape)) if shape.stroke.width > 0 => length(shape.stroke.width),
            (ItemText::LineColor, Shown::Shape(shape)) => color_text(shape.stroke.color),
            (ItemText::FillColor, Shown::Shape(shape)) => color_text(shape.fill.color),
            (ItemText::TextX, Shown::Field(field)) => length(field.text.pos.x),
            (ItemText::TextY, Shown::Field(field)) => length(field.text.pos.y),
            (ItemText::TextSize, Shown::Field(field)) => length(field.text.size.y),
            _ => String::new(),
        }
    }

    fn args(self, item: &Shown, units: Units, raw: &str) -> Result<Value, String> {
        let trimmed = raw.trim();
        if !self.is_length() {
            let word = if matches!(self, ItemText::LineColor | ItemText::FillColor) && trimmed.is_empty() { "default" } else { raw };
            return Ok(json!({ self.parts().0: word }));
        }
        let nm = match (self, length_nm(trimmed, units)) {
            (ItemText::LineWidth, _) if trimmed.is_empty() => 0,
            (_, Some(nm)) => (nm as f64 / NM_PER_IU as f64).round() as i64 * NM_PER_IU,
            _ => return Err(format!("\u{201c}{trimmed}\u{201d} is not a length.")),
        };
        Ok(match (self, item) {
            (ItemText::PinX, Shown::Pin(pin)) => json!({ "at": [nm, i64::from(pin.position.y) * NM_PER_IU] }),
            (ItemText::PinY, Shown::Pin(pin)) => json!({ "at": [i64::from(pin.position.x) * NM_PER_IU, nm] }),
            (ItemText::TextX, Shown::Field(field)) => json!({ "at": [nm, i64::from(field.text.pos.y) * NM_PER_IU] }),
            (ItemText::TextY, Shown::Field(field)) => json!({ "at": [i64::from(field.text.pos.x) * NM_PER_IU, nm] }),
            _ => json!({ self.parts().0: nm }),
        })
    }
}

impl ItemChoice {
    fn parts(self) -> (&'static str, &'static str, &'static str) {
        match self {
            ItemChoice::PinType => ("type", "Electrical type", "sym-item-type"),
            ItemChoice::PinShape => ("shape", "Graphic style", "sym-item-shape"),
            ItemChoice::PinOrientation => ("orientation", "Orientation", "sym-item-orientation"),
            ItemChoice::LineStyle => ("line_style", "Line style", "sym-item-line-style"),
            ItemChoice::Fill => ("fill", "Fill", "sym-item-fill"),
            ItemChoice::TextOrientation => ("orientation", "Orientation", "sym-item-text-orientation"),
            ItemChoice::TextAcross => ("h_align", "H align", "sym-item-h-align"),
            ItemChoice::TextUpright => ("v_align", "V align", "sym-item-v-align"),
        }
    }

    fn options(self) -> (&'static [&'static str], &'static [&'static str]) {
        match self {
            ItemChoice::PinType => (&TYPES, &TYPE_LABELS),
            ItemChoice::PinShape => (&SHAPES, &SHAPE_LABELS),
            ItemChoice::PinOrientation => (&ORIENTATIONS, &ORIENTATION_LABELS),
            ItemChoice::LineStyle => (&STYLES, &STYLE_LABELS),
            ItemChoice::Fill => (&FILLS, &FILL_LABELS),
            ItemChoice::TextOrientation => (&["horizontal", "vertical"], &["Horizontal", "Vertical"]),
            ItemChoice::TextAcross => (&["left", "center", "right"], &["Left", "Center", "Right"]),
            ItemChoice::TextUpright => (&["top", "center", "bottom"], &["Top", "Center", "Bottom"]),
        }
    }

    fn chosen(self, item: &Shown) -> &'static str {
        match (self, item) {
            (ItemChoice::PinType, Shown::Pin(pin)) => pin_type_token(pin.kind),
            (ItemChoice::PinShape, Shown::Pin(pin)) => pin_shape_token(pin.shape),
            (ItemChoice::PinOrientation, Shown::Pin(pin)) => orientation_name(pin.orientation),
            (ItemChoice::LineStyle, Shown::Shape(shape)) => shape.stroke.style.token(),
            (ItemChoice::Fill, Shown::Shape(shape)) => fill_token(shape.fill.kind),
            (ItemChoice::TextOrientation, Shown::Field(field)) => if field.text.angle.rem_euclid(180.0) == 90.0 { "vertical" } else { "horizontal" },
            (ItemChoice::TextAcross, Shown::Field(field)) => match field.text.h_align {
                HAlign::Left => "left",
                HAlign::Center => "center",
                HAlign::Right => "right",
            },
            (ItemChoice::TextUpright, Shown::Field(field)) => match field.text.v_align {
                VAlign::Top => "top",
                VAlign::Center => "center",
                VAlign::Bottom => "bottom",
            },
            _ => "",
        }
    }
}

impl State {
    fn symbol_item(&self, id: Kiid) -> Option<Shown> {
        let (library, symbol) = self.symbol_editor.open.as_deref()?.split_once(':')?;
        let view = self.symbol_view(library, symbol).ok()?;
        if let Some(field) = view.fields.iter().find(|field| super::parts::field_id(&field.display_name()) == id) {
            return Some(Shown::Field(Box::new(field.clone())));
        }
        view.items.into_iter().find_map(|item| match item {
            LibItem::Pin(pin) if pin.uuid == id => Some(Shown::Pin(Box::new(pin))),
            LibItem::Shape(shape) if shape.uuid == id => Some(Shown::Shape(Box::new(shape))),
            _ => None,
        })
    }

    fn set_symbol_item(&mut self, id: Kiid, args: Value) -> bool {
        if !self.commit_symbol_field() {
            return false;
        }
        let Some(item) = self.symbol_item(id) else { return false };
        self.symbol_call(item.command(), item.target(id, args))
    }

    fn symbol_pin_count(&self) -> usize {
        let view = self.symbol_editor.open.as_deref().and_then(|lib_id| lib_id.split_once(':')).and_then(|(library, symbol)| self.symbol_view(library, symbol).ok());
        view.map_or(0, |view| view.items.iter().filter(|item| matches!(item, LibItem::Pin(_))).count())
    }

    fn move_symbol_item(&mut self, id: Kiid, args: Value) -> bool {
        let before = self.symbol_pin_count();
        let done = self.set_symbol_item(id, args);
        let gone = before.saturating_sub(self.symbol_pin_count());
        if gone > 0 {
            let noun = if gone == 1 { "pin" } else { "pins" };
            self.say(Kind::HiddenEdit { undo: true }, "The pin is common now", format!("It took the place of {gone} matching {noun}."));
        }
        done
    }

    pub(crate) fn panel_pick(&mut self, pick: PanelPick) {
        match pick {
            PanelPick::Item(id, choice, token) => {
                self.set_symbol_item(id, json!({ choice.parts().0: token }));
            }
            PanelPick::ItemUnit(id, unit) => {
                if self.move_symbol_item(id, json!({ "unit": unit })) && unit > 0 {
                    self.show_symbol_unit(unit);
                    self.select_symbol_part(id);
                }
            }
            PanelPick::ItemBodyStyle(id, body_style) => {
                if self.move_symbol_item(id, json!({ "body_style": body_style })) && body_style > 0 {
                    self.show_symbol_body_style(body_style);
                    self.select_symbol_part(id);
                }
            }
            PanelPick::Unit(unit) => self.show_symbol_unit(unit),
            PanelPick::BodyStyle(body_style) => self.show_symbol_body_style(body_style),
        }
    }

    fn open_parent_symbol(&mut self) {
        let library = self.symbol_editor.open.as_deref().and_then(|lib_id| lib_id.split_once(':')).map(|(library, _)| library.to_owned());
        if let Some(library) = library {
            self.open_library_symbol(format!("{library}:{}", self.symbol_editor.parent), true);
        }
    }

    pub(super) fn begin_symbol_item_edit(&mut self, id: Kiid, property: ItemText, tx: &mut Tx) {
        if !self.commit_symbol_field() {
            return;
        }
        let units = self.doc.cursor.units;
        let Some(item) = self.symbol_item(id).filter(|item| matches!(item, Shown::Field(_)) || self.symbol_editor.parent.is_empty()) else { return };
        let initial = property.shown(&item, units);
        let name = property.edit_name();
        self.symbol_editor.field_text = TextEdit::new(initial.clone());
        tx.focus_when_shown(field_key(&name), true);
        self.symbol_editor.edit = Some(FieldEdit { name, error: None, armed: false, item: Some(ItemEdit { id, property, units, initial }) });
    }

    pub(super) fn symbol_edit_focus(&self) -> String {
        let item = self.symbol_editor.edit.as_ref().is_some_and(|edit| edit.item.is_some());
        crate::shell::canvas_key(self).filter(|_| item).unwrap_or_else(|| super::FILTER.to_owned())
    }

    pub(super) fn step_symbol_item(&mut self, by: isize, tx: &mut Tx) -> bool {
        let editing = self.symbol_editor.edit.as_ref().map(|edit| edit.item.clone());
        let (id, current) = match (editing, self.shown_selection().as_slice()) {
            (Some(Some(edit)), _) => (edit.id, Some(edit.property)),
            (None, [id]) => (*id, None),
            _ => return false,
        };
        let Some(properties) = self.symbol_item(id).map(|item| item.texts()) else { return false };
        let at = current.and_then(|property| properties.iter().position(|&held| held == property));
        let next = at.map_or(if by > 0 { 0 } else { properties.len() as isize - 1 }, |at| at as isize + by).rem_euclid(properties.len() as isize);
        self.symbol_editor.pins_shown = false;
        self.begin_symbol_item_edit(id, properties[next as usize], tx);
        true
    }

    pub(super) fn write_symbol_item(&mut self, edit: &ItemEdit, raw: &str) -> Result<(), String> {
        let Some(item) = self.symbol_item(edit.id).filter(|_| raw != edit.initial) else { return Ok(()) };
        let args = edit.property.args(&item, edit.units, raw)?;
        match self.symbol_args(item.command(), item.target(edit.id, args)) {
            Some(args) => self.apply_symbol_call(item.command(), args),
            None => Ok(()),
        }
    }

    pub(super) fn show_refused_symbol_text(&mut self, name: &str, item: Option<&ItemEdit>) {
        if self.ui.view != crate::shell::View::Symbol {
            return;
        }
        self.symbol_editor.pins_shown = false;
        let id = item.map_or_else(|| super::parts::field_id(name), |edit| edit.id);
        if self.shown_selection().as_slice() != [id] {
            self.set_selection(item.map(|edit| edit.id).into_iter().collect());
        }
    }
}

fn line(s: &State, label: &'static str, cell: El) -> El {
    let c = &s.theme.c;
    row().min_h(space::ROW_H).px(space::EDGE).gap(step::S2).items_center()
        .child(el().w(NAME_WIDTH).child(Cut::Tail.text(s.tr(label).to_owned()).font(ty::LABEL).color(c.ink_muted)))
        .child(cell.grow(1.0).min_w(0.0))
}

fn text_line(s: &State, id: Kiid, item: &Shown, property: ItemText) -> El {
    let c = &s.theme.c;
    let label = property.parts().1;
    let name = property.edit_name();
    let edit = s.symbol_editor.edit.as_ref().filter(|edit| edit.name == name).and_then(|edit| edit.item.as_ref().filter(|held| held.id == id).map(|held| (edit, held)));
    let units = edit.map_or(s.doc.cursor.units, |(_, held)| held.units);
    let unit = property.is_length().then(|| text(units.short_name()).font(ty::LABEL).color(c.ink_muted));
    let base = row().h(space::FIELD_H).px(space::ROW_PAD).gap(step::S1).items_center().radius(radius::ROW);
    let Some((edit, _)) = edit else {
        let value = property.shown(item, units);
        let shown = if value.is_empty() { text(if property == ItemText::LineWidth { "Default" } else { "(none)" }).font(ty::LABEL).color(c.ink_muted) } else { Cut::Tail.text(value.clone()).font(ty::LABEL).color(c.ink) };
        let cell = field_state(base.key(format!("sym-{name}")), c, FieldState::Editable)
            .cursor(Cursor::Text)
            .press(c.pressed)
            .focusable(true)
            .role("button")
            .label(format!("{label}: {value}"))
            .on_press_tx(move |s: &mut State, tx| s.begin_symbol_item_edit(id, property, tx))
            .child(el().grow(1.0).min_w(0.0).child(shown))
            .children(unit);
        return line(s, label, cell);
    };
    let cell = base.fill(c.well).border(1.0, if edit.error.is_some() { c.error } else { c.accent }).child(field_input(s, &name)).children(unit);
    let message = edit.error.clone().map(|error| text(error).font(ty::LABEL).color(c.error).wrap().px(space::EDGE).pb(step::S1));
    col().child(line(s, label, cell)).children(message)
}

pub(super) fn pick_cell(s: &State, key: &'static str, label: &'static str, note: Option<String>, options: Vec<(String, PanelPick, bool)>) -> El {
    let c = &s.theme.c;
    let shown = options.iter().find(|(_, _, on)| *on).map(|(name, ..)| name.clone()).unwrap_or_default();
    field_state(row().key(key).h(space::FIELD_H).px(space::ROW_PAD).gap(step::S1).items_center().radius(radius::ROW), c, FieldState::Editable)
        .cursor(Cursor::Pointer)
        .press(c.pressed)
        .focusable(true)
        .role("button")
        .label(format!("{label}: {shown}"))
        .on_press(move |s: &mut State| pick_rows(s, key, &options))
        .child(el().grow(1.0).min_w(0.0).child(Cut::Tail.text(s.tr(&shown).to_owned()).font(ty::LABEL).color(c.ink)))
        .children(note.map(|note| text(note).font(ty::FIGURE).color(c.ink_muted)))
        .child(icon(&glyphs::CHEVRON_DOWN, 12.0).color(c.ink_muted))
}

fn pick_line(s: &State, key: &'static str, label: &'static str, options: Vec<(String, PanelPick, bool)>) -> El {
    line(s, label, pick_cell(s, key, label, None, options))
}

fn choice_line(s: &State, id: Kiid, item: &Shown, choice: ItemChoice) -> El {
    let (_, label, key) = choice.parts();
    let (tokens, labels) = choice.options();
    let chosen = choice.chosen(item);
    pick_line(s, key, label, tokens.iter().zip(labels).map(|(&token, &name)| (name.to_owned(), PanelPick::Item(id, choice, token), token == chosen)).collect())
}

fn place_lines(s: &State, id: Kiid, item: &Shown) -> Vec<El> {
    let editor = &s.symbol_editor;
    let (unit, body_style) = item.place();
    let mut lines = Vec::new();
    if editor.units > 1 {
        let all = std::iter::once(("All units".to_owned(), PanelPick::ItemUnit(id, 0), unit == 0));
        lines.push(pick_line(s, "sym-item-unit", "Unit", all.chain((1..=editor.units).map(|at| (super::units::unit_name(s, at), PanelPick::ItemUnit(id, at), unit == at))).collect()));
    }
    if editor.body_styles > 1 {
        let all = std::iter::once(("All styles".to_owned(), PanelPick::ItemBodyStyle(id, 0), body_style == 0));
        lines.push(pick_line(s, "sym-item-body-style", "Style", all.chain((1..=editor.body_styles).map(|at| (editor.view.body_style_description(at), PanelPick::ItemBodyStyle(id, at), body_style == at))).collect()));
    }
    lines
}

fn flag_line(s: &State, id: Kiid, arg: &'static str, label: &'static str, on: bool) -> El {
    let c = &s.theme.c;
    row().key(format!("sym-item-{arg}"))
        .h(space::ROW_H)
        .px(space::EDGE)
        .items_center()
        .hover(c.hover)
        .press(c.pressed)
        .cursor(Cursor::Pointer)
        .focusable(true)
        .role("switch")
        .checked(on)
        .label(label)
        .on_press(move |s: &mut State| {
            s.set_symbol_item(id, json!({ arg: !on }));
        })
        .child(text(s.tr(label).to_owned()).font(ty::LABEL).color(c.ink_muted).grow(1.0))
        .child(switch(Some(on), c))
}

pub(super) fn view(s: &State, id: Kiid) -> El {
    let Some(item) = s.symbol_item(id) else {
        return col().px(space::EDGE).py(step::S2).child(text(s.tr("The text of a symbol cannot be changed here yet. Delete it and draw a new one.").to_owned()).font(ty::LABEL).color(s.theme.c.ink_muted).wrap());
    };
    let texts = |properties: &[ItemText]| properties.iter().map(|&property| text_line(s, id, &item, property)).collect::<Vec<_>>();
    let choice = |choice| choice_line(s, id, &item, choice);
    let rows = match &item {
        Shown::Pin(pin) => col()
            .children(texts(&[ItemText::PinName, ItemText::PinNumber]))
            .child(choice(ItemChoice::PinType))
            .child(choice(ItemChoice::PinShape))
            .children(texts(&[ItemText::PinX, ItemText::PinY]))
            .child(choice(ItemChoice::PinOrientation))
            .children(texts(&[ItemText::PinLength, ItemText::PinNameSize, ItemText::PinNumberSize]))
            .child(flag_line(s, id, "visible", "Visible", pin.visible)),
        Shown::Shape(shape) => col()
            .children(texts(&[ItemText::LineWidth]))
            .child(choice(ItemChoice::LineStyle))
            .children(texts(&[ItemText::LineColor]))
            .child(choice(ItemChoice::Fill))
            .children(texts(if shape.fill.kind == FillType::Color { &[ItemText::FillColor] } else { &[] }))
            .child(flag_line(s, id, "private", "Private to Symbol Editor", shape.private)),
        Shown::Field(field) => {
            return col().key("sym-item").gap(step::HALF)
                .children(texts(&[ItemText::TextX, ItemText::TextY, ItemText::TextSize]))
                .child(choice(ItemChoice::TextOrientation))
                .child(choice(ItemChoice::TextAcross))
                .child(choice(ItemChoice::TextUpright))
                .child(flag_line(s, id, "visible", "Visible", field.text.visible))
                .child(flag_line(s, id, "show_name", "Show field name", field.show_name))
                .child(flag_line(s, id, "bold", "Bold", field.text.bold))
                .child(flag_line(s, id, "italic", "Italic", field.text.italic));
        }
    };
    let rows = col().children(place_lines(s, id, &item)).child(rows);
    if let Some(reason) = s.symbol_drawing_locked() {
        let open = button(&s.theme.kit, "sym-open-parent", &format!("Open {}", s.symbol_editor.parent), Weight::Secondary).w_full().h(space::ROW_H).on_press(State::open_parent_symbol);
        let note = col().px(space::EDGE).pt(step::S1H).gap(step::S2).child(text(reason).font(ty::LABEL).color(s.theme.c.ink_muted).wrap()).child(open);
        return col().key("sym-item").pt(step::S1).gap(step::HALF).child(note).child(rows.inert().opacity(crate::theme::motion::DISABLED_OPACITY));
    }
    let more = button(&s.theme.kit, "sym-item-more", if matches!(item, Shown::Pin(_)) { "All pin properties\u{2026}" } else { "All shape properties\u{2026}" }, Weight::Secondary).w_full().h(space::ROW_H).on_press(|s: &mut State| {
        if s.commit_symbol_field() {
            s.run(Action::Properties);
        }
    });
    col().key("sym-item").pt(step::S1).gap(step::HALF).child(rows).child(col().px(space::EDGE).pt(step::S2).child(more))
}
