use std::borrow::Cow;
use std::collections::BTreeSet;

use kelvin_engine::core::Call;
use kelvin_engine::pcb::footprint::{FP_BOARD_ONLY, FP_DNP, FP_EXCLUDE_FROM_BOM, FP_EXCLUDE_FROM_POS_FILES, FP_SMD, FP_THROUGH_HOLE, Footprint, StackupMode};
use kelvin_engine::pcb::layer::{CMTS_USER, DWGS_USER, ECO1_USER, ECO2_USER, Lset};
use rune::{Cursor, El, Key, TextEdit, Tx, col, edit_access, el, row, spacer, text, text_input};
use serde_json::{Value, json};

use crate::shell::chrome::{Cut, FieldState, Weight, button, face, field_state, group_label, icon_button, panel, scrolled};
use crate::shell::feedback::Kind;
use crate::shell::inspector::switch;
use crate::shell::keymap::Action;
use crate::shell::model::{Units, field_length, length_nm};
use crate::shell::{LayerId, State, View, dock, icons, layers_panel, parts};
use crate::theme::{radius, size, space, text as ty};

const TYPES: [&str; 3] = ["through_hole", "smd", "unspecified"];
const TYPE_LABELS: [(&str, &str); 3] = [("THT", "Through hole"), ("SMD", "Surface mount"), ("Unspecified", "Unspecified")];
const ZONES: [&str; 4] = ["inherited", "none", "thermal", "full"];
const ZONE_LABELS: [(&str, &str); 4] = [("Inherit", "Inherited"), ("None", "None"), ("Thermal", "Thermal reliefs"), ("Solid", "Solid")];
const FLAGS: [(&str, &str, i32); 4] = [
    ("board_only", "Not in schematic", FP_BOARD_ONLY),
    ("exclude_from_position_files", "Exclude from position files", FP_EXCLUDE_FROM_POS_FILES),
    ("exclude_from_bom", "Exclude from BOM", FP_EXCLUDE_FROM_BOM),
    ("dnp", "Do not populate", FP_DNP),
];
const FIELD_LABEL_W: f32 = 4.0 * space::FIELD_H;
const GROUPS_HELP: &str = "Groups of pad numbers, a group in each part between semicolons: 1, 2; 3, 4.";
const OVERRIDE_HELP: &str = "Empty: the value of the netclass or the board.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextProperty {
    Name,
    Description,
    Keywords,
    Clearance,
    MaskMargin,
    PasteMargin,
    PasteRatio,
    NetTies,
    Jumpers,
    Field(u16),
}

