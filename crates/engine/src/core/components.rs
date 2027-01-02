use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde_json::{Value, json};

use crate::component_library::{Component, ComponentLibrary, Status, registry};
use crate::design_block::FileOp;
use crate::kiid::Kiid;
use crate::parts::FileWrite;
use crate::project::library_table::{LibraryTable, LibraryTableRow, LibraryTableType};
use crate::sch::common::LibId;
use crate::sch::field::FieldId;
use crate::sch::screen::SchItem;
use crate::sch::symbol::Symbol;
use crate::sch::parse_symbol_lib;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{DocId, Item};
use super::queries::QueryDef;
use super::args::schematic_document_for_commit;
use super::sch_create::{SymbolPlacement, cached_lib_symbol, place_resolved_symbol, point_iu, shown_reference};
use super::{CommandError, Effect, Engine, ReadScope};

const DOCUMENT: ArgDef = ArgDef::new("document", ArgKind::Text, "The schematic document, as summary names it; leave it out when the design has one.");

pub const COMPONENT_PLACE: CommandDef = CommandDef {
    name: "component.place",
    effects: &[Effect::StagesFiles, Effect::ContactsLibraryServer],
    title: "Place library component",
    description: "Places a component of a listed Kelvin component library, with its value, footprint, datasheet, manufacturer, supplier and category fields. A component library symbol or footprint is registered in the project tables when needed. Draft and retired components are refused.",
    args: &[
        DOCUMENT,
        ArgDef::new("library", ArgKind::Text, "The listed library name.").required(),
        ArgDef::new("component", ArgKind::Text, "The component id.").required(),
        ArgDef::new("at", ArgKind::Point, "The symbol's anchor in nanometres, a multiple of 100.").required(),
        ArgDef::new("unit", ArgKind::Integer, "The unit of a multi-unit symbol, from 1.").default("1"),
        ArgDef::new("body_style", ArgKind::Integer, "The body style: 1, or 2 for the De Morgan alternate.").default("1"),
        ArgDef::new("angle", ArgKind::Angle, "The rotation counterclockwise, in degrees.").default("0"),
        ArgDef::new("mirror", ArgKind::Text, "Mirror about the X axis or the Y axis.").values(&["none", "x", "y"]).default("\"none\""),
        ArgDef::new("reference", ArgKind::Text, "The reference designator, such as R1. Left out, annotation numbers the symbol."),
        ArgDef::new("revision", ArgKind::Text, "Require this library revision when placing the chosen part."),
        ArgDef::new("mpn", ArgKind::Text, "An approved manufacturer part number; left out, the preferred reference."),
        ArgDef::new("autoplace", ArgKind::Bool, "Autoplaces the fields of the new symbol.").default("true"),
        ArgDef::new("id", ArgKind::Id, "The uuid of the new symbol; a new one is made when it is left out."),
    ],
    kicad_actions: &[],
    run: component_place,
};

pub const COMPONENT_UPDATE: CommandDef = CommandDef {
    name: "component.update",
    effects: &[Effect::ContactsLibraryServer],
    title: "Update placed components",
    description: "Applies the differences of component.differences to the given symbols only. revision must be the revision that the query returned for the library; a stale revision is refused. The update is one undo step.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, "Uuids of the symbols to update.").required(),
        ArgDef::new("fields", ArgKind::Texts, "Only these fields. Omitted: every differing field."),
        ArgDef::new("revision", ArgKind::Text, "The library revision returned by component.differences.").required(),
    ],
    kicad_actions: &[],
    run: component_update,
};

pub const COMPONENT_LIBRARIES: QueryDef = QueryDef {
    name: "component.libraries",
    effects: &[],
    scope: ReadScope::Any,
    title: "List component libraries",
    description: "Lists the component libraries named in the user's component-libraries.json, with path, format, categories and component counts.",
    args: &[],
    run: libraries,
};

