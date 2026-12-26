// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) pcbnew/api/api_handler_pcb.cpp (handlePlaceFootprintFromLibrary,
// handleImportNetlist, handleRefillZones) and pcbnew/api/api_pcb_optimize_tracks.cpp.

use kelvin_engine::core::pcb_item::{move_item, BoardItem};
use kelvin_engine::core::pcb_transform::{flip_item, set_footprint_orientation, FlipContext};
use kelvin_engine::core::typed_items::ADD_TYPED;
use kelvin_engine::core::{Call, Engine};
use kelvin_engine::geom::shape::FlipDirection;
use kelvin_engine::import::common::render_cache::fill_footprint_render_caches;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::footprint::LibId;
use kelvin_engine::pcb::layer::{B_CU, F_CU, UNDEFINED_LAYER};
use kelvin_engine::pcb::track::BoardTrack;
use serde_json::{json, Value};

use super::commit::call;
use super::info::validate_document;
use super::{board, resolve_item, ItemRef, PcbHandler};
use crate::backplane::{design_rules, page, rules, set_design_rules};
use crate::board::{pack_footprint, BoardCtx};
use crate::editor::apply_as;
use crate::enums::layer_from_proto;
use crate::kiapi::backplane as bp;
use crate::kiapi::backplane::coedit;
use crate::kiapi::board::commands as bc;
use crate::kiapi::common::commands as cmd;
use crate::kiapi::common::types as ct;
use crate::kiapi::common::{ApiRequest, ApiResponseStatus};
use crate::server::{bad_request, run, unhandled, ApiResult};
use crate::utils::{pack_any, unpack_angle, unpack_vector2};

fn kiids(value: &Value) -> Vec<ct::Kiid> {
    value.as_array().into_iter().flatten().filter_map(Value::as_str).map(|id| ct::Kiid { value: id.to_string() }).collect()
}

fn count(value: &Value) -> i32 {
    value.as_i64().and_then(|count| i32::try_from(count).ok()).unwrap_or_default()
}

fn refused(error: impl ToString) -> ApiResponseStatus {
    bad_request(error.to_string())
}

impl PcbHandler {
    pub(super) fn handle_backplane(&mut self, type_name: &str, request: &ApiRequest, engine: &mut Engine, connection: u64) -> Option<ApiResult> {
        if let Some(result) = type_name.strip_prefix("kiapi.backplane.plan.").and_then(|name| self.handle_plan(name, request, engine)) {
            return Some(result);
        }
        if let Some(name) = type_name.strip_prefix("kiapi.backplane.openems.") {
            return self.handle_openems(name, request, engine);
        }
        if let Some(name) = type_name.strip_prefix("kiapi.backplane.assembly.") {
            return self.handle_multiboard(name, request, engine, connection);
        }
        Some(match type_name {
            "kiapi.board.commands.PlaceFootprintFromLibrary" => run(request, |client, request| self.place_footprint_from_library(engine, connection, client, &request)),
            "kiapi.backplane.SaveFootprintToLibrary" => run(request, |client, request| self.save_footprint_to_library(engine, connection, client, &request)),
            "kiapi.backplane.OptimizeTracks" => run(request, |client, request| self.optimize_tracks(engine, connection, client, &request)),
            "kiapi.backplane.KelvinApplyRouting" => run(request, |client, request| self.apply_routing(engine, connection, client, &request)),
            "kiapi.backplane.KelvinMatchLengths" => run(request, |client, request| self.match_lengths(engine, connection, client, &request)),
            "kiapi.backplane.SketchRoute" => run(request, |client, request| self.sketch_route(engine, connection, client, &request)),
            "kiapi.board.commands.RefillZones" => run(request, |client, request: bc::RefillZones| self.refill_zones(engine, client, &request)),
            "kiapi.board.commands.ImportNetlist" => run(request, |client, request| import_netlist(engine, client, &request)),
            "kiapi.board.commands.GetBoardDesignRules" => run(request, |_, request: bc::GetBoardDesignRules| {
                validate_document(engine, request.board.as_ref())?;
                design_rules::get(engine)
            }),
            "kiapi.board.commands.SetBoardDesignRules" => run(request, |client, request: bc::SetBoardDesignRules| {
                validate_document(engine, request.board.as_ref())?;
                set_design_rules::set(engine, client, &request.rules.unwrap_or_default())
            }),
            "kiapi.board.commands.GetCustomDesignRules" => run(request, |client, request: bc::GetCustomDesignRules| {
                validate_document(engine, request.board.as_ref())?;
                let (response, read) = rules::get(engine);
                if let Some(text) = read {
                    self.rules_read.insert(client.to_string(), text);
                }
                Ok(response)
            }),
            "kiapi.board.commands.SetCustomDesignRules" => run(request, |client, request: bc::SetCustomDesignRules| {
                validate_document(engine, request.board.as_ref())?;
                rules::set(engine, client, &mut self.rules_read, &request.rules)
            }),
            "kiapi.backplane.coedit.EditCustomRules" => run(request, |client, request: coedit::EditCustomRules| {
                validate_document(engine, request.board.as_ref())?;
                rules::edit(engine, client, &mut self.rules_read, &request)
            }),
            "kiapi.common.commands.GetPageSettings" => run(request, |_, request: cmd::GetPageSettings| {
                validate_document(engine, request.document.as_ref())?;
                page::get(engine)
            }),
            "kiapi.common.commands.SetPageSettings" => run(request, |client, request: cmd::SetPageSettings| {
                validate_document(engine, request.document.as_ref())?;
                page::set(engine, client, request.page_settings.as_ref())
            }),
            _ => return None,
        })
    }


