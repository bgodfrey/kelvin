// Port of KiCad 10.0.8 eeschema/tools/sch_find_replace_tool.cpp (nextMatch, ReplaceAndFindNext without its FindNext,
// and ReplaceAll for the current sheet or every screen), EDA_ITEM::Matches and Replace (common/eda_item.cpp) in the plain, whole word, and wildcard modes
// with wxString::Matches, EDA_TEXT::Replace (common/eda_text.cpp), and the Matches and Replace of SCH_FIELD
// (eeschema/sch_field.cpp), SCH_LABEL_BASE (eeschema/sch_label.cpp), SCH_PIN (eeschema/sch_pin.cpp), SCH_SYMBOL
// (eeschema/sch_symbol.cpp), SCH_TEXT, SCH_TEXTBOX, and SCH_SHEET_PIN (eeschema/sch_text.h, sch_textbox.h,
// sch_sheet_pin.h), with net names of labels and pins, without metadata or a selection.

use crate::core::ReadScope;
use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use crate::font::strings::{EscapeContext, escape_string};
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::sch::annotate::{Reference, set_ref, sub_reference, symbol_ref};
use crate::sch::common::{KiidPath, unescape_string};
use crate::sch::connectivity::design::Design as Resolver;
use crate::sch::connectivity::graph::ConnectionGraph;
use crate::sch::connectivity::items::transform_coordinate;
use crate::sch::field::{Field, FieldId};
use crate::sch::lib_symbol::LibItem;
use crate::sch::screen::{Screen, SchItem};
use crate::sch::wires::symbol_pins;

use super::args::{ArgDef, ArgKind, Args, schematic_document_for_commit};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{Design, DocId, Item};
use super::queries::QueryDef;
use super::sch_annotate::update_all_screen_references;
use super::sch_connection::{Node, recalculate};
use super::sch_create::{screen_document, sheet_paths};
use super::sch_netclass_assign::graph_id;
use super::{CommandError, Engine, sch_item};

const MODES: &[&str] = &["plain", "whole_word", "wildcard", "regex"];
const FIND: ArgDef = ArgDef::new("find", ArgKind::Text, "The text to find.").required();
const MODE: ArgDef =
    ArgDef::new("mode", ArgKind::Text, "How the text matches: anywhere, as a whole word, as a wildcard pattern of the whole text with * and ?, or as a regular expression.")
        .values(MODES)
        .default("\"plain\"");
const MATCH_CASE: ArgDef = ArgDef::new("match_case", ArgKind::Bool, "Match upper and lower case exactly.").default("false");
const REPLACE: ArgDef = ArgDef::new("replace", ArgKind::Text, "The text that replaces each found text.").default("\"\"");
const REPLACE_HIDDEN: ArgDef = ArgDef::new("search_all_fields", ArgKind::Bool, "Also replace in hidden fields.").default("false");
const REPLACE_REFERENCES: ArgDef = ArgDef::new("replace_references", ArgKind::Bool, "Also replace in symbol references.").default("false");

pub(super) const SCHEMATIC_FIND: QueryDef = QueryDef {
    name: "schematic.find",
    effects: &[],
    scope: ReadScope::Schematic,
    title: "Find",
    description: "Finds text in the schematic, as KiCad's find dialog does: field texts (a symbol's reference as the \
                  sheet path shows it, with the unit letter as a second try), label, text, text box, and sheet pin \
                  texts, the text items of a symbol's library graphics, and with search_all_pins the names and \
                  numbers of pins. Each sheet path is searched in page order, its items sorted by position. Without \
                  a document, every sheet path is searched; with one, its first sheet path only. A match names the \
                  document, the sheet path, the item, and for a field or pin its name or number.",
    args: &[
        FIND,
        MODE,
        MATCH_CASE,
        ArgDef::new("search_all_fields", ArgKind::Bool, "Also search hidden fields.").default("false"),
        ArgDef::new("search_all_pins", ArgKind::Bool, "Also search pin names and numbers.").default("false"),
        ArgDef::new("search_net_names", ArgKind::Bool, "Also match the net name of each label and pin on its sheet path.").default("false"),
        ArgDef::new("document", ArgKind::Text, "Schematic document whose first sheet path alone is searched. Omitted: every sheet path."),
    ],
    run: schematic_find,
};