pub const COMPONENT_SEARCH: QueryDef = QueryDef {
    name: "component.search",
    effects: &[],
    scope: ReadScope::Any,
    title: "Search component libraries",
    description: "Searches listed component libraries by words in id, value, description, manufacturer part numbers and category, one page at a time.",
    args: &[
        ArgDef::new("query", ArgKind::Text, "Words to match; empty matches every component."),
        ArgDef::new("library", ArgKind::Text, "Only this listed library."),
        ArgDef::new("category", ArgKind::Text, "Only this category id."),
        ArgDef::new("status", ArgKind::Text, "Only this status.").values(&["draft", "approved", "retired"]),
        ArgDef::new("limit", ArgKind::Integer, "The largest number of rows.").default("100"),
        ArgDef::new("offset", ArgKind::Integer, "The number of matching rows to skip.").default("0"),
    ],
    run: search,
};

pub const COMPONENT_GET: QueryDef = QueryDef {
    name: "component.get",
    effects: &[],
    scope: ReadScope::Any,
    title: "Show library component",
    description: "Returns one component of a listed library with its category fields, references and suppliers.",
    args: &[ArgDef::new("library", ArgKind::Text, "The listed library name.").required(), ArgDef::new("component", ArgKind::Text, "The component id.").required()],
    run: get,
};

pub const COMPONENT_DIFFERENCES: QueryDef = QueryDef {
    name: "component.differences",
    effects: &[],
    scope: ReadScope::Schematic,
    title: "Compare placed components",
    description: "Compares placed symbols that carry Component and Component Library fields with the listed component libraries. Power symbols and symbols excluded from the BOM are not reported as unlinked.",
    args: &[ArgDef::new("ids", ArgKind::Ids, "Only these symbol uuids.")],
    run: differences,
};

pub const COMPONENT_BOM: QueryDef = QueryDef {
    name: "component.bom",
    effects: &[],
    scope: ReadScope::Schematic,
    title: "Component BOM",
    description: "Counts the schematic as KiCad's BOM does: units of one reference count once, and DNP and BOM-excluded parts stay out. Linked rows carry manufacturer data and alternates; unlinked parts group by value, footprint and MPN.",
    args: &[],
    run: bom,
};

fn refused(error: impl ToString) -> CommandError {
    CommandError::Refused(error.to_string())
}

fn open_library(name: &str) -> Result<ComponentLibrary, CommandError> {
    registry::resolve(name).map_err(refused)
}

