// Port of KiCad 10.0.8 eeschema/annotate.cpp (AnnotateSymbols with its REPORTER messages, mapExistingAnnotation,
// DeleteAnnotation, CheckAnnotate), the annotation of a placed symbol in SCH_DRAWING_TOOLS::PlaceSymbol
// (eeschema/tools/sch_drawing_tools.cpp), SCH_SHEET_PATH::UpdateAllScreenReferences (eeschema/sch_sheet_path.cpp) for
// symbols, and SCH_EDITOR_CONTROL::IncrementAnnotations (eeschema/tools/sch_editor_control.cpp).

use crate::core::ReadScope;
use std::collections::HashMap;

use serde_json::{Value, json};

use crate::kiid::Kiid;
use crate::sch::annotate::{
    self, AnnotateAlgo, AnnotateOrder, AnnotateScope, AnnotationError, AnnotationSettings, MultiUnitMap, Reference, SymbolFilter,
    page_number_as_int, sub_reference, symbol_ref,
};
use crate::sch::common::KiidPath;
use crate::sch::connectivity::design::Design as TextResolver;
use crate::sch::field::FieldId;
use crate::sch::hierarchy::{Schematic, SheetPath};
use crate::sch::refdes_tracker::RefDesTracker;
use crate::sch::screen::SchItem;
use crate::sch::symbol::Symbol;
use crate::sch::LibSymbol;

use super::sch_item::placed_symbol;
use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{Design, DocId, Item};
use super::queries::QueryDef;
use super::sch_create::screen_document;
use super::{CommandError, Engine};

const SCOPE: ArgDef = ArgDef::new(
    "scope",
    ArgKind::Text,
    "all: the whole schematic. sheet: the sheet that document and page name. selection: the symbols that ids names, \
     with the sheets it names when recursive.",
)
.values(&["all", "sheet", "selection"])
.default("\"all\"");
const DOCUMENT: ArgDef = ArgDef::new("document", ArgKind::Text, "The schematic document of the sheet, as summary names it; required for the sheet and selection scopes. Omitted with scope all: the first sheet of the hierarchy.");
const PAGE: ArgDef = ArgDef::new(
    "page",
    ArgKind::Text,
    "The sheet when the document's file is used by several sheets: its page number, or its sheet path (/uuid/uuid); left out, the first page of the document.",
);
const IDS: ArgDef = ArgDef::new("ids", ArgKind::Ids, "Uuids of symbols, groups and sheets in the document; read by the selection scope. Omitted: nothing is selected.");
const RECURSIVE: ArgDef = ArgDef::new("recursive", ArgKind::Bool, "Include the sheets below the sheet or the selected sheets.").default("true");

pub(super) const ANNOTATE: CommandDef = CommandDef {
    name: "schematic.annotate",
    effects: &[],
    title: "Annotate",
    description: "Gives reference designators to the symbols in a scope, as KiCad's Annotate Schematic dialog does. \
                  Symbols keep an existing reference unless reset is true. The order, the numbering method and the first \
                  number default to the project's annotation settings. Returns the dialog's messages: one for each \
                  reference that changes, then the annotation errors left in the scope, or \"Annotation complete.\"; \
                  and changed, the number of symbols whose reference or unit changed. As in KiCad, the change \
                  records every symbol in the scope, also one that keeps its reference.",
    args: &[
        SCOPE,
        DOCUMENT,
        PAGE,
        IDS,
        RECURSIVE,
        ArgDef::new("order", ArgKind::Text, "Numbering order: x numbers by X position (left to right), y by Y position (top to bottom). Omitted: the project's annotation sort order.").values(&["x", "y"]),
        ArgDef::new(
            "method",
            ArgKind::Text,
            "incremental: the first free number. sheet_x100 and sheet_x1000: start at the page number times 100 or 1000. Omitted: the project's annotation numbering method.",
        )
        .values(&["incremental", "sheet_x100", "sheet_x1000"]),
        ArgDef::new("start_number", ArgKind::Integer, "Numbers start above this value, 0 to 999999, with the incremental method. Omitted: the project's annotation start number."),
        ArgDef::new("reset", ArgKind::Bool, "Renumber symbols that already have a reference.").default("false"),
        ArgDef::new("regroup_units", ArgKind::Bool, "With reset, let the units of multi-unit symbols form new packages.").default("false"),
    ],
    kicad_actions: &["eeschema.EditorControl.annotate"],
    run: annotate_command,
};

