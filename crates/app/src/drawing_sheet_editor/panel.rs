// Port of KiCad 10.0.8 pagelayout_editor, the properties panel (PROPERTIES_FRAME): the item's rows, the general options, and the page and title block of the
// preview. Every row is a field of the engine's drawing sheet commands.

use kelvin_engine::core::Engine;
use kelvin_engine::libeval::units::{EdaDataType, EdaUnits, IuScale};
use kelvin_engine::properties::units::{string_from_value, value_from_string};
use rune::{Color, Cursor, El, Icon, TextEdit, col, edit_access, el, icon, row, spacer, text, text_input};
use serde_json::{Value, json};

use crate::shell::chrome::{Cut, caps, face, group_label, icon_button, pill, surface};
use crate::shell::{Action, State, icons};
use crate::theme::{Colors, motion, radius, space, text as ty};

pub const WIDTH: f32 = 320.0;
const LABEL_W: f32 = 120.0;
const FIELD_H: f32 = 24.0;
const MICROMETRES: IuScale = IuScale::new(1000.0);
const COMMENTS: usize = 9;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Item,
    Options,
    Page,
}

impl Tab {
    pub const ALL: [Tab; 3] = [Tab::Item, Tab::Options, Tab::Page];

    pub fn name(self) -> &'static str {
        match self {
            Tab::Item => "Item",
            Tab::Options => "Options",
            Tab::Page => "Page",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Text,
    Length,
    Angle,
    Integer,
    Bool,
    Choice,
    Colour,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub name: String,
    pub label: String,
    pub group: String,
    pub kind: Kind,
    pub unit: String,
    pub choices: Vec<String>,
    pub value: Value,
    pub writable: bool,
}

impl Row {
    fn from_json(row: &Value) -> Row {
        let text = |name: &str| row[name].as_str().unwrap_or_default().to_owned();
        let kind = match row["type"].as_str().unwrap_or_default() {
            "length" => Kind::Length,
            "angle" => Kind::Angle,
            "integer" => Kind::Integer,
            "bool" => Kind::Bool,
            "enum" => Kind::Choice,
            "colour" => Kind::Colour,
            _ => Kind::Text,
        };
        Row {
            name: text("name"),
            label: text("label"),
            group: text("group"),
            kind,
            unit: row["unit"].as_str().map_or_else(String::new, |u| u.to_owned()),
            choices: row["choices"].as_array().map(|c| c.iter().filter_map(|c| c.as_str().map(str::to_owned)).collect()).unwrap_or_default(),
            value: row["value"].clone(),
            writable: row["writable"].as_bool().unwrap_or(true),
        }
    }

    fn plain(name: &str, label: &str, group: &str, kind: Kind, unit: &str, value: Value) -> Row {
        Row { name: name.into(), label: label.into(), group: group.into(), kind, unit: unit.into(), choices: Vec::new(), value, writable: true }
    }

    fn shown(&self, units: EdaUnits) -> String {
        match (&self.kind, &self.value) {
            (Kind::Text, Value::String(text)) => text.clone(),
            (Kind::Length, value) => string_from_value(&MICROMETRES, units, (value.as_f64().unwrap_or(0.0) * 1000.0).round(), false, EdaDataType::Distance),
            (Kind::Angle, value) => crate::shell::model::field_angle(value.as_f64().unwrap_or(0.0)),
            (Kind::Integer, value) => value.as_i64().unwrap_or(0).to_string(),
            (Kind::Colour, Value::Object(c)) => hex(c),
            _ => String::new(),
        }
    }

