// Port of KiCad 10.0.8 pcbnew/teardrop/teardrop.cpp.

mod edit;
mod polygon;
#[cfg(test)]
mod tests;
mod tjunction;
mod utils;

pub use edit::{teardrop_anchors, track_links, update_teardrops_after_edit, DirtyCopper, TeardropEdit, ZoneAnchors};

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::geom::box2::Box2I;
use crate::geom::corner_strategy::CornerStrategy;
use crate::geom::seg::Seg;
use crate::geom::shape_arc::ShapeArc;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::stl_sort;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::libeval::drc_rule::DrcConstraintType;

use super::board::Board;
use super::board_connected_item::ItemRef;
use super::connectivity::ConnectivityData;
use super::drc::cache::max_clearance_value;
use super::drc::describe::track_length;
use super::drc::edge_clearance::Edge;
use super::drc::engine::{DrcEngine, RulesError};
use super::drc::geometry::zone_outline_poly_set;
use super::drc::rtree::DrcRtree;
use super::expr::item::ItemId;
use super::item::Drawing;
use super::expr::{ExprBoard, ExprState};
use super::layer::{Lset, PcbLayerId, B_MASK, F_CU, F_MASK};
use super::padstack::Teardrop;
use super::polyline::LineChain;
use super::track::{BoardTrack, Track};
use super::units::mm_to_iu;
use super::zone::{HatchStyle, IslandRemovalMode, TeardropType, Zone, ZoneConnection, ZoneFill};
use super::zone_fill::{expr_board, validate_rules, FillRules};

const MAGIC_TEARDROP_ZONE_ID: u32 = 30000;

const ZONE_BORDER_HATCH_MINDIST_MM: f64 = 0.1;

#[derive(Debug, Clone)]
struct TdTrack {
    index: Option<u32>,
    track: Track,
}

struct TeardropManager<'r> {
    rules: &'r FillRules<'r>,
    connectivity: &'r ConnectivityData,
    engine: &'r DrcEngine,
    max_error: i32,
    max_clearance: i32,
    tolerance: i32,
    tracks_rtree: DrcRtree,
    track_lookup_list: BTreeMap<i32, Vec<u32>>,
    created_td_list: Vec<u32>,
    foreign_ids: HashSet<Kiid>,
    copper_rtree: Option<DrcRtree>,
    zone_connection_cache: HashMap<(u32, PcbLayerId), Vec<BTreeSet<ItemRef>>>,
    pair_clearance_cache: HashMap<(u32, ItemId, PcbLayerId), i32>,
    track_keepouts: Vec<(Lset, Box2I, ShapePolySet)>,
    edges: Vec<Edge>,
    edge_shapes: Vec<crate::geom::shape::Shape>,
    edge_bound: i32,
    edge_clearance_cache: HashMap<(u32, usize), Option<i32>>,
    caches: Option<ExprState>,
}

pub fn update_teardrops(board: &mut Board, rules: &FillRules) -> Result<Option<ConnectivityData>, RulesError> {
    update_teardrops_with(board, rules, &BTreeSet::new())
}

pub fn update_teardrops_with(board: &mut Board, rules: &FillRules, other_ids: &BTreeSet<Kiid>) -> Result<Option<ConnectivityData>, RulesError> {
    validate_rules(board, rules)?;
    if board.legacy_teardrops {
        return Ok(None);
    }
    let zones = board.zones.len();
    board.zones.retain(|zone| !zone.is_teardrop_area());
    let unchanged = board.zones.len() == zones;
    Ok(rebuild(board, rules, None, rules.design.teardrop_t_junction.enabled.then_some(other_ids)).filter(|_| unchanged))
}