pub(super) const ANNOTATION_CLEAR: CommandDef = CommandDef {
    name: "annotation.clear",
    effects: &[],
    title: "Clear annotation",
    description: "Makes the references in a scope unannotated (R5 becomes R?), as the Clear Annotation button of KiCad's \
                  Annotate Schematic dialog does. The selection scope takes the selected symbols and sheets, not the \
                  symbols of a selected group. Returns the dialog's messages, one for each symbol that it clears, and \
                  changed, the number of symbols whose reference changed. As in KiCad, the change records every \
                  symbol in the scope.",
    args: &[SCOPE, DOCUMENT, PAGE, IDS, RECURSIVE],
    kicad_actions: &[],
    run: annotation_clear,
};

pub(super) const ANNOTATION_INCREMENT: CommandDef = CommandDef {
    name: "annotation.increment",
    effects: &[],
    title: "Increment annotations",
    description: "Adds an increment to the number of each reference that has the prefix of the first reference and a \
                  number at or above its number, as KiCad's Increment Annotations dialog does: on the sheet of the \
                  document, or on every sheet. An unannotated reference counts as number 0. Returns changed, the \
                  number of symbols whose reference changed.",
    args: &[
        ArgDef::new("first", ArgKind::Text, "The first reference to change, such as R5; its prefix and its number.").required(),
        ArgDef::new("increment", ArgKind::Integer, "The number to add, from 1 to 64.").default("1"),
        ArgDef::new("all_sheets", ArgKind::Bool, "Every sheet, instead of the sheet of the document.").default("false"),
        ArgDef::new("document", ArgKind::Text, "The schematic document of the sheet, as summary names it. Required unless all_sheets is true; it may be omitted with all_sheets."),
        PAGE,
    ],
    kicad_actions: &["eeschema.EditorControl.incrementAnnotations"],
    run: annotation_increment,
};

pub(super) const ANNOTATION_CHECK: QueryDef = QueryDef {
    name: "annotation.check",
    effects: &[],
    scope: ReadScope::Schematic,
    title: "Check annotation",
    description: "The annotation errors of the whole schematic that ERC and netlisting report: unannotated symbols, \
                  units beyond the symbol's unit count, duplicate references, and units of one reference with different \
                  values.",
    args: &[],
    run: annotation_check,
};

fn annotation_increment(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let first = args.text("first");
    if first.is_empty() {
        return Err(CommandError::argument("first", "the first reference is empty".to_string()));
    }
    let increment = i32::try_from(args.int("increment"))
        .ok()
        .filter(|increment| (1..=64).contains(increment))
        .ok_or_else(|| CommandError::argument("increment", "the increment is 1 to 64".to_string()))?;
    let all_sheets = args.bool("all_sheets");
    let design = commit.design();
    let before = symbol_references(design);
    let current = current_sheet(design, args, if all_sheets { AnnotateScope::All } else { AnnotateScope::CurrentSheet })?;
    let mut start = Reference { reference: first.to_string(), ..Reference::default() };
    if !start.is_split_needed() {
        return Err(CommandError::argument("first", format!("{first} ends in neither a number nor ?")));
    }
    start.split();
    let start_number = annotate::atoi(start.ref_number().as_bytes());
    let schematic = design.schematic();
    let mut references: Vec<Reference> = Vec::new();
    let sheets = if all_sheets { schematic.hierarchy.clone() } else { vec![current.clone()] };
    for sheet in &sheets {
        annotate::sheet_symbols(&mut references, schematic, sheet, SymbolFilter::All, false);
    }
    annotate::split_references(&mut references);
    let mut changes: Vec<(usize, Kiid, KiidPath, String)> = Vec::new();
    for reference in &references {
        if reference.reference != start.reference {
            continue;
        }
        let number = annotate::atoi(reference.ref_number().as_bytes());
        if number >= start_number {
            changes.push((reference.screen, reference.symbol, reference.sheet_path.clone(), format!("{}{}", reference.reference, number + increment)));
        }
    }
    for (screen, id, path, text) in changes {
        let is_current = path == current.path;
        modify_symbol(commit, screen, id, |symbol| annotate::set_ref(symbol, &path, &text, is_current))?;
    }
    let changed = changed_symbols(commit.design(), &before);
    commit.output(json!({ "changed": changed }));
    Ok(())
}

