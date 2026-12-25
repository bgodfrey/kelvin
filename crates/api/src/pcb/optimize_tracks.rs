// Port of Backplane_KiCad pcbnew/api/api_pcb_optimize_tracks.cpp (handleOptimizeTracks, PR 50) on the board.optimize_tracks command.

use kelvin_engine::core::Call;
use kelvin_engine::core::Engine;
use serde_json::{json, Value};

use super::PcbHandler;
use crate::editor::apply_as;
use crate::kiapi::board::commands as bc;
use crate::kiapi::common::types as ct;
use crate::kiapi::common::ApiResponseStatus;
use crate::server::{bad_request, unhandled};

fn ids(value: &Value) -> Vec<ct::Kiid> {
    value.as_array().into_iter().flatten().filter_map(Value::as_str).map(|id| ct::Kiid { value: id.to_owned() }).collect()
}

fn count(value: &Value) -> i32 {
    value.as_i64().and_then(|count| i32::try_from(count).ok()).unwrap_or_default()
}

impl PcbHandler {
    pub(super) fn handle_optimize_tracks(&self, engine: &mut Engine, client: &str, request: &bc::KelvinOptimizeTracks) -> Result<bc::KelvinOptimizeTracksResponse, ApiResponseStatus> {
        Self::validate_item_header_document(engine, request.header.as_ref()).map_err(|_| unhandled())?;
        let mut args = json!({ "remove_loops": request.remove_loops });
        if !request.items.is_empty() {
            args["items"] = json!(request.items.iter().map(|id| &id.value).collect::<Vec<_>>());
        }
        if !request.nets.is_empty() {
            args["nets"] = json!(request.nets);
        }
        if !request.effort.is_empty() {
            args["effort"] = json!(request.effort);
        }
        let applied = apply_as(engine, client, &[Call { command: "board.optimize_tracks".to_owned(), args }]).map_err(|error| bad_request(error.to_string()))?;
        let report = applied.output.first().cloned().unwrap_or_default();
        Ok(bc::KelvinOptimizeTracksResponse {
            considered: count(&report["considered"]),
            optimized: count(&report["optimized"]),
            skipped_diff_pair: count(&report["skipped"]["diff_pair"]),
            skipped_arcs: count(&report["skipped"]["arcs"]),
            skipped_locked: count(&report["skipped"]["locked"]),
            loops_removed: count(&report["loops_removed"]),
            changed: ids(&report["added"]),
            removed: ids(&report["removed"]),
            length_saved: report["length_saved"].as_i64().unwrap_or_default(),
        })
    }
}