fn rebuild(board: &mut Board, rules: &FillRules, dirty: Option<&TeardropEdit>, t_junctions: Option<&BTreeSet<Kiid>>) -> Option<ConnectivityData> {
    let connectivity = ConnectivityData::build(board);
    let (engine, max_clearance, caches) = {
        let expr = expr_board(board, rules, &connectivity);
        let engine = DrcEngine::with_rules_text(&expr, rules.rules_text, rules.rules_name).0;
        let max_clearance = max_clearance_value(&engine, &expr);
        (engine, max_clearance, expr.into_state())
    };
    let mut manager = TeardropManager {
        rules,
        connectivity: &connectivity,
        engine: &engine,
        max_error: rules.design.max_error,
        max_clearance,
        tolerance: mm_to_iu(0.01),
        tracks_rtree: DrcRtree::new(),
        track_lookup_list: BTreeMap::new(),
        created_td_list: Vec::new(),
        foreign_ids: t_junctions.map_or_else(HashSet::new, |other_ids| board_item_ids(board).into_iter().chain(other_ids.iter().copied()).collect()),
        copper_rtree: None,
        zone_connection_cache: HashMap::new(),
        pair_clearance_cache: HashMap::new(),
        track_keepouts: Vec::new(),
        edges: Vec::new(),
        edge_shapes: Vec::new(),
        edge_bound: 0,
        edge_clearance_cache: HashMap::new(),
        caches: Some(caches),
    };
    manager.build_track_caches(board);
    for index in 0..board.tracks.len() as u32 {
        let BoardTrack::Track(track) = &board.tracks[index as usize] else { continue };
        let track = track.clone();
        let force_update = dirty.is_none_or(|dirty| dirty.tracks.contains(&track.uuid));
        let (pads, vias) = connectivity.connected_pads_and_vias(ItemRef::Track(index));
        for pad in pads {
            let ItemRef::Pad { footprint, pad } = pad else { unreachable!("a connected pad is a pad") };
            let uuid = board.footprints[footprint as usize].pads[pad as usize].uuid;
            if !force_update && !dirty.is_some_and(|dirty| dirty.pads_and_vias.contains(&uuid)) {
                continue;
            }
            manager.teardrops_on_pad(board, index, &track, footprint, pad);
        }
        for via in vias {
            let ItemRef::Track(via) = via else { unreachable!("a connected via is a track item") };
            let BoardTrack::Via(via_item) = &board.tracks[via as usize] else { unreachable!("a connected via is a via") };
            if !force_update && !dirty.is_some_and(|dirty| dirty.pads_and_vias.contains(&via_item.uuid)) {
                continue;
            }
            manager.teardrops_on_via(board, index, &track, via);
        }
    }
    if rules.design.teardrop_track.enabled && dirty.is_none_or(|dirty| !dirty.tracks.is_empty()) {
        manager.add_teardrops_on_tracks(board, dirty.map(|dirty| &dirty.tracks));
    }
    manager.set_teardrop_priorities(board);
    let mut created = !manager.created_td_list.is_empty();
    if t_junctions.is_some() {
        manager.created_td_list.clear();
        let first = board.zones.len();
        manager.add_teardrops_on_t_junctions(board);
        for zone in &mut board.zones[first..] {
            zone.t_junction = true;
        }
        manager.set_teardrop_priorities(board);
        created |= !manager.created_td_list.is_empty();
    }
    (!created).then_some(connectivity)
}

fn board_item_ids(board: &Board) -> HashSet<Kiid> {
    let mut ids: HashSet<Kiid> = HashSet::new();
    ids.extend(board.tracks.iter().map(|track| match track {
        BoardTrack::Track(track) => track.uuid,
        BoardTrack::Via(via) => via.uuid,
    }));
    ids.extend(board.zones.iter().filter(|zone| !zone.t_junction).map(|zone| zone.uuid));
    ids.extend(board.drawings.iter().map(|drawing| drawing.uuid()));
    ids.extend(board.groups.iter().map(|group| group.uuid));
    ids.extend(board.points.iter().map(|point| point.uuid));
    ids.extend(board.generators.iter().map(|generator| generator.uuid));
    let mut cells = |drawing: &Drawing| {
        if let Drawing::Table(table) = drawing {
            ids.extend(table.cells.iter().map(|cell| cell.textbox.uuid));
        }
    };
    board.drawings.iter().for_each(&mut cells);
    board.footprints.iter().flat_map(|footprint| &footprint.drawings).for_each(&mut cells);
    for footprint in &board.footprints {
        ids.insert(footprint.uuid);
        ids.extend(footprint.pads.iter().map(|pad| pad.uuid));
        ids.extend(footprint.drawings.iter().map(|drawing| drawing.uuid()));
        ids.extend(footprint.zones.iter().map(|zone| zone.uuid));
        ids.extend(footprint.groups.iter().map(|group| group.uuid));
        ids.extend(footprint.points.iter().map(|point| point.uuid));
        ids.extend(footprint.fields.iter().map(|field| field.text.uuid));
    }
    ids
}

