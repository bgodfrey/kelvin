// Port of KiCad 10.0.8 eeschema/tools/assign_footprints.cpp (AssignFootprints, processCmpToFootprintLinkFile,
// ImportFPAssignments) and of the commands of cvpcb/ (cvpcb_mainframe.cpp, auto_associate.cpp, footprints_listbox.cpp,
// cvpcb_association_tool.cpp, readwrite_dlgs.cpp: guessNickname and the legacy conversion of readNetListAndFpFiles)
// over the netlist that eeschema sends to cvpcb (SCH_EDIT_FRAME::sendNetlistToCvpcb).

use crate::core::FileArg;
use crate::core::ReadScope;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::jobs::SchNetlistFormat;
use crate::kiid::Kiid;
use crate::library::LibraryKind;
use crate::library::manager::LibraryManager;
use crate::project::Project;
use crate::sch::annotate::Reference;
use crate::sch::cvpcb::associate::{Assignments, AutoMatch, Association, FilterOptions};
use crate::sch::cvpcb::equ::build_equivalence_list;
use crate::sch::cvpcb::footprints::{FootprintInfo, FootprintList, Guess};
use crate::sch::cvpcb::netlist::{Component, Netlist};
use crate::sch::eeschema_helpers::LoadedSchematic;
use crate::sch::field::FieldId;
use crate::sch::hierarchy::compare_page_num;
use crate::sch::lib_symbol::str_num_cmp_ignore_case;
use crate::sch::netlist::export_loaded;
use crate::sch::screen::SchItem;

use super::args::{ArgDef, ArgKind, Args, set_if_given};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{Design, DocId, Item};
use super::queries::QueryDef;
use super::{CommandError, Engine};

pub(super) const SYMBOL_ASSIGN_FOOTPRINTS: CommandDef = CommandDef {
    name: "symbol.assign_footprints",
    effects: &[],
    title: "Assign footprints",
    description: "Sets the footprint field of the symbols that have each reference, on every unit and every sheet path, \
                  as KiCad's footprint assignment tool does when it saves to the schematic. The footprint is \
                  Library:Name, or empty to clear the assignment. A symbol whose footprint was empty gets its \
                  footprint field hidden, as KiCad does. Several assignments are one change and one undo entry. A \
                  reference that no symbol has is refused.",
    args: &[ArgDef::new(
        "assignments",
        ArgKind::Json,
        "A list of {\"reference\": \"R1\", \"footprint\": \"Resistor_SMD:R_0805_2012Metric\"}, applied in order.",
    )
    .required()],
    kicad_actions: &["eeschema.EditorControl.assignFootprints", "cvpcb.Association.Associate", "cvpcb.Association.Delete", "cvpcb.Association.DeleteAll"],
    run: symbol_assign_footprints,
};

pub(super) const SYMBOL_AUTO_ASSIGN_FOOTPRINTS: CommandDef = CommandDef {
    name: "symbol.auto_assign_footprints",
    effects: &[],
    title: "Assign footprints automatically",
    description: "Gives each symbol that has no footprint the footprint that the footprint association files (.equ) of \
                  the project name for its value, as the footprint assignment tool's automatic association does: a \
                  unique equivalence wins; among several, the one that the symbol's footprint filters allow; else the \
                  first one found; else the only footprint filter that names a footprint. The footprint.auto_associate \
                  query shows the result without applying it.",
    args: &[ArgDef::new(
        "equivalence_files",
        ArgKind::Json,
        "Array of .equ file names, e.g. [\"my_parts.equ\"], used instead of the project's list (footprint.set_equivalence_files sets it). Omitted or null: the project's list; [] means no equivalences.",
    ).file(FileArg::Reads)],
    kicad_actions: &["cvpcb.Association.AutoAssociate"],
    run: symbol_auto_assign_footprints,
};

pub(super) const SYMBOL_IMPORT_FOOTPRINT_ASSIGNMENTS: CommandDef = CommandDef {
    name: "symbol.import_footprint_assignments",
    effects: &[],
    title: "Import footprint assignments",
    description: "Reads a symbol footprint link file (.cmp), as written by the board editor, and sets the footprint \
                  field of the symbols that each BeginCmp block names by Reference, to its IdModule. The visibility \
                  argument keeps, shows, or hides the footprint fields.",
    args: &[
        ArgDef::new("file", ArgKind::Text, "The .cmp file; a relative name is relative to the project folder.").file(FileArg::Path).required(),
        ArgDef::new("visibility", ArgKind::Text, "keep leaves visibility unchanged; show and hide set it on each footprint field that the file writes.")
            .values(&["keep", "show", "hide"])
            .default("\"keep\""),
    ],
    kicad_actions: &["eeschema.EditorControl.importFPAssignments"],
    run: symbol_import_footprint_assignments,
};