fn contained_within(path: &KiidPath, base: &KiidPath) -> bool {
    path.0.starts_with(&base.0)
}

fn current_sheet(design: &Design, args: &Args, scope: AnnotateScope) -> Result<SheetPath, CommandError> {
    let schematic = design.schematic();
    let Some(name) = args.opt_text("document") else {
        if scope != AnnotateScope::All {
            return Err(CommandError::argument("document", "the sheet and selection scopes need a document".to_string()));
        }
        return schematic.hierarchy.first().cloned().ok_or_else(|| CommandError::Refused("the schematic has no sheets".to_string()));
    };
    super::sch_clipboard::current_sheet(design, screen_document(design, name)?, args.opt_text("page"))
}

fn sub_sheets(schematic: &Schematic, current: &SheetPath, only: Option<&[Kiid]>) -> Vec<SheetPath> {
    let mut sheets: Vec<&crate::sch::sheet::Sheet> = schematic.screens[current.screen]
        .screen
        .sheets()
        .filter(|sheet| only.is_none_or(|ids| ids.contains(&sheet.uuid)))
        .collect();
    crate::sch::std_sort::sort_by(&mut sheets, |a, b| {
        if a.position.x == b.position.x {
            if a.position.y == b.position.y { a.uuid < b.uuid } else { a.position.y < b.position.y }
        } else {
            a.position.x < b.position.x
        }
    });
    let mut out = Vec::new();
    for sheet in sheets {
        let mut base = current.path.clone();
        base.0.push(sheet.uuid);
        out.extend(schematic.hierarchy.iter().filter(|path| contained_within(&path.path, &base)).cloned());
    }
    out
}

fn selection(design: &Design, current: &SheetPath, args: &Args) -> Result<(Vec<Kiid>, Vec<Kiid>), CommandError> {
    let screen = &design.schematic().screens[current.screen].screen;
    let mut symbols = Vec::new();
    let mut sheets = Vec::new();
    let mut pending: Vec<Kiid> = args.opt_ids("ids").map(<[Kiid]>::to_vec).unwrap_or_default();
    while let Some(id) = pending.pop() {
        match screen.items.iter().find(|item| item.uuid() == id) {
            Some(SchItem::Symbol(_)) if !symbols.contains(&id) => symbols.push(id),
            Some(SchItem::Sheet(_)) if !sheets.contains(&id) => sheets.push(id),
            Some(SchItem::Group(group)) => pending.extend(group.members.iter().copied()),
            Some(_) => {}
            None => return Err(CommandError::argument("ids", format!("item {id} is not in the document"))),
        }
    }
    Ok((symbols, sheets))
}

fn symbol_on<'a>(schematic: &'a Schematic, screen: usize, id: Kiid) -> Option<&'a Symbol> {
    placed_symbol(&schematic.screens[screen].screen, id)
}

pub(super) fn all_references(schematic: &Schematic) -> Vec<Reference> {
    let mut list = Vec::new();
    for path in &schematic.hierarchy {
        annotate::sheet_symbols(&mut list, schematic, path, SymbolFilter::All, false);
    }
    list
}

