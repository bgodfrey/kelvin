use crate::calc::{coupled_microstrip, coupled_stripline, microstrip, stripline};
use crate::geom::V2;

use super::board::Board;
use super::board_stackup::board_stackup;
use super::layer::{LayerType, PcbLayerId, B_CU, F_CU};
use super::polyline::LineChain;
use super::setup::{Stackup, StackupItemType};
use super::zone::{TeardropType, Zone};

const FREQUENCY_HZ: f64 = 1e9;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineModel {
    Microstrip,
    BuriedMicrostrip,
    Stripline,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TrackImpedance {
    pub ohms: f64,
    pub delay_ps_per_cm: f64,
    pub model: LineModel,
    pub references: Vec<PcbLayerId>,
    pub stackup_from_board: bool,
    pub planes_assumed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoImpedance {
    LayerOutsideStackup,
    NoPlaneHere,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Slab {
    pub height_nm: f64,
    pub epsilon_r: f64,
    tan_delta: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Neighbour {
    pub layer: PcbLayerId,
    pub slab: Slab,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Section {
    pub copper_nm: f64,
    pub above: Option<Neighbour>,
    pub below: Option<Neighbour>,
}

pub fn typed_power_layers(board: &Board) -> Vec<PcbLayerId> {
    board.layers.iter().filter(|descr| descr.layer_type == LayerType::Power).filter_map(|descr| PcbLayerId::name_to_layer(&descr.name)).filter(|layer| layer.is_copper()).collect()
}

pub(super) fn pours(board: &Board) -> impl Iterator<Item = &Zone> {
    board.zones.iter().map(|zone| &**zone).filter(|zone| zone.net > 0 && !zone.is_rule_area && zone.teardrop_type == TeardropType::None)
}

pub fn track_impedance(board: &Board, layer: PcbLayerId, width: i32, pair_gap: Option<i32>, at: V2) -> Result<TrackImpedance, NoImpedance> {
    let planes: Vec<&Zone> = pours(board).collect();
    let assumed = planes.is_empty();
    let typed = typed_power_layers(board);
    let reference = |other: PcbLayerId, adjacent: bool| if assumed { adjacent } else { (typed.is_empty() || typed.contains(&other)) && planes.iter().any(|zone| covers(zone, other, at)) };
    let section = section(&board_stackup(board), layer, reference).ok_or(NoImpedance::LayerOutsideStackup)?;
    let metres = |nm: f64| nm * 1e-9;
    let width_m = metres(f64::from(width));
    let copper_m = metres(section.copper_nm);
    let outer = layer == F_CU || layer == B_CU;
    let ((ohms, delay_ps_per_cm), model, references) = match (section.above, section.below) {
        (Some(above), Some(below)) => {
            let plane_m = metres(above.slab.height_nm + section.copper_nm + below.slab.height_nm);
            let slab = blend(&[above.slab, below.slab]).ok_or(NoImpedance::LayerOutsideStackup)?;
            let line = match pair_gap {
                None => {
                    let z = stripline::analyse(&stripline::StriplineInput {
                        epsilon_r: slab.epsilon_r,
                        tan_delta: slab.tan_delta,
                        frequency_hz: FREQUENCY_HZ,
                        substrate_height_m: plane_m,
                        distance_to_top_plane_m: metres(above.slab.height_nm),
                        conductor_thickness_m: copper_m,
                        width_m,
                        ..stripline::StriplineInput::default()
                    });
                    (z.z0_ohm, z.unit_prop_delay_ps_per_cm)
                }
                Some(gap) => {
                    let z = coupled_stripline::analyse(&coupled_stripline::CoupledStriplineInput {
                        epsilon_r: slab.epsilon_r,
                        frequency_hz: FREQUENCY_HZ,
                        substrate_height_m: plane_m,
                        conductor_thickness_m: copper_m,
                        width_m,
                        spacing_m: metres(f64::from(gap)),
                        ..coupled_stripline::CoupledStriplineInput::default()
                    });
                    (z.z_diff_ohm, z.unit_prop_delay_odd_ps_per_cm)
                }
            };
            (line, LineModel::Stripline, vec![above.layer, below.layer])
        }
        (Some(only), None) | (None, Some(only)) => {
            let line = match pair_gap {
                None => {
                    let z = microstrip::analyse(&microstrip::MicrostripInput {
                        epsilon_r: only.slab.epsilon_r,
                        tan_delta: only.slab.tan_delta,
                        frequency_hz: FREQUENCY_HZ,
                        substrate_height_m: metres(only.slab.height_nm),
                        conductor_thickness_m: copper_m,
                        width_m,
                        ..microstrip::MicrostripInput::default()
                    });
                    (z.z0_ohm, z.unit_prop_delay_ps_per_cm)
                }
                Some(gap) => {
                    let z = coupled_microstrip::analyse(&coupled_microstrip::CoupledMicrostripInput {
                        epsilon_r: only.slab.epsilon_r,
                        tan_delta: only.slab.tan_delta,
                        frequency_hz: FREQUENCY_HZ,
                        substrate_height_m: metres(only.slab.height_nm),
                        conductor_thickness_m: copper_m,
                        width_m,
                        spacing_m: metres(f64::from(gap)),
                        ..coupled_microstrip::CoupledMicrostripInput::default()
                    });
                    (z.z_diff_ohm, z.unit_prop_delay_odd_ps_per_cm)
                }
            };
            (line, if outer { LineModel::Microstrip } else { LineModel::BuriedMicrostrip }, vec![only.layer])
        }
        (None, None) => return Err(NoImpedance::NoPlaneHere),
    };
    if !(ohms.is_finite() && ohms > 0.0) {
        return Err(NoImpedance::NoPlaneHere);
    }
    Ok(TrackImpedance { ohms, delay_ps_per_cm, model, references, stackup_from_board: board.design.has_stackup, planes_assumed: assumed })
}

pub(super) fn covers(zone: &Zone, layer: PcbLayerId, at: V2) -> bool {
    if !zone.layers.contains(layer) {
        return false;
    }
    match zone.fills.get(&layer) {
        Some(fill) => fill.outlines.iter().any(|outline| encloses(outline, at)),
        None => !zone.is_filled && zone.outline.iter().enumerate().fold(false, |held, (k, outline)| if k == 0 { encloses(outline, at) } else { held && !encloses(outline, at) }),
    }
}

fn encloses(chain: &LineChain, p: V2) -> bool {
    let points = &chain.points;
    let (x, y) = (f64::from(p.x), f64::from(p.y));
    (0..points.len()).fold(false, |inside, i| {
        let (a, b) = (points[i], points[(i + 1) % points.len()]);
        if (a.y > p.y) == (b.y > p.y) {
            return inside;
        }
        let (ax, ay, bx, by) = (f64::from(a.x), f64::from(a.y), f64::from(b.x), f64::from(b.y));
        inside != (x < (bx - ax) * (y - ay) / (by - ay) + ax)
    })
}

fn blend(slabs: &[Slab]) -> Option<Slab> {
    let height_nm: f64 = slabs.iter().map(|slab| slab.height_nm).sum();
    (height_nm > 0.0).then(|| Slab {
        height_nm,
        epsilon_r: slabs.iter().map(|slab| slab.epsilon_r * slab.height_nm).sum::<f64>() / height_nm,
        tan_delta: slabs.iter().map(|slab| slab.tan_delta * slab.height_nm).sum::<f64>() / height_nm,
    })
}

pub(super) fn section(stackup: &Stackup, layer: PcbLayerId, reference: impl Fn(PcbLayerId, bool) -> bool) -> Option<Section> {
    let copper: Vec<usize> = (0..stackup.items.len()).filter(|&i| stackup.items[i].item_type == StackupItemType::Copper).collect();
    let at = copper.iter().position(|&i| stackup.items[i].layer == layer)?;
    let between = |from: usize, to: usize| -> Option<Slab> {
        let slabs: Vec<Slab> = stackup.items[from + 1..to]
            .iter()
            .filter(|item| item.item_type == StackupItemType::Dielectric)
            .flat_map(|item| &item.sublayers)
            .map(|prms| Slab { height_nm: f64::from(prms.thickness), epsilon_r: prms.epsilon_r, tan_delta: prms.loss_tangent })
            .collect();
        blend(&slabs)
    };
    let own = copper[at];
    let nearest = |others: Vec<usize>| {
        others.into_iter().find(|&k| reference(stackup.items[copper[k]].layer, k.abs_diff(at) == 1)).and_then(|k| {
            let other = copper[k];
            Some(Neighbour { layer: stackup.items[other].layer, slab: between(other.min(own), other.max(own))? })
        })
    };
    Some(Section {
        copper_nm: f64::from(stackup.items[own].sublayers.first()?.thickness),
        above: nearest((0..at).rev().collect()),
        below: nearest((at + 1..copper.len()).collect()),
    })
}

#[cfg(test)]
#[path = "impedance_tests.rs"]
mod tests;