impl TextProperty {
    fn arg(self) -> &'static str {
        match self {
            TextProperty::Name => "name",
            TextProperty::Description => "description",
            TextProperty::Keywords => "keywords",
            TextProperty::Clearance => "clearance",
            TextProperty::MaskMargin => "solder_mask_margin",
            TextProperty::PasteMargin => "solder_paste_margin",
            TextProperty::PasteRatio => "solder_paste_margin_ratio",
            TextProperty::NetTies => "net_tie_pad_groups",
            TextProperty::Jumpers => "jumper_pad_groups",
            TextProperty::Field(_) => "rows",
        }
    }

    fn label(self, footprint: &Footprint) -> String {
        let label = match self {
            TextProperty::Field(index) => return footprint.fields.get(usize::from(index)).map_or_else(String::new, |field| field.name().to_owned()),
            TextProperty::Name => "Footprint name",
            TextProperty::Description => "Library description",
            TextProperty::Keywords => "Keywords",
            TextProperty::Clearance => "Pad clearance",
            TextProperty::MaskMargin => "Solder mask expansion",
            TextProperty::PasteMargin => "Solder paste clearance",
            TextProperty::PasteRatio => "Solder paste relative clearance",
            TextProperty::NetTies => "Net tie pad groups",
            TextProperty::Jumpers => "Jumper pad groups",
        };
        label.to_owned()
    }

    fn key(self) -> Cow<'static, str> {
        Cow::Borrowed(match self {
            TextProperty::Field(index) => return Cow::Owned(format!("fp-prop-field-{index}")),
            TextProperty::Name => "fp-prop-name",
            TextProperty::Description => "fp-prop-description",
            TextProperty::Keywords => "fp-prop-keywords",
            TextProperty::Clearance => "fp-prop-clearance",
            TextProperty::MaskMargin => "fp-prop-mask",
            TextProperty::PasteMargin => "fp-prop-paste",
            TextProperty::PasteRatio => "fp-prop-ratio",
            TextProperty::NetTies => "fp-prop-net-ties",
            TextProperty::Jumpers => "fp-prop-jumpers",
        })
    }

    fn is_length(self) -> bool {
        matches!(self, TextProperty::Clearance | TextProperty::MaskMargin | TextProperty::PasteMargin)
    }

    fn shown(self, s: &State, footprint: &Footprint) -> String {
        let length = |value: Option<i32>| value.map_or_else(String::new, |nm| field_length(i64::from(nm), s.doc.cursor.units));
        match self {
            TextProperty::Field(index) => footprint.fields.get(usize::from(index)).map_or_else(String::new, |field| field.text.base.text.clone()),
            TextProperty::Name => footprint.fpid.item.clone(),
            TextProperty::Description => footprint.lib_description.clone(),
            TextProperty::Keywords => footprint.keywords.clone(),
            TextProperty::Clearance => length(footprint.clearance),
            TextProperty::MaskMargin => length(footprint.solder_mask_margin),
            TextProperty::PasteMargin => length(footprint.solder_paste_margin),
            TextProperty::PasteRatio => footprint.solder_paste_margin_ratio.map_or_else(String::new, |ratio| {
                ((ratio * 100_000_000.0).round() / 1_000_000.0).to_string()
            }),
            TextProperty::NetTies => footprint.net_tie_pad_groups.join("; "),
            TextProperty::Jumpers => footprint.jumper_pad_groups.iter().map(|group| group.iter().cloned().collect::<Vec<_>>().join(", ")).collect::<Vec<_>>().join("; "),
        }
    }

    fn value(self, units: Units, raw: &str) -> Result<Value, String> {
        let trimmed = raw.trim();
        match self {
            TextProperty::Name | TextProperty::Description | TextProperty::Keywords | TextProperty::Field(_) => Ok(json!(raw)),
            TextProperty::NetTies | TextProperty::Jumpers => Ok(json!(raw.split(';').map(str::trim).filter(|group| !group.is_empty()).collect::<Vec<_>>())),
            _ if trimmed.is_empty() => Ok(Value::Null),
            TextProperty::PasteRatio => trimmed.parse::<f64>().ok().filter(|ratio| ratio.is_finite()).map(|ratio| json!(ratio)).ok_or_else(|| format!("\u{201c}{trimmed}\u{201d} is not a percentage.")),
            _ => length_nm(trimmed, units).map(|nm| json!(nm)).ok_or_else(|| format!("\u{201c}{trimmed}\u{201d} is not a length.")),
        }
    }
}

pub struct Draft {
    document: String,
    property: TextProperty,
    units: Units,
    initial: String,
    text: TextEdit,
    error: Option<String>,
    armed: bool,
    sent: bool,
}

impl Draft {
    pub fn refused(&self) -> bool {
        self.error.is_some()
    }
}

impl State {
    fn footprint_hidden_by_3d(&mut self) -> bool {
        if self.footprint_3d_shown() {
            self.say(Kind::Refusal { near: None }, "Not changed", "Switch to 2D to edit the footprint.");
            return true;
        }
        false
    }

    pub fn begin_footprint_text(&mut self, property: TextProperty, tx: &mut Tx) {
        if !self.commit_footprint_text() || self.footprint_hidden_by_3d() {
            return;
        }
        let Some(document) = self.footprint_editor.open.clone() else { return };
        let Some(footprint) = self.footprint_editor.board.as_ref().and_then(|board| board.footprints.first()) else { return };
        let initial = property.shown(self, footprint);
        let text = TextEdit::new(initial.clone());
        self.footprint_editor.draft = Some(Draft { document, property, units: self.doc.cursor.units, initial, text, error: None, armed: false, sent: false });
        tx.focus_when_shown(property.key(), true);
    }