pub(super) const SYMBOL_CONVERT_LEGACY_FOOTPRINTS: CommandDef = CommandDef {
    name: "symbol.convert_legacy_footprints",
    effects: &[],
    title: "Convert legacy footprint assignments",
    description: "Converts the footprint assignments that have no library nickname, as the footprint assignment tool \
                  asks when it opens. With convert (KiCad's Yes), each such footprint gets the nickname of the one \
                  enabled library that holds a footprint of its name; one that no library or several libraries hold \
                  keeps its text, and footprint.legacy lists why. Without convert (KiCad's No), those assignments are \
                  cleared.",
    args: &[ArgDef::new("convert", ArgKind::Bool, "Converts the legacy assignments; false clears them.").default("true")],
    kicad_actions: &[],
    run: symbol_convert_legacy_footprints,
};

pub(super) const FOOTPRINT_SET_EQUIVALENCE_FILES: CommandDef = CommandDef {
    name: "footprint.set_equivalence_files",
    effects: &[],
    title: "Set footprint equivalence files",
    description: "Replaces the project's list of footprint association files (.equ), as the Footprint association files                   dialog of the footprint assignment tool does. footprint.auto_associate and                   symbol.auto_assign_footprints read the list.",
    args: &[ArgDef::new("files", ArgKind::Texts, "The .equ file names in search order; empty clears the list.").file(FileArg::Reads).required()],
    kicad_actions: &[],
    run: footprint_set_equivalence_files,
};

fn footprint_set_equivalence_files(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let files: Vec<Value> = args.texts("files").iter().map(|file| json!(file)).collect();
    commit.edit_project(|file| {
        file.set("cvpcb.equivalence_files", Value::Array(files));
        Ok(())
    })
}

pub(super) const FOOTPRINT_LEGACY: QueryDef = QueryDef {
    name: "footprint.legacy",
    effects: &[],
    scope: ReadScope::Board,
    title: "Legacy footprint assignments",
    description: "The components whose footprint has no library nickname, each with the footprint that the conversion \
                  would give, or the problem: \"not found\" in any library or found in \"multiple\" libraries. The \
                  messages are the lines of KiCad's error list for the conversion.",
    args: &[],
    run: footprint_legacy,
};

pub(super) const FOOTPRINT_ASSIGNMENTS: QueryDef = QueryDef {
    name: "footprint.assignments",
    effects: &[],
    scope: ReadScope::Board,
    title: "Footprint assignment list",
    description: "The components of the footprint assignment tool: one for each reference, sorted by reference as the \
                  tool sorts them, with value, assigned footprint, library part, footprint filters of the library \
                  symbol, pin count, and whether the footprint is missing from every library. The footprint libraries \
                  of the project follow, pinned ones first, with their footprint counts.",
    args: &[],
    run: footprint_assignments,
};

pub(super) const FOOTPRINT_CANDIDATES: QueryDef = QueryDef {
    name: "footprint.candidates",
    effects: &[],
    scope: ReadScope::Board,
    title: "Footprint candidates",
    description: "The footprint list of the assignment tool for one component, as its filters narrow it: by the footprint \
                  filters of the symbol, by pin count, by library, and by a search text. Lists in the order of the \
                  tool: library nickname, then name. The status text is the one of the tool's status bar.",
    args: &[
        ArgDef::new("reference", ArgKind::Text, "Component reference such as \"R1\" whose footprint filters and pin count apply. Omitted: by_footprint_filters and by_pin_count filter nothing."),
        ArgDef::new("by_footprint_filters", ArgKind::Bool, "Keep the footprints that the symbol's filters allow.").default("false"),
        ArgDef::new("by_pin_count", ArgKind::Bool, "Keep the footprints with the symbol's pin count.").default("false"),
        ArgDef::new("by_library", ArgKind::Bool, "Keep the footprints of the library argument.").default("false"),
        ArgDef::new("library", ArgKind::Text, "Library nickname that by_library keeps, e.g. \"Resistor_SMD\". Omitted or empty: no library filter."),
        ArgDef::new("text", ArgKind::Text, "Search text; every word, split at white space, must match. Omitted: no text filter."),
        ArgDef::new("offset", ArgKind::Integer, "The number of footprints to skip.").default("0"),
        ArgDef::new("limit", ArgKind::Integer, "The largest number of footprints to return.").default("200"),
    ],
    run: footprint_candidates,
};