pub(super) const SCHEMATIC_REPLACE_ALL: CommandDef = CommandDef {
    name: "schematic.replace_all",
    effects: &[],
    title: "Replace all",
    description: "Replaces text in every match of the find, as KiCad's replace all does: in field texts, label texts \
                  (with the text escaped as a net name), texts, text boxes, and sheet pins. A symbol's reference \
                  changes only with replace_references, on each sheet path. Pins and library graphics do not change. \
                  The sheet file name and intersheet references fields do not change, where KiCad changes the text \
                  of the file name field without loading the file. In wildcard mode, the replacement looks for the \
                  pattern as plain text, as KiCad does.",
    args: &[
        FIND,
        REPLACE,
        MODE,
        MATCH_CASE,
        REPLACE_HIDDEN,
        REPLACE_REFERENCES,
        ArgDef::new("document", ArgKind::Text, "Schematic document to replace in, on its first sheet path only. Omitted: every sheet."),
    ],
    kicad_actions: &["common.Interactive.replaceAll"],
    run: schematic_replace_all,
};

pub(super) const SCHEMATIC_REPLACE: CommandDef = CommandDef {
    name: "schematic.replace",
    effects: &[],
    title: "Replace",
    description: "Replaces text in one match of the find, as KiCad's Replace button (replace and find next) does: the \
                  match that schematic.find returned, named by its document, sheet, item and, for a field, the field \
                  name. When the match still matches, its text changes as with replace_all and the references that \
                  the sheet shows follow. Returns replaced, false when nothing changed. The next match is a new \
                  schematic.find.",
    args: &[
        FIND,
        REPLACE,
        MODE,
        MATCH_CASE,
        REPLACE_HIDDEN,
        REPLACE_REFERENCES,
        ArgDef::new("document", ArgKind::Text, "The schematic document, as summary names it; leave it out when the design has one."),
        ArgDef::new("sheet", ArgKind::Text, "The sheet path of the match, as schematic.find gives it; left out, the first sheet path of the document."),
        ArgDef::new("item", ArgKind::Id, "Match uuid from schematic.find: a label, text, text box or sheet pin, or the symbol, sheet or label that owns a matched field.").required(),
        ArgDef::new("field", ArgKind::Text, "Field name of a field match, as schematic.find returns it in `name`. Omitted: match the item's own text (label, text, text box or sheet pin)."),
    ],
    kicad_actions: &["common.Interactive.replaceAndFindNext"],
    run: schematic_replace,
};

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Plain,
    WholeWord,
    Wildcard,
    Regex,
}

pub(super) struct Search {
    find: String,
    replace: String,
    match_case: bool,
    mode: Mode,
    find_regex: std::cell::OnceCell<Option<regex::Regex>>,
    all_fields: bool,
    all_pins: bool,
    net_names: bool,
    replace_references: bool,
}

impl Search {
    pub(super) fn for_pane(all_fields: bool) -> Search {
        Search { find: String::new(), replace: String::new(), match_case: false, mode: Mode::Plain, find_regex: Default::default(), all_fields, all_pins: false, net_names: false, replace_references: false }
    }

    fn from_args(args: &Args, replacing: bool) -> Result<Search, CommandError> {
        let find = args.text("find").to_string();
        if find.is_empty() {
            return Err(CommandError::bad_argument("find", "the text to find is empty"));
        }
        let mode = match args.text("mode") {
            "whole_word" => Mode::WholeWord,
            "wildcard" => Mode::Wildcard,
            "regex" => Mode::Regex,
            _ => Mode::Plain,
        };
        Ok(Search {
            find,
            replace: if replacing { args.text("replace").to_string() } else { String::new() },
            match_case: args.bool("match_case"),
            mode,
            find_regex: Default::default(),
            all_fields: args.bool("search_all_fields"),
            all_pins: !replacing && args.bool("search_all_pins"),
            net_names: !replacing && args.opt_bool("search_net_names").unwrap_or(false),
            replace_references: replacing && args.bool("replace_references"),
        })
    }