fn component_json(component: &Component, library: &ComponentLibrary) -> Value {
    json!({
        "id": component.id,
        "category": component.category,
        "status": component.status.to_string(),
        "value": component.value,
        "description": component.description,
        "symbol": component.symbol,
        "footprint": component.footprint,
        "datasheet": component.datasheet,
        "fields": component.fields,
        "references": component.references.iter().map(|reference| json!({
            "manufacturer": reference.manufacturer,
            "mpn": reference.mpn,
            "suppliers": reference.suppliers.iter().map(|supplier| json!({"supplier":supplier.supplier,"sku":supplier.sku,"url":supplier.url})).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "library": library.name,
    })
}

fn libraries(_: &Engine, _: &Args) -> Result<Value, CommandError> {
    let rows = registry::listed().map_err(refused)?.iter().map(|library| {
        json!({"name":library.name,"path":library.path,"format":1,"categories":library.categories.iter().map(|category| json!({"id":category.id,"title":category.title,"fields":category.fields})).collect::<Vec<_>>() ,"components":library.components.len(),"revision":library.revision()})
    }).collect::<Vec<_>>();
    Ok(json!({"libraries": rows}))
}

fn matches(component: &Component, words: &[String]) -> bool {
    if words.is_empty() {
        return true;
    }
    let mut text = format!("{} {} {} {} {}", component.id, component.value, component.description, component.category, component.symbol).to_ascii_lowercase();
    for reference in &component.references {
        text.push_str(&format!(" {} {}", reference.manufacturer, reference.mpn).to_ascii_lowercase());
    }
    words.iter().all(|word| text.contains(&word.to_ascii_lowercase()))
}

fn search(_: &Engine, args: &Args) -> Result<Value, CommandError> {
    let status = args.opt_text("status").and_then(Status::parse);
    if args.opt_text("status").is_some() && status.is_none() {
        return Err(CommandError::bad_argument("status", "status is draft, approved or retired"));
    }
    let libraries: Vec<ComponentLibrary> = match args.opt_text("library") {
        Some(name) => vec![open_library(name)?],
        None => registry::listed().map_err(refused)?,
    };
    let words: Vec<String> = args.opt_text("query").map(|query| query.split_whitespace().map(str::to_string).collect()).unwrap_or_default();
    let mut rows = Vec::new();
    for library in &libraries {
        for component in &library.components {
            if args.opt_text("category").is_some_and(|category| category != component.category) || status.is_some_and(|status| status != component.status) || !matches(component, &words) {
                continue;
            }
            rows.push(component_json(component, library));
        }
    }
    let total = rows.len();
    let offset = usize::try_from(args.int("offset")).unwrap_or(0);
    let limit = usize::try_from(args.int("limit")).unwrap_or(100);
    let rows = rows.into_iter().skip(offset).take(limit).collect::<Vec<_>>();
    Ok(json!({"total":total,"offset":offset,"components":rows}))
}

fn get(_: &Engine, args: &Args) -> Result<Value, CommandError> {
    let library = open_library(args.text("library"))?;
    let component = library.component(args.text("component")).ok_or_else(|| CommandError::Refused(format!("library {} has no component {:?}", library.name, args.text("component"))))?;
    Ok(component_json(component, &library))
}

fn field_text(symbol: &Symbol, name: &str) -> String {
    let mandatory = match name {
        "Reference" => Some(FieldId::Reference),
        "Value" => Some(FieldId::Value),
        "Footprint" => Some(FieldId::Footprint),
        "Datasheet" => Some(FieldId::Datasheet),
        "Description" => Some(FieldId::Description),
        _ => None,
    };
    mandatory.and_then(|id| symbol.fields.iter().find(|field| field.id == id)).or_else(|| symbol.field_by_name(name).map(|index| &symbol.fields[index])).map_or(String::new(), |field| field.text.text.clone())
}

struct Placed<'a> {
    symbol: &'a Symbol,
    reference: String,
}

fn placed_symbols<'a>(design: &'a super::design::Design, ids: Option<&[Kiid]>) -> Vec<Placed<'a>> {
    let mut out = Vec::new();
    for doc in design.documents().into_iter().filter(|doc| matches!(doc, DocId::Screen(_))) {
        for item in &design.screen(doc).items {
            let SchItem::Symbol(symbol) = item else { continue };
            if ids.is_some_and(|ids| !ids.contains(&symbol.uuid)) {
                continue;
            }
            out.push(Placed { symbol, reference: shown_reference(design, doc, symbol) });
        }
    }
    out
}

impl Engine {
    pub fn component_draft(&self, reference: &str, category: &crate::component_library::Category, id: &str) -> Result<crate::component_library::edit::DraftSpec, CommandError> {
        use crate::component_library::edit::{DraftSpec, ReferenceSpec, SupplierSpec};
        let mut matches = placed_symbols(self.design(), None).into_iter().filter(|p| p.reference.eq_ignore_ascii_case(reference));
        let Some(placed) = matches.next() else { return Err(CommandError::Refused(format!("No symbol has reference {reference}"))) };
        let symbol = placed.symbol;
        if matches.any(|other| other.symbol.lib_id != symbol.lib_id || field_text(other.symbol, "MPN") != field_text(symbol, "MPN") || field_text(other.symbol, "Footprint") != field_text(symbol, "Footprint")) {
            return Err(CommandError::Refused(format!("The units of {reference} disagree on the library part")));
        }
        let field = |name: &str| field_text(symbol, name);
        let manufacturer = field("Manufacturer");
        let mpn = field("MPN");
        let supplier = field("Supplier");
        let sku = field("Supplier Part");
        let mut references = Vec::new();
        if !manufacturer.is_empty() || !mpn.is_empty() || !supplier.is_empty() || !sku.is_empty() {
            if manufacturer.is_empty() || mpn.is_empty() || supplier.is_empty() != sku.is_empty() {
                return Err(CommandError::Refused(format!("Complete the manufacturer and MPN, and any supplier and supplier part number on {reference}")));
            }
            let suppliers = if supplier.is_empty() { Vec::new() } else { vec![SupplierSpec { supplier, sku, url: field("Supplier URL") }] };
            references.push(ReferenceSpec { manufacturer, mpn, suppliers });
        }
        Ok(DraftSpec {
            category: category.id.clone(), id: id.to_string(), value: field("Value"),
            description: field("Description"), symbol: symbol.lib_id.format(), footprint: field("Footprint"),
            datasheet: field("Datasheet"), fields: category.fields.iter().map(|name| (name.clone(), field(name))).collect(), references,
        })
    }
}

