// Port of KiCad 10.0.8 pcbnew/python/scripting/pcbnew_utils_3d.cpp (UTILS_STEP_MODEL: LoadSTEP, GetBoundingBox and SaveSTEP), with the STEP
// loader of this directory in place of OpenCASCADE.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;

use super::{build_meshes, Meshes, StepError};

pub const SHAPE_TOLERANCE: f64 = 1e-7;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Box3 {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    pub scale: f64,
    pub offset: [f64; 3],
}

#[derive(Debug, PartialEq, Eq)]
pub enum SaveError {
    NoSolid,
    NonFinite,
    Unwritable,
}

pub struct StepModel {
    pub(super) meshes: Meshes,
}

pub fn load_model(path: &Path) -> Result<StepModel, StepError> {
    let bytes = std::fs::read(path).map_err(|_| StepError::Unreadable)?;
    let text = String::from_utf8_lossy(&bytes);
    let meshes = catch_unwind(AssertUnwindSafe(|| build_meshes(&text, true, 1.0))).unwrap_or(Err(StepError::Geometry))?;
    if meshes.by_colour.values().all(|mesh| mesh.index.is_empty()) {
        return Err(StepError::NoGeometry);
    }
    Ok(StepModel { meshes })
}

impl StepModel {
    pub fn bounding_box(&self) -> Box3 {
        let mut result = Box3 { min: [f64::MAX; 3], max: [f64::MIN; 3] };
        let mesh_points = self.meshes.by_colour.values().flat_map(|mesh| mesh.coords.iter());
        for point in mesh_points.chain(&self.meshes.edge_extremes) {
            for axis in 0..3 {
                result.min[axis] = result.min[axis].min(point[axis]);
                result.max[axis] = result.max[axis].max(point[axis]);
            }
        }
        result
    }

    pub fn save(&self, placement: Placement, path: &Path) -> Result<(), SaveError> {
        let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let text = super::write::step_text(&self.meshes, placement, &name)?;
        std::fs::write(path, text).map_err(|_| SaveError::Unwritable)
    }
}