    fn choice(&self) -> String {
        self.value.as_str().unwrap_or_default().to_owned()
    }
}

fn hex(c: &serde_json::Map<String, Value>) -> String {
    let byte = |name: &str| (c[name].as_f64().unwrap_or(0.0) * 255.0).round() as u8;
    let alpha = c["a"].as_f64().unwrap_or(1.0);
    if alpha < 1.0 { format!("#{:02x}{:02x}{:02x}{:02x}", byte("r"), byte("g"), byte("b"), (alpha * 255.0).round() as u8) } else { format!("#{:02x}{:02x}{:02x}", byte("r"), byte("g"), byte("b")) }
}

fn parse_colour(text: &str) -> Result<Value, String> {
    let digits = text.trim().trim_start_matches('#');
    if digits.is_empty() {
        return Ok(Value::Null);
    }
    let bad = || format!("{text:?} is not a color. Write it as #rrggbb or #rrggbbaa, or leave it empty for the default.");
    if !matches!(digits.len(), 6 | 8) || !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(bad());
    }
    let byte = |at: usize| u8::from_str_radix(&digits[at..at + 2], 16).map(|b| f64::from(b) / 255.0).map_err(|_| bad());
    Ok(json!({ "r": byte(0)?, "g": byte(2)?, "b": byte(4)?, "a": if digits.len() == 8 { byte(6)? } else { 1.0 } }))
}

fn parse(row: &Row, text: &str, units: EdaUnits) -> Result<Value, String> {
    let number = |what: &str| text.trim().parse::<f64>().map_err(|_| format!("{what} must be a number."));
    match row.kind {
        Kind::Text => Ok(json!(text)),
        Kind::Length => Ok(json!(value_from_string(&MICROMETRES, units, text, EdaDataType::Distance) as f64 / 1000.0)),
        Kind::Angle => number(&row.label).map(|v| json!(v)),
        Kind::Integer => text.trim().parse::<i64>().map(|v| json!(v)).map_err(|_| format!("{} must be a whole number.", row.label)),
        Kind::Colour => parse_colour(text),
        Kind::Bool | Kind::Choice => Ok(json!(text)),
    }
}

pub struct Field {
    pub row: Row,
    pub edit: TextEdit,
    pub shown: String,
    pub was_focused: bool,
}

#[derive(Default)]
pub struct Rows {
    pub item: Option<usize>,
    pub fields: Vec<Field>,
}

impl Rows {
    pub fn sync(&mut self, item: Option<usize>, rows: Vec<Row>, units: EdaUnits) {
        let same = self.item == item && self.fields.len() == rows.len() && self.fields.iter().zip(&rows).all(|(f, r)| f.row.name == r.name);
        if !same {
            self.item = item;
            self.fields = rows.into_iter().map(|row| {
                let shown = row.shown(units);
                Field { edit: TextEdit::new(shown.clone()), row, shown, was_focused: false }
            })
            .collect();
            return;
        }
        for (field, row) in self.fields.iter_mut().zip(rows) {
            let pending = field.edit.text != field.shown;
            field.row = row;
            let shown = field.row.shown(units);
            if !pending && field.edit.text != shown {
                field.edit.replace_text(shown.clone());
            }
            field.shown = shown;
        }
    }
}

fn rows_of(properties: &Value) -> Vec<Row> {
    properties.as_array().map(|rows| rows.iter().map(Row::from_json).collect()).unwrap_or_default()
}

pub fn item_rows(engine: &Engine, index: usize) -> Vec<Row> {
    engine.query("ds_item", &json!({ "index": index })).map(|item| rows_of(&item["properties"])).unwrap_or_default()
}

pub fn settings_rows(engine: &Engine) -> Vec<Row> {
    engine.query("ds_settings", &json!({})).map(|settings| rows_of(&settings["properties"])).unwrap_or_default()
}

