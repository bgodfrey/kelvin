mod choose;
pub mod color;
pub(super) mod document;
mod edit;
mod held;
#[cfg(test)]
mod item_dialog_tests;
mod members;
mod navigator;
mod scenes;
mod symbol;
mod typed_place;
#[cfg(test)]
mod typed_place_tests;
mod value;

use std::borrow::Cow;

use kelvin_engine::libeval::units::{EdaDataType, EdaUnits, IuScale, PCB_IU_SCALE, SCH_IU_SCALE};
use kelvin_engine::properties::Display;
use kelvin_engine::properties::units::{get_text, message_text_from_value};
use rune::{Align, Color, Cursor, El, GrowthSpec, Key, KeyEvent, ScrollSpec, Side, Tx, col, el, icon, row, spacer, text, text_input};

pub use document::{PaperPick, TitleDraft, document};
pub use edit::Draft;
pub use held::Held;
pub use navigator::{details, navigator, navigator_room};
pub(super) use members::breadcrumb;
pub(crate) use members::empty_fields;
pub use scenes::{long_sheet_path, scene, typed_place};
pub use typed_place::TypedPlace;
pub(super) use typed_place::overlay as typed_overlay;

use super::chrome::{Cut, face, group_label, icon_button, panel};
use super::keymap::Action;
use super::model::{ItemAction, PropValue, Property, PropertyGroup, Selection, StandInNote};
use super::props::{ChoiceList, Edit};
use super::{LayerId, State, View, icons};
use crate::theme::{Colors, motion, radius, space, text as ty};

pub const WIDTH: f32 = 272.0;
const NAME_WIDTH: f32 = 76.0;
const HEAD_H: f32 = 52.0;
const SWATCH: f32 = 12.0;
const SWITCH_W: f32 = 26.0;
pub(crate) const FIELD: &str = "inspector-field";
pub(in crate::shell) const LIST: &str = "inspector-list";

pub fn row_key(name: &str) -> String {
    format!("prop-{name}")
}

pub fn cell_key(name: &str) -> String {
    format!("prop-cell-{name}")
}

fn one_line(t: &str) -> String {
    t.replace('\n', " ")
}

fn plain(t: &str, ink: Color) -> El {
    text(one_line(t)).font(ty::LABEL).color(ink).truncate().help_when_truncated(t)
}

fn quiet(t: &str, help: &str, c: &Colors) -> El {
    text(t).font(ty::LABEL).color(c.ink_muted).help(help)
}

fn measured(scale: &IuScale, units: EdaUnits, iu: i64, data_type: EdaDataType) -> (String, String) {
    let figure = message_text_from_value(scale, units, iu as f64, false, data_type);
    let unit = get_text(units, data_type).replace("mils", "mil");
    (figure, unit)
}

fn measure(scale: &IuScale, units: EdaUnits, iu: i64, data_type: EdaDataType, ink: Color, c: &Colors) -> El {
    let (figure, unit) = measured(scale, units, iu, data_type);
    row().gap(4.0).items_center().child(text(figure).font(ty::FIGURE).color(ink)).child(text(unit.trim()).font(ty::LABEL).color(c.ink_muted))
}

fn swatched(fill: Color, label: &str, ink: Color, c: &Colors) -> El {
    row().gap(8.0)
        .items_center()
        .w_full()
        .min_w(0.0)
        .child(el().w(SWATCH).h(SWATCH).radius(radius::KEYCAP).fill(fill).border(0.5, c.edge))
        .child(plain(label, ink).shrink())
}

pub(crate) fn switch(on: Option<bool>, c: &Colors) -> El {
    let lit = on == Some(true);
    let x = match on {
        Some(true) => 12.0,
        Some(false) => 2.0,
        None => 7.0,
    };
    el().size(SWITCH_W, 16.0)
        .radius(radius::ROW)
        .fill(if lit { c.ink } else { c.well })
        .border(0.5, c.edge)
        .motion(motion::FAST)
        .child(el().size(12.0, 12.0).radius(radius::TIP).fill(if lit { c.panel } else { c.ink_muted }).absolute(x, 2.0).motion(motion::FAST))
}

