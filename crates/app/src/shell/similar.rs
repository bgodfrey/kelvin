use kelvin_engine::font::strings::unescape_string;
use kelvin_engine::kiid::Kiid;
use rune::{Cursor, El, col, row, text};
use serde_json::{Value, json};

use super::chrome::{self, Cut, Weight};
use super::feedback::Kind;
use super::keymap::Action;
use super::palette::menu::{Pick, Row};
use super::palette::Target;
use super::{State, View, parts, tools};
use crate::theme::{Colors, radius, space, step, text as ty};

pub struct Similar {
    pub anchor: Kiid,
    pub used: Vec<String>,
    pub conditions: Vec<(String, Value)>,
    pub ids: Vec<Kiid>,
    pub elsewhere: usize,
    reveal: bool,
}

fn supported(s: &State, id: Kiid) -> bool {
    matches!(s.ui.view, View::Board | View::Schematic) && ask(s, id, None).is_some()
}

fn ask(s: &State, anchor: Kiid, used: Option<&[String]>) -> Option<Similar> {
    let mut args = json!({ "id": anchor.to_string(), "in": if s.ui.view == View::Schematic { "schematic" } else { "board" } });
    if let Some(used) = used {
        args["match"] = json!(used);
    }
    let answer = s.engine.as_ref()?.query("select.similar", &args).ok()?;
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let conditions = answer["conditions"].as_array()?;
    Some(Similar {
        anchor,
        used: conditions.iter().filter(|c| c["used"] == true).map(|c| text(&c["name"])).collect(),
        conditions: conditions.iter().map(|c| (text(&c["name"]), c["value"].clone())).collect(),
        ids: answer["ids"].as_array()?.iter().filter_map(|id| Kiid::parse(id.as_str()?)).collect(),
        elsewhere: answer["other_sheets"].as_array().map_or(0, Vec::len),
        reveal: false,
    })
}

fn open_for(s: &State) -> Option<&Similar> {
    s.similar.as_deref().filter(|similar| s.shown_selection() == [similar.anchor])
}

impl State {
    pub(in crate::shell) fn find_similar(&mut self) {
        if open_for(self).is_some() {
            return self.select_similar();
        }
        if !matches!(self.ui.view, View::Board | View::Schematic) {
            return;
        }
        if self.shown_selection().is_empty()
            && let Some(point) = self.ui.pointer
        {
            tools::select_point(self, point, Default::default());
        }
        let found = match self.shown_selection()[..] {
            [one] => ask(self, one, None),
            _ => None,
        };
        let Some(mut found) = found else {
            return self.say(Kind::Refusal { near: None }, "Find similar", "Select one part, track, via, pad, symbol, label or text first.");
        };
        self.show_inspector();
        found.reveal = true;
        self.similar = Some(Box::new(found));
    }

    pub(in crate::shell) fn close_similar(&mut self) -> bool {
        let open = open_for(self).is_some();
        self.similar = None;
        open
    }

    fn toggle_similar(&mut self, name: &str) {
        let Some(similar) = open_for(self) else { return };
        let mut used = similar.used.clone();
        match used.iter().position(|n| n == name) {
            Some(at) => {
                used.remove(at);
            }
            None => used.push(name.to_owned()),
        }
        let anchor = similar.anchor;
        if let Some(next) = ask(self, anchor, Some(&used)) {
            self.similar = Some(Box::new(next));
        }
    }

    fn select_similar(&mut self) {
        let Some(similar) = open_for(self) else { return };
        let anchor = similar.anchor;
        let used = similar.used.clone();
        let Some(fresh) = ask(self, anchor, Some(&used)) else { return };
        self.similar = None;
        self.set_selection(fresh.ids.into_iter().collect());
    }
}

pub(in crate::shell) fn with_menu_row(s: &State, mut rows: Vec<Row>) -> Vec<Row> {
    let [one] = s.shown_selection()[..] else { return rows };
    if s.tour.is_some() || tools::any_active(s) || !supported(s, one) {
        return rows;
    }
    let row = Row::Item { label: s.tr("Find similar\u{2026}").to_owned(), keys: s.keymap.caps(Action::FindSimilar), pick: Pick::Run(Target::Command(Action::FindSimilar)), disabled: None, checked: None };
    let at = rows.iter().position(|row| *row == Row::Separator).unwrap_or(rows.len());
    rows.splice(at..at, [row]);
    rows
}

pub(in crate::shell) fn poll(s: &mut State, tx: &mut rune::Tx) {
    if s.similar.as_mut().is_some_and(|similar| std::mem::take(&mut similar.reveal)) {
        tx.scroll_to_instant(super::inspector::LIST, 0.0, 0.0);
    }
}