fn parse_order(design: &Design, args: &Args) -> AnnotateOrder {
    match args.opt_text("order") {
        Some("x") => AnnotateOrder::XPosition,
        Some("y") => AnnotateOrder::YPosition,
        _ => design.annotation.sort_order,
    }
}

fn parse_method(design: &Design, args: &Args) -> AnnotateAlgo {
    match args.opt_text("method") {
        Some("incremental") => AnnotateAlgo::IncrementalByRef,
        Some("sheet_x100") => AnnotateAlgo::SheetNumberX100,
        Some("sheet_x1000") => AnnotateAlgo::SheetNumberX1000,
        _ => design.annotation.method,
    }
}

fn parse_scope(args: &Args) -> AnnotateScope {
    match args.text("scope") {
        "sheet" => AnnotateScope::CurrentSheet,
        "selection" => AnnotateScope::Selection,
        _ => AnnotateScope::All,
    }
}

fn annotate_command(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let before = symbol_references(commit.design());
    let messages = annotate_filtered(commit, args, SymbolFilter::NonPower)?;
    let changed = changed_symbols(commit.design(), &before);
    commit.output(json!({ "messages": messages, "changed": changed }));
    Ok(())
}

pub(super) fn annotate_filtered(commit: &mut Commit, args: &Args, filter: SymbolFilter) -> Result<Vec<Value>, CommandError> {
    let design = commit.design();
    let scope = parse_scope(args);
    let current = current_sheet(design, args, scope)?;
    let (selected_symbols, selected_sheets) = selection(design, &current, args)?;
    let start_number = match args.opt_int("start_number") {
        Some(number) => i32::try_from(number)
            .ok()
            .filter(|number| (0..=999_999).contains(number))
            .ok_or_else(|| CommandError::argument("start_number", "the start number is 0 to 999999".to_string()))?,
        None => design.annotation.start_number,
    };
    let options = AnnotateOptions {
        scope,
        order: parse_order(design, args),
        method: parse_method(design, args),
        start_number,
        recursive: args.bool("recursive"),
        reset: args.bool("reset"),
        regroup: args.bool("regroup_units"),
        filter,
    };
    annotate_symbols(commit, &current, &selected_symbols, &selected_sheets, options)
}

pub(super) struct AnnotateOptions {
    pub(super) scope: AnnotateScope,
    pub(super) order: AnnotateOrder,
    pub(super) method: AnnotateAlgo,
    pub(super) start_number: i32,
    pub(super) recursive: bool,
    pub(super) reset: bool,
    pub(super) regroup: bool,
    pub(super) filter: SymbolFilter,
}

