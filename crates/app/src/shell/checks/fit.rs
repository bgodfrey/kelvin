use crate::shell::model::{Units, length_text};
use kelvin_engine::core::Engine;
use kelvin_engine::pcb::drc::{
    code::DrcCode,
    marker_list::DrcMarkers,
    report::{MarkerLayer, Violation},
};
use kelvin_engine::pcb::layer::F_CU;
use kelvin_engine::pcb::model3d::cache::ModelCache;
use kelvin_render::model3d::fit::{HeightRegion, check};

pub(super) const MARKER_PREFIX: &str = "kelvin:fit:";

pub(super) fn prepare(
    engine: &Engine,
    units: Units,
) -> Option<impl FnOnce(&mut DrcMarkers) + Send + use<>> {
    let limits: Vec<_> = engine.design().height_limits().cloned().collect();
    if limits.is_empty() {
        return None;
    }
    let (path, board) = engine.design().board.as_ref()?;
    let board = board.clone();
    let folder = path.parent()?.to_owned();
    let project = engine.project.clone();
    Some(move |markers: &mut DrcMarkers| {
        let mut cache = ModelCache::new(project.as_ref(), &folder)
            .substituting_missing_wrl()
            .with_installed_libraries();
        let regions: Vec<_> = limits
            .iter()
            .map(|h| HeightRegion {
                bottom: h.bottom,
                limit_mm: f64::from(h.height_nm) / 1e6,
                min_mm: [f64::from(h.min_nm[0]) / 1e6, -f64::from(h.max_nm[1]) / 1e6],
                max_mm: [f64::from(h.max_nm[0]) / 1e6, -f64::from(h.min_nm[1]) / 1e6],
            })
            .collect();
        let report = check(&board, &mut cache, None, &regions);
        let mut add = |code, refs: &[String], message, index: Option<usize>| {
            let parts: Vec<_> = refs
                .iter()
                .filter_map(|r| {
                    index
                        .and_then(|i| board.footprints.get(i))
                        .or_else(|| board.footprints.iter().find(|fp| fp.reference() == r))
                })
                .collect();
            let Some(first) = parts.first() else { return };
            let mut v = Violation::new(
                code,
                parts.iter().map(|fp| fp.uuid).collect(),
                first.pos,
                MarkerLayer::Board(F_CU),
            );
            v.message = message;
            markers.inject(&v, refs);
            let node = &mut markers.markers.last_mut().expect("injected marker").node;
            node.key.insert_str(0, MARKER_PREFIX);
        };
        for (part, index, height) in report.height_violations {
            let area = &limits[index].name;
            let max = length_text(i64::from(limits[index].height_nm), units);
            let actual = length_text((height * 1e6).round() as i64, units);
            let message = format!("Height limit · {part} is {actual} tall. {area} allows {max}.");
            add(DrcCode::GenericError, &[part], message, None);
        }
        for (a, b) in report.collisions {
            let message = format!("3D overlap · {a} and {b} touch.");
            add(DrcCode::GenericError, &[a, b], message, None);
        }
        let mut footprints = board.footprints.iter().enumerate();
        for part in report.missing_models {
            let Some((index, fp)) = footprints.find(|(_, fp)| fp.reference() == part) else {
                continue;
            };
            let name = if part.is_empty() {
                fp.fpid.format()
            } else {
                part
            };
            let message = format!("Fit unchecked · Add a 3D model for {name}.");
            add(DrcCode::GenericWarning, &[name], message, Some(index));
        }
    })
}

pub(super) fn row(message: &str) -> Option<(&str, &str)> {
    let (title, detail) = super::run::without_severity(message).split_once(" · ")?;
    matches!(title, "Height limit" | "3D overlap" | "Fit unchecked").then_some((title, detail))
}