fn power_or_excluded(symbol: &Symbol) -> bool {
    symbol.excluded_from_bom || symbol.lib_id.lib_nickname.eq_ignore_ascii_case("power") || field_text(symbol, "Reference").starts_with('#')
}

fn listed_by_name() -> Result<BTreeMap<String, ComponentLibrary>, CommandError> {
    let mut by_name = BTreeMap::new();
    for library in registry::listed().map_err(refused)? {
        let name = library.name.clone();
        if by_name.insert(name.clone(), library).is_some() {
            return Err(CommandError::Refused(format!("More than one component library is named {name}. Rename one before using it.")));
        }
    }
    Ok(by_name)
}

#[derive(serde::Serialize)]
pub struct FieldChange {
    pub field: String,
    pub old: String,
    pub new: String,
}

fn compare_component(symbol: &Symbol, component: &Component) -> Vec<FieldChange> {
    let mut changes = Vec::new();
    let mut compare = |field: &str, new: &str, mandatory: bool| {
        let old = field_text(symbol, field);
        if mandatory && new.is_empty() {
            return;
        }
        if old != new {
            changes.push(FieldChange { field: field.to_owned(), old, new: new.to_owned() });
        }
    };
    compare("Value", &component.value, true);
    compare("Footprint", &component.footprint, true);
    compare("Datasheet", &component.datasheet, true);
    compare("Description", &component.description, true);
    let placed_mpn = field_text(symbol, "MPN");
    let reference = component.reference_for_mpn(&placed_mpn);
    compare("MPN", reference.map_or("", |reference| reference.mpn.as_str()), false);
    if let Some(reference) = reference {
        compare("Manufacturer", &reference.manufacturer, false);
        let supplier = reference.suppliers.first();
        compare("Supplier", supplier.map_or("", |supplier| supplier.supplier.as_str()), false);
        compare("Supplier Part", supplier.map_or("", |supplier| supplier.sku.as_str()), false);
    }
    for (field, new) in &component.fields {
        compare(field, new, false);
    }
    changes
}

#[derive(serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkState {
    LibraryNotListed,
    Missing,
    Draft,
    Retired,
    Current,
    Differs,
}

#[derive(serde::Serialize)]
pub struct LinkedSymbol {
    pub id: String,
    pub reference: String,
    pub library: String,
    pub component: String,
    pub state: LinkState,
    pub changes: Vec<FieldChange>,
}

impl Engine {
    pub fn component_review<'a>(&self, libraries: impl Iterator<Item = &'a ComponentLibrary>, ids: Option<&[Kiid]>) -> (Vec<LinkedSymbol>, Vec<String>) {
        let by_name: BTreeMap<_, _> = libraries.map(|lib| (lib.name.as_str(), lib)).collect();
        let mut rows = Vec::new();
        let mut not_linked = Vec::new();
        for placed in placed_symbols(self.design(), ids) {
            let mut component = field_text(placed.symbol, "Component");
            let library = field_text(placed.symbol, "Component Library");
            if component.is_empty() && library.is_empty() {
                if !power_or_excluded(placed.symbol) {
                    not_linked.push(placed.reference);
                }
                continue;
            }
            let mut changes = Vec::new();
            let state = match by_name.get(library.as_str()) {
                None => LinkState::LibraryNotListed,
                Some(lib) => match lib.component(&component) {
                    None => LinkState::Missing,
                    Some(part) => {
                        component.clone_from(&part.id);
                        changes = compare_component(placed.symbol, part);
                        match part.status {
                            Status::Draft => LinkState::Draft,
                            Status::Retired => LinkState::Retired,
                            Status::Approved if changes.is_empty() => LinkState::Current,
                            Status::Approved => LinkState::Differs,
                        }
                    }
                },
            };
            rows.push(LinkedSymbol { id: placed.symbol.uuid.to_string(), reference: placed.reference, library, component, state, changes });
        }
        (rows, not_linked)
    }
}