pub(super) const FOOTPRINT_AUTO_ASSOCIATE: QueryDef = QueryDef {
    name: "footprint.auto_associate",
    effects: &[],
    scope: ReadScope::Board,
    title: "Automatic footprint association",
    description: "What symbol.auto_assign_footprints would assign: the footprint for each component without one, the \
                  number of equivalences found, and the messages of the tool.",
    args: &[ArgDef::new("equivalence_files", ArgKind::Json, "Array of .equ file names, e.g. [\"my_parts.equ\"], used instead of the project's list (footprint.set_equivalence_files sets it). Omitted or null: the project's list; [] means no equivalences.").file(FileArg::Reads)],
    run: footprint_auto_associate,
};

pub fn read_components(engine: &Engine) -> Result<Netlist, CommandError> {
    component_list(engine.design(), engine.project.as_ref())
}

pub fn footprint_reader(engine: &Engine) -> LibraryManager {
    engine.design().library_manager.fork()
}

pub fn auto_associate(engine: &Engine, model: &mut Assignments) -> (AutoMatch, Vec<String>) {
    let project = engine.project.as_ref();
    let files = project.map(|project| project.file.equivalence_files()).unwrap_or_default();
    let environment = project.map_or_else(crate::project::env_vars::Environment::from_process, |project| project.environment.clone());
    let (equivalences, load_errors) = build_equivalence_list(&files, &environment, &search_stack(engine.design()));
    (model.automatic_footprint_matching(equivalences), load_errors)
}

pub(super) fn loaded_schematic(design: &Design, project: Option<&Project>) -> Result<LoadedSchematic, CommandError> {
    let Some(schematic) = design.schematic.clone() else { return Err(CommandError::Refused("the project has no schematic".to_string())) };
    let top_names = vec!["Root".to_string(); schematic.top_levels.len()];
    let mut hierarchy: Vec<usize> = (0..schematic.hierarchy.len()).collect();
    hierarchy.sort_by(|&a, &b| compare_page_num(&schematic.hierarchy[a].page_number, &schematic.hierarchy[b].page_number));
    Ok(LoadedSchematic { schematic, top_names, hierarchy, project: project.map(|project| project.file.clone()), project_dir: design.dir.clone(), parsed_symbols: None })
}

fn component_list(design: &Design, project: Option<&Project>) -> Result<Netlist, CommandError> {
    let loaded = loaded_schematic(design, project)?;
    let text = export_loaded(&loaded, SchNetlistFormat::KicadSexpr).map_err(CommandError::Refused)?;
    Netlist::read(&text).map_err(CommandError::Refused)
}

pub fn footprint_list(manager: &LibraryManager) -> FootprintList {
    footprint_list_counting(manager, &std::sync::atomic::AtomicUsize::new(0))
}

pub fn footprint_library_timestamp(path: &Path) -> i64 {
    let is_footprint = |entry: &std::fs::DirEntry| entry.path().extension().is_some_and(|ext| ext.eq_ignore_ascii_case("kicad_mod")) && !entry.file_name().to_string_lossy().starts_with('.');
    std::fs::read_dir(path).into_iter().flatten().flatten().filter(is_footprint).fold(0i64, |sum, entry| {
        let modified = entry.metadata().and_then(|meta| meta.modified()).ok().and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok()).map_or(1, |age| age.as_secs() as i64 + 1);
        sum.wrapping_add(modified)
    })
}

pub fn footprint_list_timestamp(manager: &LibraryManager) -> i64 {
    let name_key = |name: &str| name.bytes().fold(0i64, |key, byte| key.wrapping_mul(31).wrapping_add(i64::from(byte)));
    manager.rows(LibraryKind::Footprint).iter().filter(|row| !row.disabled).fold(0i64, |sum, row| sum.wrapping_add(footprint_library_timestamp(&row.path)).wrapping_add(name_key(&row.nickname)))
}