    fn place_footprint_from_library(&mut self, engine: &mut Engine, connection: u64, client: &str, request: &bc::PlaceFootprintFromLibrary) -> Result<cmd::PlaceFromLibraryResponse, ApiResponseStatus> {
        Self::validate_item_header_document(engine, request.header.as_ref()).map_err(|_| unhandled())?;
        let id = request.lib_id.clone().unwrap_or_default();
        if id.library_nickname.is_empty() || id.entry_name.is_empty() {
            return Err(bad_request("lib_id must specify both a library nickname and an entry name"));
        }
        let layer = match request.layer.map_or(UNDEFINED_LAYER, layer_from_proto) {
            UNDEFINED_LAYER => F_CU,
            layer @ (F_CU | B_CU) => layer,
            _ => return Err(bad_request("layer must be F_Cu or B_Cu")),
        };
        let id = LibId { library: id.library_nickname, item: id.entry_name };
        let footprint = engine.library_footprint(&id).map_err(|_| bad_request(format!("footprint '{}' not found", id.format())))?;
        let position = unpack_vector2(request.position.as_ref(), "position").map_err(refused)?;
        let (_, board) = board(engine)?;
        let context = FlipContext::new(board);
        let delta = position - footprint.pos;
        let mut item = BoardItem::Footprint(footprint);
        move_item(&mut item, delta);
        let BoardItem::Footprint(footprint) = &mut item else { unreachable!("the item is a footprint") };
        if request.orientation.is_some() {
            set_footprint_orientation(footprint, unpack_angle(request.orientation.as_ref()), context.max_error);
        }
        if footprint.layer != layer {
            flip_item(&mut item, position, FlipDirection::LeftRight, &context);
        }
        let BoardItem::Footprint(footprint) = &mut item else { unreachable!("the item is a footprint") };
        fill_footprint_render_caches(board, footprint);
        let packed = pack_any(&pack_footprint(&BoardCtx::new(board, self.board_uuid), footprint));
        let pending = self.commits.current(connection, client);
        pending.calls.push(call(ADD_TYPED, json!({ "index": pending.typed.len() })));
        pending.typed.push(item);
        if !self.commits.is_active(connection, client) {
            self.commits.push(engine, connection, client, "Placed footprint via API")?;
        }
        Ok(cmd::PlaceFromLibraryResponse { header: request.header.clone(), item: Some(packed) })
    }