fn differences(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let by_name = listed_by_name()?;
    let (rows, not_linked) = engine.component_review(by_name.values(), args.opt_ids("ids"));
    Ok(json!({
        "libraries": by_name.values().map(|library| json!({"name":library.name,"path":library.path,"revision":library.revision()})).collect::<Vec<_>>(),
        "symbols": rows,
        "not_linked": not_linked,
    }))
}

fn component_fields(library: &str, component: &Component, mpn: Option<&str>) -> Result<Vec<(String, String)>, CommandError> {
    let reference = match mpn {
        Some(mpn) => component.references.iter().find(|reference| reference.mpn == mpn).ok_or_else(|| CommandError::Refused(format!("{mpn:?} is not an approved reference of component {}", component.id)))?,
        None => component.preferred().ok_or_else(|| CommandError::Refused(format!("component {} has no reference", component.id)))?,
    };
    let supplier = reference.suppliers.first();
    let mut fields = vec![
        ("Component".to_string(), component.id.clone()),
        ("Component Library".to_string(), library.to_owned()),
        ("Description".to_string(), component.description.clone()),
        ("Datasheet".to_string(), component.datasheet.clone()),
        ("Manufacturer".to_string(), reference.manufacturer.clone()),
        ("MPN".to_string(), reference.mpn.clone()),
        ("Supplier".to_string(), supplier.map_or(String::new(), |supplier| supplier.supplier.clone())),
        ("Supplier Part".to_string(), supplier.map_or(String::new(), |supplier| supplier.sku.clone())),
    ];
    fields.extend(component.fields.iter().map(|(name, value)| (name.clone(), value.clone())));
    Ok(fields)
}

fn project_uri(project: &Path, target: &Path) -> String {
    match target.strip_prefix(project) {
        Ok(relative) => format!("${{KIPRJMOD}}/{}", relative.to_string_lossy().replace('\\', "/")),
        Err(_) => target.to_string_lossy().replace('\\', "/"),
    }
}

fn table_write(project: &Path, kind: LibraryTableType, nickname: &str, target: &Path, description: &str) -> Result<Option<FileWrite>, CommandError> {
    let file = match kind {
        LibraryTableType::Symbol => "sym-lib-table",
        LibraryTableType::Footprint => "fp-lib-table",
        _ => return Err(CommandError::Refused("unsupported library table".to_string())),
    };
    let path = project.join(file);
    if path.symlink_metadata().is_ok_and(|meta| meta.file_type().is_symlink()) {
        return Err(CommandError::Refused(format!("{} is a symbolic link", path.display())));
    }
    let mut table = if path.is_file() { LibraryTable::read(&path, kind).map_err(refused)? } else { LibraryTable { table_type: kind, version: None, rows: Vec::new() } };
    let uri = project_uri(project, target);
    if let Some(row) = table.row(nickname) {
        if row.uri == uri && row.library_type == "KiCad" && !row.disabled {
            return Ok(None);
        }
        return Err(CommandError::Refused(format!("{} already names the library {nickname} with the uri {}; move or rename that row", path.display(), row.uri)));
    }
    table.rows.push(LibraryTableRow { nickname: nickname.to_string(), library_type: "KiCad".to_string(), uri, description: description.to_string(), ..LibraryTableRow::default() });
    Ok(Some(FileWrite { path, bytes: table.write().into_bytes() }))
}

fn owned_tables(commit: &Commit, library: &ComponentLibrary, component: &Component) -> Result<Vec<FileWrite>, CommandError> {
    let project = commit.design().dir.clone();
    let mut rows = Vec::new();
    let description = format!("Component library {}", library.name);
    for (lib_id, symbol) in [(&component.symbol, true), (&component.footprint, false)] {
        if lib_id.is_empty() {
            continue;
        }
        let Some((nickname, _)) = lib_id.split_once(':') else { continue };
        let owned = if symbol { library.owns_symbol(lib_id) } else { library.owns_footprint(lib_id) };
        if !owned {
            continue;
        }
        let (kind, target) = if symbol {
            (LibraryTableType::Symbol, library.path.join("symbols").join(format!("{nickname}.kicad_sym")))
        } else {
            (LibraryTableType::Footprint, library.path.join("footprints").join(format!("{nickname}.pretty")))
        };
        if let Some(row) = table_write(&project, kind, nickname, &target, &description)? {
            rows.push(row);
        }
    }
    Ok(rows)
}

