// Port of KiCad 10.0.8 pcbnew/api/api_handler_pcb.cpp, with the document checks of common/api/api_handler_editor.cpp.

#[path = "backplane.rs"]
mod backplane_requests;
mod commit;
mod document;
mod embedded;
mod flip;
mod geometry;
pub(crate) mod info;
mod item_settings;
mod match_lengths;
pub(crate) mod items;
mod move_items;
pub(crate) mod multiboard;
mod openems;
mod optimize_tracks;
mod plan;
mod app_actions;
mod apply_routing;
mod arc_centers;
mod checked_save;
mod specctra;
mod merge;
mod merge_primitives;
mod query;
mod query_library;
mod query_targets;
mod query_board;
mod query_barcode;
mod query_geometry;
mod query_item;
mod query_netclass;
mod query_shape;
mod query_shape_poly;
mod query_step;
mod query_zone;
mod route_plan;
mod save_footprint;
mod session;
mod sketch_route;
mod stackup;
mod variants;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use kelvin_engine::backplane;
use kelvin_engine::core::Engine;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::board::Board;

use crate::board::BoardCtx;
use crate::editor::{reject_if_multiple_editors, Commits};
use crate::enums::{kicad_t_from_proto, KicadT};
use crate::kiapi::board::commands as bc;
use crate::kiapi::common::commands as cmd;
use crate::kiapi::common::types as ct;
use crate::kiapi::common::{ApiRequest, ApiResponseStatus};
use crate::server::{bad_request, run, unhandled, ApiResult, SaveGate};

use items::ItemResolver;

pub use commit::type_name_from_any;
pub use info::connected_item;
pub(crate) use info::title_block_arguments;
pub use items::{drawing_type, resolve_item, ItemRef};
pub use session::{Appearance, EditorView};

pub struct PcbHandler {
    pub board_uuid: Kiid,
    pub(crate) commits: Commits,
    rules_read: BTreeMap<String, String>,
    session: session::Session,
    plan_routing: route_plan::PlanRouting,
    item_settings: BTreeMap<Kiid, item_settings::ItemSettings>,
    pub(crate) save_gate: Option<SaveGate>,
    pub(crate) keep_reverted: bool,
    pub(crate) reverted: Option<Engine>,
    multi_boards: Vec<multiboard::UnsavedMultiBoard>,
}

fn board(engine: &Engine) -> Result<(&Path, &Board), ApiResponseStatus> {
    engine.design().board.as_ref().map(|(path, board)| (path.as_path(), &**board)).ok_or_else(|| bad_request("the board is not open"))
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or(String::new(), |name| name.to_string_lossy().into_owned())
}

impl PcbHandler {
    pub fn new() -> PcbHandler {
        PcbHandler { board_uuid: Kiid::random(), commits: Commits::default(), rules_read: BTreeMap::new(), session: session::Session::default(), plan_routing: route_plan::PlanRouting::default(), item_settings: BTreeMap::new(), save_gate: None, keep_reverted: false, reverted: None, multi_boards: Vec::new() }
    }

    pub(crate) fn document(&self, engine: &Engine) -> Result<ct::DocumentSpecifier, ApiResponseStatus> {
        open_document(engine)
    }