pub(super) fn annotate_symbols(
    commit: &mut Commit,
    current: &SheetPath,
    selected_symbols: &[Kiid],
    selected_sheets: &[Kiid],
    options: AnnotateOptions,
) -> Result<Vec<Value>, CommandError> {
    let design = commit.design();
    let AnnotateOptions { scope, order, method, start_number, recursive, reset, regroup, filter } = options;
    let current = current.clone();
    let schematic = design.schematic();
    let settings = design.annotation;
    let selected_paths = sub_sheets(schematic, &current, Some(selected_sheets));
    let subs = sub_sheets(schematic, &current, None);

    let mut locked = MultiUnitMap::new();
    if !regroup {
        match scope {
            AnnotateScope::All => {
                for path in &schematic.hierarchy {
                    annotate::sheet_multi_unit_symbols(&mut locked, schematic, path, SymbolFilter::All);
                }
            }
            AnnotateScope::CurrentSheet => {
                annotate::sheet_multi_unit_symbols(&mut locked, schematic, &current, SymbolFilter::All);
                if recursive {
                    for path in &subs {
                        annotate::sheet_multi_unit_symbols(&mut locked, schematic, path, SymbolFilter::All);
                    }
                }
            }
            AnnotateScope::Selection => {
                for &id in selected_symbols {
                    let symbol = symbol_on(schematic, current.screen, id).expect("selection holds symbols of the screen");
                    annotate::append_multi_unit_symbol(&mut locked, schematic, &current, symbol, filter);
                }
                if recursive {
                    for path in &selected_paths {
                        annotate::sheet_multi_unit_symbols(&mut locked, schematic, path, filter);
                    }
                }
            }
        }
        if reset {
            locked.retain(|_, list| {
                let mut seen = std::collections::BTreeSet::new();
                list.iter().all(|reference| seen.insert(reference.unit))
            });
        }
    }
    let previous = existing_annotation(schematic, &settings);

    let mut references = Vec::new();
    match scope {
        AnnotateScope::All => references = all_references(schematic),
        AnnotateScope::CurrentSheet => {
            annotate::sheet_symbols(&mut references, schematic, &current, SymbolFilter::All, false);
            if recursive {
                for path in subs.iter().filter(|path| contained_within(&path.path, &current.path)) {
                    annotate::sheet_symbols(&mut references, schematic, path, SymbolFilter::NonPower, true);
                }
            }
        }
        AnnotateScope::Selection => {
            for &id in selected_symbols {
                let symbol = symbol_on(schematic, current.screen, id).expect("selection holds symbols of the screen");
                annotate::append_symbol(&mut references, schematic, &current, symbol, filter, true);
            }
            if recursive {
                for path in selected_paths.iter().filter(|path| contained_within(&path.path, &current.path)) {
                    annotate::sheet_symbols(&mut references, schematic, path, filter, true);
                }
            }
        }
    }
    if reset {
        annotate::remove_annotation(&mut references);
    }
    let additional: Vec<Reference> = if scope == AnnotateScope::All {
        Vec::new()
    } else {
        all_references(schematic).into_iter().filter(|candidate| !references.iter().any(|r| r.is_same_instance(candidate))).collect()
    };
    annotate::split_references(&mut references);
    let mut tracker = design.refdes_tracker.clone();
    annotate::annotate_by_options(&mut references, order, method, start_number, &locked, &additional, false, &mut tracker);
    commit.set_refdes_tracker(tracker);
    let mut changes: Vec<(Reference, Option<String>, String)> = Vec::new();
    for reference in &mut references {
        reference.annotate();
        let is_current = reference.sheet_path == current.path;
        let applied = reference.clone();
        modify_symbol(commit, reference.screen, reference.symbol, |symbol| applied.apply(symbol, is_current))?;
        let new_ref = with_unit(reference, &settings);
        let prev_ref = previous.get(&(reference.sheet_path.clone(), reference.symbol)).cloned();
        if prev_ref.as_ref() != Some(&new_ref) {
            changes.push((reference.clone(), prev_ref, new_ref));
        }
    }
    update_all_screen_references(commit, &current)?;

    let design = commit.design();
    let schematic = design.schematic();
    let texts = TextResolver::new(schematic, Vec::new(), design.text_vars.clone());
    let mut messages = Vec::new();
    for (reference, prev_ref, new_ref) in changes {
        let symbol = symbol_on(schematic, reference.screen, reference.symbol).expect("an annotated symbol stays on its screen");
        let (value, unit) = described(design, &texts, reference.screen, symbol, &reference.sheet_path, reference.unit);
        let message = match (prev_ref, unit) {
            (Some(prev_ref), Some(unit)) => format!("Updated {value} (unit {unit}) from {prev_ref} to {new_ref}."),
            (Some(prev_ref), None) => format!("Updated {value} from {prev_ref} to {new_ref}."),
            (None, Some(unit)) => format!("Annotated {value} (unit {unit}) as {new_ref}."),
            (None, None) => format!("Annotated {value} as {new_ref}."),
        };
        messages.push(report("action", message));
    }
    let errors = check_annotate(design, &current, scope, recursive, filter, selected_symbols, selected_sheets);
    messages.extend(errors.iter().map(|error| report("error", error.message.trim_end().to_string())));
    if errors.is_empty() {
        messages.push(report("action", "Annotation complete.".to_string()));
    }
    Ok(messages)
}