pub fn preview_rows(engine: &Engine) -> Vec<Row> {
    let Ok(preview) = engine.query("ds_preview", &json!({})) else { return Vec::new() };
    let text = |name: &str| preview[name].clone();
    let user = preview["page"] == "User";
    let mut rows = vec![
        Row {
            choices: preview["page_types"].as_array().map(|t| t.iter().filter_map(|t| t.as_str().map(str::to_owned)).collect()).unwrap_or_default(),
            kind: Kind::Choice,
            ..Row::plain("page", "Page size", "Page", Kind::Choice, "", text("page"))
        },
        Row::plain("portrait", "Portrait", "Page", Kind::Bool, "", text("portrait")),
    ];
    if user {
        rows.push(Row::plain("width_mm", "Width", "Page", Kind::Length, "mm", text("width_mm")));
        rows.push(Row::plain("height_mm", "Height", "Page", Kind::Length, "mm", text("height_mm")));
    }
    for (name, label) in [("title", "Title"), ("date", "Date"), ("revision", "Revision"), ("company", "Company")] {
        rows.push(Row::plain(name, label, "Title block", Kind::Text, "", text(name)));
    }
    for n in 1..=COMMENTS {
        rows.push(Row::plain(&format!("comment{n}"), &format!("Comment {n}"), "Title block", Kind::Text, "", preview["comments"][n - 1].clone()));
    }
    rows
}

fn call_for(tab: Tab, item: Option<usize>, name: &str, value: Value) -> super::Call {
    match (tab, item) {
        (Tab::Item, Some(index)) => super::call("ds_item.set", json!({ "index": index, "property": name, "value": value })),
        (Tab::Options, _) | (Tab::Item, None) => super::call("ds_settings.set", json!({ "property": name, "value": value })),
        (Tab::Page, _) => match name.strip_prefix("comment") {
            Some(number) => super::call("ds_preview.set", json!({ "comments": { number: value } })),
            None => super::call("ds_preview.set", json!({ name: value })),
        },
    }
}

fn rows_mut(s: &mut State, tab: Tab) -> &mut Rows {
    &mut s.ds.as_mut().expect("the panel shows in the editor").rows[tab as usize]
}

pub fn commit(s: &mut State, tab: Tab, i: usize) {
    let units = s.doc.cursor.units.eda();
    let rows = rows_mut(s, tab);
    let item = rows.item;
    let Some(field) = rows.fields.get_mut(i) else { return };
    let text = field.edit.text.clone();
    if !field.row.writable || text == field.shown {
        return;
    }
    let name = field.row.name.clone();
    let value = match parse(&field.row, &text, units) {
        Ok(value) => value,
        Err(message) => {
            s.ds.as_mut().expect("the editor is open").failure = Some((tab, name, message));
            return;
        }
    };
    let previous = std::mem::replace(&mut field.shown, text);
    super::apply(s, vec![call_for(tab, item, &name, value)], Some((tab, &name)));
    if s.ds.as_ref().is_some_and(|ed| ed.failure.is_some()) {
        if let Some(field) = rows_mut(s, tab).fields.get_mut(i) {
            field.shown = previous;
        }
    }
}

fn set_value(s: &mut State, tab: Tab, i: usize, value: Value) {
    let rows = rows_mut(s, tab);
    let item = rows.item;
    let Some(name) = rows.fields.get(i).map(|f| f.row.name.clone()) else { return };
    s.ds.as_mut().expect("the editor is open").open_choice = None;
    super::apply(s, vec![call_for(tab, item, &name, value)], Some((tab, &name)));
}

pub fn commit_blurred(s: &mut State) -> bool {
    let Some(ed) = s.ds.as_mut() else { return false };
    let mut blurred = Vec::new();
    for tab in Tab::ALL {
        for (i, field) in ed.rows[tab as usize].fields.iter_mut().enumerate() {
            if std::mem::replace(&mut field.was_focused, field.edit.focused) && !field.edit.focused {
                blurred.push((tab, i));
            }
        }
    }
    let changed = !blurred.is_empty();
    for (tab, i) in blurred {
        commit(s, tab, i);
    }
    changed
}

fn toggle(on: bool, c: &Colors) -> El {
    el().w(28.0).h(16.0).radius(radius::FULL).fill(if on { c.accent } else { c.well }).border(0.5, c.edge).motion(motion::FAST).child(
        el().size(12.0, 12.0).radius(radius::FULL).fill(if on { c.accent_ink } else { c.ink_muted }).pin(Some(if on { 14.0 } else { 2.0 }), Some(2.0), None, None).motion(motion::FAST),
    )
}

