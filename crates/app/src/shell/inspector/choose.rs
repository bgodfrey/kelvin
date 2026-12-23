// Port of KiCad 10.0.8 common/widgets/net_selector.cpp (getListContent) and pcbnew/widgets/pcb_properties_panel.cpp
// (updateLists, PG_NET_SELECTOR_EDITOR).

use std::borrow::Cow;

use kelvin_engine::libeval::units::wild_compare_string;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::layer::{B_CU, F_CU, PcbLayerId};
use kelvin_engine::sch::lib_symbol::str_num_cmp_ignore_case;
use rune::{Color, Cursor, El, GrowthSpec, Key, KeyEvent, Tx, col, el, row, text, text_input};

use super::super::props::ChoiceList;
use super::super::{LayerId, State};
use super::edit::Popup;
use crate::theme::{Colors, radius, space, text as ty};

pub const NO_NET: &str = "<no net>";
pub const INDETERMINATE_STATE: &str = "-- mixed values --";
pub const KEEP: i32 = -1;
pub const WIDTH: f32 = 240.0;
const VISIBLE_ROWS: f32 = 12.0;
const LIST: &str = "choose-list";

#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub value: i32,
    pub label: String,
    pub layer: bool,
}

pub fn option_key(index: usize) -> String {
    format!("choice-{index}")
}

fn board(s: &State) -> Option<&Board> {
    s.engine.as_ref().and_then(|e| e.design().board.as_ref()).map(|(_, b)| &**b)
}

fn layer(board: &Board, id: PcbLayerId) -> Choice {
    Choice { value: id.0, label: board.layer_name(id), layer: true }
}

fn nets(names: &[String], filter: &str, mixed: bool) -> Vec<Choice> {
    let filter = filter.to_lowercase();
    let pattern = if filter.is_empty() { filter.clone() } else { format!("*{filter}*") };
    let matches = |name: &str| pattern.is_empty() || wild_compare_string(&pattern, &name.to_lowercase(), true);
    let mut listed: Vec<Choice> = names
        .iter()
        .enumerate()
        .skip(1)
        .map(|(code, name)| Choice { value: code as i32, label: super::super::net_name::display_net(name), layer: false })
        .filter(|c| matches(&c.label))
        .collect();
    listed.sort_by(|a, b| str_num_cmp_ignore_case(&a.label, &b.label));
    if matches(NO_NET) {
        listed.insert(0, Choice { value: 0, label: NO_NET.to_owned(), layer: false });
    }
    if mixed {
        listed.push(Choice { value: KEEP, label: INDETERMINATE_STATE.to_owned(), layer: false });
    }
    listed
}

fn fonts(filter: &str) -> Vec<Choice> {
    let filter = filter.to_lowercase();
    kelvin_engine::font::font_choices(true).into_iter().enumerate().filter(|(_, name)| name.to_lowercase().contains(&filter)).map(|(at, label)| Choice { value: at as i32, label, layer: false }).collect()
}

pub fn filtered(list: ChoiceList) -> bool {
    matches!(list, ChoiceList::Nets | ChoiceList::SchematicFonts)
}

pub fn options(s: &State, list: ChoiceList, filter: &str, mixed: bool) -> Vec<Choice> {
    if list == ChoiceList::SchematicFonts {
        return fonts(filter);
    }
    match (list, board(s)) {
        (ChoiceList::Fixed(entries), _) => entries.iter().map(|&(value, label)| Choice { value, label: crate::shell::props::choice_label(entries, label), layer: false }).collect(),
        (ChoiceList::Layers { copper }, Some(board)) => {
            let set = if copper { board.enabled_layers.copper_only() } else { board.enabled_layers };
            set.ui_order().into_iter().map(|id| layer(board, id)).collect()
        }
        (ChoiceList::Sides, Some(board)) => vec![layer(board, F_CU), layer(board, B_CU)],
        (ChoiceList::Nets, Some(board)) => nets(&board.nets, filter, mixed),
        _ => Vec::new(),
    }
}

fn open(s: &State) -> Option<(usize, &[Choice])> {
    match &s.ui.inspect.popup {
        Some(Popup::Choice { index, options, .. }) => Some((*index, options)),
        _ => None,
    }
}

fn step(s: &mut State, delta: isize, tx: &mut Tx) {
    if let Some(Popup::Choice { index, options, .. }) = &mut s.ui.inspect.popup {
        let last = options.len().saturating_sub(1) as isize;
        *index = (*index as isize + delta).clamp(0, last) as usize;
        tx.scroll_into_view_in(LIST, option_key(*index));
    }
}

fn accept(s: &mut State, tx: &mut Tx) {
    let value = open(s).and_then(|(index, options)| options.get(index)).map(|c| c.value);
    match value {
        Some(value) => s.choose(value, tx),
        None => s.cancel_edit(tx),
    }
}