    pub fn handle(&mut self, type_name: &str, request: &ApiRequest, engine: &mut Engine, connection: u64) -> Option<ApiResult> {
        if backplane::compatible()
            && let Some(result) = self.handle_backplane(type_name, request, engine, connection)
        {
            return Some(result);
        }
        Some(match type_name {
            "kiapi.common.commands.GetOpenDocuments" => run(request, |_, request| handle_get_open_documents(engine, &request)),
            "kiapi.common.commands.GetItems" => run(request, |client, request| self.handle_get_items(engine, connection, client, &request)),
            "kiapi.common.commands.GetItemsById" => run(request, |client, request| self.handle_get_items_by_id(engine, connection, client, &request)),
            "kiapi.common.commands.GetTitleBlockInfo" => run(request, |_, request| self.handle_get_title_block_info(engine, &request)),
            "kiapi.common.commands.HitTest" => run(request, |_, request| self.handle_hit_test(engine, &request)),
            "kiapi.common.commands.GetBoundingBox" => run(request, |_, request| self.handle_get_bounding_box(engine, &request)),
            "kiapi.board.commands.GetPadShapeAsPolygon" => run(request, |_, request| self.handle_get_pad_shape_as_polygon(engine, &request)),
            "kiapi.board.commands.CheckPadstackPresenceOnLayers" => run(request, |_, request| self.handle_check_padstack_presence(engine, &request)),
            "kiapi.board.commands.GetBoardStackup" => run(request, |_, request: bc::GetBoardStackup| self.handle_get_stackup(engine, &request)),
            "kiapi.board.commands.GetGraphicsDefaults" => run(request, |_, request: bc::GetGraphicsDefaults| self.handle_get_graphics_defaults(engine, &request)),
            "kiapi.common.commands.ExpandTextVariables" => run(request, |_, request| self.handle_expand_text_variables(engine, &request)),
            "kiapi.common.commands.SetTitleBlockInfo" => run(request, |client, request| self.handle_set_title_block_info(engine, client, &request)),
            "kiapi.board.commands.SetBoardOrigin" => run(request, |client, request: bc::SetBoardOrigin| self.handle_set_board_origin(engine, client, &request)),
            "kiapi.common.commands.SaveCopyOfDocument" => run(request, |_, request| self.handle_save_copy_of_document(engine, &request)),
            "kiapi.common.commands.GetDocumentModifiedState" if backplane::compatible() => {
                run(request, |_, request| self.handle_get_document_modified_state(engine, &request))
            }
            "kiapi.common.commands.RevertDocument" => run(request, |_, request| self.handle_revert_document(engine, &request)),
            "kiapi.board.commands.RefillZones" => run(request, |client, request: bc::RefillZones| self.handle_refill_zones(engine, client, &request)),
            "kiapi.board.commands.InjectDrcError" => run(request, |client, request: bc::InjectDrcError| self.handle_inject_drc_error(engine, client, &request)),
            "kiapi.common.commands.SaveDocumentToString" => run(request, |_, request| self.handle_save_document_to_string(engine, &request)),
            "kiapi.common.commands.ParseAndCreateItemsFromString" => {
                run(request, |_, request| self.handle_parse_and_create_items_from_string(engine, &request))
            }
            "kiapi.common.commands.GetSelection" => run(request, |_, request| self.handle_get_selection(engine, &request)),
            "kiapi.common.commands.SaveSelectionToString" => run(request, |_, _: cmd::SaveSelectionToString| self.handle_save_selection_to_string(engine)),
            "kiapi.common.commands.ClearSelection" => run(request, |_, request| self.handle_clear_selection(engine, &request)),
            "kiapi.common.commands.AddToSelection" => run(request, |_, request| self.handle_add_to_selection(engine, &request)),
            "kiapi.common.commands.RemoveFromSelection" => run(request, |_, request| self.handle_remove_from_selection(engine, &request)),
            "kiapi.board.commands.GetVisibleLayers" => run(request, |_, request: bc::GetVisibleLayers| self.handle_get_visible_layers(engine, &request)),
            "kiapi.board.commands.SetVisibleLayers" => run(request, |_, request: bc::SetVisibleLayers| self.handle_set_visible_layers(engine, &request)),
            "kiapi.board.commands.GetActiveLayer" => run(request, |_, request: bc::GetActiveLayer| self.handle_get_active_layer(engine, &request)),
            "kiapi.board.commands.SetActiveLayer" => run(request, |_, request: bc::SetActiveLayer| self.handle_set_active_layer(engine, &request)),
            "kiapi.board.commands.GetBoardEditorAppearanceSettings" => {
                run(request, |_, _: bc::GetBoardEditorAppearanceSettings| Ok(self.handle_get_appearance(engine)))
            }
            "kiapi.board.commands.SetBoardEditorAppearanceSettings" => {
                run(request, |_, request: bc::SetBoardEditorAppearanceSettings| Ok(self.handle_set_appearance(&request)))
            }
            "kiapi.common.commands.SaveDocument" => run(request, |_, request| self.handle_save_document(engine, &request)),
            "kiapi.board.commands.KelvinCheckedSave" => run(request, |client, request: bc::KelvinCheckedSave| self.handle_checked_save(engine, connection, client, &request)),
            "kiapi.common.commands.GetVariants" => run(request, |_, request| self.handle_get_variants(engine, &request)),
            "kiapi.common.commands.GetCurrentVariant" => run(request, |_, request| self.handle_get_current_variant(engine, &request)),
            "kiapi.common.commands.AddVariant" => run(request, |client, request| self.handle_add_variant(engine, client, &request)),
            "kiapi.common.commands.DeleteVariant" => run(request, |client, request| self.handle_delete_variant(engine, client, &request)),
            "kiapi.common.commands.RenameVariant" => run(request, |client, request| self.handle_rename_variant(engine, client, &request)),
            "kiapi.common.commands.CopyVariant" => run(request, |client, request| self.handle_copy_variant(engine, client, &request)),
            "kiapi.common.commands.SetVariantDescription" => run(request, |client, request| self.handle_set_variant_description(engine, client, &request)),
            "kiapi.common.commands.SetCurrentVariant" => run(request, |client, request| self.handle_set_current_variant(engine, client, &request)),
            "kiapi.common.commands.RunAction" => run(request, |_, request| self.handle_run_action(engine, &request)),
            "kiapi.board.commands.InteractiveMoveItems" => run(request, |client, request| self.handle_interactive_move_items(engine, connection, client, &request)),
            "kiapi.board.commands.FlipItems" => run(request, |client, request| self.handle_flip_items(engine, connection, client, &request)),
            "kiapi.board.commands.KelvinMoveItems" => run(request, |client, request| self.handle_move_items(engine, connection, client, &request)),
            "kiapi.board.commands.KelvinFillZones" => run(request, |client, request: bc::KelvinFillZones| self.handle_fill_zones(engine, client, &request)),
            "kiapi.board.commands.KelvinOptimizeTracks" => run(request, |client, request: bc::KelvinOptimizeTracks| self.handle_optimize_tracks(engine, client, &request)),
            "kiapi.board.commands.KelvinSetItemSettings" => run(request, |_, request: bc::KelvinSetItemSettings| self.handle_set_item_settings(engine, &request)),
            "kiapi.board.commands.KelvinExportSpecctraDsn" => run(request, |_, request: bc::KelvinExportSpecctraDsn| self.handle_export_specctra_dsn(engine, &request)),
            "kiapi.board.commands.KelvinImportSpecctraSession" => run(request, |client, request: bc::KelvinImportSpecctraSession| self.handle_import_specctra_session(engine, client, &request)),
            "kiapi.board.commands.KelvinMergePrimitives" => run(request, |_, request: bc::KelvinMergePrimitives| self.handle_merge_primitives(engine, &request)),
            "kiapi.board.commands.KelvinGetArcCenters" => run(request, |_, request: bc::KelvinGetArcCenters| self.handle_get_arc_centers(engine, &request)),
            "kiapi.board.commands.KelvinCommand" => run(request, |client, request: bc::KelvinCommand| self.handle_kelvin_command(engine, client, &request)),
            "kiapi.board.commands.KelvinQuery" => run(request, |_, request: bc::KelvinQuery| self.handle_query(engine, &request)),
            "kiapi.board.commands.KelvinRotateItems" => run(request, |client, request| self.handle_rotate_items(engine, connection, client, &request)),
            "kiapi.board.commands.GetConnectedItems" => {
                run(request, |_, request: bc::GetConnectedItems| self.handle_get_connected_items(engine, &request))
            }
            "kiapi.board.commands.GetNetClassForNets" => {
                run(request, |_, request: bc::GetNetClassForNets| Ok(crate::net_classes::handle_get_net_class_for_nets(engine, &request)))
            }
            "kiapi.board.commands.SetBoardEnabledLayers" => {
                run(request, |client, request: bc::SetBoardEnabledLayers| self.handle_set_board_enabled_layers(engine, client, &request))
            }
            "kiapi.board.commands.GetEmbeddedFiles" => run(request, |_, request: bc::GetEmbeddedFiles| self.handle_get_embedded_files(engine, &request)),
            "kiapi.board.commands.AddEmbeddedFiles" => run(request, |client, request: bc::AddEmbeddedFiles| self.handle_add_embedded_files(engine, client, &request)),
            "kiapi.board.commands.SetEmbeddedFiles" => run(request, |client, request: bc::SetEmbeddedFiles| self.handle_set_embedded_files(engine, client, &request)),
            "kiapi.board.commands.GetNets" => run(request, |_, request: bc::GetNets| self.handle_get_nets(engine, &request)),
            "kiapi.board.commands.GetItemsByNet" => run(request, |_, request: bc::GetItemsByNet| self.handle_get_items_by_net(engine, &request)),
            "kiapi.board.commands.GetItemsByNetClass" => {
                run(request, |_, request: bc::GetItemsByNetClass| self.handle_get_items_by_net_class(engine, &request))
            }
            "kiapi.board.commands.GetBoardEnabledLayers" => {
                run(request, |_, request: bc::GetBoardEnabledLayers| self.handle_get_board_enabled_layers(engine, &request))
            }
            "kiapi.board.commands.GetBoardOrigin" => run(request, |_, request: bc::GetBoardOrigin| self.handle_get_board_origin(engine, &request)),
            "kiapi.board.commands.GetBoardLayerName" => run(request, |_, request: bc::GetBoardLayerName| self.handle_get_board_layer_name(engine, &request)),
            "kiapi.board.commands.GetBoardLayerByName" => {
                run(request, |_, request: bc::GetBoardLayerByName| self.handle_get_board_layer_by_name(engine, &request))
            }
            "kiapi.common.commands.BeginCommit" => run(request, |client, request| self.handle_begin_commit(engine, connection, client, &request)),
            "kiapi.common.commands.EndCommit" => run(request, |client, request| self.handle_end_commit(engine, connection, client, &request)),
            "kiapi.common.commands.CreateItems" => run(request, |client, request| self.handle_create_items(engine, connection, client, &request)),
            "kiapi.common.commands.UpdateItems" => run(request, |client, request| self.handle_update_items(engine, connection, client, &request)),
            "kiapi.common.commands.DeleteItems" => run(request, |client, request| self.handle_delete_items(engine, connection, client, &request)),
            _ => return None,
        })
    }