pub fn footprint_list_counting(manager: &LibraryManager, done: &std::sync::atomic::AtomicUsize) -> FootprintList {
    manager.load_all_counting(LibraryKind::Footprint, done);
    let rows = manager.rows(LibraryKind::Footprint).iter().filter(|row| !row.disabled);
    let libraries: Vec<_> = rows.map(|row| manager.footprint_library(&row.nickname).map_err(|error| error.to_string())).collect();
    FootprintList::read(&libraries)
}

fn assignments_of(design: &Design, project: Option<&Project>) -> Result<Assignments, CommandError> {
    Ok(Assignments::new(component_list(design, project)?, footprint_list(&design.library_manager)))
}

fn search_stack(design: &Design) -> Vec<PathBuf> {
    let mut search = vec![design.dir.clone()];
    if let Some(stock) = crate::project::env_vars::stock_data_dir() {
        search.push(stock.join("template"));
        search.push(stock);
    }
    search
}

fn equivalence_files(args: &Args, project: Option<&Project>) -> Result<Vec<String>, CommandError> {
    match args.opt_json("equivalence_files") {
        Some(Value::Null) | None => Ok(project.map(|project| project.file.equivalence_files()).unwrap_or_default()),
        Some(Value::Array(files)) => files
            .iter()
            .map(|file| file.as_str().map(str::to_string).ok_or_else(|| CommandError::argument("equivalence_files", "each file name is a string".to_string())))
            .collect(),
        Some(_) => Err(CommandError::argument("equivalence_files", "a list of file names".to_string())),
    }
}

fn auto_match(design: &Design, project: Option<&Project>, files: &[String]) -> Result<(Assignments, crate::sch::cvpcb::associate::AutoMatch, Vec<String>), CommandError> {
    let mut assignments = assignments_of(design, project)?;
    let environment = project.map_or_else(crate::project::env_vars::Environment::from_process, |project| project.environment.clone());
    let (equivalences, load_errors) = build_equivalence_list(files, &environment, &search_stack(design));
    let result = assignments.automatic_footprint_matching(equivalences);
    Ok((assignments, result, load_errors))
}

fn component_json(index: usize, component: &Component, missing: bool) -> Value {
    json!({
        "index": index,
        "reference": component.reference,
        "value": component.value,
        "footprint": component.fpid.format(),
        "library": component.library,
        "part": component.name,
        "footprint_filters": component.footprint_filters,
        "pin_count": component.pin_count,
        "ids": component.kiids,
        "missing": missing,
        "pin_functions": component.nets.iter().filter(|net| !net.pin_function.is_empty()).map(|net| json!({ "pin": net.pin_name, "function": net.pin_function })).collect::<Vec<Value>>(),
    })
}

fn footprint_assignments(engine: &Engine, _: &Args) -> Result<Value, CommandError> {
    let design = engine.design();
    let assignments = assignments_of(design, engine.project.as_ref())?;
    let missing = assignments.missing_footprints();
    let components: Vec<Value> =
        assignments.netlist.components.iter().enumerate().map(|(index, component)| component_json(index, component, missing.contains(&index))).collect();
    let unassigned = assignments.netlist.components.iter().filter(|component| component.fpid.is_empty()).count();
    let pinned = engine.project.as_ref().map(|project| project.file.pinned_footprint_libs()).unwrap_or_default();
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for info in assignments.footprints.items() {
        *counts.entry(info.nickname.as_str()).or_default() += 1;
    }
    let rows = design.library_manager.rows(LibraryKind::Footprint).iter().filter(|row| !row.disabled);
    let mut nicknames: Vec<&str> = rows.map(|row| row.nickname.as_str()).collect();
    nicknames.sort_by(|a, b| str_num_cmp_ignore_case(a, b));
    let (pinned_libraries, other_libraries): (Vec<&str>, Vec<&str>) = nicknames.into_iter().partition(|nickname| pinned.iter().any(|name| name == nickname));
    let ordered = pinned_libraries.into_iter().map(|nickname| (nickname, true)).chain(other_libraries.into_iter().map(|nickname| (nickname, false)));
    let libraries: Vec<Value> = ordered
        .map(|(nickname, pinned)| json!({ "nickname": nickname, "pinned": pinned, "footprints": counts.get(nickname).copied().unwrap_or(0) }))
        .collect();
    Ok(json!({ "components": components, "unassigned": unassigned, "libraries": libraries, "load_errors": assignments.footprints.errors }))
}