fn keys(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let page = VISIBLE_ROWS as isize - 1;
    match ev.key {
        Key::Up => step(s, -1, tx),
        Key::Down => step(s, 1, tx),
        Key::PageUp => step(s, -page, tx),
        Key::PageDown => step(s, page, tx),
        Key::Home => step(s, isize::MIN / 2, tx),
        Key::End => step(s, isize::MAX / 2, tx),
        Key::Enter => accept(s, tx),
        _ => return false,
    }
    true
}

fn option_row(s: &State, i: usize) -> El {
    let c = &s.theme.c;
    let Some((index, options)) = open(s) else { return el() };
    let choice = &options[i];
    let value = choice.value;
    let swatch = choice.layer.then(|| el().size(12.0, 12.0).radius(radius::KEYCAP).fill(s.layer_color(LayerId(value as u8))).border(0.5, c.edge));
    let muted = value == KEEP || (value == 0 && choice.label == NO_NET);
    row().key(option_key(i))
        .h(space::ROW_H)
        .px(space::ROW_PAD)
        .gap(8.0)
        .items_center()
        .radius(radius::ROW)
        .fill(if i == index { c.active } else { Color::TRANSPARENT })
        .cursor(Cursor::Pointer)
        .press(c.pressed)
        .role("option")
        .on_press_tx(move |s: &mut State, tx| s.choose(value, tx))
        .on_hover_change(move |s: &mut State, inside, tx| match &mut s.ui.inspect.popup {
            Some(Popup::Choice { index, .. }) if inside && *index != i => *index = i,
            _ => tx.live_only(),
        })
        .children(swatch)
        .child(text(choice.label.clone()).font(ty::LABEL).color(if muted { c.ink_muted } else { c.ink }).truncate().help_when_truncated(choice.label.clone()))
}

pub fn view(s: &State, anchor: &str, c: &Colors) -> Option<El> {
    let Some(Popup::Choice { search, options, list, .. }) = &s.ui.inspect.popup else { return None };
    let list = *list;
    let count = options.len();
    let filter = filtered(list).then(|| {
        text_input(search, ty::LABEL)
            .color(c.ink)
            .key("choose-search")
            .label(if list == ChoiceList::Nets { "Filter nets" } else { "Filter fonts" })
            .single_line()
            .py(crate::theme::step::S1H)
            .px(space::ROW_PAD)
            .radius(radius::ROW)
            .fill(c.well)
            .placeholder("Filter", c.ink_muted)
            .caret(c.accent, c.accent_wash)
            .on_edit(|s: &mut State| match &mut s.ui.inspect.popup {
                Some(Popup::Choice { search, .. }) => search,
                _ => &mut s.ui.inspect.field,
            })
            .on_input_change(|s: &mut State, tx| s.refilter(tx))
            .on_input_key(keys)
    });
    let rows = col().key(LIST).growth(GrowthSpec::default()).virtual_rows(count, space::ROW_H, |_: &State, i| Cow::Owned(option_key(i)), option_row);
    let body = if count == 0 {
        row().h(space::ROW_H).px(space::ROW_PAD).items_center().child(text(if list == ChoiceList::Nets { "No net matches the filter." } else { "No font matches the filter." }).font(ty::LABEL).color(c.ink_muted))
    } else {
        crate::shell::chrome::scrolled(col().max_h(space::ROW_H * VISIBLE_ROWS).shrink().min_h(0.0)).child(rows)
    };
    let popup = col()
        .key("choose")
        .w(WIDTH)
        .padding(radius::INSET)
        .gap(radius::INSET)
        .fill(c.raised)
        .radius(radius::PANEL)
        .border(0.5, c.edge)
        .shadow(12.0, 32.0, c.shadow)
        .role("listbox")
        .min_h(0.0)
        .children(filter)
        .child(body)
        .anchored_fit(anchor.to_owned(), rune::Side::Bottom, rune::Align::End, 4.0)
        .modal_tx(true, |s: &mut State, tx| s.cancel_edit(tx));
    Some(if filtered(list) { popup } else { popup.focusable(true).autofocus().on_key(keys) })
}

impl State {
    fn refilter(&mut self, tx: &mut Tx) {
        let Some(Popup::Choice { search, list, mixed, .. }) = &self.ui.inspect.popup else { return };
        let (filter, list, mixed) = (search.text.clone(), *list, *mixed);
        let fresh = options(self, list, &filter, mixed);
        if let Some(Popup::Choice { index, options, .. }) = &mut self.ui.inspect.popup {
            *options = fresh;
            *index = 0;
        }
        tx.scroll_into_view_in(LIST, option_key(0));
    }
}