    fn validate_item_header_document(engine: &Engine, header: Option<&ct::ItemHeader>) -> Result<Option<Kiid>, ApiResponseStatus> {
        let header = header.cloned().unwrap_or_default();
        let Some(document) = header.document.filter(|document| document.r#type() == ct::DocumentType::DoctypePcb) else {
            return Err(unhandled());
        };
        if !validate_document_internal(engine, &document) {
            let name = match &document.identifier {
                Some(ct::document_specifier::Identifier::BoardFilename(name)) => name.clone(),
                _ => String::new(),
            };
            return Err(bad_request(format!("the requested document {name} is not open")));
        }
        Ok(header.container.map(|container| Kiid::parse(&container.value).unwrap_or_else(Kiid::random)))
    }

    fn handle_begin_commit(&mut self, engine: &Engine, connection: u64, client: &str, request: &cmd::BeginCommit) -> Result<cmd::BeginCommitResponse, ApiResponseStatus> {
        if request.header.is_none()
            && let Some(error) = reject_if_multiple_editors(engine, "BeginCommit")
        {
            return Err(error);
        }
        if let Some(header) = &request.header {
            Self::validate_item_header_document(engine, Some(header))?;
        }
        self.commits.begin(connection, client)
    }

    fn handle_end_commit(&mut self, engine: &mut Engine, connection: u64, client: &str, request: &cmd::EndCommit) -> Result<cmd::EndCommitResponse, ApiResponseStatus> {
        if request.header.is_none()
            && let Some(error) = reject_if_multiple_editors(engine, "EndCommit")
        {
            return Err(error);
        }
        if let Some(header) = &request.header {
            Self::validate_item_header_document(engine, Some(header))?;
        }
        if self.commits.may_end(engine, connection, client, request)? {
            self.merge_with_live(engine, connection, client)?;
        }
        self.commits.end(engine, connection, client, request)
    }