fn value(s: &State, p: &Property, ink: Color, c: &Colors) -> El {
    match &p.value {
        PropValue::Text(t) if p.name == super::props::HIERARCHICAL_PATH => Cut::Head.text(t).font(ty::LABEL).color(ink),
        PropValue::Text(t) if t.is_empty() => quiet("(none)", "This field is empty.", c),
        PropValue::Text(t) => plain(t, ink),
        PropValue::Distance { iu, schematic, area } => {
            let iu = match p.name.as_str() {
                "Position X" | "Position Y" if !*area => {
                    let axis = usize::from(p.name == "Position Y");
                    *iu + super::tools::carried_offset(s).map_or(0, |delta| delta[axis].round() as i64)
                }
                _ => *iu,
            };
            let scale = if *schematic { &SCH_IU_SCALE } else { &PCB_IU_SCALE };
            let data = if *area { EdaDataType::Area } else { EdaDataType::Distance };
            measure(scale, s.doc.cursor.units.eda(), iu, data, ink, c)
        }
        PropValue::Time { iu } => measure(&PCB_IU_SCALE, EdaUnits::Ps, *iu, EdaDataType::Time, ink, c),
        PropValue::Flag(on) if p.edit == Edit::Toggle && !s.view_only() => switch(Some(*on), c),
        PropValue::Flag(on) => plain(if *on { "Yes" } else { "No" }, ink),
        PropValue::Color { css, hex } => swatched(rune::color::hex(hex).unwrap_or(Color::TRANSPARENT), css, ink, c),
        PropValue::Layer { id, name } => swatched(s.layer_color(LayerId(*id as u8)), name, ink, c),
        PropValue::Mixed if p.edit == Edit::Toggle && !s.view_only() => row().items_center().gap(space::ROW_PAD)
            .child(quiet("\u{2014} mixed \u{2014}", "The selected items have different values.", c)).child(switch(None, c)),
        PropValue::Mixed => quiet("\u{2014} mixed \u{2014}", "The selected items have different values.", c),
        PropValue::Unavailable => quiet("Unavailable", "Kelvin cannot read this property yet.", c),
    }
}

fn field_keys(s: &mut State, name: &str, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if matches!(&ev.key, Key::Text(t) if t == "e") && s.ui.inspect.field.text == s.ui.inspect.original && super::tools::inplace::pressed_again(s, tx) {
        return true;
    }
    let free_text = s.edits_free_text();
    match ev.key {
        Key::Enter if free_text && (ev.mods.shift || ev.mods.alt) => return false,
        Key::Up | Key::Down if free_text => return false,
        Key::Enter => {
            if s.commit_edit(tx) {
                tx.focus(cell_key(name), true);
            }
        }
        Key::Escape => s.cancel_edit(tx),
        Key::Tab => return s.travel(name, !ev.mods.shift, tx),
        Key::Up | Key::Down => {
            let Some(next) = super::number_step::step_field(&s.ui.inspect.field.text, field_unit(s).as_deref(), ev.key == Key::Up, ev.mods.shift) else { return false };
            s.ui.inspect.field.text = next;
            let end = s.ui.inspect.field.text.len();
            s.ui.inspect.field.set_selection(0, end);
            s.ui.inspect.error = None;
        }
        _ => return false,
    }
    true
}

fn cell_keys(s: &mut State, name: &str, ev: &KeyEvent, tx: &mut Tx) -> bool {
    match &ev.key {
        Key::Enter => s.begin_edit(name, tx),
        Key::Text(t) if t == " " => s.begin_edit(name, tx),
        Key::Escape => return s.discard_held(name),
        Key::Tab => return s.travel(name, !ev.mods.shift, tx),
        _ => return false,
    }
    true
}

fn field_unit(s: &State) -> Option<String> {
    let unit = s.doc.cursor.units.short_name();
    match s.ui.inspect.display? {
        Display::Area => Some(super::model::area_unit(s.doc.cursor.units.eda()).to_owned()),
        Display::Size | Display::Coord => Some(unit.to_owned()),
        Display::Time => Some("ps".to_owned()),
        Display::Degree | Display::Decidegree => Some("°".to_owned()),
        _ => None,
    }
}