fn component_symbol(commit: &mut Commit, library: &ComponentLibrary, component: &Component, lib_id: &LibId) -> Result<crate::sch::LibSymbol, CommandError> {
    if !library.owns_symbol(&component.symbol) {
        return cached_lib_symbol(commit, lib_id);
    }
    let path = library.path.join("symbols").join(format!("{}.kicad_sym", lib_id.lib_nickname));
    let text = std::fs::read_to_string(&path).map_err(refused)?;
    let symbols = parse_symbol_lib(&text).map_err(refused)?;
    let symbol = symbols.symbol(&lib_id.item_name)
        .ok_or_else(|| CommandError::Refused(format!("{} has no symbol {}", path.display(), lib_id.item_name)))?;
    let mut flat = super::sch_create::flatten(&symbols, symbol);
    flat.lib_id = lib_id.clone();
    super::sch_create::read_back(&lib_id.format(), flat)
}

fn component_place(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let library = open_library(args.text("library"))?;
    if args.opt_text("revision").is_some_and(|revision| revision != library.revision()) {
        return Err(CommandError::Refused("The library changed. Reopen the component library and review the part again.".into()));
    }
    let component = library.component(args.text("component")).ok_or_else(|| CommandError::Refused(format!("library {} has no component {:?}", library.name, args.text("component"))))?;
    if component.status != Status::Approved {
        return Err(CommandError::Refused(format!("component {} is {}; only an approved component can be placed", component.id, component.status)));
    }
    let doc = schematic_document_for_commit(commit, args)?;
    let writes = owned_tables(commit, &library, component)?;
    let tables: Vec<_> = writes.iter().map(|write| write.path.clone()).collect();
    let absolute_uri = !tables.is_empty() && !library.path.starts_with(&commit.design().dir);
    if !writes.is_empty() {
        if commit.stages_parts() {
            return Err(CommandError::Refused("Finish adding the first library to the project before placing from another new table".to_owned()));
        }
        commit.stage_files(vec![FileOp::Parts(writes)]);
    }
    let lib_id = LibId::parse(&component.symbol).map_err(|_| CommandError::Refused(format!("{} is not a library symbol", component.symbol)))?;
    let lib = component_symbol(commit, &library, component, &lib_id)?;
    let unit = i32::try_from(args.int("unit")).ok().filter(|unit| (1..=lib.unit_count.max(1)).contains(unit)).ok_or_else(|| CommandError::argument("unit", format!("the symbol has units 1 to {}", lib.unit_count.max(1))))?;
    let body_style = i32::try_from(args.int("body_style")).ok().filter(|style| (1..=lib.body_style_count().max(1)).contains(style)).ok_or_else(|| CommandError::bad_argument("body_style", "the symbol has no such body style"))?;
    let fields = component_fields(&library.name, component, args.opt_text("mpn"))?;
    let position = point_iu("at", args.point("at"))?;
    let id = place_resolved_symbol(commit, doc, &lib_id, lib, SymbolPlacement {
        unit,
        body_style,
        position,
        angle: args.int("angle"),
        mirror: args.text("mirror"),
        reference: args.opt_text("reference"),
        annotate: true,
        value: Some(&component.value),
        footprint: if component.footprint.is_empty() { None } else { Some(&component.footprint) },
        fields: &fields,
        autoplace: args.bool("autoplace"),
        id: args.opt_id("id").unwrap_or_else(Kiid::random),
    })?;
    commit.output(json!({"id":id.to_string(), "component":component.id, "library":library.name, "tables":tables, "absolute_uri":absolute_uri}));
    Ok(())
}