fn teardrop_uuid(track: &Track, candidate: Kiid, slot: i32) -> Kiid {
    let mut uuid = Kiid::combine(&track.uuid, &candidate);
    for _ in 0..2 * slot {
        uuid.increment();
    }
    uuid
}

pub(super) fn mask_uuid_for(copper_uuid: Kiid) -> Kiid {
    let mut uuid = copper_uuid;
    uuid.increment();
    uuid
}

fn build_crossing_stub(track: &Track, crossed_pos: V2) -> TdTrack {
    let end = match track.mid {
        Some(mid) => ShapeArc::new(track.start, mid, track.end, 0).nearest_point(crossed_pos),
        None => Seg::new(track.start, track.end).nearest_point(crossed_pos),
    };
    let stub = Track {
        start: V2::ZERO,
        mid: None,
        end,
        width: track.width,
        layer: track.layer,
        has_solder_mask: track.has_solder_mask,
        local_solder_mask_margin: track.local_solder_mask_margin,
        net: track.net,
        locked: false,
        uuid: Kiid::NIL,
    };
    TdTrack { index: None, track: stub }
}

fn line_chain(points: &[V2]) -> LineChain {
    LineChain { shapes: crate::geom::point_shapes::PointShapes::plain(points.len()), points: points.to_vec(), arcs: Vec::new(), closed: true }
}

fn outline_of(points: &[V2]) -> ShapePolySet {
    let mut outline = ShapePolySet::new();
    outline.new_outline();
    for &point in points {
        outline.append(point, -1, -1);
    }
    outline
}

fn new_teardrop_zone(uuid: Kiid, variant: TeardropType, layer: PcbLayerId) -> Zone {
    let mut zone = Zone::new();
    zone.uuid = uuid;
    zone.net = 0;
    zone.teardrop_type = variant;
    zone.set_layer_set(Lset::of(&[layer]));
    zone.min_thickness = mm_to_iu(0.0254);
    zone.island_removal_mode = IslandRemovalMode::Never;
    zone.hatch_style = HatchStyle::NoHatch;
    zone.hatch_pitch = mm_to_iu(ZONE_BORDER_HATCH_MINDIST_MM);
    zone
}

fn create_teardrop(variant: TeardropType, points: &[V2], source: &Track, uuid: Kiid) -> Zone {
    let mut teardrop = new_teardrop_zone(uuid, variant, source.layer);
    teardrop.net = source.net;
    teardrop.clearance = 0;
    teardrop.pad_connection = ZoneConnection::Full;
    let outline = outline_of(points);
    let chain = line_chain(outline.coutline(0).cpoints());
    teardrop.outline = vec![chain.clone()];
    teardrop.fills.insert(source.layer, ZoneFill { outlines: vec![chain], islands: BTreeSet::new() });
    teardrop.is_filled = true;
    teardrop
}