fn well(c: &Colors) -> El {
    row().h(FIELD_H).px(8.0).gap(4.0).items_center().grow(1.0).min_w(0.0).radius(radius::INSET).fill(c.well).border(0.5, c.edge)
}

fn control(s: &State, tab: Tab, i: usize, field: &Field, open: bool) -> El {
    let c = &s.theme.c;
    let name = field.row.name.clone();
    match field.row.kind {
        Kind::Bool => {
            let on = field.row.value.as_bool().unwrap_or(false);
            row().grow(1.0).items_center().child(
                el().key(format!("ds-switch-{}-{name}", tab as usize))
                    .cursor(Cursor::Pointer)
                    .label(field.row.label.clone())
                    .on_press(move |s: &mut State| set_value(s, tab, i, json!(!on)))
                    .child(toggle(on, c)),
            )
        }
        Kind::Choice => well(c)
            .key(format!("ds-choice-{}-{name}", tab as usize))
            .cursor(Cursor::Pointer)
            .hover(c.hover).press(c.pressed)
            .label(field.row.label.clone())
            .on_press(move |s: &mut State| {
                let ed = s.ds.as_mut().expect("the editor is open");
                ed.open_choice = if ed.open_choice == Some((tab, i)) { None } else { Some((tab, i)) };
            })
            .child(Cut::Tail.text(field.row.choice()).font(ty::LABEL).color(c.ink).grow(1.0))
            .child(crate::shell::chrome::choice_mark(c, open)),
        _ => {
            let input = text_input(&field.edit, ty::FIGURE)
                .key(format!("ds-field-{}-{name}", tab as usize))
                .label(field.row.label.clone())
                .single_line()
                .grow(1.0)
                .min_w(0.0)
                .color(if field.row.writable { c.ink } else { c.ink_muted })
                .caret(c.accent, c.text_selection)
                .on_edit(edit_access(move |s: &mut State| &mut s.ds.as_mut().expect("the editor is open").rows[tab as usize].fields[i].edit))
                .on_submit(move |s: &mut State, tx| {
                    tx.instant();
                    commit(s, tab, i);
                });
            let swatch = (field.row.kind == Kind::Colour).then(|| {
                let fill = field.row.value.as_object().map_or(Color::TRANSPARENT, |_| rune::color::hex(&field.row.shown(s.doc.cursor.units.eda())).unwrap_or(Color::TRANSPARENT));
                el().size(12.0, 12.0).radius(radius::ROW / 2.0).fill(fill).border(0.5, c.edge)
            });
            let unit = match field.row.kind {
                Kind::Length => s.doc.cursor.units.short_name(),
                Kind::Angle => "°",
                _ => &field.row.unit,
            };
            well(c).children(swatch).child(input).children((!unit.is_empty()).then(|| text(unit.to_owned()).font(ty::LABEL).color(c.ink_muted)))
        }
    }
}

fn field_rows(s: &State, tab: Tab, mut previous_group: Option<String>) -> Vec<El> {
    let ed = s.ds.as_ref().expect("the panel shows in the editor");
    let c = &s.theme.c;
    let mut out = Vec::new();
    for (i, field) in ed.rows[tab as usize].fields.iter().enumerate() {
        if previous_group.as_deref() != Some(field.row.group.as_str()) {
            out.push(group_label(c, &field.row.group));
            previous_group = Some(field.row.group.clone());
        }
        let open = ed.open_choice == Some((tab, i));
        out.push(
            row().key(format!("ds-row-{}-{}", tab as usize, field.row.name))
                .min_h(space::ROW_H)
                .px(space::ROW_PAD)
                .gap(8.0)
                .items_center()
                .child(text(field.row.label.clone()).font(ty::LABEL).color(c.ink_muted).w(LABEL_W).truncate().help_when_truncated(field.row.label.clone()))
                .child(control(s, tab, i, field, open)),
        );
        if open {
            out.extend(field.row.choices.iter().map(|choice| {
                let current = *choice == field.row.choice();
                let value = json!(choice);
                row().key(format!("ds-option-{}-{choice}", field.row.name))
                    .h(space::ROW_H)
                    .pl(space::ROW_PAD + LABEL_W + 8.0)
                    .pr(space::ROW_PAD)
                    .items_center()
                    .radius(radius::ROW)
                    .fill(if current { c.accent_wash } else { Color::TRANSPARENT })
                    .hover(c.hover).press(c.pressed)
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut State| set_value(s, tab, i, value.clone()))
                    .child(text(choice.clone()).font(if current { ty::LABEL_STRONG } else { ty::LABEL }).color(c.ink))
            }));
        }
        if let Some((failed, name, message)) = &ed.failure {
            if *failed == tab && *name == field.row.name {
                out.push(row().px(space::ROW_PAD).pl(space::ROW_PAD + LABEL_W + 8.0).pb(4.0).role("alert").child(text(message.clone()).font(ty::LABEL).color(c.error).wrap()));
            }
        }
    }
    out
}