    fn handle_create_items(&mut self, engine: &mut Engine, connection: u64, client: &str, request: &cmd::CreateItems) -> Result<cmd::CreateItemsResponse, ApiResponseStatus> {
        Self::validate_item_header_document(engine, request.header.as_ref())?;
        let results = self.handle_create_update_items_internal(true, connection, client, engine, request.header.as_ref(), &request.items)?;
        let created_items =
            results.into_iter().map(|(status, item)| cmd::ItemCreationResult { status: Some(status), item: Some(item) }).collect();
        Ok(cmd::CreateItemsResponse { header: None, status: ct::ItemRequestStatus::IrsOk as i32, created_items })
    }

    fn handle_update_items(&mut self, engine: &mut Engine, connection: u64, client: &str, request: &cmd::UpdateItems) -> Result<cmd::UpdateItemsResponse, ApiResponseStatus> {
        Self::validate_item_header_document(engine, request.header.as_ref())?;
        let results = self.handle_create_update_items_internal(false, connection, client, engine, request.header.as_ref(), &request.items)?;
        let updated_items =
            results.into_iter().map(|(status, item)| cmd::ItemUpdateResult { status: Some(status), item: Some(item) }).collect();
        Ok(cmd::UpdateItemsResponse { header: None, status: ct::ItemRequestStatus::IrsOk as i32, updated_items })
    }