fn report(severity: &str, message: String) -> Value {
    json!({ "severity": severity, "message": message })
}

fn modify_symbol(commit: &mut Commit, screen: usize, id: Kiid, change: impl FnOnce(&mut Symbol)) -> Result<(), CommandError> {
    commit.modify_changed(DocId::Screen(screen), id, |item| {
        if let Item::Sch(SchItem::Symbol(symbol)) = item {
            change(symbol);
        }
    })
}

fn symbol_references(design: &Design) -> Vec<((usize, Kiid), SymbolReferences)> {
    let schematic = design.schematic();
    let mut list = Vec::new();
    for (screen, loaded) in schematic.screens.iter().enumerate() {
        for item in &loaded.screen.items {
            if let SchItem::Symbol(symbol) = item {
                list.push(((screen, symbol.uuid), SymbolReferences::of(symbol)));
            }
        }
    }
    list
}

#[derive(PartialEq)]
struct SymbolReferences {
    shown: Option<String>,
    unit: i32,
    instances: Vec<(KiidPath, String, i32)>,
}

impl SymbolReferences {
    fn of(symbol: &Symbol) -> SymbolReferences {
        SymbolReferences {
            shown: symbol.fields.iter().find(|field| field.id == FieldId::Reference).map(|field| field.text.text.clone()),
            unit: symbol.unit,
            instances: symbol.instances.iter().map(|instance| (instance.path.clone(), instance.reference.clone(), instance.unit)).collect(),
        }
    }
}

fn changed_symbols(design: &Design, before: &[((usize, Kiid), SymbolReferences)]) -> usize {
    let schematic = design.schematic();
    before
        .iter()
        .filter(|((screen, id), old)| symbol_on(schematic, *screen, *id).is_some_and(|symbol| SymbolReferences::of(symbol) != *old))
        .count()
}

fn with_unit(reference: &Reference, settings: &AnnotationSettings) -> String {
    let mut text = reference.reference.clone();
    if reference.unit_count() > 1 {
        text.push_str(&sub_reference(reference.lib.as_ref(), reference.unit, true, settings));
    }
    text
}

fn existing_annotation(schematic: &Schematic, settings: &AnnotationSettings) -> HashMap<(KiidPath, Kiid), String> {
    let mut map = HashMap::new();
    for reference in all_references(schematic) {
        let symbol = symbol_on(schematic, reference.screen, reference.symbol).expect("a reference names a symbol of its screen");
        if is_annotated(symbol, &reference.sheet_path) {
            map.insert((reference.sheet_path.clone(), reference.symbol), with_unit(&reference, settings));
        }
    }
    map
}

fn described(design: &Design, texts: &TextResolver, screen: usize, symbol: &Symbol, path: &KiidPath, unit: i32) -> (String, Option<String>) {
    let schematic = design.schematic();
    let lib = design.screen(DocId::Screen(screen)).lib_symbols.get(&symbol.sch_symbol_library_name());
    let row = Reference::new(screen, symbol, lib, path, 0);
    let field = symbol.fields.iter().find(|field| field.id == FieldId::Value);
    let value = match (field, schematic.hierarchy.iter().position(|sheet| sheet.path == *path)) {
        (Some(field), Some(sheet)) => texts.symbol_field_text(screen, symbol, field, sheet),
        (field, _) => field.map_or(String::new(), |field| field.text.text.clone()),
    };
    let unit = (row.unit_count() > 1).then(|| sub_reference(row.lib.as_ref(), unit, false, &design.annotation));
    (value, unit)
}