impl<'r> TeardropManager<'r> {
    fn expr<'b>(&mut self, board: &'b Board) -> ExprBoard<'b>
    where
        'r: 'b,
    {
        let caches = self.caches.take().expect("the caches are back from the previous view");
        let mut expr = ExprBoard::with_state(board, self.rules.design, self.rules.net_settings, self.connectivity, caches);
        expr.untriangulated_teardrops = true;
        expr
    }

    fn put_back(&mut self, expr: ExprBoard) {
        self.caches = Some(expr.into_state());
    }

    fn teardrops_on_pad(&mut self, board: &mut Board, index: u32, track: &Track, footprint: u32, pad: u32) {
        let other = ItemId::Pad { footprint, pad };
        let (params, position, crossing) = {
            let p = &board.footprints[footprint as usize].pads[pad as usize];
            let params = p.teardrop;
            let pad_size = p.size(track.layer);
            let annular_width = pad_size.x.min(pad_size.y);
            if !params.enabled || !self.width_allows_teardrop(&params, track.width, annular_width) {
                return;
            }
            let start_hits_pad = p.hit_test_on_layer(track.start, 0, track.layer, self.max_error);
            let end_hits_pad = p.hit_test_on_layer(track.end, 0, track.layer, self.max_error);
            if start_hits_pad && end_hits_pad {
                return;
            }
            if start_hits_pad != end_hits_pad {
                let inside = if start_hits_pad { track.start } else { track.end };
                if utils::compute_chord_through_shape(board, self.max_error, track, other, track.layer, inside) < track.width {
                    return;
                }
            }
            if !params.on_pads_in_zones && self.are_items_in_same_zone(board, ItemRef::Pad { footprint, pad }, index, track) {
                return;
            }
            (params, p.pos, !start_hits_pad && !end_hits_pad && track.hit_test(p.pos, 0))
        };
        self.teardrops_on_anchor(board, &params, index, track, other, position, crossing);
    }

    fn teardrops_on_via(&mut self, board: &mut Board, index: u32, track: &Track, via: u32) {
        let other = ItemId::Track(via);
        let (params, position, crossing) = {
            let BoardTrack::Via(v) = &board.tracks[via as usize] else { unreachable!("a connected via is a via") };
            let params = v.teardrop;
            let annular_width = v.width(track.layer);
            if !params.enabled || !self.width_allows_teardrop(&params, track.width, annular_width) {
                return;
            }
            let start_hits_via = v.hit_test(track.start, 0);
            let end_hits_via = v.hit_test(track.end, 0);
            if start_hits_via && end_hits_via {
                return;
            }
            if start_hits_via != end_hits_via {
                let inside = if start_hits_via { track.start } else { track.end };
                if utils::compute_chord_through_shape(board, self.max_error, track, other, track.layer, inside) < track.width {
                    return;
                }
            }
            (params, v.pos, !start_hits_via && !end_hits_via && track.hit_test(v.pos, 0))
        };
        self.teardrops_on_anchor(board, &params, index, track, other, position, crossing);
    }

    fn width_allows_teardrop(&self, params: &Teardrop, track_width: i32, annular_width: i32) -> bool {
        !((params.max_width > 0 && track_width >= params.max_width)
            || track_width as f64 >= annular_width as f64 * params.best_width_ratio
            || track_width as f64 >= annular_width as f64 * params.filter_ratio)
    }

    #[allow(clippy::too_many_arguments)]
    fn teardrops_on_anchor(&mut self, board: &mut Board, params: &Teardrop, index: u32, track: &Track, other: ItemId, position: V2, crossing: bool) {
        let candidate = other.uuid(board);
        if crossing {
            let mut stub = build_crossing_stub(track, position);
            stub.track.start = track.end;
            let uuid = teardrop_uuid(track, candidate, 0);
            self.try_create_track_teardrop(board, params, TeardropType::ViaPad, &stub, index, other, position, uuid);
            stub.track.start = track.start;
            let uuid = teardrop_uuid(track, candidate, 1);
            self.try_create_track_teardrop(board, params, TeardropType::ViaPad, &stub, index, other, position, uuid);
        } else {
            let source = TdTrack { index: Some(index), track: track.clone() };
            let uuid = teardrop_uuid(track, candidate, 0);
            self.try_create_track_teardrop(board, params, TeardropType::ViaPad, &source, index, other, position, uuid);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn try_create_track_teardrop(
        &mut self,
        board: &mut Board,
        params: &Teardrop,
        variant: TeardropType,
        track: &TdTrack,
        source: u32,
        candidate: ItemId,
        position: V2,
        uuid: Kiid,
    ) -> bool {
        let expr = self.expr(board);
        let points = self.compute_fitted_teardrop_polygon(&expr, params, track, source, candidate, position);
        self.put_back(expr);
        let Some(points) = points else { return false };
        self.create_and_add_teardrop_with_mask(board, variant, &points, source, uuid);
        true
    }

    fn create_and_add_teardrop_with_mask(&mut self, board: &mut Board, variant: TeardropType, points: &[V2], source: u32, uuid: Kiid) {
        let BoardTrack::Track(source_track) = &board.tracks[source as usize] else { unreachable!("a teardrop source is a track") };
        let source_track = source_track.clone();
        let with_mask = source_track.has_solder_mask && source_track.layer.is_external_copper();
        board.zones.push(create_teardrop(variant, points, &source_track, uuid).into());
        self.foreign_ids.insert(uuid);
        if with_mask {
            self.foreign_ids.insert(mask_uuid_for(uuid));
        }
        let zone = board.zones.len() as u32 - 1;
        self.created_td_list.push(zone);
        let expr = self.expr(board);
        self.ensure_copper_index(&expr);
        self.copper_rtree.as_mut().expect("the copper index is built").insert(&expr, ItemId::Zone(zone), source_track.layer, 0, false);
        let mask = with_mask.then(|| self.create_teardrop_mask(&expr, variant, points, source, &source_track, uuid));
        self.put_back(expr);
        if let Some(mask) = mask {
            board.zones.push(mask.into());
        }
    }

    fn create_teardrop_mask(&self, expr: &ExprBoard, variant: TeardropType, points: &[V2], source: u32, track: &Track, uuid: Kiid) -> Zone {
        let layer = if track.layer == F_CU { F_MASK } else { B_MASK };
        let mut mask = new_teardrop_zone(mask_uuid_for(uuid), variant, layer);
        let mut outline = outline_of(points);
        let expansion = self.solder_mask_expansion(expr, source, track);
        if expansion != 0 {
            mask.min_thickness = mask.min_thickness.max(expansion);
            outline.inflate(expansion, CornerStrategy::AllowAcuteCorners, self.max_error, false);
        }
        if outline.outline_count() > 0 {
            mask.outline = std::iter::once(outline.coutline(0))
                .chain((0..outline.hole_count(0)).map(|hole| outline.chole(0, hole)))
                .map(|chain| line_chain(chain.cpoints()))
                .collect();
        }
        let fill = (0..outline.outline_count()).map(|i| line_chain(outline.coutline(i).cpoints())).collect();
        mask.fills.insert(layer, ZoneFill { outlines: fill, islands: BTreeSet::new() });
        mask.is_filled = true;
        mask
    }

    fn solder_mask_expansion(&self, expr: &ExprBoard, source: u32, track: &Track) -> i32 {
        let mut margin = if self.engine.has_rules_for_constraint_type(DrcConstraintType::SolderMaskExpansion) {
            let constraint = self.engine.eval_rules(expr, DrcConstraintType::SolderMaskExpansion, Some(ItemId::Track(source)), None, track.layer);
            if constraint.value.has_opt() { constraint.value.opt() } else { 0 }
        } else {
            track.local_solder_mask_margin.unwrap_or(expr.design.solder_mask_expansion)
        };
        if margin < 0 {
            margin = margin.max(-track.width / 2);
        }
        margin
    }

    fn set_teardrop_priorities(&self, board: &mut Board) {
        let mut created: Vec<(u32, f64)> =
            self.created_td_list.iter().map(|&z| (z, zone_outline_poly_set(&board.zones[z as usize]).area().abs())).collect();
        stl_sort::sort_by(&mut created, |a, b| {
            let (za, zb) = (&board.zones[a.0 as usize], &board.zones[b.0 as usize]);
            if za.first_layer() == zb.first_layer() {
                if a.1 != b.1 {
                    return a.1 > b.1;
                }
                return za.uuid < zb.uuid;
            }
            za.first_layer().0 < zb.first_layer().0
        });
        let created_set: BTreeSet<u32> = created.iter().map(|(z, _)| *z).collect();
        let mut taken: BTreeMap<i32, BTreeSet<u32>> = BTreeMap::new();
        for (z, zone) in board.zones.iter().enumerate() {
            if zone.is_teardrop_area() && !created_set.contains(&(z as u32)) {
                taken.entry(zone.first_layer().0).or_default().insert(zone.priority);
            }
        }
        let mut curr_layer = -1;
        let mut priority_base = MAGIC_TEARDROP_ZONE_ID;
        for (z, _) in created {
            let layer = board.zones[z as usize].first_layer().0;
            if layer != curr_layer {
                curr_layer = layer;
                priority_base = MAGIC_TEARDROP_ZONE_ID;
            }
            let layer_taken = taken.entry(curr_layer).or_default();
            while layer_taken.contains(&priority_base) && priority_base < u32::MAX {
                priority_base += 1;
            }
            board.zones[z as usize].priority = priority_base;
            if priority_base < u32::MAX {
                priority_base += 1;
            }
        }
    }

    fn add_teardrops_on_tracks(&mut self, board: &mut Board, dirty_tracks: Option<&BTreeSet<Kiid>>) {
        let mut params = self.rules.design.teardrop_track;
        let width = |board: &Board, t: u32| track_at(board, t).width;
        let groups: Vec<Vec<u32>> = std::mem::take(&mut self.track_lookup_list).into_values().collect();
        for mut sublist in groups {
            if sublist.len() <= 1 {
                continue;
            }
            stl_sort::sort_by(&mut sublist, |&a, &b| width(board, a) < width(board, b));
            let min_width = width(board, sublist[0]);
            let max_width = width(board, sublist[sublist.len() - 1]);
            if max_width == min_width {
                continue;
            }
            for ii in 0..sublist.len() - 1 {
                let index = sublist[ii];
                let track = track_at(board, index).clone();
                let track_len = track_length(&track) as i32;
                let track_needs_update = dirty_tracks.is_none_or(|dirty| dirty.contains(&track.uuid));
                params.filter_ratio = params.filter_ratio.max(0.1);
                let threshold = 1.0 / params.filter_ratio;
                let min_width = crate::geom::util::ki_round(track.width as f64 * threshold);
                for &candidate in &sublist[ii + 1..] {
                    let candidate_track = track_at(board, candidate).clone();
                    if min_width >= candidate_track.width || track_len <= candidate_track.width / 2 {
                        continue;
                    }
                    let mut position = candidate_track.start;
                    let mut match_points = is_point_on_ends(&track, position, self.tolerance);
                    if match_points == 0 {
                        position = candidate_track.end;
                        match_points = is_point_on_ends(&track, position, self.tolerance);
                    }
                    if match_points == 0 {
                        continue;
                    }
                    if !track_needs_update && !dirty_tracks.is_some_and(|dirty| dirty.contains(&candidate_track.uuid)) {
                        continue;
                    }
                    if self.pad_or_via_at(board, index, position) {
                        continue;
                    }
                    let uuid = teardrop_uuid(&track, candidate_track.uuid, 0);
                    let source = TdTrack { index: Some(index), track: track.clone() };
                    self.try_create_track_teardrop(board, &params, TeardropType::TrackEnd, &source, index, ItemId::Track(candidate), position, uuid);
                }
            }
        }
    }

    fn pad_or_via_at(&self, board: &Board, index: u32, position: V2) -> bool {
        let (pads, vias) = self.connectivity.connected_pads_and_vias(ItemRef::Track(index));
        let on_pad = pads.iter().any(|&pad| match pad {
            ItemRef::Pad { footprint, pad } => board.footprints[footprint as usize].pads[pad as usize].hit_test(position, 0, self.max_error),
            _ => false,
        });
        let on_via = vias.iter().any(|&via| match via {
            ItemRef::Track(via) => matches!(&board.tracks[via as usize], BoardTrack::Via(v) if v.hit_test(position, 0)),
            _ => false,
        });
        on_pad || on_via
    }
}

fn track_at(board: &Board, index: u32) -> &Track {
    match &board.tracks[index as usize] {
        BoardTrack::Track(track) => track,
        BoardTrack::Via(_) => unreachable!("a teardrop track is a segment or an arc"),
    }
}

const STARTPOINT: u32 = 1 << 9;
const ENDPOINT: u32 = 1 << 10;

fn is_point_on_ends(track: &Track, point: V2, min_dist: i32) -> u32 {
    let min_dist = if min_dist < 0 { track.width / 2 } else { min_dist };
    let mut result = 0;
    if min_dist == 0 {
        if track.start == point {
            result |= STARTPOINT;
        }
        if track.end == point {
            result |= ENDPOINT;
        }
    } else {
        if min_dist as f64 >= track.start.distance(point) {
            result |= STARTPOINT;
        }
        if min_dist as f64 >= track.end.distance(point) {
            result |= ENDPOINT;
        }
    }
    result
}