    pub fn commit_footprint_text(&mut self) -> bool {
        let Some(draft) = self.footprint_editor.draft.as_ref() else { return true };
        if draft.sent || self.engine.is_none() {
            return false;
        }
        let (document, property, units, raw, unchanged) = (draft.document.clone(), draft.property, draft.units, draft.text.text.clone(), draft.text.text == draft.initial);
        if unchanged || self.footprint_document(&document).is_none() {
            self.footprint_editor.draft = None;
            return true;
        }
        match property.value(units, &raw) {
            Ok(value) => {
                if let Some(draft) = self.footprint_editor.draft.as_mut() {
                    draft.sent = true;
                }
                match property {
                    TextProperty::Field(index) => self.set_footprint_field(&document, usize::from(index), value),
                    _ => self.set_footprint_property(&document, property.arg(), value, |s| s.footprint_editor.draft = None, State::refuse_footprint_text),
                }
            }
            Err(error) => self.refuse_footprint_text(error),
        }
        self.footprint_editor.draft.is_none()
    }

    fn refuse_footprint_text(&mut self, error: String) {
        self.say(Kind::Refusal { near: None }, "Not changed", error.clone());
        let open = self.footprint_editor.open.clone();
        match self.footprint_editor.draft.as_mut() {
            Some(draft) if open.as_deref() == Some(draft.document.as_str()) => {
                draft.error = Some(error);
                draft.armed = false;
                draft.sent = false;
            }
            _ => self.footprint_editor.draft = None,
        }
        self.show_refused_footprint_text();
    }

    pub fn footprint_text_refused(&self) -> bool {
        self.ui.view == View::Footprint && self.footprint_editor.draft.as_ref().is_some_and(|draft| draft.error.is_some())
    }

    pub fn show_refused_footprint_text(&mut self) {
        if self.footprint_text_refused() {
            dock::set_open(self, dock::Side::Right, true, dock::via_of(self));
        }
    }

    fn toggle_custom_stackup(&mut self) {
        let Some(footprint) = self.footprint_editor.board.as_ref().and_then(|board| board.footprints.first()) else { return };
        let value = if footprint.stackup_mode == StackupMode::CustomLayers {
            Value::Null
        } else {
            let count = copper_count(footprint);
            let copper = if (2..=32).contains(&count) && count % 2 == 0 { count } else { 2 };
            custom_layers(copper, &layer_names(footprint.stackup_layers.and(Lset::user_defined_layers())))
        };
        self.set_open_footprint("custom_layers", value);
    }

    pub fn reveal_footprint_text(&mut self, tx: &mut Tx) {
        let Some(draft) = self.footprint_editor.draft.as_mut() else { return };
        let key = draft.property.key();
        if tx.focused() == Some(key.as_ref()) {
            draft.armed = true;
        } else if draft.armed && !self.commit_footprint_text() {
            tx.focus_when_shown(key, false);
        }
    }

    fn set_footprint_property(&mut self, document: &str, name: &str, value: Value, then: impl FnOnce(&mut State) + 'static, refused: impl FnOnce(&mut State, String) + 'static) {
        let mut args = serde_json::Map::new();
        args.insert("document".into(), json!(document));
        args.insert(name.into(), value);
        self.engine_send_checked(vec![Call { command: "footprint.set_properties".into(), args: Value::Object(args) }], then, refused);
    }

    fn set_footprint_field(&mut self, document: &str, index: usize, value: Value) {
        let mut table = match crate::fp_fields::field_table(self, document, None) {
            Ok(table) => table,
            Err(error) => return self.refuse_footprint_text(error),
        };
        let Some(row) = table["fields"].get_mut(index) else { return self.refuse_footprint_text("The field is no longer there.".to_owned()) };
        row["text"] = value;
        let args = json!({ "document": document, "rows": table["fields"].take() });
        self.engine_send_checked(vec![Call { command: "footprint.edit_fields".into(), args }], |s| s.footprint_editor.draft = None, State::refuse_footprint_text);
    }

    fn set_open_footprint(&mut self, name: &str, value: Value) {
        if self.footprint_hidden_by_3d() {
            return;
        }
        let Some(document) = self.footprint_editor.open.clone() else { return };
        self.set_footprint_property(&document, name, value, |_| {}, |s, error| s.say(Kind::Refusal { near: None }, "Not changed", error));
    }
}

fn pick_type(s: &mut State, index: usize) {
    s.set_open_footprint("type", json!(TYPES[index]));
}

fn pick_zone(s: &mut State, index: usize) {
    s.set_open_footprint("zone_connection", json!(ZONES[index]));
}

