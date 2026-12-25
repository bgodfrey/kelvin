use std::path::Path;

use kelvin_engine::core::Engine;
use kelvin_engine::parts::{NamedSpec, PartError, plan_named, write_all};
use serde::Deserialize;
use serde_json::Value;

use super::{CreateArgs, paired, refused, relative};
use crate::error::Failure;
use crate::outputs::{self, Outputs, Reach};

const OP: &str = "kelvin.lib.create";

pub(super) fn create(engine: &mut Engine, reach: &Reach, written: &mut Outputs, args: &CreateArgs, loose_in: Option<&Path>) -> Result<Value, Failure> {
    let project = match loose_in {
        Some(folder) => std::path::absolute(folder).map_err(|error| refused(OP, PartError::Spec(error.to_string())))?,
        None => outputs::project_dir(engine, OP)?,
    };
    let spec = NamedSpec::deserialize(&args.spec).map_err(|error| refused(OP, PartError::Spec(error.to_string())))?;
    if args.replace {
        return Err(refused(OP, PartError::Spec("replace does not apply to a named library; this call never overwrites a symbol or footprint".to_owned())));
    }
    if engine.library_has_unsaved_edits(&spec.library) {
        return Err(Failure::new("the library has unsaved edits", OP, format!("{} is open with changes", spec.library), "save or revert it in the symbol or footprint editor first"));
    }
    engine.reread_library(&spec.library);
    let mut planned = plan_named(engine.design(), engine.own_parts(), &spec, loose_in).map_err(|error| refused(OP, error))?;
    planned.writes.iter().try_for_each(|write| outputs::confined_in(&project, OP, &write.path))?;
    if args.picture.unwrap_or(reach.dry) && !written.asked_to_show && let Some(png) = paired(&planned.symbol, planned.footprint.clone(), &spec.name, &planned.footprint.fpid.item) {
        written.picture = Some(png);
        written.asked_to_show = true;
    }
    if reach.dry {
        if loose_in.is_none() {
            engine.stage_planned_library(&planned).map_err(|error| refused(OP, error))?;
        }
        return Ok(serde_json::to_value(&planned.report).expect("a part report serializes"));
    }
    for write in &planned.writes {
        written.provisional(OP, &write.path)?;
    }
    planned.report.written = write_all(&planned.writes).map_err(|error| refused(OP, error))?;
    engine.note_own_part(&planned);
    written.added_pair(engine, &spec.library, &planned.report.written);
    let mut report = serde_json::to_value(&planned.report).expect("a part report serializes");
    if args.brief {
        relative(&mut report, &project);
    }
    Ok(report)
}
