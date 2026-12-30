use super::*;
use super::super::pad::ZoneLayerOverrides;
pub(super) fn set_conditional_flashing(board: &mut Board, board_cu: Lset, max_error: i32) {
    let zones: Vec<(usize, ShapePolySet, Box2I)> =
        board.zones.iter().enumerate().map(|(i, zone)| (i, zone_outline_poly_set(zone), zone_bbox(zone))).collect();
    let in_pour_keepout = |board: &Board, bbox: &Box2I, layer: PcbLayerId, point: crate::geom::V2| {
        zones.iter().any(|(i, outline, zone_bbox)| {
            let zone = &board.zones[*i];
            zone.is_rule_area
                && zone.has_keepout_parameters_set()
                && zone.do_not_allow_zone_fills
                && zone.layers.contains(layer)
                && zone.total_vertices() > 2
                && zone_bbox.intersects(bbox)
                && outline.contains(point, -1, 0, false)
        })
    };
    let highest_priority_zone = |board: &Board, bbox: &Box2I, layer: PcbLayerId, net: i32, test: &dyn Fn(&ShapePolySet) -> bool| {
        let mut highest = 0u32;
        let mut found: Option<usize> = None;
        for (i, outline, zone_bbox) in &zones {
            let zone = &board.zones[*i];
            if zone.is_rule_area || zone.priority < highest || !zone.layers.contains(layer) || zone.total_vertices() <= 2 {
                continue;
            }
            if !zone_bbox.intersects(bbox) || !test(outline) {
                continue;
            }
            if zone.priority > highest || zone.net == net {
                highest = zone.priority;
                found = Some(*i);
            }
        }
        found
    };

    let shared: &Board = &*board;
    let via_overrides: Vec<(usize, Vec<(PcbLayerId, ZoneLayerOverride)>)> = shared
        .tracks
        .par_iter()
        .enumerate()
        .filter_map(|(t, track)| {
            let BoardTrack::Via(via) = track else { return None };
            if !via.padstack.remove_unconnected() {
                return Some((t, Vec::new()));
            }
            let bbox = via.bounding_box();
            let center = via.pos;
            let hole_radius = via.drill_value(&shared.legacy, shared.net_name(via.net)) / 2 + 1;
            let test = |outline: &ShapePolySet| outline.contains(center, -1, hole_radius, false);
            let mut overrides = Vec::new();
            for layer in via.board_layer_set(shared).and(board_cu).seq() {
                if !via.conditionally_flashed(layer) {
                    continue;
                }
                let value = if in_pour_keepout(shared, &bbox, layer, center) {
                    ZoneLayerOverride::ForceNoZoneConnection
                } else {
                    let drill = &via.padstack.drill;
                    let start_end_only = via.padstack.unconnected_layer_mode == crate::pcb::padstack::UnconnectedLayerMode::StartEndOnly;
                    match highest_priority_zone(shared, &bbox, layer, via.net, &test) {
                        Some(z) if shared.zones[z].net == via.net && (!start_end_only || layer == drill.start || layer == drill.end) => {
                            ZoneLayerOverride::ForceFlashed
                        }
                        _ => ZoneLayerOverride::ForceNoZoneConnection,
                    }
                };
                overrides.push((layer, value));
            }
            Some((t, overrides))
        })
        .collect();

    let pad_overrides: Vec<(usize, usize, Vec<(PcbLayerId, ZoneLayerOverride)>)> = shared
        .footprints
        .par_iter()
        .enumerate()
        .flat_map_iter(|(f, fp)| {
            let (in_pour_keepout, highest_priority_zone) = (&in_pour_keepout, &highest_priority_zone);
            fp.pads.iter().enumerate().map(move |(p, pad)| {
                if !pad.padstack.remove_unconnected() {
                    return (f, p, Vec::new());
                }
                let bbox = pad.build_effective_shapes(max_error).bbox;
                let center = pad.pos;
                let test = |outline: &ShapePolySet| outline.contains(center, -1, 0, false);
                let mut overrides = Vec::new();
                for layer in pad.padstack.layer_set.and(board_cu).seq() {
                    if !pad.conditionally_flashed(layer) {
                        continue;
                    }
                    let value = if in_pour_keepout(shared, &bbox, layer, center) {
                        ZoneLayerOverride::ForceNoZoneConnection
                    } else {
                        match highest_priority_zone(shared, &bbox, layer, pad.net, &test) {
                            Some(z) if shared.zones[z].net == pad.net => ZoneLayerOverride::ForceFlashed,
                            _ => ZoneLayerOverride::ForceNoZoneConnection,
                        }
                    };
                    overrides.push((layer, value));
                }
                (f, p, overrides)
            })
        })
        .collect();

    for (t, overrides) in via_overrides {
        let mut value = ZoneLayerOverrides::default();
        value.extend(overrides);
        if matches!(&board.tracks[t], BoardTrack::Via(via) if via.zone_layer_overrides == value) {
            continue;
        }
        let BoardTrack::Via(via) = &mut board.tracks[t] else { unreachable!() };
        via.zone_layer_overrides = value;
    }
    for (f, p, overrides) in pad_overrides {
        let mut value = board.footprints[f].pads[p].zone_layer_overrides;
        value.reset_values();
        value.extend(overrides);
        if board.footprints[f].pads[p].zone_layer_overrides != value {
            board.footprints[f].pads[p].zone_layer_overrides = value;
        }
    }
}