fn text_row(s: &State, footprint: &Footprint, property: TextProperty, help: &'static str) -> El {
    let c = &s.theme.c;
    let label = s.tr(&property.label(footprint)).to_owned();
    let open = s.footprint_editor.open.as_deref();
    let draft = s.footprint_editor.draft.as_ref().filter(|draft| draft.property == property && open == Some(draft.document.as_str()));
    let unit = if property.is_length() {
        Some(draft.map_or(s.doc.cursor.units, |draft| draft.units).short_name())
    } else if property == TextProperty::PasteRatio {
        Some("%")
    } else {
        None
    };
    let cell = match draft {
        Some(draft) => row()
            .h(space::FIELD_H)
            .px(space::ROW_PAD)
            .gap(crate::theme::step::S1)
            .items_center()
            .radius(radius::ROW)
            .fill(c.well)
            .border(1.0, if draft.error.is_some() { c.error } else { c.accent })
            .child(
                text_input(&draft.text, ty::LABEL)
                    .color(c.ink)
                    .key(property.key().into_owned())
                    .label(label.clone())
                    .single_line()
                    .grow(1.0)
                    .min_w(0.0)
                    .caret(c.accent, c.text_selection)
                    .on_edit(edit_access(|s: &mut State| match s.footprint_editor.draft.as_mut() {
                        Some(draft) => &mut draft.text,
                        None => &mut s.footprint_editor.filter,
                    }))
                    .on_input_change(|s: &mut State, _| {
                        if let Some(draft) = s.footprint_editor.draft.as_mut() {
                            draft.error = None;
                        }
                    })
                    .on_input_key(move |s: &mut State, ev, tx| match ev.key {
                        Key::Enter => {
                            tx.instant();
                            s.commit_footprint_text();
                            true
                        }
                        Key::Escape => {
                            s.footprint_editor.draft = None;
                            true
                        }
                        _ => false,
                    }),
            ),
        None => {
            let value = property.shown(s, footprint);
            let shown = if value.is_empty() { text("(none)").font(ty::LABEL).color(c.ink_muted) } else { Cut::Tail.text(value.clone()).font(ty::LABEL).color(c.ink) };
            let cell = row().key(format!("{}-value", property.key())).h(space::FIELD_H).px(space::ROW_PAD).gap(crate::theme::step::S1).items_center().radius(radius::ROW);
            field_state(cell, c, FieldState::Editable)
                .cursor(Cursor::Text)
                .press(c.pressed)
                .focusable(true)
                .role("button")
                .label(label.clone())
                .help(if help.is_empty() { value } else { help.to_owned() })
                .on_press_tx(move |s: &mut State, tx| s.begin_footprint_text(property, tx))
                .child(el().grow(1.0).min_w(0.0).child(shown))
        }
    };
    let cell = cell.children(unit.map(|unit| text(unit).font(ty::LABEL).color(c.ink_muted)));
    let message = draft.and_then(|draft| draft.error.clone()).map(|error| text(error).font(ty::LABEL).color(c.error).wrap());
    if matches!(property, TextProperty::Field(_)) {
        let line = row().min_h(space::FIELD_H).gap(crate::theme::step::S1H).items_center()
            .child(el().w(FIELD_LABEL_W).child(Cut::Tail.text(label.clone()).font(ty::LABEL).color(c.ink_muted)).help(label))
            .child(cell.grow(1.0).min_w(0.0));
        return col().px(space::ROW_PAD).pb(crate::theme::step::S1).gap(crate::theme::step::S1).child(line).children(message);
    }
    col().px(space::ROW_PAD).pb(crate::theme::step::S1H).gap(crate::theme::step::S1).child(text(label).font(ty::LABEL).color(c.ink_muted)).child(cell).children(message)
}

fn readout(s: &State, label: &str, value: String) -> El {
    let c = &s.theme.c;
    row().min_h(space::FIELD_H).px(space::ROW_PAD).gap(crate::theme::step::S1H).items_center()
        .child(el().w(FIELD_LABEL_W).child(Cut::Tail.text(s.tr(label).to_owned()).font(ty::LABEL).color(c.ink_muted)))
        .child(el().px(space::ROW_PAD).grow(1.0).min_w(0.0).child(Cut::Middle.text(value.clone()).font(ty::LABEL).color(c.ink_muted)).help(value))
}

fn position(s: &State, nm: i32) -> String {
    format!("{} {}", field_length(i64::from(nm), s.doc.cursor.units), s.doc.cursor.units.short_name())
}