fn footprint_row(info: &FootprintInfo) -> Value {
    json!({
        "library": info.nickname,
        "name": info.name,
        "id": info.lib_id(),
        "pads": info.unique_pad_count(),
        "keywords": info.keywords(),
        "description": info.description(),
    })
}

pub fn filter_status(options: FilterOptions, component: Option<&Component>, library: &str, text: &str, matching: usize) -> String {
    let mut filters = String::new();
    let add = |filters: &mut String, name: &str, detail: String| {
        if !filters.is_empty() {
            filters.push_str(", ");
        }
        filters.push_str(name);
        if !detail.is_empty() {
            filters.push_str(&format!(" ({detail})"));
        }
    };
    if options.by_footprint_filters {
        add(&mut filters, "Keywords", component.map(|component| component.footprint_filters.join(", ")).unwrap_or_default());
    }
    if options.by_pin_count {
        add(&mut filters, "Pin Count", component.map(|component| component.pin_count.to_string()).unwrap_or_default());
    }
    if options.by_library {
        add(&mut filters, "Library", library.to_string());
    }
    if !text.is_empty() {
        add(&mut filters, "Search Text", text.to_string());
    }
    let head = if filters.is_empty() { "No Filtering".to_string() } else { format!("Filtered by {filters}") };
    format!("{head}: {matching} matching footprints")
}

fn footprint_candidates(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let design = engine.design();
    let mut assignments = Assignments::new(component_list(design, engine.project.as_ref())?, FootprintList::default());
    let component = match args.opt_text("reference") {
        Some(reference) => Some(
            assignments
                .netlist
                .components
                .iter()
                .find(|component| component.reference == reference)
                .ok_or_else(|| CommandError::argument("reference", format!("no component has the reference {reference}")))?,
        ),
        None => None,
    };
    let options = FilterOptions {
        by_footprint_filters: args.bool("by_footprint_filters"),
        by_pin_count: args.bool("by_pin_count"),
        by_library: args.bool("by_library"),
    };
    let (library, text) = (args.opt_text("library").unwrap_or_default(), args.opt_text("text").unwrap_or_default());
    let manager = &design.library_manager;
    assignments.footprints = if options.by_library && !library.is_empty() {
        let selected: Vec<_> = manager.rows(LibraryKind::Footprint).iter()
            .filter(|row| !row.disabled && row.nickname == library)
            .map(|row| manager.footprint_library(&row.nickname).map_err(|error| error.to_string()))
            .collect();
        FootprintList::read(&selected)
    } else {
        footprint_list(manager)
    };
    let found = assignments.candidates(component, library, text, options);
    let (offset, limit) = (args.int("offset").max(0) as usize, args.int("limit").max(0) as usize);
    let rows: Vec<Value> = found.iter().skip(offset).take(limit).map(|info| footprint_row(info)).collect();
    Ok(json!({
        "total": found.len(),
        "offset": offset,
        "status": filter_status(options, component, library, text, found.len()),
        "footprints": rows,
    }))
}

fn footprint_auto_associate(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let files = equivalence_files(args, engine.project.as_ref())?;
    let (assignments, result, load_errors) = auto_match(engine.design(), engine.project.as_ref(), &files)?;
    let associations: Vec<Value> = result
        .associated
        .iter()
        .map(|&index| {
            let component = &assignments.netlist.components[index];
            json!({ "reference": component.reference, "footprint": component.fpid.format() })
        })
        .collect();
    Ok(json!({
        "equivalences_found": result.equivalences_found,
        "message": format!("{} footprint/symbol equivalences found.", result.equivalences_found),
        "associations": associations,
        "errors": result.errors,
        "load_errors": load_errors,
    }))
}

struct FieldEdits {
    symbols: Vec<((usize, Kiid), crate::sch::symbol::Symbol)>,
}