    fn folded(&self, text: &str) -> Vec<char> {
        if self.match_case { text.chars().collect() } else { upper(text) }
    }

    fn matches(&self, text: &str) -> bool {
        let (text, pattern) = (self.folded(text), self.folded(&self.find));
        match self.mode {
            Mode::Plain => find_from(&text, &pattern, 0).is_some(),
            Mode::WholeWord => {
                let mut from = 0;
                while from < text.len() {
                    let Some(at) = find_from(&text, &pattern, from) else { return false };
                    let end = at + pattern.len();
                    if (at == 0 || !is_word_char(text[at - 1])) && (end == text.len() || !is_word_char(text[end])) {
                        return true;
                    }
                    from = at + 1;
                }
                false
            }
            Mode::Wildcard => wildcard_matches(&text, &pattern),
            Mode::Regex => self.find_regex
                .get_or_init(|| regex_of(&pattern.iter().collect::<String>(), self.match_case))
                .as_ref()
                .is_some_and(|regex| regex.is_match(&text.iter().collect::<String>())),
        }
    }

    fn replace_in(&self, text: &mut String, find: &str, replacement: &str) -> bool {
        if self.mode == Mode::Regex {
            let Some(regex) = regex_of(find, self.match_case) else { return false };
            if !regex.is_match(text) {
                return false;
            }
            *text = regex.replace_all(text, |captures: &regex::Captures| expand_replacement(replacement, captures)).into_owned();
            return true;
        }
        let original: Vec<char> = text.chars().collect();
        let (folded, pattern) = (self.folded(text), self.folded(find));
        let mut result = String::new();
        let mut replaced = false;
        let mut at = 0;
        while at < folded.len() {
            let Some(next) = find_from(&folded, &pattern, at) else {
                result.extend(&original[at..]);
                break;
            };
            result.extend(&original[at..next]);
            at = next;
            let end = next + pattern.len();
            let whole = self.mode != Mode::WholeWord
                || ((at == 0 || !is_word_char(folded[at - 1])) && (end == folded.len() || !is_word_char(folded[end])));
            if whole {
                result.push_str(replacement);
                replaced = true;
                at = end;
            } else {
                result.push(original[at]);
                at += 1;
            }
        }
        *text = result;
        replaced
    }
}

fn regex_of(pattern: &str, match_case: bool) -> Option<regex::Regex> {
    regex::RegexBuilder::new(pattern).case_insensitive(!match_case).build().ok()
}

fn expand_replacement(replacement: &str, captures: &regex::Captures) -> String {
    let mut out = String::new();
    let mut chars = replacement.chars();
    while let Some(c) = chars.next() {
        match c {
            '&' => out.push_str(captures.get(0).map_or("", |whole| whole.as_str())),
            '\\' => match chars.next() {
                Some(digit) if digit.is_ascii_digit() => out.push_str(captures.get(digit as usize - '0' as usize).map_or("", |group| group.as_str())),
                Some(other) => out.push(other),
                None => out.push('\\'),
            },
            other => out.push(other),
        }
    }
    out
}

