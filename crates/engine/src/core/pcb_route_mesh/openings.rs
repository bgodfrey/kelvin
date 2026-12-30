use std::collections::BTreeSet;

use crate::geom::shape::ErrorLoc;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::item::Drawing;
use crate::pcb::layer::{B_CU, B_MASK, F_CU, F_MASK, PcbLayerId};

use super::ground::fill_rows;
use super::lattice::Lattice;
use super::style::Style;
use super::walls::{Walls, block};

pub(in crate::core) fn bare_openings(board: &Board, mask: PcbLayerId, copper: PcbLayerId, room: i32) -> ShapePolySet {
    let error = board.design.max_error;
    let mut open = ShapePolySet::new();
    let drawings = board.drawings.iter().chain(board.footprints.iter().flat_map(|footprint| &footprint.drawings));
    for shape in drawings.filter_map(|drawing| match drawing {
        Drawing::Shape(shape) if shape.layer == mask => Some(shape),
        _ => None,
    }) {
        shape.base.transform_shape_to_polygon(&mut open, room, error, ErrorLoc::Outside, false);
    }
    for pad in board.footprints.iter().flat_map(|footprint| &footprint.pads).filter(|pad| pad.is_on_layer(mask) && !pad.is_on_layer(copper)) {
        pad.transform_shape_to_polygon(&mut open, mask, room, error, ErrorLoc::Outside, error);
    }
    open
}

fn bares_a_pad(board: &Board, copper: PcbLayerId, open: &ShapePolySet, but: i32) -> bool {
    let mut pads = board.footprints.iter().flat_map(|footprint| &footprint.pads);
    pads.any(|pad| but != pad.net && pad.is_on_layer(copper) && open.contains(pad.pos, -1, 0, false))
}

fn poured_net(board: &Board, copper: PcbLayerId, open: &ShapePolySet) -> Option<i32> {
    let zones: Vec<_> = board.zones.iter().filter(|zone| !zone.is_rule_area && zone.net > 0 && zone.layers.contains(copper)).collect();
    let mut nets: BTreeSet<i32> = BTreeSet::new();
    for &at in (0..open.outline_count()).flat_map(|outline| open.coutline(outline).cpoints()) {
        let over = zones.iter().filter(|zone| zone.outline.first().is_some_and(|edge| ShapeLineChain::from_points(&edge.points, true).point_inside(at, 0, false)));
        nets.extend(over.max_by_key(|zone| zone.priority).map(|zone| zone.net));
    }
    nets.pop_first().filter(|_| nets.is_empty())
}

pub(super) fn give_openings(board: &Board, bridged: &BTreeSet<Kiid>, lattice: &Lattice, style: &Style, walls: &mut Walls) {
    let error = board.design.max_error;
    let drawings = board.drawings.iter().chain(board.footprints.iter().flat_map(|footprint| &footprint.drawings));
    for shape in drawings.filter_map(|drawing| match drawing {
        Drawing::Shape(shape) if !bridged.contains(&shape.uuid) => Some(shape),
        _ => None,
    }) {
        let Some(&(_, copper)) = [(F_MASK, F_CU), (B_MASK, B_CU)].iter().find(|(mask, _)| *mask == shape.layer) else { continue };
        let Some(layer) = lattice.layer_index(copper) else { continue };
        let grown = |room: i32| {
            let mut open = ShapePolySet::new();
            shape.base.transform_shape_to_polygon(&mut open, room, error, ErrorLoc::Outside, false);
            open.fracture(true);
            open
        };
        let bare = grown(0);
        let Some(net) = poured_net(board, copper, &bare).filter(|&net| !bares_a_pad(board, copper, &bare, net)) else { continue };
        let Ok(owner) = u16::try_from(net) else { continue };
        let give = |cells: &mut [u16], room: i32| {
            let open = grown(room);
            for outline in 0..open.outline_count() {
                fill_rows(lattice, open.coutline(outline).cpoints(), |row| cells[row].iter_mut().for_each(|cell| block(cell, owner)));
            }
        };
        let flat = layer * lattice.flat..(layer + 1) * lattice.flat;
        give(&mut walls.track[flat.clone()], style.width[layer] / 2);
        if let Some(neck) = &mut walls.neck {
            give(&mut neck[flat], style.neck[layer] / 2);
        }
        give(&mut walls.via, style.via.0 / 2);
        if let Some(small) = &mut walls.small {
            give(small, style.small.0 / 2);
        }
        for (blind, cells) in lattice.blinds.iter().zip(&mut walls.blinds).filter(|(blind, _)| blind.holds(layer)) {
            give(cells, blind.diameter / 2);
        }
    }
}

pub(super) fn price_openings(board: &Board, lattice: &Lattice, [room, via]: [i32; 2], price: u16, history: &mut [u16]) {
    for (mask, copper) in [(F_MASK, F_CU), (B_MASK, B_CU)] {
        let Some(layer) = lattice.layer_index(copper) else { continue };
        let open = bare_openings(board, mask, copper, room);
        for outline in 0..open.outline_count() {
            fill_rows(lattice, open.coutline(outline).cpoints(), |cells| history[layer * lattice.flat..][cells].fill(price));
        }
        let open = bare_openings(board, mask, copper, via);
        for outline in 0..open.outline_count() {
            fill_rows(lattice, open.coutline(outline).cpoints(), |cells| history[lattice.nodes()..][cells].fill(price));
        }
    }
}