pub(super) fn reevaluate_flashing(board: &mut Board, board_cu: Lset, memo: Option<&Memo>) {
    let querying = crate::pcb::drc::phase::phase("flashing: queries");
    let copper_count = board.copper_layer_count;
    let shared: &Board = &*board;
    let via_queries: Vec<(usize, PcbLayerId, i32, crate::geom::V2, i32)> = shared
        .tracks
        .par_iter()
        .enumerate()
        .flat_map_iter(|(t, track)| match track {
            BoardTrack::Via(via) => {
                let hole_radius = via.drill_value(&shared.legacy, shared.net_name(via.net)) / 2;
                let layers = via.layer_set(copper_count, shared.design.tent_vias_front, shared.design.tent_vias_back).and(board_cu).seq();
                layers.into_iter().filter(|&layer| via.zone_layer_override(layer) == ZoneLayerOverride::ForceFlashed).map(|layer| (t, layer, via.net, via.pos, hole_radius.max(via.width(layer) / 2))).collect::<Vec<_>>()
            }
            _ => Vec::new(),
        })
        .collect();
    let pad_queries: Vec<(usize, usize, PcbLayerId, i32, crate::geom::V2, i32)> = shared
        .footprints
        .par_iter()
        .enumerate()
        .flat_map_iter(|(f, fp)| {
            fp.pads.iter().enumerate().flat_map(move |(p, pad)| {
                let drill = pad.padstack.drill.size;
                let hole_radius = if drill.x > 0 && drill.y > 0 { drill.x.min(drill.y) / 2 } else { 0 };
                let layers = pad.padstack.layer_set.and(board_cu).seq();
                layers.into_iter().filter(move |&layer| pad.zone_layer_override(layer) == ZoneLayerOverride::ForceFlashed).map(move |layer| {
                    let size = pad.padstack.copper_layer(layer).shape.size;
                    (f, p, layer, pad.net, pad.pos, hole_radius.max(size.x.min(size.y) / 2))
                })
            })
        })
        .collect();
    let mut wanted: HashMap<(i32, PcbLayerId), Vec<(crate::geom::V2, i32)>> = HashMap::new();
    for &(_, layer, net, center, reach) in &via_queries {
        wanted.entry((net, layer)).or_default().push((center, reach));
    }
    for &(_, _, layer, net, center, reach) in &pad_queries {
        wanted.entry((net, layer)).or_default().push((center, reach));
    }
    let jobs: Vec<(&Zone, PcbLayerId)> = shared
        .zones
        .iter()
        .map(|zone| &**zone)
        .filter(|zone| !zone.is_rule_area)
        .flat_map(|zone| zone.layers.seq().map(move |layer| (zone, layer)))
        .filter_map(|(zone, layer)| {
            let queries = wanted.get(&(zone.net, layer))?;
            let bbox = zone_bbox(zone);
            queries.iter().any(|&(center, radius)| bbox.inflated_by(radius).contains(center)).then_some((zone, layer))
        })
        .collect();
    drop(querying);
    let indexing = crate::pcb::drc::phase::phase("flashing: indexes");
    let indexes: Vec<Option<Arc<PolyContainmentIndex>>> = jobs
        .par_iter()
        .map(|&(zone, layer)| {
            let outlines = zone.fills.get(&layer).map_or(&[][..], |fill| &fill.outlines[..]);
            let vertices: usize = outlines.iter().map(|outline| outline.points.len()).sum();
            let key = memo.filter(|memo| memo.worth_keeping(vertices as i32)).map(|memo| {
                let mut hasher = memo.hasher(8);
                hasher.word(outlines.len() as u64);
                for outline in outlines {
                    hasher.word(outline.points.len() as u64).flag(outline.closed);
                    for point in &outline.points {
                        hasher.word(u64::from(point.x as u32) | (u64::from(point.y as u32) << 32));
                    }
                }
                hasher.finish()
            });
            if let Some(index) = key.and_then(|key| memo?.get::<PolyContainmentIndex>(key)) {
                return Some(index);
            }
            let started = std::time::Instant::now();
            let fill = zone.fill_poly_set(layer);
            (!fill.is_empty()).then(|| {
                let mut index = PolyContainmentIndex::default();
                index.build(&fill);
                let index = Arc::new(index);
                if let (Some(key), Some(memo)) = (key, memo) {
                    let bytes = index.heap_bytes();
                    memo.put_arc(key, index.clone(), bytes, started.elapsed());
                }
                index
            })
        })
        .collect();
    drop(indexing);
    let _reaching = crate::pcb::drc::phase::phase("flashing: reaches");
    let mut filled: HashMap<(i32, PcbLayerId), Vec<(Box2I, Arc<PolyContainmentIndex>)>> = HashMap::new();
    for ((zone, layer), index) in jobs.into_iter().zip(indexes) {
        if let Some(index) = index {
            filled.entry((zone.net, layer)).or_default().push((zone_bbox(zone), index));
        }
    }
    let reaches = |net: i32, layer: PcbLayerId, center: crate::geom::V2, radius: i32| {
        filled
            .get(&(net, layer))
            .is_some_and(|zones| zones.iter().any(|(bbox, index)| bbox.inflated_by(radius).contains(center) && index.contains(center, radius)))
    };
    let changes: Vec<(usize, PcbLayerId)> = via_queries.par_iter().filter(|&&(_, layer, net, center, reach)| !reaches(net, layer, center, reach)).map(|&(t, layer, ..)| (t, layer)).collect();
    let pad_changes: Vec<(usize, usize, PcbLayerId)> = pad_queries.par_iter().filter(|&&(_, _, layer, net, center, reach)| !reaches(net, layer, center, reach)).map(|&(f, p, layer, ..)| (f, p, layer)).collect();
    for (t, layer) in changes {
        let BoardTrack::Via(via) = &mut board.tracks[t] else { unreachable!() };
        via.zone_layer_overrides.insert(layer, ZoneLayerOverride::ForceNoZoneConnection);
    }
    for (f, p, layer) in pad_changes {
        board.footprints[f].pads[p].zone_layer_overrides.insert(layer, ZoneLayerOverride::ForceNoZoneConnection);
    }
}