fn field(s: &State, name: &str, c: &Colors, unit: Option<String>) -> El {
    let refused = s.ui.inspect.error.is_some();
    let keys_for = name.to_owned();
    let face = if matches!(s.ui.inspect.display, Some(Display::Size | Display::Coord | Display::Area | Display::Time)) { ty::FIGURE } else { ty::LABEL };
    let input = text_input(&s.ui.inspect.field, face).color(c.ink)
        .key(FIELD)
        .label(name.to_owned())
        .grow(1.0)
        .min_w(0.0)
        .caret(c.accent, c.text_selection)
        .on_edit(|s: &mut State| &mut s.ui.inspect.field)
        .on_input_change(|s: &mut State, _| {
            s.ui.inspect.error = None;
            s.follow_typed_place();
        })
        .on_input_key(move |s: &mut State, ev, tx| {
            let taken = field_keys(s, &keys_for, ev, tx);
            s.follow_typed_place();
            taken
        });
    let input = if s.edits_free_text() { input.help("Shift+Enter starts a new line") } else { input.single_line() };
    row().items_center().gap(crate::theme::step::S1).grow(1.0).min_w(0.0)
        .px(space::ROW_PAD)
        .py(3.0)
        .radius(radius::TIP)
        .fill(c.well)
        .border(1.0, if refused { c.error } else { c.accent })
        .child(input)
        .children(unit.map(|unit| text(unit).font(ty::LABEL).color(c.ink_muted)))
}

fn unsaved(s: &State, kept: &held::Kept) -> El {
    let c = &s.theme.c;
    let (resume, discard) = (kept.name.clone(), kept.name.clone());
    let why = if kept.changed {
        Some("The applied value changed. Choose Resume again to open your draft.".to_owned())
    } else {
        kept.error.clone()
    };
    let title = if kept.text.is_empty() { "Draft clears this field".to_owned() } else { format!("Draft {}", kept.text) };
    let controls = row().w_full().gap(crate::theme::step::S2).items_center()
        .child(super::chrome::button(&s.theme.kit, format!("draft-resume-{}", kept.name), "Resume", super::chrome::Weight::Secondary)
            .label(format!("Resume {} draft", kept.name))
            .on_press_tx(move |s: &mut State, tx| s.resume_held(&resume, tx)))
        .child(super::chrome::button(&s.theme.kit, format!("draft-discard-{}", kept.name), "Discard", super::chrome::Weight::Secondary)
            .label(format!("Discard {} draft", kept.name))
            .on_press(move |s: &mut State| { s.discard_held(&discard); }));
    col().key(format!("draft-{}", kept.name)).w_full().min_w(0.0)
        .px(space::ROW_PAD).py(crate::theme::step::S2).gap(crate::theme::step::S1H)
        .child(Cut::Tail.text(title).font(ty::FIGURE).color(if kept.error.is_some() { c.error } else { c.ink }).min_w(0.0).w_full())
        .children(why.map(|why| text(why).font(ty::LABEL).color(c.ink_muted).wrap().w_full().min_w(0.0).role("status")))
        .child(controls)
}

fn copy_value(s: &State, p: &Property) -> Option<String> {
    let quantity = |scale, units, n, data| {
        let (number, unit) = measured(scale, units, n, data);
        format!("{number} {}", unit.trim())
    };
    Some(match &p.value {
        PropValue::Text(value) if !value.is_empty() => value.clone(),
        PropValue::Distance { iu, schematic, area } => quantity(if *schematic { &SCH_IU_SCALE } else { &PCB_IU_SCALE }, s.doc.cursor.units.eda(), *iu, if *area { EdaDataType::Area } else { EdaDataType::Distance }),
        PropValue::Time { iu } => quantity(&PCB_IU_SCALE, EdaUnits::Ps, *iu, EdaDataType::Time),
        PropValue::Flag(flag) => if *flag { "Yes" } else { "No" }.to_owned(),
        PropValue::Color { hex, .. } => hex.clone(),
        PropValue::Layer { name, .. } => name.clone(),
        _ => return None,
    })
}