    fn handle_delete_items(&mut self, engine: &mut Engine, connection: u64, client: &str, request: &cmd::DeleteItems) -> Result<cmd::DeleteItemsResponse, ApiResponseStatus> {
        if Self::validate_item_header_document(engine, request.header.as_ref()).is_err() {
            return Err(unhandled());
        }
        let mut items_to_delete: BTreeMap<Kiid, cmd::ItemDeletionStatus> = request
            .item_ids
            .iter()
            .filter(|id| !id.value.is_empty())
            .map(|id| (Kiid::parse(&id.value).unwrap_or_else(Kiid::random), cmd::ItemDeletionStatus::IdsNonexistent))
            .collect();
        if items_to_delete.is_empty() {
            return Err(bad_request("no valid items to delete were given"));
        }
        self.delete_items_internal(engine, connection, client, &mut items_to_delete)?;
        let deleted_items = items_to_delete
            .into_iter()
            .map(|(id, status)| cmd::ItemDeletionResult { id: Some(ct::Kiid { value: id.to_string() }), status: status as i32 })
            .collect();
        Ok(cmd::DeleteItemsResponse { header: None, status: ct::ItemRequestStatus::IrsOk as i32, deleted_items })
    }

    fn handle_get_items(&self, engine: &Engine, connection: u64, client: &str, request: &cmd::GetItems) -> Result<cmd::GetItemsResponse, ApiResponseStatus> {
        if Self::validate_item_header_document(engine, request.header.as_ref()).is_err() {
            return Err(unhandled());
        }
        let (_, board) = board(engine)?;
        let board = &*self.commits.shown_on(connection, client, board);
        let mut items: Vec<ItemRef> = Vec::new();
        let mut types_requested: BTreeSet<KicadT> = BTreeSet::new();
        let mut types_inserted: BTreeSet<KicadT> = BTreeSet::new();
        let mut handled_anything = false;
        const DIMENSIONS: [KicadT; 5] =
            [KicadT::PcbDimAligned, KicadT::PcbDimCenter, KicadT::PcbDimRadial, KicadT::PcbDimOrthogonal, KicadT::PcbDimLeader];
        for kicad_type in request.types.iter().filter_map(|&value| kicad_t_from_proto(value)) {
            types_requested.insert(kicad_type);
            if types_inserted.contains(&kicad_type) {
                continue;
            }
            match kicad_type {
                KicadT::PcbTrace | KicadT::PcbArc | KicadT::PcbVia => {
                    handled_anything = true;
                    items.extend(board.tracks.iter().map(ItemRef::Track));
                    types_inserted.extend([KicadT::PcbTrace, KicadT::PcbArc, KicadT::PcbVia]);
                }
                KicadT::PcbPad => {
                    handled_anything = true;
                    for footprint in &board.footprints {
                        items.extend(footprint.pads.iter().map(|pad| ItemRef::Pad(pad, footprint)));
                    }
                    types_inserted.insert(KicadT::PcbPad);
                }
                KicadT::PcbFootprint => {
                    handled_anything = true;
                    items.extend(board.footprints.iter().map(|footprint| ItemRef::Footprint(footprint)));
                    types_inserted.insert(KicadT::PcbFootprint);
                }
                KicadT::PcbShape | KicadT::PcbTable | KicadT::PcbText | KicadT::PcbTextbox | KicadT::PcbBarcode | KicadT::PcbReferenceImage => {
                    handled_anything = true;
                    let before = items.len();
                    items.extend(board.drawings.iter().filter(|drawing| drawing_type(drawing) == kicad_type).map(|drawing| ItemRef::Drawing(drawing, None)));
                    if items.len() > before {
                        types_inserted.insert(kicad_type);
                    }
                }
                KicadT::PcbDimension => {
                    handled_anything = true;
                    let before = items.len();
                    items.extend(
                        board.drawings.iter().filter(|drawing| DIMENSIONS.contains(&drawing_type(drawing))).map(|drawing| ItemRef::Drawing(drawing, None)),
                    );
                    types_requested.extend(DIMENSIONS);
                    if items.len() > before {
                        types_inserted.extend(DIMENSIONS);
                    }
                }
                KicadT::PcbZone => {
                    handled_anything = true;
                    items.extend(board.zones.iter().map(|zone| ItemRef::Zone(zone, None)));
                    types_inserted.insert(KicadT::PcbZone);
                }
                KicadT::PcbGroup => {
                    handled_anything = true;
                    items.extend(board.groups.iter().map(|group| ItemRef::Group(group, None)));
                    types_inserted.insert(KicadT::PcbGroup);
                }
                KicadT::PcbPoint => {
                    handled_anything = true;
                    items.extend(board.points.iter().map(|point| ItemRef::Point(point, None)));
                    types_inserted.insert(KicadT::PcbPoint);
                }
                _ => {}
            }
        }
        if !handled_anything {
            return Err(bad_request("none of the requested types are valid for a Board object"));
        }
        let ctx = BoardCtx::new(board, self.board_uuid);
        let items = items
            .into_iter()
            .filter(|item| item.kicad_type().is_some_and(|kicad_type| types_requested.contains(&kicad_type)))
            .map(|item| item.pack(&ctx))
            .collect();
        Ok(cmd::GetItemsResponse { header: None, status: ct::ItemRequestStatus::IrsOk as i32, items })
    }

