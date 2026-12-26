// Port of KiCad 10.0.8 eeschema/dialogs/dialog_change_symbols.cpp (isMatch, processMatchingSymbols, processSymbols,
// and the defaults of the constructor and updateFieldsList), with the library symbol naming of SCH_SCREEN::Append and
// getLibSymbolNameMatches (eeschema/sch_screen.cpp) and UTIL::GetRefDesNumber (common/refdes_utils.cpp).

use crate::core::{Effect, ReadScope};
use std::collections::BTreeSet;

use serde_json::json;

use crate::kiid::Kiid;
use crate::libeval::units::wild_compare_string;
use crate::sch::LibSymbol;
use crate::sch::annotate::{ref_des_unannotated, set_ref, symbol_ref};
use crate::sch::common::{KiidPath, LibId, unescape_string};
use crate::sch::connectivity::design::ref_des_prefix;
use crate::sch::field::{Field, FieldId};
use crate::sch::lib_symbol::{LibItem, PowerKind};
use crate::sch::screen::SchItem;
use crate::sch::symbol::Symbol;

use super::CommandError;
use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{Design, DocId, Item};
use super::queries::QueryDef;
use super::sch_create::{cached_lib_symbol, library_symbol, read_back, sheet_paths};
use super::Engine;
use super::sch_edit::autoplace_placed_symbol;

pub(super) const SYMBOL_UPDATE: CommandDef = CommandDef {
    name: "symbol.update",
    effects: &[Effect::ContactsLibraryServer],
    title: "Update symbols from library",
    description: "Updates symbols from their library symbols, or changes them to another library symbol, as KiCad's \
                  Update Symbols from Library and Change Symbols dialogs do. Give at most one match: ids, a \
                  reference pattern, a value pattern, or a library identifier; an update without one takes every \
                  symbol. Each matched symbol gets the flattened library symbol, a cache entry of the same name or a \
                  numbered one such as R_1 when other symbols keep the old entry, and the chosen field updates. A \
                  private field always updates. A matched symbol whose library symbol is missing or has too few \
                  units stays as it is, and the others change, as in KiCad. Returns the messages of the dialog's \
                  panel: one error for each symbol that stays or for a match of nothing, one action message \
                  (`R1: OK` after the description of the update) for each symbol that changes; and changed, the \
                  number of symbols that changed.",
    args: &[
        ArgDef::new("new_lib_id", ArgKind::Text, "The library symbol to change to, as LIBRARY:NAME, e.g. \"Device:R\". Omitted: each symbol updates from its own library symbol."),
        ArgDef::new("ids", ArgKind::Ids, "Uuids of the symbols to match. Give at most one of ids, reference, value and lib_id. Omitted: no id match; with none of the four, an update takes every symbol and a change is refused."),
        ArgDef::new("reference", ArgKind::Text, "Match the symbols whose reference on a sheet path fits this pattern, with * and ?, in any case. Omitted: no reference match."),
        ArgDef::new("value", ArgKind::Text, "Match the symbols whose value fits this pattern, with * and ?, in any case. Omitted: no value match."),
        ArgDef::new("lib_id", ArgKind::Text, "Match the symbols of this library identifier, as LIBRARY:NAME. Omitted: no library match."),
        ArgDef::new(
            "fields",
            ArgKind::Texts,
            "Field names to update, e.g. [\"Datasheet\"]. Default: Footprint, Datasheet, Description, and each user field of matched symbols and of their library symbols.",
        ),
        ArgDef::new("user_fields", ArgKind::Bool, "With fields: update each user field of the matched symbols and of their library symbols as well.").default("false"),
        ArgDef::new("remove_extra", ArgKind::Bool, "Delete user fields that the library symbol lacks.").default("false"),
        ArgDef::new("reset_empty", ArgKind::Bool, "Overwrite text where library text is empty.").default("false"),
        ArgDef::new("reset_text", ArgKind::Bool, "Overwrite text where library text is not empty.").default("true"),
        ArgDef::new("reset_visibility", ArgKind::Bool, "Set the field visibilities from the library. Default: true for a change, false for an update."),
        ArgDef::new("reset_effects", ArgKind::Bool, "Set the field sizes and styles from the library. Default: true for a change, false for an update."),
        ArgDef::new(
            "reset_positions",
            ArgKind::Bool,
            "Set the field positions from the library, then place autoplaced fields again. Default: true for a change, false for an update.",
        ),
        ArgDef::new(
            "reset_attributes",
            ArgKind::Bool,
            "Set the exclusions from simulation, BOM, board, and position files from the library. Default: true for a change, false for an update.",
        ),
        ArgDef::new("reset_alternate_pins", ArgKind::Bool, "Clear every alternate pin function. Default: true for a change, false for an update."),
        ArgDef::new("reset_custom_power", ArgKind::Bool, "Set the value of a power symbol from the library too.").default("false"),
    ],
    kicad_actions: &[
        "eeschema.InteractiveEdit.updateSymbols",
        "eeschema.InteractiveEdit.updateSymbol",
        "eeschema.InteractiveEdit.changeSymbols",
        "eeschema.InteractiveEdit.changeSymbol",
    ],
    run: symbol_update,
};

