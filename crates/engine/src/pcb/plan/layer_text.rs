// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) pcbnew/backplane/board_plan.cpp (PlanLayerChip, DescribePlanLayer).

use crate::geom::util::ki_round;
use crate::pcb::board::Board;
use crate::pcb::board_stackup::board_stackup;
use crate::pcb::layer::{B_CU, F_CU, LayerType, PcbLayerId, UNDEFINED_LAYER};
use crate::pcb::setup::{StackupItem, StackupItemType};

use super::BoardPlan;

fn um(nm: i32) -> String {
    format!("{} \u{b5}m", ki_round(f64::from(nm) / 1000.0))
}

pub fn layer_chip(board: &Board, layer: PcbLayerId) -> String {
    let copper = board.enabled_layers.cu_stack();
    let above = copper.iter().position(|&other| other == layer).unwrap_or(copper.len());
    format!("L{} \u{b7} {}", above + 1, board.layer_name(layer))
}

struct Side {
    name: String,
    dielectric: String,
    thickness: i32,
    plane: bool,
}

fn side<'a>(board: &Board, items: impl Iterator<Item = &'a StackupItem>) -> Option<Side> {
    let (mut thickness, mut dielectric) = (0, String::new());
    for item in items {
        match item.item_type {
            StackupItemType::Dielectric => {
                thickness += item.sublayers.iter().map(|sublayer| sublayer.thickness).sum::<i32>();
                let kind = item.type_name.to_lowercase();
                dielectric = if kind.is_empty() { um(thickness) } else { format!("{} {kind}", um(thickness)) };
            }
            StackupItemType::Copper => {
                let name = board.layer_name(item.layer);
                let upper = name.to_ascii_uppercase();
                let plane = board.layer_type(item.layer) == LayerType::Power || ["GND", "PWR", "VCC"].iter().any(|word| upper.contains(word));
                return Some(Side { name, dielectric, thickness, plane });
            }
            _ => {}
        }
    }
    None
}

pub fn describe_layer(board: &Board, layer: PcbLayerId, plan: Option<&BoardPlan>) -> String {
    if layer == UNDEFINED_LAYER || !layer.is_copper() {
        return String::new();
    }
    let stackup = board_stackup(board);
    let items = &stackup.items;
    let Some(at) = items.iter().rposition(|item| item.item_type == StackupItemType::Copper && item.layer == layer) else { return String::new() };
    let (above, below) = (side(board, items[..at].iter().rev()), side(board, items[at + 1..].iter()));
    let name = layer.name();
    let planned = plan.and_then(|plan| plan.layers.iter().find(|entry| entry.layer == name)).is_some_and(|entry| entry.role == "power");
    if board.layer_type(layer) == LayerType::Power || planned {
        let nearest = match (above, below) {
            (Some(above), Some(below)) => Some(if above.thickness <= below.thickness { above } else { below }),
            (above, below) => above.or(below),
        };
        return nearest.map_or_else(|| "Plane layer".to_owned(), |side| format!("Power plane, faces {} across {}", side.name, um(side.thickness)));
    }
    match (above, below) {
        (Some(above), Some(below)) if above.plane && below.plane => {
            format!("Stripline between {} ({}) and {} ({})", above.name, above.dielectric, below.name, below.dielectric)
        }
        (above, below) => {
            let below_is_plane = below.as_ref().is_some_and(|side| side.plane);
            let reference = if above.as_ref().is_some_and(|side| side.plane) || !below_is_plane { above.or(below) } else { below };
            reference.map_or_else(String::new, |side| {
                let kind = if layer == F_CU || layer == B_CU { "Microstrip" } else { "Signal" };
                format!("{kind} {} {} across {}", if side.plane { "over" } else { "next to" }, side.name, um(side.thickness))
            })
        }
    }
}
