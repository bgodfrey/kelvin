use std::collections::HashMap;
use std::sync::Arc;

use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::item_bbox::footprint_bbox;
use kelvin_engine::pcb::layer::{B_CU, PcbLayerId};
use kelvin_engine::xray::{DcResult, Path as Route, PieceKind, PinRef, Report, Schematic, Setup, Stop, ThermalOptions, ThermalResult, Xray, XrayError, from_file, guess_setup_with};

use super::numbers::percent_of;
use super::picture::{Picture, board_picture, chip_picture, heat_picture, source_volts};
use super::supply;

const TEST_AMPS: f64 = 0.1;
const HOT_PARTS: usize = 12;
const MOST_PIECES: usize = 6;

#[derive(Clone)]
pub(super) struct Hot {
    pub part: String,
    pub celsius: f64,
    pub bounds: [i32; 4],
}

pub(super) struct Base {
    pub xray: Arc<Xray>,
    pub setup: Setup,
    pub report: Report,
    pub volts: Option<Arc<Picture>>,
    pub heat: Option<Arc<Picture>>,
    pub first: Option<Arc<Picture>>,
    pub supply_volts: HashMap<String, f64>,
    pub hot: Vec<Hot>,
    pub order: Vec<usize>,
    pub by_design: usize,
    pub rejected: Option<String>,
}

impl Base {
    pub(super) fn volts_of(&self, net: &str) -> f64 {
        self.supply_volts.get(net).copied().unwrap_or(0.0)
    }
}

pub(super) enum Failure {
    NoSupply,
    Other(String),
}

impl Failure {
    fn from(error: XrayError) -> Failure {
        match error {
            XrayError::NoSupply => Failure::NoSupply,
            other => Failure::Other(other.to_string()),
        }
    }
}

pub(super) fn measured(setup: &Setup) -> bool {
    !setup.loads.is_empty() && setup.loads.iter().all(|load| load.guessed.is_none()) && setup.links.iter().all(|link| link.guessed.is_none())
}

const FILTER_OHMS: f64 = 1.0;

pub(super) fn through_a_resistor_on_purpose(route: &Route) -> bool {
    route.through.first().is_some_and(|part| {
        !part.guessed && part.part.trim_end_matches(|c: char| c.is_ascii_digit()) == "R" && part.ohms >= FILTER_OHMS && part.ohms > route.ohms * 0.5
    })
}

pub(super) fn drop_of(report: &Report, route: &Route) -> f64 {
    report.pins.iter().filter(|pin| route.pins.contains(&pin.pin)).filter_map(|pin| pin.drop).map(f64::abs).fold(0.0, f64::max)
}

fn ranked(report: &Report, supply_volts: &HashMap<String, f64>) -> (Vec<usize>, usize) {
    let volts = |route: &Route| supply_volts.get(&route.net).copied().unwrap_or(0.0);
    let mut order: Vec<usize> = (0..report.paths.len()).collect();
    if report.measured {
        let lost = |at: usize| percent_of(drop_of(report, &report.paths[at]), volts(&report.paths[at]));
        order.sort_by(|&a, &b| lost(b).total_cmp(&lost(a)));
        return (order, 0);
    }
    let allowed = |at: usize| report.paths[at].limit_amps.unwrap_or(f64::INFINITY);
    order.sort_by(|&a, &b| allowed(a).total_cmp(&allowed(b)));
    order.sort_by_key(|&at| through_a_resistor_on_purpose(&report.paths[at]));
    let by_design = report.paths.iter().filter(|route| through_a_resistor_on_purpose(route)).count();
    (order, by_design)
}

fn only_a_contact(reference: &str) -> bool {
    supply::names_a_connector(reference) || matches!(reference.trim_end_matches(|c: char| c.is_ascii_digit()), "TP" | "H")
}

fn hot_parts(board: &Board, thermal: &ThermalResult) -> Vec<Hot> {
    let columns = thermal.x_edges.len().saturating_sub(1);
    let mut found: Vec<Hot> = board
        .footprints
        .iter()
        .filter(|footprint| !only_a_contact(footprint.reference()) && footprint.pads.iter().any(|pad| pad.net > 0))
        .filter_map(|footprint| {
            let area = footprint_bbox(board, footprint, false)?;
            let bounds = [area.left(), area.top(), area.right(), area.bottom()];
            let layer = if footprint.layer == B_CU { thermal.layers.last() } else { thermal.layers.first() }?;
            let span = |edges: &[i32], low: i32, high: i32| edges.partition_point(|&edge| edge <= low).saturating_sub(1)..edges.partition_point(|&edge| edge < high);
            let mut most = f64::NEG_INFINITY;
            for row in span(&thermal.y_edges, bounds[1], bounds[3]) {
                for column in span(&thermal.x_edges, bounds[0], bounds[2]) {
                    if column < columns && let Some(Some(celsius)) = layer.celsius.get(row * columns + column) {
                        most = most.max(f64::from(*celsius));
                    }
                }
            }
            most.is_finite().then(|| Hot { part: footprint.reference().to_string(), celsius: most, bounds })
        })
        .collect();
    found.sort_by(|a, b| b.celsius.total_cmp(&a.celsius).then_with(|| a.part.cmp(&b.part)));
    found.truncate(HOT_PARTS);
    found
}

