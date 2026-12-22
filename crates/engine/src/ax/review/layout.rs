use std::collections::BTreeMap;

use crate::font::strings::unescape_string;
use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::layer::{B_CU, F_CU, PcbLayerId};
use crate::pcb::pad::{Pad, PadAttrib, ZoneLayerOverride};
use crate::pcb::polyline::LineChain;
use crate::pcb::zone::{TeardropType, Zone};

use super::super::names::pad_label;
use super::{Cause, Evidence, Pass, Raw, TOMBSTONE_PAD_MM, count, listed};

fn inside(chain: &LineChain, p: V2) -> bool {
    let points = &chain.points;
    let mut crossing = false;
    for (k, a) in points.iter().enumerate() {
        let b = points[(k + 1) % points.len()];
        if (a.y > p.y) != (b.y > p.y) {
            let x = f64::from(a.x) + (f64::from(p.y) - f64::from(a.y)) * (f64::from(b.x) - f64::from(a.x)) / (f64::from(b.y) - f64::from(a.y));
            if f64::from(p.x) < x {
                crossing = !crossing;
            }
        }
    }
    crossing
}

fn solid_on(zone: &Zone, pad: &Pad, layer: PcbLayerId) -> bool {
    pad.zone_layer_override(layer) != ZoneLayerOverride::ForceNoZoneConnection && zone.fills.get(&layer).is_some_and(|fill| fill.outlines.iter().any(|outline| inside(outline, pad.pos)))
}

fn pours(board: &Board) -> impl Iterator<Item = (usize, &Zone)> {
    board.zones.iter().map(|zone| &**zone).enumerate().filter(|(_, zone)| !zone.is_rule_area && zone.net > 0 && zone.teardrop_type == TeardropType::None && zone.is_filled)
}

fn solid_zone(board: &Board, pad: &Pad) -> Option<(usize, Vec<String>)> {
    pours(board).filter(|(_, zone)| zone.net == pad.net).find_map(|(z, zone)| {
        let layers: Vec<String> = zone.fills.keys().filter(|&&layer| pad.is_on_layer(layer) && solid_on(zone, pad, layer)).map(|&layer| board.layer_name(layer)).collect();
        (!layers.is_empty()).then_some((z, layers))
    })
}

#[derive(Default)]
struct Joins {
    leads: Vec<String>,
    one_sided: Vec<String>,
    layers: Vec<String>,
    at: Option<V2>,
}

fn is_lead(pad: &Pad) -> bool {
    let number = pad.number.to_ascii_uppercase();
    !number.is_empty() && number != "SH" && !number.starts_with("MP")
}

pub(super) fn thermal(board: &Board) -> Pass {
    let mut looked_at = 0;
    let mut by_zone: BTreeMap<usize, Joins> = BTreeMap::new();
    let limit = (TOMBSTONE_PAD_MM * 1e6) as i32;
    for footprint in &board.footprints {
        let solid: Vec<Option<(usize, Vec<String>)>> = footprint.pads.iter().map(|pad| if pad.net > 0 { solid_zone(board, pad) } else { None }).collect();
        if footprint.pads.len() >= 2 {
            let mechanical = super::letters(footprint.reference()) == "H" || footprint.fpid.format().to_ascii_lowercase().replace(|c: char| !c.is_ascii_alphanumeric(), "").contains("mountinghole");
            for (p, pad) in footprint.pads.iter().enumerate().filter(|(_, pad)| pad.attribute == PadAttrib::Pth && pad.net > 0 && !mechanical && is_lead(pad)) {
                looked_at += 1;
                if let Some((zone, layers)) = &solid[p] {
                    let joins = by_zone.entry(*zone).or_default();
                    let name = pad_label(footprint, p);
                    if !joins.leads.contains(&name) {
                        joins.leads.push(name);
                    }
                    joins.layers.extend(layers.iter().filter(|layer| !joins.layers.contains(layer)).cloned().collect::<Vec<_>>());
                    joins.at.get_or_insert(pad.pos);
                }
            }
        }
        let small = footprint.pads.len() == 2
            && footprint.pads.iter().all(|pad| {
                let size = pad.padstack.copper_layer(if pad.is_on_layer(F_CU) { F_CU } else { B_CU }).shape.size;
                pad.attribute == PadAttrib::Smd && size.x <= limit && size.y <= limit
            });
        if small {
            looked_at += 1;
            if let (Some((zone, _)), None) | (None, Some((zone, _))) = (&solid[0], &solid[1]) {
                let joins = by_zone.entry(*zone).or_default();
                joins.one_sided.push(footprint.reference().to_owned());
                joins.at.get_or_insert(footprint.pos);
            }
        }
    }
    let mut found = Vec::new();
    for (z, joins) in by_zone {
        let zone = &board.zones[z];
        let net = unescape_string(board.net_name(zone.net));
        let at = joins.at.unwrap_or(V2::ZERO);
        if !joins.leads.is_empty() {
            let detail = format!("the {net} pour on {} joins {} solidly; a thermal relief keeps them solderable by hand", joins.layers.join(", "), count(joins.leads.len(), "through-hole lead"));
            let mut refs: Vec<String> = Vec::new();
            for lead in &joins.leads {
                let part = lead.split('.').next().unwrap_or(lead).to_owned();
                if !refs.contains(&part) {
                    refs.push(part);
                }
            }
            found.push(Raw::new(Cause::SolidLead, at, refs, vec![net.clone()], listed(&joins.leads, 4), detail, format!("set the {net} pour to thermal relief where it joins those leads")).sized(joins.leads.len() as f64).with_evidence(Evidence { measured: joins.leads.len() as f64, limit: 0.0, unit: "leads" }));
        }
        if !joins.one_sided.is_empty() {
            let detail = format!("the {net} pour joins one pad of {} solidly and not the other; those pads heat unevenly and the parts can tombstone", count(joins.one_sided.len(), "two-pad SMD part"));
            found.push(Raw::new(Cause::OneSidedPour, at, joins.one_sided.clone(), vec![net.clone()], listed(&joins.one_sided, 4), detail, format!("join both pads of each part through the {net} pour with the same relief")).sized(joins.one_sided.len() as f64).with_evidence(Evidence { measured: joins.one_sided.len() as f64, limit: 0.0, unit: "parts" }));
        }
    }
    Pass { looked_at, not_judged: 0, found }
}