fn component_update(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let libraries = listed_by_name()?;
    let wanted: Option<BTreeSet<&str>> = args.opt_texts("fields").map(|rows| rows.iter().map(String::as_str).collect());
    let mut changed = Vec::new();
    for id in args.ids("ids") {
        let doc = commit.find(*id)?;
        let Some(SchItem::Symbol(current)) = commit.design().sch_item(doc, *id) else {
            return Err(CommandError::argument("ids", format!("{id} is not a symbol")));
        };
        let library_name = field_text(current, "Component Library");
        let component_id = field_text(current, "Component");
        let library = libraries.get(&library_name).ok_or_else(|| CommandError::Refused(format!("component library {library_name:?} is not listed")))?;
        if library.revision() != args.text("revision") {
            return Err(CommandError::Refused(format!("library {} changed since component.differences was read", library.name)));
        }
        let component = library.component(&component_id).ok_or_else(|| CommandError::Refused(format!("library {} has no component {component_id:?}", library.name)))?;
        if component.status != Status::Approved {
            return Err(CommandError::Refused(format!("Component {} must be approved before updating symbols.", component.id)));
        }
        let mut symbol = current.clone();
        for FieldChange { field: name, new: text, .. } in compare_component(current, component) {
            if wanted.as_ref().is_some_and(|fields| !fields.contains(name.as_str())) {
                continue;
            }
            let index = match symbol.field_by_name(&name) {
                Some(index) => index,
                None => {
                    symbol.fields.push(super::sch_fields::new_field(commit.design(), &symbol, &name));
                    symbol.fields.len() - 1
                }
            };
            symbol.fields[index].set_text(&text);
            if !matches!(name.as_str(), "Value" | "Footprint" | "Datasheet" | "Description") {
                symbol.fields[index].text.visible = false;
                symbol.fields[index].text.pos = symbol.position;
            }
        }
        if symbol != *current {
            commit.modify(doc, *id, |item| *item = Item::Sch(SchItem::Symbol(symbol)))?;
            changed.push(id.to_string());
        }
    }
    commit.output(json!({"changed":changed}));
    Ok(())
}

fn bom(engine: &Engine, _: &Args) -> Result<Value, CommandError> {
    let design = engine.design();
    let libraries = listed_by_name()?;
    #[derive(Default)]
    struct Row {
        references: BTreeSet<String>,
        value: String,
        footprint: String,
        manufacturer: String,
        mpn: String,
        supplier: String,
        sku: String,
        url: String,
        component: String,
        library: String,
        alternates: Vec<Value>,
        differs: bool,
    }
    let mut groups = BTreeMap::new();
    for placed in placed_symbols(design, None) {
        let symbol = placed.symbol;
        if symbol.excluded_from_bom || symbol.dnp {
            continue;
        }
        let component_id = field_text(symbol, "Component");
        let library_name = field_text(symbol, "Component Library");
        let library = libraries.get(&library_name);
        let component = library.and_then(|library| library.component(&component_id));
        let value = field_text(symbol, "Value");
        let footprint = field_text(symbol, "Footprint");
        let mpn = field_text(symbol, "MPN");
        let key = (library_name.clone(), component_id.clone(), value.clone(), footprint.clone(), mpn.clone());
        let row = groups.entry(key).or_insert_with(|| {
            let mut row = Row {
                value, footprint, mpn: mpn.clone(), component: component_id, library: library_name,
                manufacturer: field_text(symbol, "Manufacturer"),
                supplier: field_text(symbol, "Supplier"),
                sku: field_text(symbol, "Supplier Part"),
                ..Row::default()
            };
            if let Some(component) = component {
                if let Some(reference) = component.references.iter().find(|reference| reference.mpn == mpn) {
                    row.manufacturer = reference.manufacturer.clone();
                    row.mpn = reference.mpn.clone();
                    if let Some(supplier) = reference.suppliers.first() {
                        row.supplier = supplier.supplier.clone();
                        row.sku = supplier.sku.clone();
                        row.url = supplier.url.clone();
                    }
                }
                row.alternates = component.references.iter().filter(|reference| reference.mpn != mpn).map(|reference| json!({"manufacturer":reference.manufacturer,"mpn":reference.mpn})).collect();

            }
            row
        });
        if let Some(component) = component
            && !compare_component(symbol, component).is_empty() {
            row.differs = true;
        }
        row.references.insert(placed.reference);
    }
    let rows = groups.into_values().map(|row| {
        let mut references = row.references.into_iter().collect::<Vec<_>>();
        references.sort();
        json!({"references":references,"quantity":references.len(),"value":row.value,"footprint":row.footprint,"manufacturer":row.manufacturer,"mpn":row.mpn,"alternates":row.alternates,"supplier":row.supplier,"sku":row.sku,"url":row.url,"component":row.component,"library":row.library,"differs":row.differs})
    }).collect::<Vec<_>>();
    Ok(json!({"rows":rows}))
}