pub(super) const UPDATE_SYMBOL_FIELDS: QueryDef = QueryDef {
    name: "schematic.update_symbol_fields",
    effects: &[Effect::ContactsLibraryServer],
    scope: ReadScope::Schematic,
    title: "Fields that Update Symbols lists",
    description: "Lists the names that the field list of KiCad's Update Symbols from Library and Change Symbols dialogs \
                  holds below the mandatory fields: the public user fields of the matched symbols and, for an update, of \
                  their library symbols, or, for a change (new_lib_id given), of the new library symbol. Give at most one \
                  match: ids, reference, value, or lib_id; without one every symbol matches. Returns the names in the \
                  order of the dialog.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, "Uuids of the symbols to match. Give at most one of ids, reference, value and lib_id. Omitted: no id match; with none of the four, every symbol."),
        ArgDef::new("reference", ArgKind::Text, "Match the symbols whose reference on a sheet path fits this pattern, with * and ?, in any case. Omitted: no reference match."),
        ArgDef::new("value", ArgKind::Text, "Match the symbols whose value fits this pattern, with * and ?, in any case. Omitted: no value match."),
        ArgDef::new("lib_id", ArgKind::Text, "Match the symbols of this library identifier, as LIBRARY:NAME. Omitted: no library match."),
        ArgDef::new("new_lib_id", ArgKind::Text, "The library symbol of a change, as LIBRARY:NAME. Omitted: list names for an update from each symbol's own library symbol."),
    ],
    run: update_symbol_fields,
};

fn update_symbol_fields(engine: &Engine, args: &Args) -> Result<serde_json::Value, CommandError> {
    let design = engine.design();
    let new_lib_id = args.opt_text("new_lib_id");
    let criterion = criterion(args, false)?;
    let mut names: BTreeSet<String> = BTreeSet::new();
    let listed = |fields: &[Field], names: &mut BTreeSet<String>| names.extend(fields.iter().filter(|field| !field.id.is_mandatory() && !field.private).map(|field| field.display_name().into_owned()));
    for symbol in matching_symbols(design, &criterion, None) {
        let target = symbol_at(design, symbol.doc, symbol.id);
        listed(&target.fields, &mut names);
        if new_lib_id.is_none()
            && target.lib_id.is_valid()
            && let Ok(lib) = library_symbol(design, &target.lib_id)
        {
            listed(&lib.fields, &mut names);
        }
    }
    if let Some(text) = new_lib_id
        && let Ok(id) = LibId::parse(text)
        && id.is_valid()
        && let Ok(lib) = library_symbol(design, &id)
    {
        listed(&lib.fields, &mut names);
    }
    Ok(json!({ "names": names }))
}