fn note(s: &State, title: &str, detail: &str) -> El {
    let c = &s.theme.c;
    col().px(12.0).py(16.0).gap(4.0).child(text(title.to_owned()).font(ty::LABEL_STRONG).color(c.ink)).child(text(detail.to_owned()).font(ty::LABEL).color(c.ink_muted).wrap())
}

fn tab_content(s: &State) -> Vec<El> {
    let ed = s.ds.as_ref().expect("the panel shows in the editor");
    let c = &s.theme.c;
    match ed.tab {
        Tab::Item => match ed.selected.as_slice() {
            [] => vec![note(s, "No item selected", "Select an item on the page or in the design tree to edit its properties.")],
            [_] => field_rows(s, Tab::Item, None),
            many => vec![note(s, &format!("{} items selected", many.len()), "Select one item to edit its properties.")],
        },
        Tab::Options => {
            let mut rows = field_rows(s, Tab::Options, None);
            rows.push(
                row().px(space::ROW_PAD).py(8.0).child(
                    row().key("ds-defaults")
                        .h(space::ROW_H)
                        .px(12.0)
                        .items_center()
                        .radius(radius::ROW)
                        .fill(c.hover)
                        .cursor(Cursor::Pointer)
                        .help("Set the text size, the line width and the text thickness to KiCad's defaults.")
                        .on_press(|s: &mut State| {
                            super::apply(s, vec![super::call("ds_settings.reset", json!({}))], None);
                        })
                        .child(text("Set to default").font(ty::LABEL_STRONG).color(c.ink)),
                ),
            );
            rows.extend(append_rows(s));
            rows
        }
        Tab::Page => {
            let mut rows = vec![mode_row(s), theme_row(s)];
            rows.extend(field_rows(s, Tab::Page, None));
            rows
        }
    }
}

fn tabs(s: &State, c: &Colors) -> El {
    let ed = s.ds.as_ref().expect("the panel shows in the editor");
    row().h(space::CONTROL)
        .pl(8.0)
        .pr(4.0)
        .gap(2.0)
        .items_center()
        .children(Tab::ALL.map(|tab| {
            let on = ed.tab == tab;
            row().key(format!("ds-tab-{}", tab.name()))
                .h(space::ROW_H)
                .px(10.0)
                .items_center()
                .radius(radius::ROW)
                .fill(if on { c.active } else { Color::TRANSPARENT })
                .hover(c.hover).press(c.pressed)
                .motion(motion::FAST)
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut State| {
                    let ed = s.ds.as_mut().expect("the editor is open");
                    ed.tab = tab;
                    ed.open_choice = None;
                })
                .child(text(tab.name()).font(if on { ty::LABEL_STRONG } else { ty::LABEL }).color(if on { c.ink } else { c.ink_muted }))
        }))
        .child(spacer())
        .child(
            icon_button(c, "ds-panel-hide".into(), &icons::PANEL_HIDE, space::ROW_H, false)
                .help("Hide the properties")
                .help_keys(s.keymap.caps(Action::ToggleInspector))
                .on_press(|s: &mut State| s.run(Action::ToggleInspector)),
        )
}