fn upper(text: &str) -> Vec<char> {
    text.chars()
        .map(|c| {
            let mut mapped = c.to_uppercase();
            match (mapped.next(), mapped.next()) {
                (Some(single), None) => single,
                _ => c,
            }
        })
        .collect()
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn find_from(text: &[char], pattern: &[char], from: usize) -> Option<usize> {
    if pattern.len() > text.len() {
        return None;
    }
    (from..=text.len() - pattern.len()).find(|&at| text[at..at + pattern.len()] == *pattern)
}

pub(super) fn text_matches(text: &str, find: &str, match_case: bool, mode: &str) -> bool {
    let mode = match mode {
        "whole_word" => Mode::WholeWord,
        "wildcard" => Mode::Wildcard,
        "regex" => Mode::Regex,
        _ => Mode::Plain,
    };
    Search { find: find.to_string(), replace: String::new(), match_case, mode, find_regex: Default::default(), all_fields: false, all_pins: false, net_names: false, replace_references: false }.matches(text)
}

pub(crate) fn wildcard_matches(text: &[char], pattern: &[char]) -> bool {
    let (mut t, mut p) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while t < text.len() {
        if p < pattern.len() && (pattern[p] == '?' || pattern[p] == text[t]) {
            t += 1;
            p += 1;
        } else if p < pattern.len() && pattern[p] == '*' {
            star = Some((p, t));
            p += 1;
        } else if let Some((star_p, star_t)) = star {
            p = star_p + 1;
            t = star_t + 1;
            star = Some((star_p, star_t + 1));
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|&c| c == '*')
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Candidate {
    Field { owner: Kiid, index: usize },
    Pin { symbol: Kiid, number: String },
    SheetPin { sheet: Kiid, index: usize },
    Item(Kiid),
}

impl Candidate {
    fn owner(&self) -> Option<Kiid> {
        match self {
            Candidate::Field { owner, .. } => Some(*owner),
            Candidate::SheetPin { sheet, .. } => Some(*sheet),
            Candidate::Item(id) => Some(*id),
            Candidate::Pin { .. } => None,
        }
    }
}

fn candidates(items: &[SchItem], design: &Design, doc: DocId) -> Vec<Candidate> {
    let lib_symbols = &design.screen(doc).lib_symbols;
    let mut sorted: Vec<(V2, Kiid, usize, Candidate)> = Vec::new();
    let push = |position: V2, id: Kiid, candidate: Candidate, sorted: &mut Vec<(V2, Kiid, usize, Candidate)>| {
        let order = sorted.len();
        sorted.push((position, id, order, candidate));
    };
    for item in items {
        let owner = item.uuid();
        match item {
            SchItem::Symbol(symbol) => {
                push(symbol.position, owner, Candidate::Item(owner), &mut sorted);
                for (index, field) in symbol.fields.iter().enumerate() {
                    let position = transform_coordinate(&symbol.transform, field.text.pos - symbol.position) + symbol.position;
                    push(position, owner, Candidate::Field { owner, index }, &mut sorted);
                }
                for pin in symbol_pins(symbol, lib_symbols.get(&symbol.sch_symbol_library_name())) {
                    push(pin.position, pin.uuid, Candidate::Pin { symbol: owner, number: pin.number }, &mut sorted);
                }
            }
            SchItem::Sheet(sheet) => {
                push(sheet.position, owner, Candidate::Item(owner), &mut sorted);
                for (index, field) in sheet.fields.iter().enumerate() {
                    push(field.text.pos, owner, Candidate::Field { owner, index }, &mut sorted);
                }
                for (index, pin) in sheet.pins.iter().enumerate() {
                    push(pin.text.pos, pin.uuid, Candidate::SheetPin { sheet: owner, index }, &mut sorted);
                }
            }
            SchItem::Label(label) => {
                push(label.text.pos, owner, Candidate::Item(owner), &mut sorted);
                for (index, field) in label.fields.iter().enumerate() {
                    push(field.text.pos, owner, Candidate::Field { owner, index }, &mut sorted);
                }
            }
            SchItem::Text(text) => push(text.text.pos, owner, Candidate::Item(owner), &mut sorted),
            SchItem::TextBox(text_box) => push(text_box.start, owner, Candidate::Item(owner), &mut sorted),
            _ => {}
        }
    }
    sorted.sort_by(|a, b| (a.0.x, a.0.y, a.1, a.2).cmp(&(b.0.x, b.0.y, b.1, b.2)));
    sorted.into_iter().map(|(_, _, _, candidate)| candidate).collect()
}

fn owner_item<'a>(items: &'a [SchItem], id: Kiid) -> &'a SchItem {
    items.iter().find(|item| item.uuid() == id).expect("a candidate names an item of the screen")
}

fn fields_of(item: &SchItem) -> &[Field] {
    match item {
        SchItem::Symbol(symbol) => &symbol.fields,
        SchItem::Sheet(sheet) => &sheet.fields,
        SchItem::Label(label) => &label.fields,
        _ => &[],
    }
}

pub(super) fn match_texts(design: &Design, doc: DocId, items: &[SchItem], candidate: &Candidate, path: &KiidPath, search: &Search) -> Vec<String> {
    let screen = design.screen(doc);
    match candidate {
        Candidate::Field { owner, index } => {
            let item = owner_item(items, *owner);
            let field = &fields_of(item)[*index];
            if !field.text.visible && !search.all_fields {
                return Vec::new();
            }
            match item {
                SchItem::Symbol(symbol) if field.id == FieldId::Reference => {
                    let reference = symbol_ref(symbol, path);
                    let DocId::Screen(index) = doc else { unreachable!("a schematic document is a screen") };
                    let row = Reference::new(index, symbol, screen.lib_symbols.get(&symbol.sch_symbol_library_name()), path, 0);
                    let mut texts = vec![reference.clone()];
                    if row.unit_count() > 1 {
                        texts.push(reference + &sub_reference(row.lib.as_ref(), row.unit, true, &design.annotation));
                    }
                    texts
                }
                _ => vec![unescape_string(&field.text.text)],
            }
        }
        Candidate::Pin { symbol, number } => {
            let SchItem::Symbol(symbol) = owner_item(items, *symbol) else { return Vec::new() };
            if !search.all_pins {
                return Vec::new();
            }
            let Some(pin) = symbol.pins.iter().find(|pin| &pin.number == number) else { return Vec::new() };
            let name = if pin.alt.is_empty() { pin.base_name.clone() } else { pin.alt.clone() };
            vec![name, number.clone()]
        }
        Candidate::SheetPin { sheet, index } => match owner_item(items, *sheet) {
            SchItem::Sheet(sheet) => vec![sheet.pins[*index].text.text.clone()],
            _ => Vec::new(),
        },
        Candidate::Item(id) => match owner_item(items, *id) {
            SchItem::Label(label) => vec![unescape_string(&label.text.text)],
            SchItem::Text(text) => vec![text.text.text.clone()],
            SchItem::TextBox(text_box) => vec![text_box.text.text.clone()],
            SchItem::Symbol(symbol) => {
                let Some(lib) = screen.lib_symbols.get(&symbol.sch_symbol_library_name()) else { return Vec::new() };
                let mut texts = Vec::new();
                for item in &lib.items {
                    match item {
                        LibItem::Text(text) => texts.push(text.text.text.clone()),
                        LibItem::TextBox(text_box) => texts.push(text_box.text.text.clone()),
                        LibItem::Pin(pin) if search.all_pins => {
                            texts.push(pin.name.clone());
                            texts.push(pin.number.clone());
                        }
                        _ => {}
                    }
                }
                texts
            }
            _ => Vec::new(),
        },
    }
}

fn matches(design: &Design, doc: DocId, items: &[SchItem], candidate: &Candidate, path: &KiidPath, search: &Search) -> Option<String> {
    match_texts(design, doc, items, candidate, path, search).into_iter().find(|text| search.matches(text))
}

fn net_match(graph: &ConnectionGraph, screen_index: usize, screen: &Screen, candidate: &Candidate, sheet: usize, search: &Search) -> Option<String> {
    let items = &screen.items;
    let node = match candidate {
        Candidate::Item(id) => {
            let index = items.iter().position(|item| item.uuid() == *id)?;
            matches!(items[index], SchItem::Label(_)).then_some(Node::Item(index))?
        }
        Candidate::Pin { symbol, number } => {
            let index = items.iter().position(|item| item.uuid() == *symbol)?;
            let SchItem::Symbol(owner) = &items[index] else { return None };
            Node::Pin(index, owner.pins.iter().position(|pin| &pin.number == number)?)
        }
        _ => return None,
    };
    let conn = graph.connection(graph_id(graph, screen, screen_index, node)?, sheet)?;
    let names: BTreeSet<String> = if graph.conns.is_bus(conn) {
        graph.conns.members(conn).into_iter().map(|member| graph.conns.name(member, false).to_string()).collect()
    } else {
        BTreeSet::from([graph.conns.name(conn, false).to_string()])
    };
    names.into_iter().find(|name| search.matches(name))
}

fn schematic_find(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let design = engine.design();
    let search = Search::from_args(args, false)?;
    let resolver = search.net_names.then(|| Resolver::new(design.schematic(), Vec::new(), design.text_vars.clone()));
    let graph = resolver.as_ref().map(|resolver| recalculate(design, resolver));
    let only = args.opt_text("document").map(|name| screen_document(design, name)).transpose()?;
    let mut found = Vec::new();
    for (sheet_index, sheet) in design.schematic().hierarchy.iter().enumerate() {
        let doc = DocId::Screen(sheet.screen);
        if only.is_some_and(|only| only != doc || sheet_paths(design, only).first() != Some(&sheet.path)) {
            continue;
        }
        let items = &design.screen(doc).items;
        for candidate in candidates(items, design, doc) {
            let text = matches(design, doc, items, &candidate, &sheet.path, &search)
                .or_else(|| graph.as_ref().and_then(|graph| net_match(graph, sheet.screen, design.screen(doc), &candidate, sheet_index, &search)));
            let Some(text) = text else { continue };
            let (item, kind, name) = match &candidate {
                Candidate::Field { owner, index } => (*owner, "field", Some(fields_of(owner_item(items, *owner))[*index].display_name())),
                Candidate::Pin { symbol, number } => (*symbol, "pin", Some(number.as_str().into())),
                Candidate::SheetPin { sheet, index } => match owner_item(items, *sheet) {
                    SchItem::Sheet(owner) => (owner.pins[*index].uuid, "sheet_pin", None),
                    _ => unreachable!("a sheet pin candidate names a sheet"),
                },
                Candidate::Item(id) => (*id, sch_item::kind(owner_item(items, *id)), None),
            };
            found.push(json!({
                "document": design.name(doc),
                "sheet": sheet.path.as_string(),
                "item": item.to_string(),
                "kind": kind,
                "name": name,
                "text": text,
            }));
        }
    }
    Ok(json!({ "matches": found }))
}

fn schematic_replace_all(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let search = Search::from_args(args, true)?;
    let design = commit.design();
    let only = args.opt_text("document").map(|name| screen_document(design, name)).transpose()?;
    let mut screens: Vec<(DocId, Vec<KiidPath>)> = Vec::new();
    match only {
        Some(doc) => screens.push((doc, sheet_paths(design, doc).into_iter().take(1).collect())),
        None => {
            for sheet in &design.schematic().hierarchy {
                let doc = DocId::Screen(sheet.screen);
                match screens.iter_mut().find(|(existing, _)| *existing == doc) {
                    Some((_, paths)) => paths.push(sheet.path.clone()),
                    None => screens.push((doc, vec![sheet.path.clone()])),
                }
            }
        }
    }
    let mut changed: BTreeMap<(usize, Kiid), SchItem> = BTreeMap::new();
    for (doc, paths) in &screens {
        let DocId::Screen(screen) = *doc else { unreachable!("a schematic document is a screen") };
        let current = sheet_paths(design, *doc).first().cloned();
        let items = design.screen(*doc).items.clone();
        let list = candidates(&items, design, *doc);
        for (index, path) in paths.iter().enumerate() {
            for candidate in &list {
                if matches(design, *doc, &items, candidate, path, &search).is_none() {
                    continue;
                }
                let Some(owner) = candidate.owner() else { continue };
                let item = changed.entry((screen, owner)).or_insert_with(|| owner_item(&items, owner).clone());
                let is_reference = matches!(candidate, Candidate::Field { owner: _, index: field } if fields_of(item)[*field].id == FieldId::Reference);
                if index == 0 || is_reference {
                    replace(&search, item, candidate, path, current.as_ref() == Some(path));
                }
            }
        }
    }
    for ((screen, id), item) in changed {
        let doc = DocId::Screen(screen);
        let unchanged = commit.design().screen(doc).items.iter().any(|existing| *existing == item);
        if !unchanged {
            commit.modify(doc, id, |slot| *slot = Item::Sch(item))?;
        }
    }
    Ok(())
}

fn schematic_replace(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let search = Search::from_args(args, true)?;
    let doc = schematic_document_for_commit(commit, args)?;
    let design = commit.design();
    let DocId::Screen(screen) = doc else { unreachable!("a schematic document is a screen") };
    let mut paths = design.schematic().hierarchy.iter().filter(|sheet| sheet.screen == screen);
    let sheet = match args.opt_text("sheet") {
        Some(text) => paths.find(|sheet| sheet.path.as_string() == text),
        None => paths.next(),
    }
    .cloned()
    .ok_or_else(|| CommandError::bad_argument("sheet", "no sheet path of the document has that path"))?;
    let items = &design.screen(doc).items;
    let candidate = selected_match(items, args.id("item"), args.opt_text("field"))?;
    let mut replaced = false;
    if let (Some(owner), Some(_)) = (candidate.owner(), matches(design, doc, items, &candidate, &sheet.path, &search)) {
        let original = owner_item(items, owner);
        let mut item = original.clone();
        replace(&search, &mut item, &candidate, &sheet.path, true);
        replaced = item != *original;
        if replaced {
            commit.modify(doc, owner, |slot| *slot = Item::Sch(item))?;
            update_all_screen_references(commit, &sheet)?;
        }
    }
    commit.output(json!({ "replaced": replaced }));
    Ok(())
}

fn selected_match(items: &[SchItem], id: Kiid, field: Option<&str>) -> Result<Candidate, CommandError> {
    if let Some(item) = items.iter().find(|item| item.uuid() == id) {
        return match field {
            Some(name) => fields_of(item)
                .iter()
                .position(|field| field.display_name() == name)
                .map(|index| Candidate::Field { owner: id, index })
                .ok_or_else(|| CommandError::argument("field", format!("item {id} has no field {name:?}"))),
            None => Ok(Candidate::Item(id)),
        };
    }
    items
        .iter()
        .find_map(|item| match item {
            SchItem::Sheet(sheet) => {
                sheet.pins.iter().position(|pin| pin.uuid == id).map(|index| Candidate::SheetPin { sheet: sheet.uuid, index })
            }
            _ => None,
        })
        .ok_or(CommandError::UnknownItem(id))
}

fn replace(search: &Search, item: &mut SchItem, candidate: &Candidate, path: &KiidPath, current: bool) {
    match (candidate, item) {
        (Candidate::Field { index, .. }, SchItem::Symbol(symbol)) if symbol.fields[*index].id == FieldId::Reference => {
            if !search.replace_references {
                return;
            }
            let mut text = symbol_ref(symbol, path);
            if search.replace_in(&mut text, &search.find, &search.replace) {
                set_ref(symbol, path, &text, current);
            }
        }
        (Candidate::Field { index, .. }, item) => {
            let fields = match item {
                SchItem::Symbol(symbol) => &mut symbol.fields,
                SchItem::Sheet(sheet) => &mut sheet.fields,
                SchItem::Label(label) => &mut label.fields,
                _ => return,
            };
            let field = &mut fields[*index];
            if matches!(field.id, FieldId::SheetFilename | FieldId::IntersheetRefs) {
                return;
            }
            search.replace_in(&mut field.text.text, &search.find, &search.replace);
        }
        (Candidate::SheetPin { index, .. }, SchItem::Sheet(sheet)) => {
            search.replace_in(&mut sheet.pins[*index].text.text, &search.find, &search.replace);
        }
        (Candidate::Item(_), SchItem::Label(label)) => {
            let find = escape_string(&search.find, EscapeContext::NetName);
            let replacement = escape_string(&search.replace, EscapeContext::NetName);
            search.replace_in(&mut label.text.text, &find, &replacement);
        }
        (Candidate::Item(_), SchItem::Text(text)) => {
            search.replace_in(&mut text.text.text, &search.find, &search.replace);
        }
        (Candidate::Item(_), SchItem::TextBox(text_box)) => {
            search.replace_in(&mut text_box.text.text, &search.find, &search.replace);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests;