impl FieldEdits {
    fn symbol(&mut self, design: &Design, screen: usize, id: Kiid) -> &mut crate::sch::symbol::Symbol {
        let key = (screen, id);
        let index = match self.symbols.iter().position(|(existing, _)| *existing == key) {
            Some(index) => index,
            None => {
                let Some(SchItem::Symbol(symbol)) = design.sch_item(DocId::Screen(screen), id) else {
                    unreachable!("the symbol list holds symbols of the design")
                };
                self.symbols.push((key, symbol.clone()));
                self.symbols.len() - 1
            }
        };
        &mut self.symbols[index].1
    }

    fn push(self, commit: &mut Commit) -> Result<(), CommandError> {
        for ((screen, id), symbol) in self.symbols {
            let unchanged = matches!(commit.design().sch_item(DocId::Screen(screen), id), Some(SchItem::Symbol(current)) if *current == symbol);
            if !unchanged {
                commit.modify(DocId::Screen(screen), id, |item| *item = Item::Sch(SchItem::Symbol(symbol)))?;
            }
        }
        Ok(())
    }
}

fn footprint_text(design: &Design, row: &Reference) -> String {
    match design.sch_item(DocId::Screen(row.screen), row.symbol) {
        Some(SchItem::Symbol(symbol)) => symbol.fields.iter().find(|field| field.id == FieldId::Footprint).map(|field| field.text.text.clone()).unwrap_or_default(),
        _ => String::new(),
    }
}

fn assign(design: &Design, rows: &[Reference], edits: &mut FieldEdits, reference: &str, footprint: &str) -> bool {
    let mut found = false;
    for row in rows.iter().filter(|row| row.reference == reference) {
        found = true;
        let old = footprint_text(design, row);
        let symbol = edits.symbol(design, row.screen, row.symbol);
        let field = symbol.field_mut(FieldId::Footprint);
        if old.is_empty() && field.text.visible {
            field.text.visible = false;
        }
        if old != footprint {
            field.set_text(footprint);
        }
    }
    found
}

fn symbol_assign_footprints(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let Value::Array(list) = args.json("assignments") else {
        return Err(CommandError::argument("assignments", "a list of {reference, footprint}".to_string()));
    };
    let design = commit.design();
    let rows = crate::core::sch_fields::symbol_list(design);
    let mut edits = FieldEdits { symbols: Vec::new() };
    for entry in list {
        let text = |name: &str| entry.get(name).and_then(Value::as_str);
        let (Some(reference), Some(footprint)) = (text("reference"), text("footprint")) else {
            return Err(CommandError::argument("assignments", "each assignment has a reference and a footprint, both text".to_string()));
        };
        let association = Association::new(0, footprint);
        if !association.new_footprint.is_empty() && !association.new_footprint.is_valid() {
            return Err(CommandError::argument("assignments", format!("'{}' is not a valid footprint.", association.new_footprint.format())));
        }
        if !assign(design, &rows, &mut edits, reference, footprint) {
            return Err(CommandError::argument("assignments", format!("no symbol has the reference {reference}")));
        }
    }
    edits.push(commit)
}

fn symbol_auto_assign_footprints(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let design = commit.design();
    let files = equivalence_files(args, commit.project())?;
    let (assignments, result, _) = auto_match(design, commit.project(), &files)?;
    let rows = crate::core::sch_fields::symbol_list(design);
    let mut edits = FieldEdits { symbols: Vec::new() };
    for &index in &result.associated {
        let component = &assignments.netlist.components[index];
        assign(design, &rows, &mut edits, &component.reference, &component.fpid.format());
    }
    edits.push(commit)
}

fn legacy_guesses(assignments: &Assignments) -> Vec<(&Component, Guess)> {
    let components = assignments.netlist.components.iter().filter(|component| component.fpid.is_legacy());
    components.map(|component| (component, assignments.footprints.guess_nickname(&component.fpid.item))).collect()
}

fn footprint_legacy(engine: &Engine, _: &Args) -> Result<Value, CommandError> {
    let assignments = assignments_of(engine.design(), engine.project.as_ref())?;
    let mut messages = Vec::new();
    let rows: Vec<Value> = legacy_guesses(&assignments)
        .into_iter()
        .map(|(component, guess)| {
            let (reference, name) = (&component.reference, &component.fpid.item);
            let (footprint, problem) = match guess {
                Guess::Found(nickname) => (Some(format!("{nickname}:{name}")), None),
                Guess::NotFound => {
                    messages.push(format!("Component '{reference}' footprint '{name}' <b>not found</b> in any library."));
                    (None, Some("not found"))
                }
                Guess::Multiple => {
                    messages.push(format!("Component '{reference}' footprint '{name}' was found in <b>multiple</b> libraries."));
                    (None, Some("multiple"))
                }
            };
            json!({ "reference": reference, "legacy": name, "footprint": footprint, "problem": problem })
        })
        .collect();
    Ok(json!({ "components": rows, "messages": messages }))
}

