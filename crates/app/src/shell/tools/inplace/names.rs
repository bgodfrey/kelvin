use super::*;
use kelvin_engine::sch::{
    common::unescape_string,
    label::LabelKind,
    lib_symbol::{PowerKind, str_num_cmp},
};

#[derive(Default)]
pub(super) struct Names {
    values: Vec<String>,
    pub pointed: Option<usize>,
}

impl Names {
    pub(super) fn load(s: &State) -> Self {
        let (Some(design), Some(sheets)) = (s.schematic(), &s.sheets) else { return Self::default() };
        let Some(current) = design.hierarchy.get(sheets.current) else { return Self::default() };
        let mut values = Vec::new();
        for (i, file) in design.screens.iter().enumerate() {
            let here = i == current.screen;
            for item in &file.screen.items {
                let name = match item {
                    SchItem::Label(l) if (here && l.kind != LabelKind::Directive) || l.kind == LabelKind::Global => Some(&l.text.text),
                    SchItem::Symbol(symbol)
                        if file
                            .screen
                            .lib_symbols
                            .get(&symbol.sch_symbol_library_name())
                            .is_some_and(|lib| lib.power == PowerKind::Global || (here && lib.power == PowerKind::Local)) =>
                    {
                        symbol.fields.iter().find(|field| field.id == kelvin_engine::sch::field::FieldId::Value).map(|field| &field.text.text)
                    }
                    _ => None,
                };
                if let Some(name) = name.filter(|name| !name.trim().is_empty()) {
                    values.push(unescape_string(name));
                }
            }
        }
        values.sort_by(|a, b| str_num_cmp(a, b).then(a.cmp(b)));
        values.dedup();
        Self { values, pointed: None }
    }

    pub(super) fn matching(&self, input: &TextEdit) -> Vec<&str> {
        if self.values.is_empty() || input.is_composing() || input.text.trim().is_empty() {
            return Vec::new();
        }
        let query = input.text.to_lowercase();
        self.values.iter().filter(|v| v.as_str() != input.text && v.to_lowercase().starts_with(&query)).take(4).map(String::as_str).collect()
    }
}

fn accept(s: &mut State, i: usize) {
    let Some(card) = s.tools.inplace.card.as_mut() else { return };
    let values = card.names.matching(&card.input);
    let Some(&name) = values.get(i) else { return };
    card.input.set_selection(0, card.input.text.len());
    card.input.insert(name);
    card.names.pointed = None;
    card.focus = true;
    card.error = None;
}

pub(super) fn key(s: &mut State, ev: &KeyEvent) -> bool {
    let Some(card) = s.tools.inplace.card.as_mut() else { return false };
    let count = card.names.matching(&card.input).len();
    if count == 0 || ev.mods.cmd || ev.mods.alt || ev.mods.ctrl || ev.mods.shift {
        return false;
    }
    let active = &mut card.names.pointed;
    match ev.key {
        Key::Down => *active = Some(active.map_or(0, |i| (i + 1) % count)),
        Key::Up => *active = Some(active.map_or(count - 1, |i| (i + count - 1) % count)),
        Key::Enter | Key::Tab if active.is_some() => {
            let i = active.take().unwrap_or_default();
            accept(s, i);
        }
        Key::Escape if active.is_some() => *active = None,
        _ => return false,
    }
    true
}

pub(super) fn rows<'a>(s: &'a State, card: &'a Card, values: &'a [&'a str]) -> impl Iterator<Item = El> + 'a {
    let c = &s.theme.c;
    values.iter().enumerate().map(move |(i, &name)| {
        let active = card.names.pointed == Some(i);
        let choice = row()
            .key(format!("inplace-net-{i}"))
            .h(space::ROW_H)
            .px(8.0)
            .items_center()
            .radius(radius::ROW)
            .role("option")
            .label(format!("Use net name {name}"))
            .child(text(name.to_owned()).font(ty::BODY).color(c.ink).truncate().help_when_truncated(name.to_owned()))
            .on_press(move |s: &mut State| accept(s, i));
        if active { choice.fill(c.hover) } else { choice.hover(c.hover).press(c.pressed) }
    })
}
