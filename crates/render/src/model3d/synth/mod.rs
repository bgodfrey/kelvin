mod axial;
pub(super) mod bands;
mod batteries;
mod chips;
mod classify;
mod edge;
mod geometry;
mod hardware;
mod headers;
mod leaded;
mod leadless;
mod local;
pub(super) mod marking;
mod mesh;
pub(super) mod names;
mod palette;
mod radial;
mod sockets;
mod stand_in;
#[cfg(test)]
pub(crate) mod tests;
mod transistors;

use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::footprint::{Footprint, FP_BOARD_ONLY};
use kelvin_engine::pcb::layer::{B_PASTE, F_PASTE};
use kelvin_engine::pcb::pad::PadAttrib;
use kelvin_engine::pcb::model3d::cache::ModelCache;
use kelvin_engine::pcb::model3d::resolver::ModelOrigin;
use kelvin_engine::pcb::model3d::s3d_model::S3dModel;

pub use classify::Package;
pub use local::SMALLEST_DRILL_NM;
pub use palette::Finish;
pub use stand_in::{with_stand_ins, StandIn};

use mesh::Builder;
use names::Name;

pub struct Synthesized {
    pub package: Package,
    pub height_estimated: bool,
    pub model: S3dModel,
}

pub fn is_missing(footprint: &Footprint, origin: &ModelOrigin, cache: &mut ModelCache) -> bool {
    if !footprint.models.is_empty() && footprint.models.iter().all(|model| !model.show) {
        return false;
    }
    !footprint.models.iter().filter(|model| model.show && !model.filename.is_empty()).any(|model| cache.get_model(&model.filename, origin).is_some())
}

pub fn unresolved(board: &Board, footprint: &Footprint, cache: &ModelCache) -> Option<Synthesized> {
    if !footprint.models.is_empty() && footprint.models.iter().all(|model| !model.show) {
        return None;
    }
    let origin = cache.origin(board, footprint);
    if footprint.models.iter().filter(|model| model.show && !model.filename.is_empty()).any(|model| cache.not_found(&model.filename, &origin).is_none()) {
        return None;
    }
    synthesize(board, footprint)
}

fn name_hints(footprint: &Footprint) -> Vec<String> {
    let stems = footprint.models.iter().filter_map(|model| {
        let file = model.filename.rsplit(['/', '\\', ':']).next()?;
        let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
        (!stem.is_empty()).then(|| stem.to_owned())
    });
    std::iter::once(footprint.fpid.item.clone()).chain(stems).collect()
}

fn built(local: &local::Local, text: &str, package: Package) -> Option<Synthesized> {
    let mut builder = Builder::default();
    classify::build(&mut builder, local, &Name::new(text), package)?;
    let height_estimated = builder.estimated();
    let model = builder.finish();
    (!model.meshes.is_empty()).then_some(Synthesized { package, height_estimated, model })
}

fn is_bare_copper(footprint: &Footprint) -> bool {
    let electrical = footprint.pads.iter().filter(|pad| pad.attribute != PadAttrib::Npth);
    footprint.models.is_empty() && electrical.clone().next().is_some() && electrical.clone().all(|pad| pad.attribute != PadAttrib::Pth) && !electrical.into_iter().any(|pad| pad.is_on_layer(F_PASTE) || pad.is_on_layer(B_PASTE))
}

pub fn synthesize(board: &Board, footprint: &Footprint) -> Option<Synthesized> {
    if is_bare_copper(footprint) {
        return None;
    }
    let thickness = (f64::from(board.design.board_thickness) / 1e6) as f32;
    let mut local = local::analyze(board, footprint, thickness);
    if classify::is_not_a_part(&local) {
        return None;
    }
    let names = name_hints(footprint);
    if local.fab.is_none() && local.courtyard.is_none() {
        if let Some((length, width, span)) = names.iter().map(|text| Name::new(text)).find_map(|name| Some((name.labelled("L")?, name.labelled("W")?, name.labelled("LS")))) {
            local.outline_from_dimensions(length, width, span);
        }
    }
    let classify::Class { package, text, basis } = classify::classify(&local, &names);
    if let Some(mut part) = (package != Package::Block).then(|| built(&local, text, package)).flatten() {
        part.height_estimated |= basis == classify::Basis::Geometry && !package.has_standard_height();
        return Some(part);
    }
    let has_outline = local.fab.is_some() || local.courtyard.is_some();
    if !has_outline && footprint.models.is_empty() || footprint.attributes & FP_BOARD_ONLY != 0 {
        return None;
    }
    built(&local, text, Package::Block)
}
