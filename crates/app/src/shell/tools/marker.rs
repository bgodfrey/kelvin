use super::super::View;
use super::super::State;
use super::{canvas, editor, world};

const MARKER_HIT_POINTS: f64 = 6.0;
const MARKER_BODY: f64 = 13.0;
const SCH_MARKER_SCALE: f64 = 1500.0;
const BOARD_MARKER_SCALE_NM: f64 = 162_500.0;

pub(crate) fn marker_at(s: &State, local: [f32; 2]) -> Option<u32> {
    let board = match s.ui.view {
        View::Board => true,
        View::Schematic => false,
        _ => return None,
    };
    if (s.checks.shown == super::super::checks::Checker::Design) != board {
        return None;
    }
    let points_per_nm = canvas(s).points_per_nm;
    let scale = if board { BOARD_MARKER_SCALE_NM / (points_per_nm * 25.4e6 / 72.0).sqrt() } else { SCH_MARKER_SCALE };
    let (body, pad) = (MARKER_BODY * scale, MARKER_HIT_POINTS / points_per_nm);
    let sheet = s.sheets.as_ref().and_then(|sheets| sheets.entries.get(sheets.current)).map(|entry| entry.path.as_str());
    let at = editor(s).mirror(s, world(s, local));
    let listed = |id: u32| s.checks.rows.iter().any(|row| matches!(row, super::super::checks::Row::Marker(m) if *m == id));
    s.doc
        .violations
        .iter()
        .filter(|v| match &v.place {
            super::super::model::Place::Board { marker } => board && *marker,
            super::super::model::Place::Sheet(path) => !board && Some(path.as_str()) == sheet,
        })
        .filter(|v| listed(v.id))
        .filter_map(|v| {
            let (dx, dy) = (f64::from(at.x - v.at.x), f64::from(at.y - v.at.y));
            (dx.abs() <= body + pad && dy >= -pad && dy <= body + pad).then_some((v.id, dx.hypot(dy)))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(id, _)| id)
}