fn outline_edge_boxes(outline: &ShapePolySet) -> Vec<[i64; 4]> {
    let mut boxes = Vec::new();
    for chains in outline.cpolygons() {
        for chain in chains.iter() {
            let points = chain.cpoints();
            for (i, a) in points.iter().enumerate() {
                let b = points[(i + 1) % points.len()];
                boxes.push([i64::from(a.x.min(b.x)), i64::from(a.y.min(b.y)), i64::from(a.x.max(b.x)), i64::from(a.y.max(b.y))]);
            }
        }
    }
    boxes
}

fn edge_boxes_touch(edge_boxes: &[[i64; 4]], island: &ShapeLineChain) -> bool {
    let b = island.bbox(0);
    let (x0, y0, x1, y1) = (i64::from(b.left()) - 1, i64::from(b.top()) - 1, i64::from(b.right()) + 1, i64::from(b.bottom()) + 1);
    edge_boxes.iter().any(|e| e[0] <= x1 && e[2] >= x0 && e[1] <= y1 && e[3] >= y0)
}

struct BoardArea {
    outline: ShapePolySet,
    key: Option<u128>,
}

impl BoardArea {
    fn new(board_outline: &ShapePolySet, memo: Option<&Memo>) -> BoardArea {
        let mut outline = board_outline.clone();
        outline.clear_arcs();
        let key = memo.and_then(|memo| {
            let mut hasher = memo.hasher(10);
            hasher.poly(&outline).then(|| hasher.finish())
        });
        BoardArea { outline, key }
    }