pub(super) fn base(board: &Board, schematic: &Schematic, stored: Option<&str>, earlier: Option<&Xray>, stop: &Stop) -> Result<Base, Failure> {
    let guessed = || guess_setup_with(board, schematic, &[]).map_err(Failure::Other);
    let (mut setup, rejected) = match stored.map(|text| from_file(text, board, schematic)) {
        Some(Ok(setup)) => (setup, None),
        Some(Err(reason)) => (guessed()?, Some(reason)),
        None => (guessed()?, None),
    };
    supply::add_loads(board, &mut setup);
    if setup.questions.is_empty() && stored.is_some() {
        setup.questions = guessed()?.questions.into_iter().filter(|question| !supply::answered(board, &setup, &question.net)).collect();
    }
    let known = measured(&setup);
    let options = ThermalOptions::default();
    let built = match earlier {
        Some(earlier) => earlier.rebuild(board, &setup, stop),
        None => Xray::build(board, &setup, stop),
    };
    let xray = Arc::new(built.map_err(Failure::from)?);
    let report = xray.report(known.then_some(&options)).map_err(Failure::from)?;
    let supply_volts = source_volts(&report.dc, &setup);
    let volts = known.then(|| Arc::new(board_picture(&report.dc, &setup)));
    let layer_of = |name: &str| report.dc.layers.iter().find(|field| field.layer == name).map_or(PcbLayerId(0), |field| field.layer_id);
    let heat = report.thermal.as_ref().map(|thermal| Arc::new(heat_picture(thermal, layer_of)));
    let hot = report.thermal.as_ref().map_or_else(Vec::new, |thermal| hot_parts(board, thermal));
    let (order, by_design) = ranked(&report, &supply_volts);
    let first = order.first().map(|&at| &report.paths[at]).map(|path| chip(&xray, path, supply_volts.get(&path.net).copied().unwrap_or(0.0))).transpose()?;
    Ok(Base { xray, setup, report, volts, heat, first, supply_volts, hot, order, by_design, rejected })
}

pub(super) fn basis_amps(route: &Route) -> f64 {
    route.limit_amps.filter(|amps| *amps > 0.0).unwrap_or(TEST_AMPS)
}

pub(super) fn chip(xray: &Xray, path: &Route, supply_volts: f64) -> Result<Arc<Picture>, Failure> {
    let layers = xray.field(path, basis_amps(path)).map_err(Failure::from)?;
    let picture = chip_picture(&DcResult { layers, ..DcResult::default() }, supply_volts);
    if picture.patches.is_empty() {
        return Err(Failure::Other(format!("No current can reach {} on {}: nothing joins it to a supply.", path.part, path.net)));
    }
    Ok(Arc::new(picture))
}

#[derive(Clone)]
pub(super) struct Piece {
    pub kind: PieceKind,
    pub part: Option<String>,
    pub layer: Option<String>,
    pub width_mm: Option<f64>,
    pub length_mm: f64,
    pub ends: Option<[[i32; 2]; 2]>,
    pub amount: f64,
}

fn rest(amount: f64) -> Piece {
    Piece { kind: PieceKind::Other, part: None, layer: None, width_mm: None, length_mm: 0.0, ends: None, amount }
}

pub(super) fn pieces_of(base: &Base, index: usize) -> Vec<Piece> {
    let Some(route) = base.report.paths.get(index) else { return Vec::new() };
    let volts_at = |pin: Option<&PinRef>| base.report.pins.iter().find(|found| Some(&found.pin) == pin).and_then(|found| found.volts);
    let across = |part: &str| {
        let link = base.setup.links.iter().find(|link| link.part == part)?;
        Some((volts_at(link.a.first())? - volts_at(link.b.first())?).abs() * 1e3)
    };
    let between = |layer: &str, [from, to]: [[i32; 2]; 2]| {
        let picture = base.volts.as_ref()?;
        let layer = base.report.dc.layers.iter().find(|field| field.layer == layer)?.layer_id;
        let lost = |at: [i32; 2]| picture.value_at(at.map(f64::from), layer).map(|(lost, _)| lost);
        Some((lost(from)? - lost(to)?).abs())
    };
    let mut found: Vec<Piece> = route
        .pieces
        .iter()
        .filter_map(|piece| {
            let ends = (piece.from != piece.to).then_some([piece.from, piece.to]);
            let amount = match (base.report.measured, piece.kind) {
                (false, _) => piece.ohms,
                (true, PieceKind::Part) => across(piece.part.as_deref()?)?,
                (true, PieceKind::Track | PieceKind::Zone) => between(piece.layer.as_deref()?, ends?)?,
                (true, _) => return None,
            };
            Some(Piece { kind: piece.kind, part: piece.part.clone(), layer: piece.layer.clone(), width_mm: piece.width_mm, length_mm: piece.length_mm, ends, amount })
        })
        .collect();
    if base.report.measured {
        let total = drop_of(&base.report, route) * 1e3;
        let named: f64 = found.iter().map(|piece| piece.amount).sum();
        if total - named > total * 0.005 {
            found.push(rest(total - named));
        }
    }
    found.sort_by(|a, b| b.amount.total_cmp(&a.amount));
    found.truncate(MOST_PIECES);
    found
}