fn check_annotate(
    design: &Design,
    current: &SheetPath,
    scope: AnnotateScope,
    recursive: bool,
    filter: SymbolFilter,
    selected_symbols: &[Kiid],
    selected_sheets: &[Kiid],
) -> Vec<AnnotationError> {
    let schematic = design.schematic();
    let mut references = Vec::new();
    match scope {
        AnnotateScope::All => references = all_references(schematic),
        AnnotateScope::CurrentSheet => {
            annotate::sheet_symbols(&mut references, schematic, current, SymbolFilter::NonPower, false);
            if recursive {
                for path in sub_sheets(schematic, current, None) {
                    annotate::sheet_symbols(&mut references, schematic, &path, SymbolFilter::NonPower, false);
                }
            }
        }
        AnnotateScope::Selection => {
            for &id in selected_symbols {
                let symbol = symbol_on(schematic, current.screen, id).expect("selection holds symbols of the screen");
                annotate::append_symbol(&mut references, schematic, current, symbol, filter, true);
            }
            if recursive {
                for path in sub_sheets(schematic, current, Some(selected_sheets)) {
                    annotate::sheet_symbols(&mut references, schematic, &path, filter, false);
                }
            }
        }
    }
    if references.is_empty() {
        return Vec::new();
    }
    annotate::check_annotation(&mut references, &design.annotation)
}

fn is_annotated(symbol: &Symbol, path: &KiidPath) -> bool {
    symbol.instance(path).is_some_and(|instance| !instance.reference.ends_with('?'))
}

fn annotation_clear(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let design = commit.design();
    let scope = parse_scope(args);
    let current = current_sheet(design, args, scope)?;
    let (symbols, sheets) = selection(design, &current, args)?;
    let recursive = args.bool("recursive");
    let schematic = design.schematic();
    let mut targets: Vec<(usize, Kiid, KiidPath)> = Vec::new();
    let whole_sheet = |targets: &mut Vec<(usize, Kiid, KiidPath)>, path: &SheetPath| {
        for item in &schematic.screens[path.screen].screen.items {
            if let SchItem::Symbol(symbol) = item {
                targets.push((path.screen, symbol.uuid, path.path.clone()));
            }
        }
    };
    match scope {
        AnnotateScope::All => schematic.hierarchy.iter().for_each(|path| whole_sheet(&mut targets, path)),
        AnnotateScope::CurrentSheet => {
            whole_sheet(&mut targets, &current);
            if recursive {
                sub_sheets(schematic, &current, None).iter().for_each(|path| whole_sheet(&mut targets, path));
            }
        }
        AnnotateScope::Selection => {
            let mut selected_sheets = Vec::new();
            for &id in args.opt_ids("ids").unwrap_or_default() {
                if symbols.contains(&id) {
                    targets.push((current.screen, id, current.path.clone()));
                } else if recursive && sheets.contains(&id) {
                    selected_sheets.extend(sub_sheets(schematic, &current, Some(&[id])));
                }
            }
            selected_sheets.iter().for_each(|path| whole_sheet(&mut targets, path));
        }
    }
    let before = symbol_references(design);
    let texts = TextResolver::new(schematic, Vec::new(), design.text_vars.clone());
    let mut messages = Vec::new();
    let mut visited = Vec::new();
    for (screen, id, path) in targets {
        let symbol = symbol_on(schematic, screen, id).expect("a target is a symbol of its screen");
        let annotated = is_annotated(symbol, &path);
        if annotated {
            let message = match described(design, &texts, screen, symbol, &path, symbol.unit) {
                (value, Some(unit)) => format!("Cleared annotation for {value} (unit {unit})."),
                (value, None) => format!("Cleared annotation for {value}."),
            };
            messages.push(report("action", message));
        }
        visited.push((screen, id, path, annotated));
    }
    for (screen, id, path, annotated) in visited {
        modify_symbol(commit, screen, id, |symbol| {
            if annotated {
                annotate::clear_annotation(symbol, Some(&path), false);
            }
        })?;
    }
    update_all_screen_references(commit, &current)?;
    let changed = changed_symbols(commit.design(), &before);
    commit.output(json!({ "messages": messages, "changed": changed }));
    Ok(())
}

