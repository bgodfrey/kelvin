// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) pcbnew/api/api_pcb_plan.cpp (handleSelectPlanItems) and
// pcbnew/pcb_edit_frame.cpp (PlanChanged): the plan view as the host sees it.

use std::sync::Arc;

use kelvin_api::embed::Embed;
use kelvin_api::kiapi::backplane::embed::EventType;
use kelvin_api::kiapi::backplane::plan as bp;
use kelvin_api::kiapi::common::ApiStatusCode;
use kelvin_api::kiapi::common::types::document_specifier::Identifier;
use kelvin_api::server::{bad_request, status};
use kelvin_engine::pcb::plan::{BoardPlan, PERSON};
use serde_json::json;

use super::commands::Answer;
use super::dialog_open;
use crate::shell::{State, plan};

#[derive(Default)]
pub struct Told(Option<(String, Arc<BoardPlan>)>);

fn board_file(s: &State) -> Option<&std::path::Path> {
    s.engine.as_ref()?.design().board.as_ref().map(|(path, _)| path.as_path())
}

pub fn select(s: &mut State, request: &bp::SelectPlanItems) -> Answer<bp::SelectPlanItemsResponse> {
    let asked = match request.board.as_ref().and_then(|board| board.identifier.as_ref()) {
        Some(Identifier::BoardFilename(name)) => name.as_str(),
        _ => "",
    };
    if board_file(s).and_then(|path| path.file_name()).is_none_or(|name| name.to_string_lossy() != asked) {
        return Err(bad_request(format!("the requested document {asked} is not open")));
    }
    if dialog_open(s) {
        return Err(status(ApiStatusCode::AsBusy, "a dialog is open"));
    }
    if plan::view(s).is_some_and(|view| view.busy()) {
        return Err(status(ApiStatusCode::AsBusy, "the person is dragging or drawing plan items; retry in a moment"));
    }
    if request.ids.is_empty() {
        return Err(bad_request("no ids given"));
    }
    let selected = plan::select(s, &request.ids, request.zoom);
    if selected.is_empty() {
        return Err(bad_request(format!("no plan item has these ids: {}", request.ids.join(", "))));
    }
    let missing = request.ids.iter().filter(|id| !selected.contains(id)).cloned().collect();
    Ok(bp::SelectPlanItemsResponse { selected, missing, active_layer: plan::layer_name(s), in_plan_view: plan::view(s).is_some() })
}

impl Told {
    pub fn report(&mut self, s: &State, link: &Embed) {
        let (Some(plan), Some(file)) = (plan::plan(s), board_file(s)) else { return };
        let file = file.display().to_string();
        let Some((_, told)) = self.0.replace((file.clone(), Arc::clone(&plan))).filter(|(board, told)| *board == file && !Arc::ptr_eq(told, &plan)) else { return };
        let post = |actor: &str, op: &str, items: &[String], revision: u64| {
            let detail = json!({ "board": file, "revision": revision, "actor": actor, "op": op, "items": items });
            link.post(EventType::EtPlanChanged, None, detail.to_string());
        };
        if plan.revision <= told.revision && *plan != *told {
            post(PERSON, "undo", &[], plan.revision);
        }
        for change in plan.history.iter().filter(|change| change.revision > told.revision) {
            post(&change.actor, &change.op, &change.items, change.revision);
        }
    }
}