pub fn collapsed(s: &State, key: &'static str, glyph: &'static Icon, label: String, action: Action) -> El {
    let c = &s.theme.c;
    pill(c)
        .key(key)
        .clip_rounded(radius::PANEL)
        .motion(motion::MODERATE)
        .px(12.0)
        .cursor(Cursor::Pointer)
        .hover(c.hover).press(c.pressed)
        .help(s.action_name(action))
        .help_keys(s.keymap.caps(action))
        .on_press(move |s: &mut State| s.run(action))
        .child(
            face(row(), &format!("{key}-face"))
                .gap(8.0)
                .items_center()
                .child(icon(glyph, 16.0).color(c.ink_muted))
                .child(text(label).font(ty::LABEL_STRONG).color(c.ink))
                .child(caps(c, &s.keymap.caps(action))),
        )
}

pub fn view(s: &State, room: f32) -> Option<El> {
    let ed = s.ds.as_ref()?;
    let c = &s.theme.c;
    if !ed.inspector_open {
        return Some(collapsed(s, "ds-panel-pill", &icons::INSPECT, "Properties".into(), Action::ToggleInspector));
    }
    let most = (room - space::CONTROL).max(space::ROW_H * 4.0);
    let list = crate::shell::chrome::scrolled(col().key("ds-panel-list").px(4.0).pb(8.0).max_h(most)).children(tab_content(s));
    Some(surface(c).key("ds-panel").w(WIDTH).clip_rounded(radius::PANEL).motion(motion::MODERATE).child(face(col(), "ds-panel-face").child(tabs(s, c)).child(list)))
}

pub fn title(s: &State) -> String {
    let ed = s.ds.as_ref().expect("the editor is open");
    ed.path.file_name().map_or_else(|| "Drawing sheet".to_owned(), |n| n.to_string_lossy().into_owned())
}

pub fn status(s: &State) -> El {
    let c = &s.theme.c;
    let ed = s.ds.as_ref().expect("the editor is open");
    let state = &s.engine.as_ref().expect("the editor holds an engine").design().drawing_sheet_doc().state;
    let live = |label: &str, sizing: &str, value: &rune::LiveText| {
        row().gap(6.0).items_center().child(text(label.to_owned()).font(ty::LABEL).color(c.ink_muted)).child(text(sizing.to_owned()).live_text(value).font(ty::FIGURE).color(c.ink))
    };
    let (width, unit) = crate::shell::model::length((state.page.width_mm() * 1e6).round() as i64, s.doc.cursor.units);
    let height = crate::shell::model::length((state.page.height_mm() * 1e6).round() as i64, s.doc.cursor.units).0;
    let page = format!("{} {width} x {height} {unit}", state.page.type_as_string());
    row().key("status")
        .h(space::STATUS_H)
        .px(space::EDGE)
        .items_center()
        .fill(c.substrate)
        .border_sides([0.5, 0.0, 0.0, 0.0], c.rule)
        .child(
            row().gap(20.0)
                .items_center()
                .child(live("Zoom", "00000%", &s.zoom))
                .child(text(format!("X 00000.0000  Y 00000.0000  {}", s.doc.cursor.units.short_name())).live_text(&s.cursor).font(ty::MONO).color(c.ink))
                .child(row().gap(6.0).items_center().child(text("Grid").font(ty::LABEL).color(c.ink_muted)).child(text(super::tools::grid_label(s)).font(ty::FIGURE).color(c.ink))),
        )
        .child(spacer())
        .child(
            row().gap(20.0)
                .items_center()
                .children((!ed.selected.is_empty()).then(|| text(format!("{} selected", ed.selected.len())).font(ty::LABEL).color(c.ink)))
                .child(text(page).font(ty::LABEL).color(c.ink_muted))
                .child(text(if s.doc.dirty { "Edited" } else { "Saved" }).font(ty::LABEL).color(c.ink_muted)),
        )
}

