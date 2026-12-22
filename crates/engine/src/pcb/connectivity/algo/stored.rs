use std::sync::Arc;

use rayon::prelude::*;

use super::triangulations::{same_outlines, ZoneLayers};
use crate::cache::{ktri, Cache, Key};
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::layer::PcbLayerId;
use crate::pcb::polyline::LineChain;

pub(super) fn with_stored_triangulations<T>(board: &Board, jobs: &[(usize, PcbLayerId)], cache: Option<Cache>, work: impl FnOnce() -> T) -> T {
    let missed = cache.filter(|_| !all_cached(board, jobs)).and_then(|cache| install_stored(board, jobs, cache));
    let result = work();
    if let Some((cache, key)) = missed {
        let map = board.zone_triangulations.entries.read().expect("no thread panics while it holds the zone triangulations");
        let fills: Vec<Option<Arc<ShapePolySet>>> = jobs.iter().map(|job| map.get(job).map(|entry| entry.0.clone()).filter(|poly| poly.is_triangulation_up_to_date())).collect();
        if fills.iter().any(Option::is_some) {
            ktri::store(cache, key, fills);
        }
    }
    result
}

fn outlines(board: &Board, (zone, layer): (usize, PcbLayerId)) -> &[LineChain] {
    board.zones[zone].fills.get(&layer).map_or(&[][..], |fill| &fill.outlines[..])
}

fn all_cached(board: &Board, jobs: &[(usize, PcbLayerId)]) -> bool {
    let map = board.zone_triangulations.entries.read().expect("no thread panics while it holds the zone triangulations");
    jobs.iter().all(|&job| map.get(&job).is_some_and(|(poly, _)| same_outlines(poly, outlines(board, job))))
}

fn install_stored(board: &Board, jobs: &[(usize, PcbLayerId)], cache: Cache) -> Option<(Cache, Key)> {
    let inputs: Vec<ktri::FillInput> = jobs
        .iter()
        .map(|&(zone, layer)| ktri::FillInput { zone, layer: layer.0, rings: outlines(board, (zone, layer)).iter().map(|outline| (&outline.points[..], outline.closed)).collect() })
        .collect();
    let key = ktri::key(&inputs);
    let rings: Vec<Vec<ktri::Ring>> = inputs.par_iter().map(|input| input.rings.iter().map(|&(points, _)| ktri::Ring::of(points)).collect()).collect();
    let Ok(fills) = ktri::load(&cache, &key, &rings) else { return Some((cache, key)) };
    let built: Vec<Option<Arc<ShapePolySet>>> = jobs
        .par_iter()
        .zip(fills)
        .map(|(&(zone, layer), polygons)| {
            let polygons = polygons?;
            let mut poly = board.zones[zone].fill_poly_set(layer);
            poly.install_triangulation(polygons);
            Some(Arc::new(poly))
        })
        .collect();
    let mut map = board.zone_triangulations.entries.write().expect("no thread panics while it holds the zone triangulations");
    for (&job, entry) in jobs.iter().zip(built) {
        if let Some(poly) = entry {
            if map.get(&job).is_none_or(|(current, _)| !same_outlines(current, outlines(board, job))) {
                map.insert(job, (poly, ZoneLayers::default()));
            }
        }
    }
    None
}

pub fn zone_triangulation_text(board: &Board) -> String {
    let map = board.zone_triangulations.entries.read().expect("no thread panics while it holds the zone triangulations");
    let mut jobs: Vec<(usize, PcbLayerId)> = map.keys().copied().collect();
    jobs.sort_by_key(|&(zone, layer)| (zone, layer.0));
    jobs.iter()
        .map(|job| {
            let (poly, _) = &map[job];
            let outlines: Vec<&[V2]> = (0..poly.outline_count()).map(|index| poly.coutline(index).cpoints()).collect();
            let polygons: Vec<String> = (0..poly.triangulated_poly_count()).map(|index| format!("{:?}", poly.triangulated_polygon(index as i32))).collect();
            format!("{} {} {} {outlines:?} {polygons:?}\n", job.0, job.1 .0, poly.is_triangulation_up_to_date())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pcb::board_connected_item::fill_outlines_poly_set;

    #[test]
    fn a_triangulation_is_reused_exactly_when_the_new_outlines_convert_to_its_outlines() {
        let (p, q) = (V2::new(0, 0), V2::new(5, 0));
        let mut chains = Vec::new();
        for len in 0..=4 {
            for bits in 0..1u32 << len {
                for closed in [false, true] {
                    let points: Vec<V2> = (0..len).map(|at| if bits >> at & 1 == 1 { q } else { p }).collect();
                    chains.push(LineChain { points, closed, ..LineChain::default() });
                }
            }
        }
        let converted = |chain: &LineChain| fill_outlines_poly_set(std::slice::from_ref(chain)).coutline(0).cpoints().to_vec();
        let mut reused = 0;
        for cached in &chains {
            let poly = fill_outlines_poly_set(std::slice::from_ref(cached));
            for new in &chains {
                let same = same_outlines(&poly, std::slice::from_ref(new));
                assert_eq!(same, converted(cached) == converted(new), "cached {cached:?} new {new:?}");
                reused += same as usize;
            }
        }
        assert!(reused > chains.len());
    }
}
