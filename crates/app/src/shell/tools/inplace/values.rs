use super::*;
use kelvin_engine::sch::{annotate::symbol_ref, field::FieldId, lib_symbol::str_num_cmp};
use std::collections::HashSet;

struct Part {
    id: Kiid,
    name: String,
    row: usize,
}

pub(super) struct Series {
    parts: Vec<Part>,
    pub(super) index: usize,
}

fn ordered(s: &State) -> Option<Vec<Part>> {
    if !matches!(s.ui.view, View::Schematic | View::Board) || s.tools.active.is_some() || s.selected.len() < 2 {
        return None;
    }
    let mut ids: HashSet<_> = s.shown_selection().into_iter().collect();
    let mut parts = Vec::new();
    if s.ui.view == View::Board {
        let board = s.board()?;
        for id in &ids {
            let kelvin_engine::pcb::expr::item::ItemId::Footprint(row) = s.engine.as_ref()?.board_item(id)? else { return None };
            let row = row as usize;
            let fp = board.footprints.get(row)?;
            if fp.locked || fp.uuid != *id {
                return None;
            }
            parts.push(Part { id: *id, name: fp.reference().to_owned(), row });
        }
    } else {
        let sheets = s.sheets.as_ref()?;
        let schematic = s.schematic()?;
        let path = &schematic.hierarchy.get(sheets.current)?.path;
        for sub in &sheets.subs {
            if sub.kind == "symbol field" && ids.remove(&sub.id) {
                ids.insert(sheets.items[sub.owner].uuid);
            }
        }
        for (row, item) in sheets.screen(schematic).items.iter().enumerate() {
            if let SchItem::Symbol(symbol) = item
                && ids.contains(&symbol.uuid)
                && symbol.fields.iter().any(|f| f.id == FieldId::Value)
            {
                parts.push(Part { id: symbol.uuid, name: symbol_ref(symbol, path), row });
            }
        }
    }
    if parts.len() < 2 || parts.len() != ids.len() {
        return None;
    }
    parts.sort_by(|a, b| str_num_cmp(&a.name, &b.name).then_with(|| a.id.cmp(&b.id)));
    Some(parts)
}

pub fn available(s: &State) -> bool {
    ordered(s).is_some()
}

pub fn edit(s: &mut State) {
    let Some(parts) = ordered(s) else {
        return s.say(Kind::Info, "Edit values", "Select two or more symbols or unlocked footprints.");
    };
    if commit(s) {
        show(s, Series { parts, index: 0 });
    }
}

impl Part {
    fn footprint<'a>(&self, s: &'a State) -> Option<&'a kelvin_engine::pcb::footprint::Footprint> {
        let footprints = &s.board()?.footprints;
        footprints.get(self.row).filter(|fp| fp.uuid == self.id).or_else(|| footprints.iter().find(|fp| fp.uuid == self.id)).map(|fp| &**fp)
    }

    fn field(&self, s: &State) -> Option<(Target, String, Anchor)> {
        let id = self.id;
        if s.ui.view == View::Board {
            let fp = self.footprint(s).filter(|fp| !fp.locked)?;
            let field = &fp.field(kelvin_engine::pcb::text::FieldId::Value).text.base;
            let at = if field.visible { field.pos } else { fp.pos };
            Some((Target::BoardValue { id, reference: fp.reference().to_owned() }, fp.value().to_owned(), Anchor::board(s, id, at, at.y <= fp.pos.y)))
        } else {
            let (value, anchor) = field_row(s, id, "Value")?;
            Some((Target::Field { id, name: "Value".to_owned() }, value, anchor))
        }
    }

    fn value(&self, s: &State) -> Option<String> {
        if s.ui.view == View::Board {
            return self.footprint(s).map(|fp| fp.value().to_owned());
        }
        let items = &s.sheets.as_ref()?.screen(s.schematic()?).items;
        let item = items.get(self.row).filter(|item| item.uuid() == self.id).or_else(|| items.iter().find(|item| item.uuid() == self.id))?;
        let SchItem::Symbol(symbol) = item else { return None };
        let field = symbol.fields.iter().find(|field| field.id == FieldId::Value)?;
        Some(kelvin_engine::sch::common::unescape_string(&field.text.text))
    }
}

fn show(s: &mut State, series: Series) {
    let part = &series.parts[series.index];
    let Some((target, value, anchor)) = part.field(s) else {
        return s.say(Kind::Refusal { near: None }, "Value unavailable", format!("Select {} again.", part.name));
    };
    let at = anchor.bounds.center();
    let nm = super::super::editor(s).nm_per_iu() as i32;
    if super::super::per_point(s) * f64::from(nm) > 127_000.0 {
        let r = 8_000_000 / nm;
        s.go_to(V2::new(at.x.saturating_sub(r), at.y.saturating_sub(r)), V2::new(at.x.saturating_add(r), at.y.saturating_add(r)), false);
    } else {
        s.focus_on_location([f64::from(at.x), f64::from(at.y)]);
    }
    open(s, target, anchor, value);
    if let Some(card) = s.tools.inplace.card.as_mut() {
        card.series = Some(series);
    }
}

