// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) eeschema/api/api_handler_sch.cpp (handleSaveDocument,
// handleRevertDocument, handleGetSchematicNetlist, getPageSettings, setPageSettings, getTitleBlock).

use std::collections::BTreeSet;

use kelvin_engine::core::design::Design;
use kelvin_engine::core::sch_typed::schematic_nets;
use kelvin_engine::core::{Call, DocId, Engine};
use kelvin_engine::sch::connectivity::items::ItemType;
use kelvin_engine::sch::label::LabelKind;
use serde_json::{json, Value};

use super::backplane::{validate_document, Sheets};
use super::pack;
use crate::backplane::{open_project, page, unsaved};
use crate::editor::apply_as;
use crate::enums::{kicad_t_from_proto, KicadT};
use crate::kiapi::common::commands as cmd;
use crate::kiapi::common::types as ct;
use crate::kiapi::common::ApiResponseStatus;
use crate::kiapi::schematic::commands as sc;
use crate::kiapi::schematic::types as st;
use crate::server::bad_request;
use crate::utils::pack_kiid;

const NETLIST_TYPES: [KicadT; 12] = [
    KicadT::SchPin,
    KicadT::SchSheetPin,
    KicadT::SchLine,
    KicadT::SchBusWireEntry,
    KicadT::SchBusBusEntry,
    KicadT::SchJunction,
    KicadT::SchNoConnect,
    KicadT::SchLabel,
    KicadT::SchGlobalLabel,
    KicadT::SchHierLabel,
    KicadT::SchDirectiveLabel,
    KicadT::SchSymbol,
];

pub(super) fn save(engine: &mut Engine, request: &cmd::SaveDocument) -> Result<(), ApiResponseStatus> {
    validate_document(engine, engine.design(), request.document.as_ref())?;
    engine.save_every_sheet().map_err(|error| bad_request(error.to_string()))?;
    let unsaved = engine.modified().iter().any(|doc| matches!(doc, DocId::Screen(_)));
    if unsaved { Err(bad_request(format!("not every changed sheet was saved: {}", engine.kept_sheets().join("; ")))) } else { Ok(()) }
}

pub(super) fn revert(engine: &mut Engine) -> Result<(), ApiResponseStatus> {
    if unsaved(engine, false) {
        return Err(bad_request("the board of this project has unsaved changes; save it before reverting the schematic"));
    }
    let file = match &engine.project {
        Some(project) => project.path.clone(),
        None => {
            let schematic = super::schematic(engine)?;
            schematic.screens[schematic.top_levels[0].screen].file.clone()
        }
    };
    *engine = open_project(&file)?;
    Ok(())
}

fn item_type(kind: ItemType) -> KicadT {
    match kind {
        ItemType::Wire | ItemType::Bus | ItemType::Notes => KicadT::SchLine,
        ItemType::BusWireEntry => KicadT::SchBusWireEntry,
        ItemType::Junction => KicadT::SchJunction,
        ItemType::NoConnect => KicadT::SchNoConnect,
        ItemType::Label(LabelKind::Local) => KicadT::SchLabel,
        ItemType::Label(LabelKind::Global) => KicadT::SchGlobalLabel,
        ItemType::Label(LabelKind::Hierarchical) => KicadT::SchHierLabel,
        ItemType::Label(LabelKind::Directive) => KicadT::SchDirectiveLabel,
        ItemType::SheetPin => KicadT::SchSheetPin,
        ItemType::Pin => KicadT::SchPin,
    }
}

pub(super) fn get_netlist(engine: &Engine, design: &Design, request: &sc::GetSchematicNetlist) -> Result<sc::SchematicNetlistResponse, ApiResponseStatus> {
    validate_document(engine, design, request.document.as_ref())?;
    let types: BTreeSet<KicadT> = request.types.iter().filter_map(|kind| kicad_t_from_proto(*kind)).filter(|kind| NETLIST_TYPES.contains(kind)).collect();
    if !request.types.is_empty() && types.is_empty() {
        return Err(bad_request("none of the requested types are valid for a netlist object"));
    }
    let sheets = Sheets::new(engine, design)?;
    let nets = schematic_nets(design, &sheets.resolver).into_iter().map(|(name, groups)| st::SchematicNet {
        name,
        sheets: groups
            .into_iter()
            .map(|group| st::SchematicNetSheetContents {
                path: Some(pack::sheet_path(&sheets.schematic.hierarchy[group.sheet].path, String::new())),
                items: group.items.into_iter().filter(|(kind, _)| types.is_empty() || types.contains(&item_type(*kind))).filter_map(|(_, id)| pack_kiid(id)).collect(),
            })
            .collect(),
    });
    Ok(sc::SchematicNetlistResponse { document: request.document.clone(), nets: nets.collect() })
}

fn asked_screen(engine: &Engine, document: Option<&ct::DocumentSpecifier>) -> Result<usize, ApiResponseStatus> {
    let asked = validate_document(engine, engine.design(), document)?;
    let schematic = super::schematic(engine)?;
    let entry = asked.and_then(|path| schematic.hierarchy.iter().find(|entry| entry.path == path));
    Ok(entry.map_or(schematic.top_levels[0].screen, |entry| entry.screen))
}

fn set_settings(engine: &mut Engine, client: &str, screen: usize, mut args: Value) -> Result<(), ApiResponseStatus> {
    args["document"] = json!(engine.design().name(DocId::Screen(screen)));
    let call = Call { command: "schematic.set_page_settings".to_string(), args };
    apply_as(engine, client, &[call]).map(|_| ()).map_err(|error| bad_request(error.to_string()))
}

pub(super) fn get_page(engine: &Engine, document: Option<&ct::DocumentSpecifier>) -> Result<ct::PageSettings, ApiResponseStatus> {
    let page = engine.design().screen_settings(asked_screen(engine, document)?).page;
    let sheet = engine.project.as_ref().map(|project| project.file.schematic_drawing_sheet_file()).unwrap_or_default();
    Ok(page::message(page.type_as_string(), (page.width_mils, page.height_mils), page.portrait, sheet))
}

pub(super) fn set_page(engine: &mut Engine, client: &str, request: &cmd::SetPageSettings) -> Result<ct::PageSettings, ApiResponseStatus> {
    let current = get_page(engine, request.document.as_ref())?;
    let args = page::arguments(request.page_settings.as_ref(), &current.drawing_sheet)?;
    let screen = asked_screen(engine, request.document.as_ref())?;
    set_settings(engine, client, screen, args)?;
    get_page(engine, request.document.as_ref())
}

pub(super) fn get_title_block(engine: &Engine, document: Option<&ct::DocumentSpecifier>) -> Result<ct::TitleBlockInfo, ApiResponseStatus> {
    let block = engine.design().screen_settings(asked_screen(engine, document)?).title_block;
    let [comment1, comment2, comment3, comment4, comment5, comment6, comment7, comment8, comment9] = block.comments;
    Ok(ct::TitleBlockInfo {
        title: block.title,
        date: block.date,
        revision: block.revision,
        company: block.company,
        comment1,
        comment2,
        comment3,
        comment4,
        comment5,
        comment6,
        comment7,
        comment8,
        comment9,
    })
}

pub(super) fn set_title_block(engine: &mut Engine, client: &str, request: &cmd::SetTitleBlockInfo) -> Result<(), ApiResponseStatus> {
    let screen = asked_screen(engine, request.document.as_ref())?;
    let args = crate::pcb::title_block_arguments(request)?;
    set_settings(engine, client, screen, args)
}