    fn optimize_tracks(&mut self, engine: &mut Engine, connection: u64, client: &str, request: &bp::OptimizeTracks) -> Result<bp::OptimizeTracksResponse, ApiResponseStatus> {
        validate_document(engine, request.board.as_ref())?;
        if request.require_obtuse_angles {
            return Err(bad_request("Kelvin does not keep optimized lines to obtuse corners"));
        }
        let ids: Vec<Kiid> = if request.items.is_empty() { self.selection() } else { request.items.iter().map(|id| Kiid::parse(&id.value).unwrap_or_else(Kiid::random)).collect() };
        let (_, board) = board(engine)?;
        if let Some(stray) = ids.iter().find(|id| resolve_item(board, self.board_uuid, **id).is_none()) {
            return Err(bad_request(format!("item {stray} is not on the board")));
        }
        let tracks: Vec<String> = ids.iter().filter(|id| matches!(resolve_item(board, self.board_uuid, **id), Some(ItemRef::Track(BoardTrack::Track(_))))).map(Kiid::to_string).collect();
        if tracks.is_empty() {
            return Ok(bp::OptimizeTracksResponse::default());
        }
        let calls = [Call { command: "board.optimize_tracks".to_string(), args: json!({ "items": tracks }) }];
        let report = if self.commits.is_active(connection, client) {
            let (_, mut output, _) = engine.preview_batch_output(&calls).map_err(refused)?;
            let [call] = calls;
            self.stage_call(connection, client, call);
            output.pop()
        } else {
            apply_as(engine, client, &calls).map_err(refused)?.output.pop()
        }
        .unwrap_or_default();
        let skipped = &report["skipped"];
        let (diff_pair, arcs, locked) = (count(&skipped["diff_pair"]), count(&skipped["arcs"]), count(&skipped["locked"]));
        Ok(bp::OptimizeTracksResponse {
            considered: count(&report["considered"]),
            optimized: count(&report["optimized"]),
            skipped: diff_pair + arcs + locked,
            changed: kiids(&report["added"]),
            removed: kiids(&report["removed"]),
            skipped_diff_pair: diff_pair,
            skipped_arcs: arcs,
            skipped_locked: locked,
        })
    }

    fn refill_zones(&self, engine: &mut Engine, client: &str, request: &bc::RefillZones) -> Result<(), ApiResponseStatus> {
        if request.zones.is_empty() {
            return self.handle_refill_zones(engine, client, request);
        }
        validate_document(engine, request.board.as_ref())?;
        let (_, board) = board(engine)?;
        let mut zones: Vec<String> = Vec::new();
        for id in &request.zones {
            match Kiid::parse(&id.value).and_then(|uuid| resolve_item(board, self.board_uuid, uuid)) {
                Some(ItemRef::Zone(zone, _)) if zone.is_rule_area => return Err(bad_request(format!("zone with ID {} is a rule area and cannot be filled", id.value))),
                Some(ItemRef::Zone(zone, _)) => zones.push(zone.uuid.to_string()),
                _ => return Err(bad_request(format!("zone with ID {} not found on the board", id.value))),
            }
        }
        zones.sort();
        zones.dedup();
        apply_as(engine, client, &[Call { command: "zone.fill_selected".to_string(), args: json!({ "zones": zones }) }]).map(|_| ()).map_err(refused)
    }
}

fn import_netlist(engine: &mut Engine, client: &str, request: &bc::ImportNetlist) -> Result<bc::ImportNetlistResponse, ApiResponseStatus> {
    validate_document(engine, request.board.as_ref())?;
    let path = engine.design().dir.join(&request.netlist_path);
    if !path.is_file() {
        return Err(bad_request(format!("netlist file '{}' could not be opened", path.display())));
    }
    let args = json!({
        "netlist": path.to_string_lossy(),
        "match": if request.match_mode() == bc::NetlistMatchMode::NmmReference { "reference" } else { "timestamp" },
        "replace_footprints": request.update_footprints,
        "delete_extra_footprints": request.delete_extra_footprints,
        "transfer_groups": request.transfer_groups,
        "override_locks": request.override_locks,
        "dry_run": request.dry_run,
    });
    let output = apply_as(engine, client, &[Call { command: "board.import_netlist".to_string(), args }]).map_err(|error| {
        let error = error.to_string();
        let reason = error.split_once(" failed: ").map_or(error.as_str(), |(_, reason)| reason);
        bad_request(format!("unable to handle netlist file '{}': {reason}\n", path.display()))
    })?.output.pop().unwrap_or_default();
    let rows: Vec<&Value> = output["report"].as_array().into_iter().flatten().filter(|row| row["kind"] != "head").collect();
    let counted = |key: &str, value: &str| rows.iter().filter(|row| row[key] == value).count() as u32;
    Ok(bc::ImportNetlistResponse {
        error_count: counted("severity", "error"),
        warning_count: counted("severity", "warning"),
        new_footprint_count: counted("kind", "add"),
        report: rows.iter().filter_map(|row| row["message"].as_str()).map(|message| format!("{message}\n")).collect(),
    })
}