fn symbol_convert_legacy_footprints(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let design = commit.design();
    let assignments = assignments_of(design, commit.project())?;
    let rows = crate::core::sch_fields::symbol_list(design);
    let mut edits = FieldEdits { symbols: Vec::new() };
    for (component, guess) in legacy_guesses(&assignments) {
        let footprint = match (args.bool("convert"), guess) {
            (true, Guess::Found(nickname)) => format!("{nickname}:{}", component.fpid.item),
            (true, _) => continue,
            (false, _) => String::new(),
        };
        assign(design, &rows, &mut edits, &component.reference, &footprint);
    }
    edits.push(commit)
}

fn cmp_blocks(text: &str) -> Vec<(String, String)> {
    let value = |line: &str| {
        let after = line.split_once('=').map_or("", |(_, after)| after);
        after.rsplit_once(';').map_or(after, |(before, _)| before).trim().to_string()
    };
    let mut blocks = Vec::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        if !line.starts_with("BeginCmp") {
            continue;
        }
        let (mut reference, mut footprint) = (String::new(), String::new());
        for line in lines.by_ref() {
            if line.starts_with("EndCmp") {
                break;
            }
            if line.starts_with("Reference") {
                reference = value(line);
            } else if line.starts_with("IdModule") {
                footprint = value(line);
            }
        }
        if !reference.is_empty() {
            blocks.push((reference, footprint));
        }
    }
    blocks
}

fn symbol_import_footprint_assignments(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let design = commit.design();
    let path = Path::new(args.text("file"));
    let path = if path.is_absolute() { path.to_path_buf() } else { design.dir.join(path) };
    let bytes = std::fs::read(&path).map_err(|_| CommandError::argument("file", format!("Failed to open symbol-footprint link file '{}'.", path.display())))?;
    let visibility = match args.text("visibility") {
        "show" => Some(true),
        "hide" => Some(false),
        _ => None,
    };
    let rows = crate::core::sch_fields::symbol_list(design);
    let mut edits = FieldEdits { symbols: Vec::new() };
    for (reference, footprint) in cmp_blocks(&String::from_utf8_lossy(&bytes)) {
        for row in rows.iter().filter(|row| row.reference == reference) {
            let field = edits.symbol(design, row.screen, row.symbol).field_mut(FieldId::Footprint);
            field.set_text(&footprint);
            set_if_given(&mut field.text.visible, visibility);
        }
    }
    edits.push(commit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cmp_file_gives_one_footprint_for_each_reference() {
        let text = "Cmp-Mod V01 Created by CvPcb\n\nBeginCmp\nTimeStamp = /5A1B2C3D;\nReference = R1;\nValue = 10k;\nIdModule  = Resistor_SMD:R_0805_2012Metric;\nEndCmp\n\nBeginCmp\nReference = C1;\nIdModule  = ;\nEndCmp\n\nEndListe\n";
        assert_eq!(cmp_blocks(text), [("R1".to_string(), "Resistor_SMD:R_0805_2012Metric".to_string()), ("C1".to_string(), String::new())]);
    }
}

#[cfg(test)]
mod timestamp_tests {
    use super::footprint_library_timestamp;

    #[test]
    fn a_library_timestamp_changes_with_the_footprint_files_and_not_with_other_files() {
        let dir = crate::test_ref::scratch("fp-timestamp");
        assert_eq!(footprint_library_timestamp(&dir), 0);
        std::fs::write(dir.join("A.kicad_mod"), "(footprint \"A\")").unwrap();
        let one = footprint_library_timestamp(&dir);
        assert!(one > 0);
        std::fs::write(dir.join("notes.txt"), "x").unwrap();
        assert_eq!(footprint_library_timestamp(&dir), one);
        std::fs::write(dir.join("B.kicad_mod"), "(footprint \"B\")").unwrap();
        assert_ne!(footprint_library_timestamp(&dir), one);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
