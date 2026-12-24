// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) eeschema/api/api_handler_sch.cpp (validateDocumentInternal,
// handleGetOpenDocuments, handleGetDocumentModifiedState, handleGetItems, handleGetItemsById, handleGetSchematicHierarchy).

use std::collections::BTreeSet;

use kelvin_engine::core::checks::top_names;
use kelvin_engine::core::design::Design;
use kelvin_engine::core::{DocId, Engine};
use kelvin_engine::kiid::Kiid;
use kelvin_engine::sch::common::KiidPath;
use kelvin_engine::sch::connectivity::design::Design as Resolver;
use kelvin_engine::sch::hierarchy::{compare_page_num, Schematic};
use kelvin_engine::sch::label::LabelKind;
use kelvin_engine::sch::screen::SchItem;
use prost_types::Any;

use super::{document, edit, pack, pack_symbol, schematic, SchHandler};
use crate::enums::{kicad_t_from_proto, KicadT};
use crate::kiapi::common::commands as cmd;
use crate::kiapi::common::types as ct;
use crate::kiapi::common::{ApiRequest, ApiResponseStatus, ApiStatusCode};
use crate::kiapi::schematic::commands as sc;
use crate::kiapi::schematic::types as st;
use crate::server::{bad_request, run, status, unhandled, ApiResult};

const ALLOWED_TYPES: [KicadT; 17] = [
    KicadT::SchJunction,
    KicadT::SchNoConnect,
    KicadT::SchBusWireEntry,
    KicadT::SchBusBusEntry,
    KicadT::SchLine,
    KicadT::SchShape,
    KicadT::SchBitmap,
    KicadT::SchTextbox,
    KicadT::SchText,
    KicadT::SchTable,
    KicadT::SchLabel,
    KicadT::SchGlobalLabel,
    KicadT::SchGroup,
    KicadT::SchHierLabel,
    KicadT::SchDirectiveLabel,
    KicadT::SchSymbol,
    KicadT::SchSheet,
];

pub(super) fn kicad_type(item: &SchItem) -> Option<KicadT> {
    Some(match item {
        SchItem::Symbol(_) => KicadT::SchSymbol,
        SchItem::Bitmap(_) => KicadT::SchBitmap,
        SchItem::Sheet(_) => KicadT::SchSheet,
        SchItem::Junction(_) => KicadT::SchJunction,
        SchItem::NoConnect(_) => KicadT::SchNoConnect,
        SchItem::BusEntry(_) => KicadT::SchBusWireEntry,
        SchItem::Line(_) => KicadT::SchLine,
        SchItem::Shape(_) => KicadT::SchShape,
        SchItem::Text(_) => KicadT::SchText,
        SchItem::TextBox(_) => KicadT::SchTextbox,
        SchItem::Table(_) => KicadT::SchTable,
        SchItem::Group(_) => KicadT::SchGroup,
        SchItem::Label(label) => match label.kind {
            LabelKind::Local => KicadT::SchLabel,
            LabelKind::Global => KicadT::SchGlobalLabel,
            LabelKind::Hierarchical => KicadT::SchHierLabel,
            LabelKind::Directive => KicadT::SchDirectiveLabel,
        },
        SchItem::RuleArea(_) => return None,
    })
}

fn unpack_sheet_path(path: &ct::SheetPath) -> KiidPath {
    KiidPath(path.path.iter().map(|id| Kiid::parse(&id.value).unwrap_or_else(Kiid::random)).collect())
}

pub(super) fn asked_sheet(document: &ct::DocumentSpecifier) -> Option<KiidPath> {
    match &document.identifier {
        Some(ct::document_specifier::Identifier::SheetPath(path)) => Some(unpack_sheet_path(path)),
        _ => None,
    }
}

fn path_text(path: &KiidPath) -> String {
    path.0.iter().map(|id| format!("/{id}")).collect()
}