fn prop_row(s: &State, p: &Property, c: &Colors) -> El {
    let d = &s.ui.inspect;
    let locked = s.editing_object().is_some() || s.view_only();
    let editing = !locked && d.row.as_deref() == Some(p.name.as_str()) && s.draft_live();
    let side = p.label.is_none() && matches!(p.edit, Edit::Choice { list: ChoiceList::Sides, .. });
    let label = s.tr(p.label.as_deref().unwrap_or(if side { "Side" } else { p.name.as_str() }));
    let toggle = p.edit == Edit::Toggle;
    let name = Cut::Tail.text(label).font(ty::LABEL).color(c.ink_muted).shrink().max_lines(1);
    let name = if toggle { name.grow(1.0).min_w(0.0) } else { name.w_frac(0.5).max_w(NAME_WIDTH) };
    let base = |control| super::parts::field_row(name, control, false)
        .key(cell_key(&p.name)).min_h(space::ROW_H).px(space::ROW_PAD).py(crate::theme::step::HALF).gap(8.0).radius(radius::ROW);
    let line = match &p.edit {
        _ if s.view_only() => {
            let shown = if toggle {
                row().justify_end().child(value(s, p, c.ink, c))
            } else {
                el().grow(1.0).min_w(0.0).child(value(s, p, c.ink, c))
            };
            let row = base(shown);
            if let Some(contents) = copy_value(s, p) {
                let caption = format!("Copied {}", p.name);
                row.role("button").label(format!("Copy {}, {contents}", p.name)).help(format!("Copy {}", p.name))
                    .focusable(true).cursor(Cursor::Pointer).hover(c.hover).press(c.pressed)
                    .on_press_tx(move |s: &mut State, tx| {
                        tx.copy(contents.clone());
                        s.say(super::feedback::Kind::Info, caption.clone(), contents.clone());
                    })
            } else {
                row
            }
        }
        _ if locked => {
            let shown = if toggle {
                row().justify_end().child(value(s, p, c.ink_muted, c))
            } else {
                el().grow(1.0).min_w(0.0).child(value(s, p, c.ink_muted, c))
            };
            base(shown).disabled(true)
        }
        Edit::ReadOnly(reason) => {
            let shown = el().grow(1.0).min_w(0.0).child(value(s, p, c.read_only_ink, c));
            let line = base(shown);
            match reason {
                Some(reason) => line.help(reason),
                None => line,
            }
        }
        edit => {
            let open = editing && d.popup.is_none() && *edit == Edit::Field;
            let cell = if open {
                field(s, &p.name, c, field_unit(s))
            } else if toggle {
                row().justify_end().child(value(s, p, c.ink, c))
            } else {
                let shown = value(s, p, c.ink, c);
                super::chrome::field_state(row().grow(1.0).min_w(0.0).items_center().h(space::FIELD_H).px(space::ROW_PAD)
                    .radius(radius::ROW).child(shown), c, super::chrome::FieldState::Editable)
            };
            let chevron = matches!(edit, Edit::Choice { .. }).then(|| icon(&rune_kit::glyphs::CHEVRON_DOWN, 12.0).color(c.ink_muted));
            let (press, keys) = (p.name.clone(), p.name.clone());
            base(cell)
                .children(chevron)
                .fill(if editing && d.popup.is_some() { c.selected_wash } else { Color::TRANSPARENT })
                .hover(c.hover).press(c.pressed)
                .cursor(Cursor::Pointer)
                .focusable(!open)
                .role("button")
                .label(p.name.clone())
                .motion(motion::FAST)
                .on_press_tx(move |s: &mut State, tx| s.begin_edit(&press, tx))
                .on_key(move |s: &mut State, ev, tx| cell_keys(s, &keys, ev, tx))
        }
    };
    let editor = if !locked && !editing && s.ui.view == View::Schematic
        && s.doc.selection.as_ref().is_some_and(|sel| sel.actions.contains(&ItemAction::EditSymbol))
        && let PropValue::Text(id) = &p.value
    {
        match p.name.as_str() {
            "Library Link" => Some(("Edit symbol in schematic", None)),
            "Footprint" if id.split_once(':').is_some_and(|(library, name)| !library.is_empty() && !name.is_empty()) => Some(("Edit library footprint", Some(id.clone()))),
            _ => None,
        }
    } else { None };
    let line = if let Some((label, footprint)) = editor {
        let open = super::chrome::button(&s.theme.kit, format!("inspector-open-{}", p.name), "Edit", super::chrome::Weight::Secondary)
            .h(space::ROW_H).label(label).help(label)
            .on_press(move |s: &mut State| match &footprint {
                Some(id) => s.open_library_footprint(id.clone(), true),
                None => s.item_action(ItemAction::EditSymbol),
            });
        row().w_full().items_center().child(line.grow(1.0).min_w(0.0)).child(open)
    } else { line };
    let error = editing.then(|| d.error.clone()).flatten();
    let message = error.map(|m| row().w_full().px(space::ROW_PAD).pb(crate::theme::step::S1H).child(text(m).font(ty::LABEL).color(c.error).wrap().grow(1.0).min_w(0.0)));
    let draft = s.ui.inspect_held.pending(&p.name).filter(|_| !editing && !locked && p.edit == Edit::Field).map(|kept| unsaved(s, kept));
    col().w_full().child(line).children(message).children(draft)
}