pub fn type_into(s: &mut State, tab: Tab, name: &str, text: &str) {
    let Some(i) = rows_mut(s, tab).fields.iter().position(|f| f.row.name == name) else { return };
    rows_mut(s, tab).fields[i].edit.replace_text(text);
    commit(s, tab, i);
}

pub fn open_choice(s: &mut State, tab: Tab, name: &str) {
    let Some(i) = rows_mut(s, tab).fields.iter().position(|f| f.row.name == name) else { return };
    s.ds.as_mut().expect("the editor is open").open_choice = Some((tab, i));
}

fn mode_row(s: &State) -> El {
    let c = &s.theme.c;
    let on = s.ds.as_ref().is_some_and(|ed| ed.edit_mode);
    row().key("ds-mode-row")
        .min_h(space::ROW_H)
        .px(space::ROW_PAD)
        .gap(8.0)
        .items_center()
        .child(text("Show keywords").font(ty::LABEL).color(c.ink_muted).w(LABEL_W))
        .child(
            el().key("ds-edit-mode")
                .cursor(Cursor::Pointer)
                .label("Show the texts as written, with their keywords")
                .help("Show each text as written in the file, with its keyword tokens, instead of the preview data.")
                .on_press(move |s: &mut State| s.run(if on { Action::DsNormalMode } else { Action::DsEditMode }))
                .child(toggle(on, c)),
        )
}

fn theme_row(s: &State) -> El {
    let c = &s.theme.c;
    let themes = s.theme_choices().into_iter().map(|choice| {
        let on = s.theme_chosen_now(&choice);
        let key = choice.file.as_ref().map_or_else(|| format!("ds-theme-{}", choice.name), |file| format!("ds-theme-file-{file}"));
        let name = choice.name.clone();
        row().key(key)
            .h(FIELD_H)
            .px(8.0)
            .items_center()
            .radius(radius::INSET)
            .fill(if on { c.accent_wash } else { Color::TRANSPARENT })
            .hover(c.hover).press(c.pressed)
            .cursor(Cursor::Pointer)
            .motion(motion::FAST)
            .role("radio")
            .checked(on)
            .label(name.clone())
            .on_press(move |s: &mut State| super::set_theme(s, &choice))
            .child(text(name).font(if on { ty::LABEL_STRONG } else { ty::LABEL }).color(c.ink))
    });
    row().key("ds-theme-row")
        .px(space::ROW_PAD)
        .py((space::ROW_H - FIELD_H) / 2.0)
        .gap(8.0)
        .items_start()
        .child(row().w(LABEL_W).h(FIELD_H).items_center().child(text("Colors").font(ty::LABEL).color(c.ink_muted)))
        .child(col().grow(1.0).gap(2.0).role("radiogroup").label("Colors").children(themes))
}

fn append_rows(s: &State) -> Vec<El> {
    let c = &s.theme.c;
    let ed = s.ds.as_ref().expect("the panel shows in the editor");
    let input = text_input(&ed.append_path, ty::FIGURE)
        .key("ds-append-path")
        .label("Drawing sheet file to append")
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .color(c.ink)
        .placeholder("Path of a .kicad_wks file", c.ink_muted)
        .caret(c.accent, c.text_selection)
        .on_edit(edit_access(|s: &mut State| &mut s.ds.as_mut().expect("the editor is open").append_path))
        .on_submit(|s: &mut State, tx| {
            tx.instant();
            super::append_sheet(s);
        });
    vec![
        group_label(c, "Append a drawing sheet"),
        row().px(space::ROW_PAD).py(4.0).child(well(c).child(input)),
        row().px(space::ROW_PAD).py(4.0).child(
            row().key("ds-append")
                .h(space::ROW_H)
                .px(12.0)
                .items_center()
                .radius(radius::ROW)
                .fill(c.hover)
                .cursor(Cursor::Pointer)
                .help("Add the items of the file to the end of this drawing sheet.")
                .on_press(|s: &mut State| super::append_sheet(s))
                .child(text("Append").font(ty::LABEL_STRONG).color(c.ink)),
        ),
    ]
}