pub(crate) fn open_document(engine: &Engine) -> Result<ct::DocumentSpecifier, ApiResponseStatus> {
    let schematic = schematic(engine)?;
    let name = match &engine.project {
        Some(project) => project.name.clone(),
        None => file_stem(schematic, schematic.top_levels[0].screen),
    };
    let path = format!("{}{}", engine.design().dir.display(), std::path::MAIN_SEPARATOR);
    Ok(ct::DocumentSpecifier { r#type: ct::DocumentType::DoctypeSchematic as i32, project: Some(ct::ProjectSpecifier { name, path }), identifier: None })
}

pub(crate) fn validate_document(engine: &Engine, design: &Design, asked: Option<&ct::DocumentSpecifier>) -> Result<Option<KiidPath>, ApiResponseStatus> {
    let asked = asked.filter(|asked| asked.r#type() == ct::DocumentType::DoctypeSchematic).ok_or_else(unhandled)?;
    let given = asked.project.clone().unwrap_or_default();
    let open = open_document(engine)?.project.unwrap_or_default();
    if given.name != open.name {
        return Err(bad_request(format!("the requested project {} is not open", given.name)));
    }
    if !kelvin_engine::same_file_on_disk(std::path::Path::new(&given.path), &engine.design().dir) {
        return Err(bad_request(format!("the requested project {} is not open at path {}", given.name, given.path)));
    }
    let sheet = asked_sheet(asked);
    if let Some(path) = &sheet
        && !loaded(design)?.hierarchy.iter().any(|entry| &entry.path == path)
    {
        return Err(bad_request(format!("the requested sheet path {} is not valid for this schematic", path_text(path))));
    }
    Ok(sheet)
}

pub(super) fn validate_header(engine: &Engine, design: &Design, header: Option<&ct::ItemHeader>) -> Result<Option<KiidPath>, ApiResponseStatus> {
    validate_document(engine, design, header.and_then(|header| header.document.as_ref()))
}

fn loaded(design: &Design) -> Result<&Schematic, ApiResponseStatus> {
    design.schematic.as_ref().ok_or_else(|| bad_request("the schematic is not open"))
}

fn file_stem(schematic: &Schematic, screen: usize) -> String {
    schematic.screens[screen].file.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default()
}

pub(super) struct Sheets<'a> {
    pub schematic: &'a Schematic,
    pub resolver: Resolver<'a>,
}

impl<'a> Sheets<'a> {
    pub(super) fn new(engine: &Engine, design: &'a Design) -> Result<Sheets<'a>, ApiResponseStatus> {
        loaded(design)?;
        Ok(Sheets::of(design, top_names(engine)))
    }

    pub(super) fn of(design: &'a Design, top_names: Vec<String>) -> Sheets<'a> {
        let schematic = design.schematic();
        Sheets { schematic, resolver: Resolver::new(schematic, top_names, design.text_vars.clone()) }
    }

    pub(super) fn human_readable(&self, sheet: usize) -> String {
        self.resolver.path_human_readable(sheet, false, false)
    }

    pub(super) fn pack(&self, item: &SchItem, sheet: usize) -> Result<Option<Any>, ApiResponseStatus> {
        let path = &self.schematic.hierarchy[sheet];
        Ok(Some(match item {
            SchItem::Symbol(symbol) => {
                let lib = self.schematic.screens[path.screen].screen.lib_symbols.get(&symbol.sch_symbol_library_name());
                return Ok(pack_symbol::symbol(symbol, lib, &path.path, self.human_readable(sheet)));
            }
            SchItem::Sheet(child) => pack::sheet(child, &path.path, self.human_readable(sheet)),
            SchItem::Junction(junction) => pack::junction(junction),
            SchItem::NoConnect(marker) => pack::no_connect(marker),
            SchItem::BusEntry(entry) => pack::bus_entry(entry),
            SchItem::Line(line) => pack::line(line),
            SchItem::Shape(shape) => pack::shape(shape),
            SchItem::Text(text) => pack::text(text),
            SchItem::TextBox(text_box) => pack::text_box(text_box),
            SchItem::Label(label) => pack::label(label),
            SchItem::Bitmap(_) => return Err(not_handled("images")),
            SchItem::RuleArea(_) => return Err(not_handled("rule areas")),
            SchItem::Table(_) => return Err(not_handled("tables")),
            SchItem::Group(_) => return Err(not_handled("groups")),
        }))
    }

    fn instance(&self, sheet: usize) -> st::SheetInstance {
        let entry = &self.schematic.hierarchy[sheet];
        let own = self.resolver.last_sheet(sheet);
        let shown = if own.is_some() { self.resolver.sheet_name(sheet, entry.path.0.len() - 1) } else { String::new() };
        let filename = match own {
            Some(own) => own.file_name().to_string(),
            None => self.schematic.screens[entry.screen].file.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default(),
        };
        let depth = entry.path.0.len();
        let children = (0..self.schematic.hierarchy.len()).filter(|&child| {
            let path = &self.schematic.hierarchy[child].path.0;
            path.len() == depth + 1 && path.starts_with(&entry.path.0)
        });
        st::SheetInstance {
            path: Some(pack::sheet_path(&entry.path, self.human_readable(sheet))),
            name: if shown.is_empty() { file_stem(self.schematic, entry.screen) } else { shown },
            filename,
            page_number: entry.page_number.clone(),
            children: self.by_page(children).into_iter().map(|child| self.instance(child)).collect(),
        }
    }

    fn by_page(&self, sheets: impl Iterator<Item = usize>) -> Vec<usize> {
        let mut sheets: Vec<usize> = sheets.collect();
        sheets.sort_by(|&a, &b| compare_page_num(&self.schematic.hierarchy[a].page_number, &self.schematic.hierarchy[b].page_number));
        sheets
    }
}

fn not_handled(kind: &str) -> ApiResponseStatus {
    status(ApiStatusCode::AsUnimplemented, format!("Kelvin's API does not read schematic {kind} yet"))
}

fn get_open_documents(engine: &Engine, request: &cmd::GetOpenDocuments) -> Result<cmd::GetOpenDocumentsResponse, ApiResponseStatus> {
    if request.r#type() != ct::DocumentType::DoctypeSchematic {
        return Err(unhandled());
    }
    Ok(cmd::GetOpenDocumentsResponse { documents: vec![open_document(engine)?] })
}

fn get_modified_state(engine: &Engine, design: &Design, staged: bool, request: &cmd::GetDocumentModifiedState) -> Result<cmd::GetDocumentModifiedStateResponse, ApiResponseStatus> {
    let sheet = validate_document(engine, design, request.document.as_ref())?;
    let asked = sheet.and_then(|path| loaded(design).ok()?.hierarchy.iter().find(|entry| entry.path == path)).map(|entry| entry.screen);
    let modified = staged || engine.modified().iter().any(|doc| matches!(doc, DocId::Screen(screen) if asked.is_none_or(|asked| asked == *screen)));
    let state = if modified { cmd::DocumentModifiedState::DmsModified } else { cmd::DocumentModifiedState::DmsUnmodified };
    Ok(cmd::GetDocumentModifiedStateResponse { state: state as i32 })
}

fn get_hierarchy(engine: &Engine, design: &Design, request: &sc::GetSchematicHierarchy) -> Result<sc::SchematicHierarchyResponse, ApiResponseStatus> {
    validate_document(engine, design, request.document.as_ref())?;
    let sheets = Sheets::new(engine, design)?;
    let tops = (0..sheets.schematic.hierarchy.len()).filter(|&sheet| sheets.schematic.hierarchy[sheet].path.0.len() == 1);
    let top_level_sheets = sheets.by_page(tops).into_iter().map(|sheet| sheets.instance(sheet)).collect();
    Ok(sc::SchematicHierarchyResponse { document: request.document.clone(), top_level_sheets })
}

fn get_items(engine: &Engine, design: &Design, request: &cmd::GetItems) -> Result<cmd::GetItemsResponse, ApiResponseStatus> {
    let only = validate_header(engine, design, request.header.as_ref())?;
    let mut types: BTreeSet<KicadT> = request.types.iter().filter_map(|kind| kicad_t_from_proto(*kind)).collect();
    if request.types.is_empty() {
        types.extend(ALLOWED_TYPES);
    }
    types.retain(|kind| ALLOWED_TYPES.contains(kind));
    if types.is_empty() {
        return Err(bad_request("none of the requested types are valid for a Schematic object"));
    }
    let sheets = Sheets::new(engine, design)?;
    let mut items = Vec::new();
    for kind in types {
        for (sheet, entry) in sheets.schematic.hierarchy.iter().enumerate().filter(|(_, entry)| only.as_ref().is_none_or(|path| path == &entry.path)) {
            for item in &sheets.schematic.screens[entry.screen].screen.items {
                let wanted = kicad_type(item).map_or(request.types.is_empty(), |found| found == kind);
                if wanted {
                    items.extend(sheets.pack(item, sheet)?);
                }
            }
        }
    }
    Ok(cmd::GetItemsResponse { header: None, items, status: ct::ItemRequestStatus::IrsOk as i32 })
}

fn get_items_by_id(engine: &Engine, design: &Design, request: &cmd::GetItemsById) -> Result<cmd::GetItemsResponse, ApiResponseStatus> {
    let only = validate_header(engine, design, request.header.as_ref()).map_err(|_| unhandled())?;
    let sheets = Sheets::new(engine, design)?;
    let mut items = Vec::new();
    for id in &request.items {
        let Some(id) = Kiid::parse(&id.value) else { continue };
        let found = sheets.schematic.hierarchy.iter().enumerate().filter(|(_, entry)| only.as_ref().is_none_or(|path| path == &entry.path)).find_map(|(sheet, entry)| {
            let item = sheets.schematic.screens[entry.screen].screen.items.iter().find(|item| item.uuid() == id)?;
            Some((sheet, item))
        });
        if let Some((sheet, item)) = found {
            items.extend(sheets.pack(item, sheet)?);
        }
    }
    if items.is_empty() {
        return Err(bad_request("none of the requested IDs were found or valid"));
    }
    Ok(cmd::GetItemsResponse { header: None, items, status: ct::ItemRequestStatus::IrsOk as i32 })
}

fn friendly_name(item: &SchItem) -> &'static str {
    match item {
        SchItem::Symbol(_) => "Symbol",
        SchItem::Sheet(_) => "Sheet",
        SchItem::Junction(_) => "Junction",
        SchItem::NoConnect(_) => "No Connect",
        SchItem::BusEntry(_) => "Wire to Bus Entry",
        SchItem::Line(_) => "Line",
        SchItem::Shape(_) => "Shape",
        SchItem::Text(_) => "Text",
        SchItem::TextBox(_) => "Text Box",
        SchItem::Label(label) => match label.kind {
            LabelKind::Local => "Label",
            LabelKind::Global => "Global Label",
            LabelKind::Hierarchical => "Hierarchical Label",
            LabelKind::Directive => "Directive Label",
        },
        SchItem::Bitmap(_) => "Bitmap",
        SchItem::RuleArea(_) => "Rule Area",
        SchItem::Table(_) => "Table",
        SchItem::Group(_) => "Group",
    }
}

pub(crate) fn packed_item(engine: &Engine, header: Option<&ct::ItemHeader>, id: Kiid, instead: Option<&SchItem>) -> Option<(Any, String)> {
    let design = engine.design();
    let only = header.and_then(|header| header.document.as_ref()).and_then(asked_sheet);
    let sheets = Sheets::new(engine, design).ok()?;
    let on = |entry: &kelvin_engine::sch::hierarchy::SheetPath| sheets.schematic.screens[entry.screen].screen.items.iter().find(|item| item.uuid() == id);
    let mut found = sheets.schematic.hierarchy.iter().enumerate().filter_map(|(sheet, entry)| Some((sheet, on(entry)?, only.as_ref() == Some(&entry.path)))).collect::<Vec<_>>();
    found.sort_by_key(|(.., asked)| !asked);
    let (sheet, item, _) = *found.first()?;
    Some((sheets.pack(instead.unwrap_or(item), sheet).ok()??, friendly_name(item).to_owned()))
}

impl SchHandler {
    pub(super) fn held<'a>(&'a self, engine: &'a Engine, connection: u64, client: &str) -> &'a Design {
        self.commits.draft(connection, client).map_or_else(|| engine.design(), |draft| draft.design())
    }

    pub(super) fn handle_backplane(&mut self, type_name: &str, request: &ApiRequest, engine: &mut Engine, connection: u64) -> Option<ApiResult> {
        Some(match type_name {
            "kiapi.common.commands.GetOpenDocuments" => run(request, |_, request| get_open_documents(engine, &request)),
            "kiapi.common.commands.GetDocumentModifiedState" => run(request, |client, request| {
                let staged = self.commits.draft(connection, client).is_some_and(|draft| !draft.is_empty());
                get_modified_state(engine, self.held(engine, connection, client), staged, &request)
            }),
            "kiapi.schematic.commands.GetSchematicHierarchy" => run(request, |client, request| get_hierarchy(engine, self.held(engine, connection, client), &request)),
            "kiapi.schematic.commands.GetSchematicNetlist" => {
                run(request, |client, request| document::get_netlist(engine, self.held(engine, connection, client), &request))
            }
            "kiapi.common.commands.GetItems" => run(request, |client, request| get_items(engine, self.held(engine, connection, client), &request)),
            "kiapi.common.commands.GetItemsById" => run(request, |client, request| get_items_by_id(engine, self.held(engine, connection, client), &request)),
            "kiapi.common.commands.CreateItems" => run(request, |client, request: cmd::CreateItems| {
                let results = self.create_or_update(engine, connection, client, request.header.as_ref(), &request.items, true)?;
                let created_items = results.into_iter().map(|(status, item)| cmd::ItemCreationResult { status: Some(status), item: Some(item) }).collect();
                Ok(cmd::CreateItemsResponse { header: None, status: ct::ItemRequestStatus::IrsOk as i32, created_items })
            }),
            "kiapi.common.commands.UpdateItems" => run(request, |client, request: cmd::UpdateItems| {
                let results = self.create_or_update(engine, connection, client, request.header.as_ref(), &request.items, false)?;
                let updated_items = results.into_iter().map(|(status, item)| cmd::ItemUpdateResult { status: Some(status), item: Some(item) }).collect();
                Ok(cmd::UpdateItemsResponse { header: None, status: ct::ItemRequestStatus::IrsOk as i32, updated_items })
            }),
            "kiapi.common.commands.DeleteItems" => run(request, |client, request| self.delete_items(engine, connection, client, &request)),
            "kiapi.schematic.commands.PlaceSymbolFromLibrary" => run(request, |client, request| self.place_symbol(engine, connection, client, request)),
            "kiapi.common.commands.SaveDocument" => run(request, |_, request| document::save(engine, &request)),
            "kiapi.common.commands.RevertDocument" => run(request, |_, request: cmd::RevertDocument| {
                validate_document(engine, engine.design(), request.document.as_ref())?;
                if !self.commits.is_empty() {
                    return Err(status(ApiStatusCode::AsBusy, "cannot revert while a commit is open"));
                }
                document::revert(engine)
            }),
            "kiapi.common.commands.GetPageSettings" => run(request, |_, request: cmd::GetPageSettings| document::get_page(engine, request.document.as_ref())),
            "kiapi.common.commands.SetPageSettings" => run(request, |client, request| document::set_page(engine, client, &request)),
            "kiapi.common.commands.GetTitleBlockInfo" => run(request, |_, request: cmd::GetTitleBlockInfo| document::get_title_block(engine, request.document.as_ref())),
            "kiapi.common.commands.SetTitleBlockInfo" => run(request, |client, request| document::set_title_block(engine, client, &request)),
            _ => return self.handle_simulation(type_name, request, engine, connection),
        })
    }

    fn create_or_update(
        &mut self,
        engine: &mut Engine,
        connection: u64,
        client: &str,
        header: Option<&ct::ItemHeader>,
        items: &[Any],
        create: bool,
    ) -> Result<Vec<(cmd::ItemStatus, Any)>, ApiResponseStatus> {
        let asked = validate_header(engine, self.held(engine, connection, client), header)?;
        let names = top_names(engine);
        let message = if create { "Created items via API" } else { "Modified items via API" };
        self.commits.edit_schematic(engine, connection, client, message, |draft| {
            let sheet = edit::sheet_or_first(draft, asked.as_ref());
            edit::create_or_update(draft, names, create, sheet, items)
        })
    }

    fn delete_items(&mut self, engine: &mut Engine, connection: u64, client: &str, request: &cmd::DeleteItems) -> Result<cmd::DeleteItemsResponse, ApiResponseStatus> {
        validate_header(engine, self.held(engine, connection, client), request.header.as_ref())?;
        let ids = edit::ids(&request.item_ids);
        if ids.is_empty() {
            return Err(bad_request("no valid items to delete were given"));
        }
        let deleted_items = self.commits.edit_schematic(engine, connection, client, "Deleted items via API", |draft| {
            let delete = |id: Kiid| Ok(cmd::ItemDeletionResult { id: Some(ct::Kiid { value: id.to_string() }), status: edit::delete(draft, id)? as i32 });
            ids.into_iter().map(delete).collect::<Result<Vec<_>, _>>()
        })?;
        Ok(cmd::DeleteItemsResponse { header: None, status: ct::ItemRequestStatus::IrsOk as i32, deleted_items })
    }

    fn place_symbol(&mut self, engine: &mut Engine, connection: u64, client: &str, request: sc::PlaceSymbolFromLibrary) -> Result<cmd::PlaceFromLibraryResponse, ApiResponseStatus> {
        let asked = validate_header(engine, self.held(engine, connection, client), request.header.as_ref())?;
        let names = top_names(engine);
        let item = self.commits.edit_schematic(engine, connection, client, "Placed symbol via API", |draft| {
            let sheet = edit::sheet_or_first(draft, asked.as_ref());
            edit::place(draft, names, sheet, &request)
        })?;
        Ok(cmd::PlaceFromLibraryResponse { header: request.header, item })
    }
}