fn action_button(s: &State, action: ItemAction, reference: &str) -> El {
    super::chrome::button(&s.theme.kit, format!("inspector-{action:?}"), action.label(), super::chrome::Weight::Secondary)
        .grow(1.0)
        .h(28.0)
        .disabled(s.editing_object().is_some())
        .help(action.help(reference))
        .on_press(move |s: &mut State| s.item_action(action))
}

enum Entry<'a> {
    Group(&'a str),
    Prop(&'a Property),
}

fn optional_empty(p: &Property) -> bool {
    matches!(&p.value, PropValue::Text(text) if text.is_empty()) && !matches!(p.name.as_str(), "Name" | "Zone Name" | "Text")
}

fn lead_names(kind: &str) -> &'static [&'static str] {
    match kind.to_ascii_lowercase().as_str() {
        "footprint" => &["Reference", "Value", "Locked", "Position X", "Position Y", "Orientation", "Layer"],
        "segment" | "arc" => &["Net", "Layer", "Width"],
        _ => &[],
    }
}

fn entries<'a>(s: &State, sel: &'a Selection) -> std::vec::IntoIter<Entry<'a>> {
    let show = s.ui.show_empty_fields;
    let said = move |p: &Property| show || !optional_empty(p);
    let symbol_first = |g: &&PropertyGroup| sel.kind == "Symbol" && g.title == "Fields";
    let mut taken: Vec<(usize, usize)> = Vec::new();
    let mut out: Vec<Entry<'a>> = Vec::new();
    for name in lead_names(&sel.kind) {
        let found = sel.groups.iter().enumerate().find_map(|(g, group)| group.props.iter().position(|p| p.name == *name && said(p)).map(|i| (g, i)));
        if let Some((g, i)) = found {
            taken.push((g, i));
            out.push(Entry::Prop(&sel.groups[g].props[i]));
        }
    }
    let (first, rest): (Vec<_>, Vec<_>) = sel.groups.iter().enumerate().partition(|(_, g)| symbol_first(g));
    for (g, group) in first.into_iter().chain(rest) {
        let props: Vec<&Property> = group.props.iter().enumerate().filter(|(i, p)| said(*p) && !taken.contains(&(g, *i))).map(|(_, p)| p).collect();
        if props.is_empty() {
            continue;
        }
        out.push(Entry::Group(&group.title));
        out.extend(props.into_iter().map(Entry::Prop));
    }
    out.into_iter()
}

fn entry_key(s: &State, i: usize) -> Cow<'_, str> {
    match s.doc.selection.as_ref().and_then(|sel| entries(s, sel).nth(i)) {
        Some(Entry::Group(title)) => Cow::Owned(format!("group-{title}")),
        Some(Entry::Prop(p)) => Cow::Owned(row_key(&p.name)),
        None => Cow::Borrowed("missing"),
    }
}