    fn handle_get_items_by_id(&self, engine: &Engine, connection: u64, client: &str, request: &cmd::GetItemsById) -> Result<cmd::GetItemsResponse, ApiResponseStatus> {
        if Self::validate_item_header_document(engine, request.header.as_ref()).is_err() {
            return Err(unhandled());
        }
        let (_, board) = board(engine)?;
        let board = &*self.commits.shown_on(connection, client, board);
        let resolver = ItemResolver::new(board, self.board_uuid, request.items.len());
        let items: Vec<ItemRef> = request.items.iter().filter_map(|id| Kiid::parse(&id.value)).filter_map(|id| resolver.resolve(id)).collect();
        if items.is_empty() {
            return Err(bad_request("none of the requested IDs were found or valid"));
        }
        let ctx = BoardCtx::new(board, self.board_uuid);
        let items = items.into_iter().map(|item| item.pack(&ctx)).collect();
        Ok(cmd::GetItemsResponse { header: None, status: ct::ItemRequestStatus::IrsOk as i32, items })
    }
}

fn validate_document_internal(engine: &Engine, document: &ct::DocumentSpecifier) -> bool {
    if document.r#type() != ct::DocumentType::DoctypePcb {
        return false;
    }
    let name = match &document.identifier {
        Some(ct::document_specifier::Identifier::BoardFilename(name)) => name.as_str(),
        _ => "",
    };
    board(engine).is_ok_and(|(path, _)| name == file_name(path))
}

fn project_name(engine: &Engine) -> String {
    match &engine.project {
        Some(project) => project.name.clone(),
        None => board(engine).map_or(String::new(), |(path, _)| path.file_stem().map_or(String::new(), |stem| stem.to_string_lossy().into_owned())),
    }
}

fn handle_get_open_documents(engine: &Engine, request: &cmd::GetOpenDocuments) -> Result<cmd::GetOpenDocumentsResponse, ApiResponseStatus> {
    if request.r#type() != ct::DocumentType::DoctypePcb {
        return Err(unhandled());
    }
    Ok(cmd::GetOpenDocumentsResponse { documents: vec![open_document(engine)?] })
}

fn open_document(engine: &Engine) -> Result<ct::DocumentSpecifier, ApiResponseStatus> {
    let mut directory = engine.design().dir.display().to_string();
    if !backplane::compatible() {
        directory.push(std::path::MAIN_SEPARATOR);
    }
    let (path, _) = board(engine)?;
    Ok(ct::DocumentSpecifier {
        r#type: ct::DocumentType::DoctypePcb as i32,
        project: Some(ct::ProjectSpecifier { name: project_name(engine), path: directory }),
        identifier: Some(ct::document_specifier::Identifier::BoardFilename(file_name(path))),
    })
}