pub(super) fn advance(s: &mut State, forward: bool) {
    let Some(at) = s.tools.inplace.card.as_ref().and_then(|card| card.series.as_ref().map(|series| series.index)) else { return };
    if forward {
        go_to(s, at + 1);
    } else if at > 0 {
        go_to(s, at - 1);
    }
}

fn go_to(s: &mut State, next: usize) {
    let Some(mut series) = s.tools.inplace.card.as_mut().and_then(|card| card.series.take()) else { return };
    if !commit(s) {
        if let Some(card) = s.tools.inplace.card.as_mut() {
            card.series = Some(series);
        }
        return;
    }
    series.index = next;
    if series.index < series.parts.len() {
        show(s, series);
    }
}

impl Series {
    pub(super) fn title(&self) -> String {
        format!("{} value · {} of {}", self.parts[self.index].name, self.index + 1, self.parts.len())
    }

    pub(super) fn actions(&self, s: &State) -> El {
        let last = self.index + 1 == self.parts.len();
        let names = self.parts.iter().map(|part| part.name.as_str()).collect::<Vec<_>>().join("  ·  ");
        let order =
            text(names.clone()).font(ty::LABEL).color(s.theme.c.ink_muted).truncate().help_when_truncated(names.clone()).label(format!("Edit order, {names}")).grow(1.0).min_w(0.0);
        row()
            .gap(space::BUTTON_GAP)
            .items_center()
            .child(order)
            .child(chrome::button(&s.theme.kit, "inplace-next", if last { "Done" } else { "Next" }, chrome::Weight::Secondary).on_press(|s: &mut State| advance(s, true)))
    }
}

pub fn inspector(s: &State) -> Option<El> {
    let card = s.tools.inplace.card.as_ref()?;
    let series = card.series.as_ref()?;
    let c = &s.theme.c;
    let rows = series.parts.iter().enumerate().map(|(i, part)| {
        let name = &part.name;
        let editing = i == series.index;
        let value = if editing { card.input.text.clone() } else { part.value(s).unwrap_or_else(|| "Unavailable".to_owned()) };
        let mut line = row()
            .key(format!("edit-value-{i}"))
            .role("button")
            .label(format!("{} of {}, {name}, {value}", i + 1, series.parts.len()))
            .gap(8.0)
            .items_center()
            .h(space::ROW_H)
            .px(space::ROW_PAD)
            .radius(radius::ROW)
            .child(text(name).font(ty::LABEL_STRONG).color(c.ink).min_w(0.0).grow(1.0).truncate().help_when_truncated(name))
            .child(text(&value).font(ty::FIGURE).color(c.ink).min_w(0.0).grow(2.0).truncate().help_when_truncated(value));
        if editing {
            line = line.fill(c.selected_wash).child(text("Editing").font(ty::LABEL).color(c.accent));
        }
        line.hover(c.hover).press(c.pressed).focusable(true).cursor(rune::Cursor::Pointer).on_press_tx(move |s: &mut State, tx| {
            if !editing {
                go_to(s, i);
            }
            tx.focus_when_shown(FIELD_KEY, true);
        })
    });
    let list = chrome::scrolled(col().key("value-order").min_h(0.0).grow(1.0).children(rows));
    Some(
        col()
            .padding(space::ROW_PAD)
            .gap(8.0)
            .min_h(0.0)
            .grow(1.0)
            .child(text("Edit values").font(ty::BODY_MEDIUM).color(c.ink))
            .child(text(format!("{} {}", series.parts.len(), if s.ui.view == View::Board { "footprints · Board only" } else { "symbols" })).font(ty::LABEL).color(c.ink))
            .child(list)
            .child(text("Tab for next · Shift+Tab for previous").font(ty::LABEL).color(c.ink_muted).wrap()),
    )
}

pub(super) fn scene(s: &mut State) {
    if s.ui.view == View::Board {
        let Some(board) = s.board() else { return };
        let ids = board.footprints.iter().filter(|fp| matches!(fp.reference(), "R1" | "R2" | "R10")).map(|fp| fp.uuid).collect();
        s.set_selection(ids);
        return edit(s);
    }
    let Some(schematic) = s.schematic() else { return };
    let Some(sheets) = &s.sheets else { return };
    let path = &schematic.hierarchy[sheets.current].path;
    let ids = sheets
        .screen(schematic)
        .items
        .iter()
        .filter_map(|item| {
            let SchItem::Symbol(symbol) = item else { return None };
            matches!(symbol_ref(symbol, path).as_str(), "R1" | "R2" | "R10").then_some(symbol.uuid)
        })
        .collect();
    s.set_selection(ids);
    edit(s);
}