fn entry_row(s: &State, i: usize) -> El {
    let c = &s.theme.c;
    match s.doc.selection.as_ref().and_then(|sel| entries(s, sel).nth(i)) {
        Some(Entry::Group(title)) => group_label(c, s.tr(title)),
        Some(Entry::Prop(p)) => prop_row(s, p, c),
        None => el(),
    }
}

impl State {
    pub(in crate::shell) fn show_inspector(&mut self) {
        self.ui.panels = true;
        self.ui.inspector_open = true;
        self.vcs.open &= super::dock::files::offered(self);
        super::dock::properties::show(self);
    }
}

fn title(s: &State, sel: &Selection, c: &Colors) -> El {
    super::parts::header_bar(
        c,
        col().min_w(0.0)
            .shrink()
            .child(row().gap(8.0).items_center().child(Cut::Middle.text(one_line(&super::net_name::display_net(&sel.reference))).font(ty::BODY_STRONG).color(c.ink)).child(text(&sel.kind).font(ty::LABEL).color(c.ink_muted)))
            .children((!sel.value.is_empty()).then(|| Cut::Middle.text(&sel.value).font(ty::LABEL).color(c.ink_muted))),
        icon_button(c, "inspector-hide".into(), &icons::PANEL_HIDE, space::ROW_H, false)
            .label("Hide Inspector")
            .help("Hide Inspector")
            .help_keys(s.keymap.caps(Action::ToggleInspector))
            .on_press(|s: &mut State| s.run(Action::ToggleInspector)),
    )
}

const ACTIONS_PER_ROW: usize = 2;

const ACTION_BUTTONS: usize = 2;

fn action_link(s: &State, action: ItemAction, reference: &str) -> El {
    let c = &s.theme.c;
    row().key(format!("inspector-{action:?}"))
        .w_frac(1.0 / ACTIONS_PER_ROW as f32)
        .h(space::ROW_H)
        .px(8.0)
        .items_center()
        .radius(radius::ROW)
        .cursor(Cursor::Pointer)
        .hover(c.hover).press(c.pressed)
        .disabled(s.editing_object().is_some())
        .role("button")
        .label(action.label())
        .help(action.help(reference))
        .on_press(move |s: &mut State| s.item_action(action))
        .child(Cut::Tail.text(super::chrome::ellipsis(action.label())).font(ty::LABEL).color(c.ink).min_w(0.0).shrink())
}

fn stand_in_row(s: &State, note: &StandInNote, c: &Colors) -> El {
    let missing = match &note.tried {
        Some(path) => format!("The 3D model was not found: {path}."),
        None => "The footprint names no 3D model.".to_owned(),
    };
    let height = if note.height_estimated { "Its height is an estimate: nothing in the footprint gives it." } else { "Its height follows the package standard or the footprint name." };
    let press = match (note.in_view, s.viewer3d.shown_parts().fill_missing) {
        (true, _) => "Press to highlight every synthesized part in the 3D view.",
        (false, true) => "Synthesized parts are hidden. Press to show them in the 3D view.",
        (false, false) => "The Classic look leaves it out. The Studio look and Studio exports include it. Press to show it in the Classic look.",
    };
    let help = format!("{missing} Kelvin builds this {} from the pads, the outlines, the footprint name and the value. {height} {press}", note.package);
    let in_view = note.in_view;
    let marked = in_view && s.viewer3d.mark_synthesized;
    let name = row()
        .h(space::ROW_H)
        .gap(8.0)
        .items_center()
        .child(el().size(8.0, 8.0).radius(radius::FULL).fill(c.warning))
        .child(Cut::Middle.text(format!("{}: {}", if note.in_view { "Synthesized 3D" } else { "No 3D model" }, note.package)).font(ty::LABEL).color(c.ink).shrink().min_w(0.0));
    let estimated = note.height_estimated.then(|| row().h(space::ROW_H).pl(16.0).items_center().child(text("Estimated height").font(ty::LABEL).color(c.ink)));
    let highlight = row()
        .h(space::ROW_H)
        .pl(16.0)
        .gap(8.0)
        .items_center()
        .child(text(if note.in_view { "Highlight in the 3D view" } else { "Show in the 3D view" }).font(ty::LABEL).color(c.ink_muted))
        .child(spacer())
        .child(switch(Some(marked), c));
    col()
        .key("inspector-stand-in")
        .mx(4.0)
        .mb(4.0)
        .px(space::ROW_PAD)
        .radius(radius::ROW)
        .cursor(Cursor::Pointer)
        .hover(c.hover)
        .press(c.pressed)
        .focusable(true)
        .role("button")
        .label("Synthesized 3D part")
        .help(help)
        .on_press(move |s: &mut State| match in_view {
            true => s.toggle_synthesized_marks(),
            false => s.show_synthesized_parts(),
        })
        .child(name)
        .children(estimated)
        .child(highlight)
}