fn switch_row(s: &State, key: String, label: String, on: bool, lead: Option<El>, press: impl Fn(&mut State) + 'static) -> El {
    let c = &s.theme.c;
    row().key(key)
        .min_h(space::ROW_H)
        .px(space::ROW_PAD)
        .gap(crate::theme::step::S2)
        .items_center()
        .radius(radius::ROW)
        .hover(c.hover)
        .press(c.pressed)
        .cursor(Cursor::Pointer)
        .focusable(true)
        .role("button")
        .label(format!("{label}: {}", if on { "on" } else { "off" }))
        .on_press(press)
        .children(lead)
        .child(Cut::Tail.text(label).font(ty::LABEL).color(c.ink_muted).grow(1.0).min_w(0.0))
        .child(switch(Some(on), c))
}

fn flag_row(s: &State, arg: &'static str, label: &'static str, on: bool) -> El {
    switch_row(s, format!("fp-prop-{arg}"), s.tr(label).to_owned(), on, None, move |s: &mut State| s.set_open_footprint(arg, json!(!on)))
}

fn layer_names(layers: Lset) -> BTreeSet<String> {
    layers.ui_order().iter().map(|layer| layer.name()).collect()
}

fn custom_layers(copper: u32, user: &BTreeSet<String>) -> Value {
    json!({ "copper_layers": copper, "user_layers": user })
}

fn copper_count(footprint: &Footprint) -> u32 {
    footprint.stackup_layers.and(Lset::all_cu()).count()
}

fn layer_rows(s: &State, footprint: &Footprint, private: bool) -> Vec<El> {
    let (allowed, chosen) = if private {
        (Lset::of(&[DWGS_USER, CMTS_USER, ECO1_USER, ECO2_USER]).or(Lset::user_defined_layers()), footprint.private_layers)
    } else {
        (Lset::user_defined_layers(), footprint.stackup_layers.and(Lset::user_defined_layers()))
    };
    let names = layer_names(chosen);
    let copper = copper_count(footprint);
    allowed
        .ui_order()
        .into_iter()
        .map(|layer| {
            let name = layer.name();
            let on = names.contains(&name);
            let mut next = names.clone();
            if !next.remove(&name) {
                next.insert(name.clone());
            }
            let dot = el().size(size::DOT, size::DOT).radius(radius::FULL).fill(s.layer_color(LayerId(layer.0 as u8))).a11y_hidden();
            let key = format!("fp-prop-{}-{name}", if private { "private" } else { "user" });
            switch_row(s, key, name, on, Some(dot), move |s: &mut State| {
                if private {
                    s.set_open_footprint("private_layers", json!(next));
                } else {
                    s.set_open_footprint("custom_layers", custom_layers(copper, &next));
                }
            })
        })
        .collect()
}

fn copper_row(s: &State, footprint: &Footprint) -> El {
    let c = &s.theme.c;
    let count = copper_count(footprint);
    let user = layer_names(footprint.stackup_layers.and(Lset::user_defined_layers()));
    let step = |key: &'static str, label: &'static str, help: &'static str, next: u32| {
        let user = user.clone();
        button(&s.theme.kit, key, label, Weight::Secondary)
            .h(space::FIELD_H)
            .help(help)
            .disabled(!(2..=32).contains(&next))
            .on_press(move |s: &mut State| s.set_open_footprint("custom_layers", custom_layers(next, &user)))
    };
    row().min_h(space::ROW_H)
        .px(space::ROW_PAD)
        .gap(crate::theme::step::S2)
        .items_center()
        .child(text(s.tr("Copper layers").to_owned()).font(ty::LABEL).color(c.ink_muted))
        .child(spacer())
        .child(step("fp-prop-copper-less", "\u{2212}", "Two copper layers fewer", count.saturating_sub(2)))
        .child(text(count.to_string()).font(ty::FIGURE).color(c.ink))
        .child(step("fp-prop-copper-more", "+", "Two copper layers more", count + 2))
}

fn toggle_section<const INDEX: usize>(s: &mut State) {
    if !s.footprint_editor.sections[INDEX] || s.commit_footprint_text() {
        s.footprint_editor.sections[INDEX] ^= true;
    }
}

fn section<const INDEX: usize>(s: &State, title: &str) -> El {
    let open = s.footprint_editor.sections[INDEX];
    let title = s.tr(title).to_owned();
    layers_panel::disclosure(s, &format!("fp-section-{INDEX}"), &title, None, open, toggle_section::<INDEX>)
        .focusable(true)
        .role("button")
        .label(title.clone())
}