pub(super) fn update_all_screen_references(commit: &mut Commit, current: &SheetPath) -> Result<(), CommandError> {
    let screen = &commit.design().schematic().screens[current.screen].screen;
    let changes: Vec<(Kiid, String, i32)> = screen
        .items
        .iter()
        .filter_map(|item| match item {
            SchItem::Symbol(symbol) => {
                let reference = symbol_ref(symbol, &current.path);
                let unit = symbol.instance(&current.path).map_or(symbol.unit, |instance| instance.unit);
                let shown = symbol.fields.iter().find(|field| field.id == FieldId::Reference).map(|field| field.text.text.as_str());
                (shown != Some(reference.as_str()) || symbol.unit != unit).then_some((symbol.uuid, reference, unit))
            }
            _ => None,
        })
        .collect();
    for (id, reference, unit) in changes {
        commit.modify(DocId::Screen(current.screen), id, |item| {
            if let Item::Sch(SchItem::Symbol(symbol)) = item {
                symbol.field_mut(FieldId::Reference).set_text(&reference);
                symbol.unit = unit;
            }
        })?;
    }
    Ok(())
}

fn annotation_check(engine: &Engine, _: &Args) -> Result<Value, CommandError> {
    let design = engine.design();
    if design.schematic.is_none() {
        return Ok(json!([]));
    }
    let mut references = all_references(design.schematic());
    let errors = annotate::check_annotation(&mut references, &design.annotation);
    let describe = |reference: &Reference| {
        json!({
            "symbol": reference.symbol.to_string(),
            "document": design.name(DocId::Screen(reference.screen)),
            "sheet_path": reference.sheet_path.as_string(),
        })
    };
    let kind = |kind: annotate::AnnotationErrorKind| match kind {
        annotate::AnnotationErrorKind::Unannotated => "unannotated",
        annotate::AnnotationErrorKind::ExtraUnits => "extra_units",
        annotate::AnnotationErrorKind::DuplicateReference => "duplicate_reference",
        annotate::AnnotationErrorKind::DifferentUnitValue => "different_unit_value",
    };
    Ok(Value::Array(
        errors
            .iter()
            .map(|error| {
                let items: Vec<Value> = std::iter::once(&error.first).chain(error.second.as_ref()).map(describe).collect();
                json!({ "kind": kind(error.kind), "message": error.message.trim_end(), "items": items })
            })
            .collect(),
    ))
}

pub(super) fn annotate_placed(design: &Design, doc: DocId, symbol: &mut Symbol, lib: &LibSymbol) -> RefDesTracker {
    let mut tracker = design.refdes_tracker.clone();
    let DocId::Screen(screen) = doc else { return tracker };
    let schematic = design.schematic();
    let settings = design.annotation;
    let mut existing = all_references(schematic);
    let instances: Vec<&SheetPath> = schematic.hierarchy.iter().filter(|path| path.screen == screen).collect();
    let current = instances.first().map(|path| path.path.clone());
    let sheet_numbers = |path: &KiidPath| schematic.hierarchy.iter().find(|candidate| &candidate.path == path).map(page_number_as_int);
    for sheet in instances {
        let mut references = vec![Reference::new(screen, symbol, Some(lib), &sheet.path, page_number_as_int(sheet))];
        let placed: &Symbol = symbol;
        annotate::reannotate_by_options(
            &mut references,
            settings.sort_order,
            settings.method,
            settings.start_number,
            &existing,
            false,
            &|reference: &Reference| symbol_ref(placed, &reference.sheet_path),
            Some(&sheet_numbers),
            &mut tracker,
        );
        annotate::update_annotation(&mut references);
        for reference in &references {
            reference.apply(symbol, current.as_ref() == Some(&reference.sheet_path));
        }
        existing.extend(references);
    }
    tracker
}

#[cfg(test)]
mod tests;