fn selected_group(s: &State) -> Option<(usize, kelvin_engine::geom::V2)> {
    use kelvin_engine::sch::screen::SchItem;
    let [id] = s.shown_selection()[..] else { return None };
    let count = match s.ui.view {
        View::Schematic => {
            let engine = s.engine.as_ref()?;
            let document = super::palette::form::sheet_of(s).0?;
            let doc = engine.design().document(&document).ok()?;
            engine.design().screen(doc).items.iter().find_map(|item| match item {
                SchItem::Group(group) if group.uuid == id => Some(group.members.len()),
                _ => None,
            })?
        }
        View::Footprint => s.footprint_editor.board.as_ref().and_then(|board| board.groups.iter().find(|group| group.uuid == id)).map(|group| group.members.len())?,
        View::Board => {
            let board = s.board()?;
            board.groups.iter().find(|group| group.uuid == id).map(|group| group.members.len())?
        }
        _ => return None,
    };
    let (lo, _) = s.selection_bounds()?;
    Some((count, lo))
}

fn kv_row(label: &str, shown: String, unit: Option<&'static str>, c: &Colors) -> El {
    let value = match unit {
        Some(unit) => row().gap(4.0).items_center().child(text(shown).font(ty::FIGURE).color(c.ink)).child(text(unit).font(ty::LABEL).color(c.ink_muted)),
        None => text(shown).font(ty::FIGURE).color(c.ink),
    };
    row()
        .key(format!("group-{label}"))
        .min_h(space::ROW_H)
        .px(space::ROW_PAD)
        .gap(8.0)
        .items_center()
        .child(Cut::Tail.text(label).font(ty::LABEL).color(c.ink_muted).w_frac(0.5).max_w(NAME_WIDTH).shrink().max_lines(1))
        .child(value)
}

fn group_section(s: &State, c: &Colors) -> Option<El> {
    let (count, lo) = selected_group(s)?;
    let schematic = s.ui.view == View::Schematic;
    let coord = |v: i32| {
        let (figure, unit) = super::model::length(if schematic { i64::from(v) * 100 } else { i64::from(v) }, s.doc.cursor.units);
        (figure, unit)
    };
    let (x, xu) = coord(lo.x);
    let (y, yu) = coord(lo.y);
    let done = super::chrome::button(&s.theme.kit, "group-done", "Done", super::chrome::Weight::Secondary)
        .grow(1.0)
        .h(28.0)
        .on_press(|s: &mut State| {
            if s.vertex_pane.is_some() {
                s.toggle_vertex_pane();
            }
            s.set_selection(Default::default());
        });
    Some(
        col()
            .key("group-section")
            .w_full()
            .border_sides([0.5, 0.0, 0.0, 0.0], c.rule)
            .child(group_label(c, "Group"))
            .child(kv_row("Members", count.to_string(), None, c))
            .child(kv_row("Origin X", x, Some(xu), c))
            .child(kv_row("Origin Y", y, Some(yu), c))
            .child(row().px(8.0).py(8.0).child(done)),
    )
}

