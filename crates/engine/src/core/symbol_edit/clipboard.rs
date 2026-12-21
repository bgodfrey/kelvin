// Port of KiCad 10.0.8 eeschema/tools/symbol_editor_edit_tool.cpp (Copy, Paste, Duplicate) and LIB_SYMBOL::GetMaxPinNumber.

use crate::core::ReadScope;
use std::cmp::Ordering;

use serde_json::{Value, json};

use crate::kiid::Kiid;
use crate::pcb::sort::str_num_cmp;
use crate::sch::lib_symbol::{LibItem, LibSymbol};
use crate::sch::symbol_editor::renew_ids;
use crate::sch::text::Text;
use crate::sch::parse_symbol_lib;
use crate::sexpr::{FormatMode, Writer};

use super::super::args::{ArgDef, ArgKind, Args};
use super::super::commands::CommandDef;
use super::super::commit::Commit;
use super::super::queries::QueryDef;
use super::super::{CommandError, Engine};
use super::{Edit, LIBRARY, SYMBOL, item_index, items, symbol_in};

const IDS: ArgDef = ArgDef::new("ids", ArgKind::Ids, "Draw items of the symbol, as lib_symbol.items lists them.").required();
const PASTE_TEXT_LIMIT: usize = 5000;

pub(in crate::core) const LIB_ITEM_COPY: QueryDef = QueryDef {
    name: "lib_item.copy",
    effects: &[],
    scope: ReadScope::Any,
    title: "Copy symbol items",
    description: "The KiCad library text of the symbol with only the given draw items (and every field), as the symbol \
                  editor Copy puts it on the clipboard; lib_item.paste pastes it.",
    args: &[LIBRARY, SYMBOL, IDS],
    run: lib_item_copy,
};

pub(in crate::core) const LIB_ITEM_PASTE: CommandDef = CommandDef {
    name: "lib_item.paste",
    effects: &[],
    title: "Paste symbol items",
    description: "Adds the draw items of clipboard text to a library symbol with new identifiers, on the unit and body \
                  style that the editor shows (items common to all stay common). Text that is no symbol becomes one \
                  graphic text of at most 5000 characters at the origin.",
    args: &[
        LIBRARY,
        SYMBOL,
        ArgDef::new("text", ArgKind::Text, "The clipboard text.").required(),
        ArgDef::new("unit", ArgKind::Integer, "The unit that the editor shows, from 1.").default("1"),
        ArgDef::new("body_style", ArgKind::Integer, "The body style that the editor shows, from 1.").default("1"),
    ],
    kicad_actions: &["common.Interactive.paste"],
    run: lib_item_paste,
};

pub(in crate::core) const LIB_ITEM_DUPLICATE: CommandDef = CommandDef {
    name: "lib_item.duplicate",
    effects: &[],
    title: "Duplicate symbol items",
    description: "Adds a copy of each given draw item with a new identifier; a copied pin with a number takes the \
                  number after the highest numeric pin number of the symbol.",
    args: &[LIBRARY, SYMBOL, IDS],
    kicad_actions: &["common.Interactive.duplicate"],
    run: lib_item_duplicate,
};

fn lib_item_copy(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let lib = engine.design().library_view(args.text("library"))?;
    let mut symbol = symbol_in(&lib, args.text("symbol"))?.clone();
    let mut wanted = Vec::new();
    for &id in args.ids("ids") {
        item_index(&symbol, id, "ids")?;
        wanted.push(id);
    }
    symbol.items.retain(|item| wanted.contains(&item.uuid()));
    let mut w = Writer::new();
    crate::sch::save_symbol(&mut w, &symbol, None, None);
    Ok(json!({ "text": w.finish(FormatMode::CompactTextProperties) }))
}

fn max_pin_number(symbol: &LibSymbol) -> i64 {
    symbol
        .items
        .iter()
        .filter_map(|item| match item {
            LibItem::Pin(pin) => pin.number.parse::<i64>().ok(),
            _ => None,
        })
        .max()
        .unwrap_or(0)
}

fn lib_item_paste(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let mut edit = Edit::open_drawing(commit, args)?;
    let text = args.text("text");
    let symbol_lib_file_version = crate::backplane::symbol_lib_file_version();
    let wrapped = format!("(kicad_symbol_lib (version {symbol_lib_file_version}) {text})");
    let mut pasted: Vec<LibItem> = match parse_symbol_lib(&wrapped) {
        Ok(parsed) => match parsed.symbols.into_iter().next() {
            Some(mut symbol) => {
                renew_ids(&mut symbol);
                symbol.items
            }
            None => return Err(CommandError::argument("text", "the text holds no (symbol ...) list".to_string())),
        },
        Err(_) => {
            let shown: String = if text.chars().count() > PASTE_TEXT_LIMIT { text.chars().take(PASTE_TEXT_LIMIT).chain("...".chars()).collect() } else { text.to_owned() };
            let mut graphic = Text::new(Kiid::random());
            graphic.text.text = shown;
            vec![LibItem::Text(graphic)]
        }
    };
    let (unit_count, body_style_count) = (edit.symbol.unit_count, edit.symbol.body_style_count());
    let (unit, body_style) = super::draw::placement(args, unit_count, body_style_count)?;
    for item in &mut pasted {
        item.set_unit(if item.unit() != 0 { unit } else { 0 });
        item.set_body_style(if item.body_style() != 0 { body_style } else { 0 });
    }
    edit.symbol.items.extend(pasted);
    edit.store(commit);
    Ok(())
}

fn rank(item: &LibItem) -> u8 {
    match item {
        LibItem::Shape(_) => 0,
        LibItem::Text(_) => 1,
        LibItem::TextBox(_) => 2,
        LibItem::Pin(_) => 3,
    }
}

fn is_number(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| c.is_ascii_digit())
}

fn duplicate_order(a: &LibItem, b: &LibItem) -> Ordering {
    if rank(a) != rank(b) {
        return rank(a).cmp(&rank(b));
    }
    if let (LibItem::Pin(pin_a), LibItem::Pin(pin_b)) = (a, b) {
        let cmp = str_num_cmp(&pin_a.number, &pin_b.number);
        if is_number(&pin_a.number) && is_number(&pin_b.number) && cmp != 0 {
            return cmp.cmp(&0);
        }
    }
    let (at_a, at_b) = (items::position(a), items::position(b));
    (at_a.x, at_a.y).cmp(&(at_b.x, at_b.y)).then_with(|| a.uuid().to_string().cmp(&b.uuid().to_string()))
}

fn lib_item_duplicate(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let mut edit = Edit::open_drawing(commit, args)?;
    let mut old: Vec<(usize, LibItem)> = Vec::new();
    for &id in args.ids("ids") {
        let index = item_index(&edit.symbol, id, "ids")?;
        if !old.iter().any(|(existing, _)| *existing == index) {
            old.push((index, edit.symbol.items[index].clone()));
        }
    }
    old.sort_by(|(_, a), (_, b)| duplicate_order(a, b));
    for (_, mut item) in old {
        item.set_uuid(Kiid::random());
        if let LibItem::Pin(pin) = &mut item
            && !pin.number.is_empty()
        {
            pin.number = (max_pin_number(&edit.symbol) + 1).to_string();
        }
        edit.symbol.items.push(item);
    }
    edit.store(commit);
    Ok(())
}