    fn holds_under_half(&self, island: &ShapeLineChain, memo: Option<&Memo>) -> bool {
        let key = memo
            .zip(self.key)
            .filter(|(memo, _)| memo.worth_keeping(self.outline.total_vertices() + island.point_count()))
            .and_then(|(memo, outline)| {
                let mut hasher = memo.hasher(10);
                hasher.word(outline as u64).word((outline >> 64) as u64);
                hasher.chain(island).then(|| (memo, hasher.finish()))
            });
        if let Some(done) = key.and_then(|(memo, key)| memo.get::<bool>(key)) {
            return *done;
        }
        let started = std::time::Instant::now();
        let mut single = ShapePolySet::new();
        single.add_outline(island);
        let mut intersection = ShapePolySet::new();
        intersection.boolean_intersection_from(&self.outline, &single);
        let under_half = intersection.area() < island.area(true) / 2.0;
        if let Some((memo, key)) = key {
            memo.put(key, under_half, 0, started.elapsed());
        }
        under_half
    }
}

pub(super) fn remove_islands_outside_board(board: &Board, zones: &[u32], state: &mut FillState, memo: Option<&Memo>) {
    let board_cu = Lset::all_cu_mask(board.copper_layer_count);
    let mut keys: Vec<(FillKey, f64)> = Vec::new();
    for &z in zones {
        let zone = board.zone(z);
        let min_area = f64::from(zone.min_thickness) * f64::from(zone.min_thickness) * 3.0;
        for layer in zone.layers.and(board_cu).seq() {
            if state.fills.contains_key(&(z as usize, layer)) {
                keys.push(((z as usize, layer), min_area));
            }
        }
    }
    let area = BoardArea::new(&state.board_outline, memo);
    let outline = &state.board_outline;
    let edge_boxes = outline_edge_boxes(outline);
    let fills = &state.fills;
    let tests: Vec<(usize, i32)> = keys.iter().enumerate().flat_map(|(k, (key, _))| (0..fills[key].outline_count()).rev().map(move |jj| (k, jj))).collect();
    let outside: Vec<bool> = tests
        .par_iter()
        .map(|&(k, jj)| {
            let (key, min_area) = &keys[k];
            let test_poly = fills[key].coutline(jj);
            let island_area = test_poly.area(true);
            if island_area < *min_area {
                return false;
            }
            if !edge_boxes_touch(&edge_boxes, test_poly) {
                let inside = outline.contains(test_poly.cpoint(0), -1, 1, false);
                return !inside && 0.0 < island_area / 2.0;
            }
            area.holds_under_half(test_poly, memo)
        })
        .collect();
    for (&(k, jj), delete) in tests.iter().zip(outside) {
        if delete {
            state.fills.get_mut(&keys[k].0).expect("a listed fill exists").delete_polygon(jj);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::memo::DEFAULT_BUDGET_BYTES;

    fn square(x: i32, size: i32) -> ShapeLineChain {
        let mut chain = ShapeLineChain::new();
        for (px, py) in [(x, 0), (x + size, 0), (x + size, size), (x, size)] {
            chain.append(crate::geom::V2::new(px, py), false);
        }
        chain.set_closed(true);
        chain
    }

    fn board(size: i32) -> ShapePolySet {
        let mut set = ShapePolySet::new();
        set.add_outline(&square(0, size));
        set
    }

    #[test]
    fn the_island_outside_board_answer_from_the_memo_is_the_computed_one() {
        let memo = Memo::new(DEFAULT_BUDGET_BYTES, 1);
        for (board_size, x, under_half) in [(1000, 100, false), (1000, 900, true), (1000, 400, false), (500, 400, true)] {
            let area = BoardArea::new(&board(board_size), Some(&memo));
            for _ in 0..2 {
                assert_eq!(area.holds_under_half(&square(x, 300), Some(&memo)), under_half);
                assert_eq!(BoardArea::new(&board(board_size), None).holds_under_half(&square(x, 300), None), under_half);
            }
        }
        assert_eq!(memo.stats(), (4, 4));
    }
}