enum Criterion<'a> {
    All,
    Ids(&'a [Kiid]),
    Reference(&'a str),
    Value(&'a str),
    LibId(LibId),
}

struct Options {
    remove_extra: bool,
    reset_empty: bool,
    reset_text: bool,
    reset_visibility: bool,
    reset_effects: bool,
    reset_positions: bool,
    reset_attributes: bool,
    reset_alternate_pins: bool,
    reset_custom_power: bool,
}

struct Matched {
    doc: DocId,
    id: Kiid,
    instances: Vec<KiidPath>,
    lib_id: LibId,
}

fn parse_lib_id(arg: &str, text: &str) -> Result<LibId, CommandError> {
    LibId::parse(text)
        .ok()
        .filter(LibId::is_valid)
        .ok_or_else(|| CommandError::argument(arg, format!("{text:?} is not a valid library identifier")))
}

fn criterion(args: &Args, change: bool) -> Result<Criterion<'_>, CommandError> {
    let mut given = Vec::new();
    if let Some(ids) = args.opt_ids("ids") {
        given.push(Criterion::Ids(ids));
    }
    if let Some(pattern) = args.opt_text("reference") {
        given.push(Criterion::Reference(pattern));
    }
    if let Some(pattern) = args.opt_text("value") {
        given.push(Criterion::Value(pattern));
    }
    if let Some(text) = args.opt_text("lib_id") {
        given.push(Criterion::LibId(parse_lib_id("lib_id", text)?));
    }
    match (given.len(), change) {
        (0, false) => Ok(Criterion::All),
        (0, true) => Err(CommandError::Refused("a change needs one of ids, reference, value, and lib_id".to_string())),
        (1, _) => Ok(given.remove(0)),
        _ => Err(CommandError::Refused("give one of ids, reference, value, and lib_id".to_string())),
    }
}

fn is_match(criterion: &Criterion, symbol: &Symbol, instance: &KiidPath) -> bool {
    match criterion {
        Criterion::All => true,
        Criterion::Ids(ids) => ids.contains(&symbol.uuid),
        Criterion::Reference(pattern) => wild_compare_string(pattern, &unescape_string(&symbol_ref(symbol, instance)), false),
        Criterion::Value(pattern) => {
            let value = symbol.fields.iter().find(|field| field.id == FieldId::Value).map_or("", |field| field.text.text.as_str());
            wild_compare_string(pattern, &unescape_string(value), false)
        }
        Criterion::LibId(id) => symbol.lib_id == *id,
    }
}

fn symbol_at(design: &Design, doc: DocId, id: Kiid) -> &Symbol {
    match design.sch_item(doc, id) {
        Some(SchItem::Symbol(symbol)) => symbol,
        _ => unreachable!("a matched symbol stays on its screen"),
    }
}

fn matching_symbols(design: &Design, criterion: &Criterion, new_lib_id: Option<&LibId>) -> Vec<Matched> {
    let mut matched: Vec<Matched> = Vec::new();
    for sheet in &design.schematic().hierarchy {
        let doc = DocId::Screen(sheet.screen);
        for item in &design.screen(doc).items {
            let SchItem::Symbol(symbol) = item else { continue };
            if !is_match(criterion, symbol, &sheet.path) {
                continue;
            }
            match matched.iter_mut().find(|known| known.doc == doc && known.id == symbol.uuid) {
                Some(known) => known.instances.push(sheet.path.clone()),
                None => matched.push(Matched {
                    doc,
                    id: symbol.uuid,
                    instances: vec![sheet.path.clone()],
                    lib_id: new_lib_id.unwrap_or(&symbol.lib_id).clone(),
                }),
            }
        }
    }
    matched
}

fn ref_des_number(reference: &str) -> i32 {
    reference.find(|c: char| c.is_ascii_digit()).and_then(|first| reference[first..].parse::<i32>().ok()).unwrap_or(-1)
}

pub(super) fn set_attributes(field: &mut Field, source: &Field) {
    let text = std::mem::take(&mut field.text.text);
    let hyperlink = std::mem::take(&mut field.text.hyperlink);
    field.text = source.text.clone();
    field.text.text = text;
    field.text.hyperlink = hyperlink;
}

fn default_fields(design: &Design, matched: &[Matched], libs: &[LibSymbol]) -> BTreeSet<String> {
    let mut names: BTreeSet<String> = [FieldId::Footprint, FieldId::Datasheet, FieldId::Description].map(|id| id.canonical_name().to_owned()).into();
    for (symbol, lib) in matched.iter().zip(libs) {
        let fields = symbol_at(design, symbol.doc, symbol.id).fields.iter().chain(&lib.fields);
        names.extend(fields.filter(|field| !field.id.is_mandatory() && !field.private).map(|field| field.display_name().into_owned()));
    }
    names
}

fn update_fields(symbol: &mut Symbol, lib: &LibSymbol, names: &BTreeSet<String>, options: &Options, instances: &[KiidPath], current: Option<&KiidPath>) {
    let position = symbol.position;
    let is_power = lib.power != PowerKind::Normal;
    for index in (0..symbol.fields.len()).rev() {
        let field = &symbol.fields[index];
        if !field.private && !names.contains(field.display_name().as_ref()) {
            continue;
        }
        let lib_field = if field.id.is_mandatory() { lib.field(field.id) } else { lib.field_by_name(&field.display_name()) };
        let Some(lib_field) = lib_field else {
            if !field.id.is_mandatory() && options.remove_extra {
                symbol.fields.remove(index);
            }
            continue;
        };
        let id = field.id;
        symbol.fields[index].private = lib_field.private;
        let reset_text = if lib_field.text.text.is_empty() { options.reset_empty } else { options.reset_text };
        if reset_text && id == FieldId::Reference {
            let prefix = ref_des_prefix(&lib_field.text.text).to_string();
            for instance in instances {
                let number = ref_des_number(&symbol_ref(symbol, instance));
                let reference = if number >= 0 { format!("{prefix}{number}") } else { ref_des_unannotated(&prefix) };
                set_ref(symbol, instance, &reference, current == Some(instance));
            }
        }
        let field = &mut symbol.fields[index];
        if reset_text && id == FieldId::Value {
            if !is_power || options.reset_custom_power {
                field.set_text(&unescape_string(&lib_field.text.text));
            }
        } else if reset_text && id != FieldId::Reference {
            field.set_text(&lib_field.text.text);
        }
        if options.reset_visibility {
            field.text.visible = lib_field.text.visible;
        }
        if options.reset_effects {
            let (visible, pos) = (field.text.visible, field.text.pos);
            set_attributes(field, lib_field);
            field.text.visible = visible;
            field.text.pos = pos;
            field.show_name = lib_field.show_name;
            field.can_autoplace = lib_field.can_autoplace;
        }
        if options.reset_positions {
            field.text.pos = position + lib_field.text.pos;
        }
    }
    for lib_field in lib.ordered_fields() {
        let name = lib_field.display_name();
        if lib_field.id.is_mandatory() || !names.contains(name.as_ref()) || symbol.field_by_name(&name).is_some() {
            continue;
        }
        let mut field = Field::new(FieldId::User, &name, symbol.next_field_ordinal());
        set_attributes(&mut field, lib_field);
        field.text.visible = lib_field.text.visible;
        field.set_text(&lib_field.text.text);
        field.text.pos = position + lib_field.text.pos;
        field.private = lib_field.private;
        symbol.fields.push(field);
    }
}

pub(super) fn append_lib_symbol(commit: &mut Commit, doc: DocId, symbol: &mut Symbol, lib: LibSymbol) -> Result<LibSymbol, CommandError> {
    let name = symbol.sch_symbol_library_name();
    let cache = &commit.design().screen(doc).lib_symbols;
    let Some(found) = cache.get(&name) else {
        commit.set_lib_symbol(doc, &name, Some(lib.clone()))?;
        return Ok(lib);
    };
    if *found == lib {
        return Ok(lib);
    }
    let item_name = &symbol.lib_id.item_name;
    let mut matches: Vec<&String> = cache.keys().filter(|&key| *key == symbol.lib_id.format()).collect();
    matches.extend(cache.keys().filter(|key| key.strip_prefix(&format!("{item_name}_")).is_some_and(|suffix| suffix.parse::<i64>().is_ok())));
    for candidate in matches {
        let existing = &cache[candidate];
        let mut renamed = lib.clone();
        renamed.name = existing.name.clone();
        if *existing == renamed {
            symbol.lib_name = candidate.clone();
            return Ok(existing.clone());
        }
    }
    let mut count = 1;
    while cache.contains_key(&format!("{item_name}_{count}")) {
        count += 1;
    }
    let new_name = format!("{item_name}_{count}");
    let mut entry = lib;
    entry.lib_id = LibId { lib_nickname: String::new(), item_name: new_name.clone() };
    entry.name = new_name.clone();
    let entry = read_back(&new_name, entry)?;
    symbol.lib_name = new_name.clone();
    commit.set_lib_symbol(doc, &new_name, Some(entry.clone()))?;
    Ok(entry)
}

fn clear_alternates(symbol: &mut Symbol, lib: &LibSymbol, instances: &[KiidPath], reset: bool) {
    for instance in instances {
        let unit = symbol.instance(instance).map_or(symbol.unit, |found| found.unit);
        for pin in &mut symbol.pins {
            let lib_pin = pin.lib_pin.and_then(|index| match &lib.items[index] {
                LibItem::Pin(lib_pin) => Some(lib_pin),
                _ => None,
            });
            let pin_unit = lib_pin.map_or(0, |lib_pin| lib_pin.unit);
            if (unit != 0 && pin_unit != 0 && pin_unit != unit) || pin.alt.is_empty() {
                continue;
            }
            if reset || pin.alt == pin.base_name || !lib_pin.is_some_and(|lib_pin| lib_pin.alternates.contains_key(&pin.alt)) {
                pin.alt.clear();
            }
        }
    }
}

fn symbol_update(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let new_lib_id = args.opt_text("new_lib_id").map(|text| parse_lib_id("new_lib_id", text)).transpose()?;
    let change = new_lib_id.is_some();
    let criterion = criterion(args, change)?;
    if let Criterion::Ids(ids) = &criterion {
        for &id in *ids {
            let doc = commit.find(id)?;
            if !matches!(commit.design().sch_item(doc, id), Some(SchItem::Symbol(_))) {
                return Err(CommandError::argument("ids", format!("{id} is not a symbol")));
            }
        }
    }
    let option = |name: &str| args.opt_bool(name).unwrap_or(change);
    let options = Options {
        remove_extra: args.bool("remove_extra"),
        reset_empty: args.bool("reset_empty"),
        reset_text: args.bool("reset_text"),
        reset_visibility: option("reset_visibility"),
        reset_effects: option("reset_effects"),
        reset_positions: option("reset_positions"),
        reset_attributes: option("reset_attributes"),
        reset_alternate_pins: option("reset_alternate_pins"),
        reset_custom_power: args.bool("reset_custom_power"),
    };
    let all_matched = matching_symbols(commit.design(), &criterion, new_lib_id.as_ref());
    let mut messages: Vec<serde_json::Value> = Vec::new();
    if all_matched.is_empty() {
        messages.push(json!({ "severity": "error", "message": "*** No symbols matching criteria found ***" }));
        commit.output(json!({ "messages": messages, "changed": 0 }));
        return Ok(());
    }
    let description = |commit: &Commit, symbol: &Matched| {
        let target = symbol_at(commit.design(), symbol.doc, symbol.id);
        let references: Vec<String> = symbol.instances.iter().map(|instance| symbol_ref(target, instance)).collect();
        let verb = if change { "Change" } else { "Update" };
        let noun = if target.instances.len() == 1 { "symbol" } else { "symbols" };
        format!("{verb} {noun} {} from '{}' to '{}'", references.join(" "), unescape_string(&target.lib_id.format()), unescape_string(&symbol.lib_id.format()))
    };
    let mut matched = Vec::new();
    let mut libs = Vec::new();
    for symbol in all_matched {
        let references: Vec<String> =
            symbol.instances.iter().map(|instance| symbol_ref(symbol_at(commit.design(), symbol.doc, symbol.id), instance)).collect();
        let reason = match cached_lib_symbol(commit, &symbol.lib_id) {
            Ok(lib) if lib.unit_count < symbol_at(commit.design(), symbol.doc, symbol.id).unit => Some("*** new symbol has too few units ***"),
            Ok(lib) => {
                libs.push(lib);
                None
            }
            Err(_) => Some("*** symbol not found ***"),
        };
        match reason {
            Some(reason) => messages.push(json!({ "severity": "error", "message": format!("{}: {reason}", references.join(" ")) })),
            None => matched.push(symbol),
        }
    }
    let descriptions: Vec<String> = matched.iter().map(|symbol| description(commit, symbol)).collect();
    if matched.is_empty() {
        commit.output(json!({ "messages": messages, "changed": 0 }));
        return Ok(());
    }
    let names: BTreeSet<String> = match args.opt_texts("fields") {
        Some(names) => {
            let mut names: BTreeSet<String> = names.iter().cloned().collect();
            if args.bool("user_fields") {
                let mandatory = [FieldId::Footprint, FieldId::Datasheet, FieldId::Description].map(FieldId::canonical_name);
                names.extend(default_fields(commit.design(), &matched, &libs).into_iter().filter(|name| !mandatory.contains(&name.as_str())));
            }
            names
        }
        None => default_fields(commit.design(), &matched, &libs),
    };
    let mut docs: Vec<DocId> = Vec::new();
    for symbol in &matched {
        if !docs.contains(&symbol.doc) {
            docs.push(symbol.doc);
        }
    }
    for doc in docs {
        let ids: Vec<Kiid> = matched.iter().filter(|symbol| symbol.doc == doc).map(|symbol| symbol.id).collect();
        let symbols: Vec<&Symbol> = commit
            .design()
            .screen(doc)
            .items
            .iter()
            .filter_map(|item| match item {
                SchItem::Symbol(symbol) => Some(symbol),
                _ => None,
            })
            .collect();
        let removed: BTreeSet<String> = symbols.iter().filter(|symbol| ids.contains(&symbol.uuid)).map(|symbol| symbol.sch_symbol_library_name()).collect();
        let kept: BTreeSet<String> = symbols.iter().filter(|symbol| !ids.contains(&symbol.uuid)).map(|symbol| symbol.sch_symbol_library_name()).collect();
        for name in removed.difference(&kept) {
            commit.set_lib_symbol(doc, name, None)?;
        }
    }
    for (target, lib) in matched.iter().zip(libs) {
        let current = sheet_paths(commit.design(), target.doc).first().cloned();
        let mut symbol = symbol_at(commit.design(), target.doc, target.id).clone();
        symbol.lib_id = target.lib_id.clone();
        if options.reset_attributes {
            symbol.excluded_from_sim = lib.excluded_from_sim;
            symbol.excluded_from_bom = lib.excluded_from_bom;
            symbol.excluded_from_board = lib.excluded_from_board;
            symbol.excluded_from_pos_files = lib.excluded_from_pos_files;
        }
        update_fields(&mut symbol, &lib, &names, &options, &target.instances, current.as_ref());
        symbol.lib_name.clear();
        let entry = append_lib_symbol(commit, target.doc, &mut symbol, lib)?;
        symbol.update_pins(Some(&entry));
        if options.reset_positions && symbol.fields_autoplaced {
            autoplace_placed_symbol(commit.design(), target.doc, &mut symbol);
        }
        clear_alternates(&mut symbol, &entry, &target.instances, options.reset_alternate_pins);
        commit.modify(target.doc, target.id, |item| *item = Item::Sch(SchItem::Symbol(symbol)))?;
    }
    messages.extend(descriptions.iter().map(|text| json!({ "severity": "action", "message": format!("{text}: OK") })));
    commit.output(json!({ "messages": messages, "changed": matched.len() }));
    Ok(())
}

#[cfg(test)]
mod tests;
