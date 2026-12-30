use crate::geom::memo::Memo;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::ItemRef;
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::layer::PcbLayerId;
use crate::pcb::polyline::LineChain;

use super::{FillKey, FillState};

pub(super) fn published_outlines(fill: &ShapePolySet) -> Vec<LineChain> {
    (0..fill.outline_count())
        .map(|i| {
            let points = fill.coutline(i).cpoints().to_vec();
            LineChain { shapes: crate::geom::point_shapes::PointShapes::plain(points.len()), points, arcs: Vec::new(), closed: true }
        })
        .collect()
}

pub(super) fn cache_fill_triangulation(board: &Board, zone: usize, layer: PcbLayerId, fill: &ShapePolySet, memo: Option<&Memo>) {
    let compute = |poly: &mut ShapePolySet| {
        super::inner_pool().install(|| poly.cache_triangulation_memo(true, false, crate::geom::shape_poly_set::Threads::Pool, memo));
    };
    super::super::connectivity::algo::cache_zone_fill_triangulation(board, zone, layer, published_outlines(fill), compute);
}

pub(super) fn publish_fills(board: &mut Board, state: &FillState, items: &[FillKey]) {
    for &(z, layer) in items {
        let fill = &state.fills[&(z, layer)];
        board.zones[z].fills.entry(layer).or_default().outlines = published_outlines(fill);
    }
}

pub(super) fn refresh_zones_in_connectivity(connectivity: &mut ConnectivityData, board: &Board, zones: impl Iterator<Item = u32>) {
    let zones: Vec<u32> = zones.collect();
    for &z in &zones {
        connectivity.remove(board, ItemRef::Zone(z));
    }
    connectivity.add_zones(board, &zones);
}
