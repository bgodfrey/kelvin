// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) common/api/api_handler_common.cpp (validateProject).

use std::path::Path;

use kelvin_engine::core::Engine;

use crate::kiapi::common::types::ProjectSpecifier;
use crate::kiapi::common::ApiResponseStatus;
use crate::server::bad_request;

pub(crate) fn check_project(engine: &Engine, given: Option<&ProjectSpecifier>, allow_empty: bool) -> Result<(), ApiResponseStatus> {
    let given = given.cloned().unwrap_or_default();
    if !allow_empty && (given.name.is_empty() || given.path.is_empty()) {
        return Err(bad_request("a project name and path must be specified"));
    }
    let open = engine.project.as_ref();
    if !given.name.is_empty() && open.is_none_or(|project| project.name != given.name) {
        return Err(bad_request(format!("the requested project {} is not open", given.name)));
    }
    let same_folder = |file: &Path| file.parent().is_some_and(|folder| kelvin_engine::same_file_on_disk(folder, Path::new(&given.path)));
    if !given.path.is_empty() && !open.is_some_and(|project| same_folder(&project.path)) {
        return Err(bad_request(format!("the requested project {} is not open at path {}", given.name, given.path)));
    }
    Ok(())
}