fn list_scroll(s: &State, sel: &Selection, tail: Vec<El>) -> El {
    let count = entries(s, sel).count();
    let rows = col().key("inspector-rows").growth(GrowthSpec::default()).virtual_rows(count, space::ROW_H, entry_key, entry_row);
    let hidden = sel.groups.iter().flat_map(|group| &group.props).any(optional_empty);
    col().key(LIST).px(space::ROW_PAD).pb(space::ROW_PAD).grow(1.0).min_h(0.0)
        .scroll(ScrollSpec { stick_bottom: false }).scroll_edge_fade(space::FIELD_H)
        .children(super::similar::section(s)).children(super::signals::section(s)).children(super::crosstalk::section(s)).children(members::list(s, sel)).children(hidden.then(|| empty_fields(s))).children((count > 0).then_some(rows)).children(tail)
}

fn actions_block(s: &State, sel: &Selection, c: &Colors) -> Option<El> {
    if s.view_only() {
        let (action, title) = s.counterpart()?;
        let reveal = super::chrome::button(&s.theme.kit, "inspector-counterpart", s.tr(title), super::chrome::Weight::Secondary)
            .w_full().h(space::ROW_H)
            .help_keys(s.keymap.caps(action))
            .on_press(move |s: &mut State| s.run(action));
        return Some(col().px(8.0).py(8.0).child(reveal));
    }
    (!sel.actions.is_empty()).then(|| {
        if sel.actions.len() <= ACTION_BUTTONS {
            col().px(8.0).py(8.0).child(row().gap(crate::theme::step::S1H).children(sel.actions.iter().map(|&a| action_button(s, a, &sel.reference))))
        } else {
            let lines = sel.actions.chunks(ACTIONS_PER_ROW).map(|line| row().children(line.iter().map(|&a| action_link(s, a, &sel.reference))));
            col().px(4.0).pt(4.0).pb(4.0).border_sides([0.5, 0.0, 0.0, 0.0], c.rule).children(lines)
        }
    })
}

fn editing_banner(s: &State, c: &Colors) -> Option<El> {
    s.editing_object().map(|title| {
        row().key("inspector-editing")
            .h(space::ROW_H)
            .px(space::ROW_PAD)
            .gap(4.0)
            .items_center()
            .fill(c.well)
            .child(text("Editing in").font(ty::LABEL).color(c.ink_muted))
            .child(Cut::Middle.text(title).font(ty::LABEL).color(c.ink).min_w(0.0))
    })
}

pub fn view(s: &State, sel: &Selection) -> El {
    let c = &s.theme.c;
    let list = list_scroll(s, sel, Vec::new());
    panel(c)
        .key("inspector")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .instant_changes()
        .child(face(col().h_full().min_h(0.0), "inspector-face").child(title(s, sel, c)).children(members::group(s)).children(editing_banner(s, c)).children(sel.stand_in.as_ref().map(|note| stand_in_row(s, note, c))).child(list).children(super::vertex_pane::section(s)).children(group_section(s, c)).children(actions_block(s, sel, c)))
}

pub fn empty(s: &State) -> El {
    let c = &s.theme.c;
    panel(c)
        .key("inspector")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(
            face(col().h_full().min_h(0.0), "inspector-face")
                .child(members::group(s).unwrap_or_else(|| row().px(space::DIALOG_PAD).pt(crate::theme::step::S3).child(text("Select an item to see its properties.").font(ty::LABEL).color(c.ink_muted).wrap())))
                .child(el().grow(1.0).min_h(0.0))
                .children(super::vertex_pane::section(s)),
        )
}

pub fn overlay(s: &State) -> Option<El> {
    let d = &s.ui.inspect;
    let name = d.row.as_deref()?;
    if !s.ui.panels || !s.ui.inspector_open || !s.draft_live() || s.editing_object().is_some() || super::dock::properties::behind_checks(s) {
        return None;
    }
    let c = &s.theme.c;
    match d.popup.as_ref()? {
        edit::Popup::Choice { .. } => choose::view(s, &cell_key(name), c),
        edit::Popup::Color(picker) => Some(
            color::view(picker, &s.theme)
                .anchored_fit(cell_key(name), Side::Bottom, Align::End, 4.0)
                .modal_tx(true, |s: &mut State, tx| s.cancel_edit(tx)),
        ),
    }
}
