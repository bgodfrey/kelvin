// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) common/api/api_handler_common.cpp (handleGetNetClassAssignments, handleSetNetClassAssignments).

use std::collections::BTreeSet;

use kelvin_engine::core::typed_items::SET_NET_CLASS_ASSIGNMENTS;
use kelvin_engine::core::{Call, Engine};
use kelvin_engine::pcb::netclass::DEFAULT;
use serde_json::json;

use crate::editor::apply_as;
use crate::kiapi::common::commands as cmd;
use crate::kiapi::common::project as cp;
use crate::kiapi::common::types as ct;
use crate::kiapi::common::ApiResponseStatus;
use crate::net_classes::settings;
use crate::server::bad_request;

pub(super) fn get(engine: &Engine) -> cmd::NetClassAssignmentsResponse {
    let settings = settings(engine);
    cmd::NetClassAssignmentsResponse {
        assignments: settings
            .label_assignments
            .iter()
            .map(|(net, classes)| cp::NetClassAssignment { net: net.clone(), netclasses: classes.iter().cloned().collect() })
            .collect(),
        pattern_assignments: settings
            .pattern_assignments()
            .map(|(pattern, netclass)| cp::NetClassPatternAssignment { pattern: pattern.to_string(), netclass: netclass.to_string() })
            .collect(),
    }
}

pub(super) fn set(engine: &mut Engine, client: &str, request: &cmd::SetNetClassAssignments) -> Result<(), ApiResponseStatus> {
    let held = settings(engine);
    let known: BTreeSet<String> = held.net_classes.keys().cloned().chain([DEFAULT.to_string()]).collect();
    let check = |name: &str, kind: &str| if known.contains(name) { Ok(()) } else { Err(bad_request(format!("unknown netclass '{name}' in {kind} assignment"))) };
    for assignment in &request.assignments {
        if assignment.net.is_empty() {
            return Err(bad_request("net name cannot be empty in a netclass assignment"));
        }
        assignment.netclasses.iter().try_for_each(|name| check(name, "net"))?;
    }
    for pattern in &request.pattern_assignments {
        if pattern.pattern.is_empty() {
            return Err(bad_request("pattern cannot be empty in a netclass pattern assignment"));
        }
        if !pattern.netclass.is_empty() {
            check(&pattern.netclass, "pattern")?;
        }
    }
    let mut wanted = held;
    if request.merge_mode() == ct::MapMergeMode::MmmReplace {
        wanted.label_assignments.clear();
        wanted.clear_pattern_assignments();
    }
    for assignment in &request.assignments {
        if assignment.netclasses.is_empty() {
            wanted.label_assignments.remove(&assignment.net);
        } else {
            wanted.label_assignments.insert(assignment.net.clone(), assignment.netclasses.iter().cloned().collect());
        }
    }
    for given in &request.pattern_assignments {
        wanted.remove_pattern_assignment(&given.pattern);
    }
    for given in request.pattern_assignments.iter().filter(|given| !given.netclass.is_empty()) {
        wanted.set_netclass_pattern_assignment(&given.pattern, &given.netclass);
    }
    let patterns: Vec<_> = wanted.pattern_assignments().map(|(pattern, netclass)| json!({ "pattern": pattern, "netclass": netclass })).collect();
    let call = Call { command: SET_NET_CLASS_ASSIGNMENTS.to_string(), args: json!({ "patterns": patterns, "nets": wanted.label_assignments }) };
    apply_as(engine, client, &[call]).map(|_| ()).map_err(|error| bad_request(error.to_string()))
}