fn label(name: &str) -> &'static str {
    match name {
        "value" => "Same value",
        "footprint" => "Same footprint",
        "side" => "Same side",
        "width" => "Same width",
        "size" => "Same size",
        "layer" => "Same layer",
        "layers" => "Same via layers",
        "net" => "Same net",
        "net_class" => "Same net class",
        "symbol" => "Same library symbol",
        "text_size" => "Same text size",
        "text" => "Same text",
        _ => "Same",
    }
}

fn shown(s: &State, similar: &Similar, name: &str, value: &Value) -> String {
    let lengths = |mut list: Vec<i64>| {
        list.dedup_by(|a, b| a == b);
        let units = s.doc.cursor.units;
        let via = similar.conditions.iter().any(|(name, _)| name == "layers");
        let figures: Vec<String> = list.into_iter().map(|nm| super::model::length(nm, units).0).collect();
        format!("{} {}", figures.join(if via { " / " } else { " \u{d7} " }), units.short_name())
    };
    match value {
        Value::Array(list) => lengths(list.iter().filter_map(Value::as_i64).collect()),
        Value::Number(number) => lengths(number.as_i64().into_iter().collect()),
        Value::String(text) if name == "net" => super::net_name::display_net(&unescape_string(text)),
        Value::String(text) if !text.is_empty() => unescape_string(text),
        _ => "(none)".to_owned(),
    }
}

fn condition(s: &State, similar: &Similar, name: &str, value: &Value, c: &Colors) -> El {
    let on = similar.used.iter().any(|used| used == name);
    let words = shown(s, similar, name, value);
    let chosen = name.to_owned();
    row().key(format!("similar-{name}")).min_h(space::ROW_H).px(space::ROW_PAD).py(step::S1).gap(step::S2).items_center()
        .radius(radius::ROW).cursor(Cursor::Pointer).hover(c.hover).press(c.pressed).focusable(true)
        .role("switch").label(label(name)).checked(on)
        .child(col().min_w(0.0).shrink().grow(1.0)
            .child(text(label(name)).font(ty::LABEL).color(c.ink))
            .child(Cut::Middle.text(&words).font(ty::LABEL).color(c.ink_muted)))
        .child(super::inspector::switch(Some(on), c))
        .on_press(move |s: &mut State| s.toggle_similar(&chosen))
}

pub(in crate::shell) fn section(s: &State) -> Option<El> {
    let similar = open_for(s)?;
    let c = &s.theme.c;
    let count = similar.ids.len();
    let select = chrome::button(&s.theme.kit, "similar-select", &format!("Select {count}"), Weight::Primary)
        .grow(1.0)
        .on_press(|s: &mut State| s.select_similar());
    let cancel = chrome::button(&s.theme.kit, "similar-cancel", "Cancel", Weight::Secondary).on_press(|s: &mut State| {
        s.close_similar();
    });
    let more = (similar.elsewhere != 0).then(|| text(format!("{} more on other sheets", similar.elsewhere)).font(ty::LABEL).color(c.ink).px(space::ROW_PAD));
    Some(col().key("similar").pb(step::S2)
        .child(parts::section_heading(c, "Find similar").px(space::ROW_PAD).py(step::S2))
        .children(similar.conditions.iter().map(|(name, value)| condition(s, similar, name, value, c)))
        .children(more)
        .child(row().px(space::ROW_PAD).pt(step::S2).gap(step::S2).child(select).child(cancel)))
}

pub(in crate::shell) fn scene(s: &mut State, kind: &str) {
    s.set_view(if kind == "symbols" { View::Schematic } else { View::Board });
    let ids = |s: &State| match kind {
        "symbols" => s.sheets.as_ref().zip(s.engine.as_ref().and_then(|engine| engine.design().schematic.as_ref())).map(|(sheets, schematic)| sheets.screen(schematic).items.iter().filter_map(|item| match item {
            kelvin_engine::sch::screen::SchItem::Symbol(symbol) if !symbol.prefix.starts_with('#') => Some(symbol.uuid),
            _ => None,
        }).collect::<Vec<_>>()),
        _ => s.board().map(|board| match kind {
            "parts" => board.footprints.iter().map(|footprint| footprint.uuid).collect(),
            _ => board.tracks.iter().filter(|item| matches!(item, kelvin_engine::pcb::track::BoardTrack::Track(_))).map(|item| item.uuid()).collect(),
        }),
    };
    let anchor = ids(s).unwrap_or_default().into_iter().max_by_key(|id| ask(s, *id, None).map_or(0, |found| found.ids.len()));
    let Some(anchor) = anchor else { return };
    s.set_selection([anchor].into());
    s.find_similar();
    if kind == "edit" {
        s.toggle_similar("width");
        s.select_similar();
    }
}