fn link(s: &State, key: &'static str, label: &'static str, open: fn(&mut State)) -> El {
    button(&s.theme.kit, key, label, Weight::Secondary).w_full().h(space::ROW_H).on_press(move |s: &mut State| {
        if s.commit_footprint_text() {
            open(s);
        }
    })
}

pub fn tabbed(s: &State, body: El) -> El {
    if s.footprint_editor.board.is_none() {
        return body;
    }
    let tabs = row().h(space::CONTROL).px(crate::theme::step::S1).items_center().child(layers_panel::tab_button(s, s.tr("Properties"), true, |_| {}));
    col().h_full().min_h(0.0).child(tabs).child(col().grow(1.0).min_h(0.0).min_w(0.0).child(body))
}

pub fn view(s: &State) -> Option<El> {
    if s.ui.view != View::Footprint || (!s.selected.is_empty() && !s.footprint_text_refused()) {
        return None;
    }
    let footprint = s.footprint_editor.board.as_ref()?.footprints.first()?;
    let c = &s.theme.c;
    let open = s.footprint_editor.sections;
    let chosen = if footprint.attributes & FP_THROUGH_HOLE != 0 {
        0
    } else if footprint.attributes & FP_SMD != 0 {
        1
    } else {
        2
    };
    let zone = usize::try_from(footprint.zone_connection + 1).unwrap_or(0).min(3);
    let title = col().min_w(0.0).shrink()
        .child(Cut::Middle.text(footprint.fpid.item.clone()).font(ty::BODY_STRONG).color(c.ink))
        .child(text("Footprint").font(ty::LABEL).color(c.ink_muted));
    let hide = icon_button(c, "inspector-hide".into(), &icons::PANEL_HIDE, space::ROW_H, false)
        .label("Hide Inspector")
        .help("Hide Inspector")
        .help_keys(s.keymap.caps(Action::ToggleInspector))
        .on_press(|s: &mut State| s.run(Action::ToggleInspector));
    let mut body = col().px(space::ROW_PAD).pt(crate::theme::step::S1H).pb(space::ROW_PAD)
        .child(text_row(s, footprint, TextProperty::Name, ""))
        .child(text_row(s, footprint, TextProperty::Description, ""))
        .child(text_row(s, footprint, TextProperty::Keywords, ""))
        .child(readout(s, "Library link", s.footprint_editor.open.clone().unwrap_or_default()))
        .child(readout(s, "Position X", position(s, footprint.pos.x)))
        .child(readout(s, "Position Y", position(s, footprint.pos.y)))
        .child(group_label(c, s.tr("Fields")))
        .children((0..footprint.fields.len()).filter_map(|index| u16::try_from(index).ok()).map(|index| text_row(s, footprint, TextProperty::Field(index), "")))
        .child(col().px(space::ROW_PAD).pt(crate::theme::step::S1).child(link(s, "fp-prop-fields", "Add or format fields\u{2026}", State::open_fp_fields)))
        .child(group_label(c, s.tr("Component type")))
        .child(col().px(space::ROW_PAD).child(layers_panel::choice(s, "fp-prop-type", &TYPE_LABELS, chosen, pick_type)))
        .child(group_label(c, s.tr("Fabrication Attributes")))
        .children(FLAGS.iter().map(|&(arg, label, flag)| flag_row(s, arg, label, footprint.attributes & flag != 0)))
        .child(section::<0>(s, "Clearances"));
    if open[0] {
        body = body
            .children([TextProperty::Clearance, TextProperty::MaskMargin, TextProperty::PasteMargin, TextProperty::PasteRatio].map(|property| text_row(s, footprint, property, OVERRIDE_HELP)))
            .child(flag_row(s, "allow_solder_mask_bridges", "Allow bridged mask apertures", footprint.allow_solder_mask_bridges))
            .child(flag_row(s, "allow_missing_courtyard", "Exempt from courtyard rule", footprint.allow_missing_courtyard));
    }
    body = body.child(section::<1>(s, "Connection to copper zones"));
    if open[1] {
        body = body.child(col().px(space::ROW_PAD).pb(crate::theme::step::S1H).child(layers_panel::choice(s, "fp-prop-zone", &ZONE_LABELS, zone, pick_zone)));
    }
    body = body.child(section::<2>(s, "Net ties and jumpers"));
    if open[2] {
        body = body
            .child(text_row(s, footprint, TextProperty::NetTies, GROUPS_HELP))
            .child(flag_row(s, "duplicate_pad_numbers_are_jumpers", "Duplicate pad numbers are jumpers", footprint.duplicate_pad_numbers_are_jumpers))
            .child(text_row(s, footprint, TextProperty::Jumpers, GROUPS_HELP));
    }
    body = body.child(section::<3>(s, "Custom stackup"));
    if open[3] {
        let custom = footprint.stackup_mode == StackupMode::CustomLayers;
        body = body.child(switch_row(s, "fp-prop-custom-stackup".into(), s.tr("Use custom stackup").to_owned(), custom, None, State::toggle_custom_stackup));
        if custom {
            body = body.child(copper_row(s, footprint)).child(group_label(c, s.tr("User layers"))).children(layer_rows(s, footprint, false));
        }
    }
    body = body.child(section::<4>(s, "Private layers"));
    if open[4] {
        body = body.children(layer_rows(s, footprint, true));
    }
    body = body.child(
        col().px(space::ROW_PAD).pt(crate::theme::step::S3).gap(crate::theme::step::S1H)
            .child(link(s, "fp-prop-models", "3D models\u{2026}", State::open_document_models))
            .child(link(s, "fp-prop-files", "Embedded files\u{2026}", State::open_document_embedded_files)),
    );
    Some(
        panel(c)
            .key("fp-properties")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(face(col().h_full().min_h(0.0), "inspector-face").child(parts::header_bar(c, title, hide)).child(scrolled(body).grow(1.0).min_h(0.0))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIRST: &str = "Package_SO:SOIC-8_3.9x4.9mm_P1.27mm";
    const SECOND: &str = "Capacitor_SMD:C_0603_1608Metric";

    fn typed(s: &mut State, text: &str) {
        s.begin_footprint_text(TextProperty::Description, &mut Tx::default());
        s.footprint_editor.draft.as_mut().unwrap().text = TextEdit::new(text);
    }

    fn description(s: &State, lib_id: &str) -> String {
        let doc = s.footprint_document(lib_id).unwrap();
        s.engine.as_ref().unwrap().design().footprint(doc).lib_description.clone()
    }

    fn opened() -> State {
        let mut s = crate::shell::test_support::opened(crate::test_ref::demo("pic_programmer/pic_programmer.kicad_pro"));
        s.set_view(crate::shell::View::Board);
        s
    }

    #[test]
    fn text_typed_in_the_panel_is_written_once_to_its_own_footprint_and_never_lost_or_changed_in_3d() {
        let mut s = opened();
        s.show_footprint_editor();
        s.open_library_footprint(FIRST.into(), true);
        assert!(!crate::shell::leaving::holds(&s));
        typed(&mut s, "typed for the first");
        assert!(crate::shell::leaving::holds(&s), "a window close waits for text that is not committed");
        s.open_library_footprint(SECOND.into(), true);
        let second = description(&s, SECOND);
        s.commit_footprint_text();
        assert_eq!((description(&s, FIRST).as_str(), description(&s, SECOND)), ("typed for the first", second), "the text goes to the footprint it was typed for");

        let doc = s.footprint_document(SECOND).unwrap();
        let clearance = |s: &State| s.engine.as_ref().unwrap().design().footprint(doc).clearance;
        s.begin_footprint_text(TextProperty::Clearance, &mut Tx::default());
        s.set_open_footprint("clearance", json!(100_000));
        assert!(s.commit_footprint_text());
        assert_eq!(clearance(&s), Some(100_000), "a length left untouched is not written back");
        s.begin_footprint_text(TextProperty::Clearance, &mut Tx::default());
        s.footprint_editor.draft.as_mut().unwrap().text = TextEdit::new("abc");
        assert!(!s.commit_footprint_text());
        assert_eq!(s.footprint_editor.draft.as_ref().unwrap().text.text, "abc", "a bad length keeps what was typed");
        s.open_library_footprint(FIRST.into(), true);
        s.toggle_footprint_3d();
        assert!(s.footprint_editor.open.as_deref() == Some(SECOND) && !s.footprint_editor.show_3d && s.footprint_editor.draft.is_some(), "refused text keeps its footprint in view until it is corrected");
        s.footprint_editor.draft.as_mut().unwrap().text = TextEdit::new("0.25");
        s.doc.cursor.units = Units::Inch;
        assert!(s.commit_footprint_text());
        assert_eq!(clearance(&s), Some(250_000), "a length is read in the units it was typed in");

        s.toggle_footprint_3d();
        s.set_open_footprint("clearance", json!(100_000));
        s.begin_footprint_text(TextProperty::Description, &mut Tx::default());
        assert!(clearance(&s) == Some(250_000) && s.footprint_editor.draft.is_none(), "the panel changes nothing while 3D hides the footprint");
        s.toggle_footprint_3d();

        let exported = |s: &State| s.engine.as_ref().unwrap().query("footprint.export_file", &json!({ "document": SECOND })).unwrap()["text"].as_str().unwrap().to_owned();
        let placed = |s: &State| {
            let engine = s.engine.as_ref().unwrap();
            engine.design().board.iter().flat_map(|(_, board)| &board.footprints).filter(|footprint| footprint.fpid.format() == SECOND).map(|footprint| footprint.lib_description.clone()).collect::<Vec<_>>()
        };
        let bad_clearance = |s: &mut State| {
            s.begin_footprint_text(TextProperty::Clearance, &mut Tx::default());
            s.footprint_editor.draft.as_mut().unwrap().text = TextEdit::new("abc");
        };
        let before = placed(&s);
        bad_clearance(&mut s);
        for action in [Action::ExportFootprint, Action::FootprintExportView, Action::InsertFootprint] {
            s.run(action);
        }
        assert!(!s.footprint_editor.export_requested && !s.footprint_editor.view_png_requested && placed(&s) == before, "nothing is written out while a field is refused");

        s.footprint_editor.sections[0] = true;
        toggle_section::<0>(&mut s);
        assert!(s.footprint_editor.sections[0], "a section does not close over a refused field");
        s.set_selection(std::iter::once(s.footprint_editor.board.as_ref().unwrap().footprints[0].pads[0].uuid).collect());
        dock::set_open(&mut s, dock::Side::Right, false, dock::Via::Pointer);
        assert!(!s.commit_footprint_text());
        assert!(dock::side_visible(&s, dock::Side::Right) && view(&s).is_some(), "a refused field comes back over a hidden Inspector and a selected pad");
        s.set_view(View::Board);
        crate::shell::leaving::asked(&mut s, &mut Tx::default());
        assert!(s.ui.view == View::Footprint && view(&s).is_some(), "a window close on the board shows the field that holds it");
        s.set_view(View::Board);
        s.before_quitting_the_tab(|_, _| {});
        assert!(s.ui.view == View::Footprint, "closing the project on the board shows the field that holds it");
        s.footprint_editor.draft = None;

        typed(&mut s, "typed before export");
        s.run(Action::ExportFootprint);
        assert!(s.footprint_editor.export_requested && exported(&s).contains("typed before export"), "Export writes the pending text");
        typed(&mut s, "typed before the picture");
        s.run(Action::FootprintExportView);
        assert!(s.footprint_editor.view_png_requested && description(&s, SECOND) == "typed before the picture", "View as PNG draws the pending text");

        let stackup = |s: &State| {
            let footprint = &s.footprint_editor.board.as_ref().unwrap().footprints[0];
            (footprint.stackup_mode == StackupMode::CustomLayers, copper_count(footprint), layer_names(footprint.stackup_layers.and(Lset::user_defined_layers())).len())
        };
        assert_eq!(stackup(&s), (false, 3, 0));
        s.toggle_custom_stackup();
        assert_eq!(stackup(&s), (true, 2, 0), "the placeholder of three copper layers starts as two");
        s.set_open_footprint("custom_layers", json!({ "copper_layers": 4, "user_layers": ["User.1"] }));
        s.toggle_custom_stackup();
        s.toggle_custom_stackup();
        assert!(stackup(&s) == (true, 4, 1) && exported(&s).contains("(layer \"In2.Cu\")") && exported(&s).contains("(layer \"User.1\")"), "custom off and on keeps the layers");

        typed(&mut s, "typed before insert");
        s.run(Action::InsertFootprint);
        assert_eq!(placed(&s).last().map(String::as_str), Some("typed before insert"), "Insert puts the pending text on the board");
    }
}
