// Port of Backplane KiCad bp.17.3 pcbnew/router/pns_sketch_router.cpp (SKETCH_ROUTER::formBundles, searchSpine,
// activateBundle, bundlePitch and assignLanes).

use std::collections::{BTreeMap, BTreeSet};

use crate::geom::box2::Box2I;
use crate::geom::seg::Seg;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::vector2d::{V2, V2D};
use crate::router::pns_item::{ItemId, NetHandle};
use crate::router::pns_node::World;

use super::geometry::{cut_tight_loops, octilinear_guide};
use super::search::{Context, GridSearch, Outcome, Params};
use super::{trace, Bundle, Connection, SketchRouter};

pub(super) struct SpineEnds {
    pub from: V2,
    pub to: V2,
    pub free_from: i32,
    pub free_to: i32,
}

pub(super) struct Band<'a> {
    pub corridor: &'a ShapeLineChain,
    pub half_width: i32,
    pub center_cost: f64,
}

fn inside(at: V2D, center: V2D, radius: f64) -> bool {
    (at - center).euclidean_norm() <= radius
}

fn crossing(seg: &Seg, center: V2D, radius: f64) -> V2 {
    let (a, along) = (seg.a.to_v2d(), (seg.b - seg.a).to_v2d());
    let from_inside = inside(a, center, radius);
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..40 {
        let mid = (lo + hi) / 2.0;
        if inside(a + along * mid, center, radius) == from_inside {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    (a + along * hi).round()
}

fn clear_of_ends(path: &ShapeLineChain, ends: &SpineEnds, pitch: i32) -> ShapeLineChain {
    let start = (ends.from.to_v2d(), f64::from(ends.free_from));
    let end = (ends.to.to_v2d(), f64::from(ends.free_to));
    let at_start = |at: V2| inside(at.to_v2d(), start.0, start.1);
    let at_end = |at: V2| inside(at.to_v2d(), end.0, end.1);
    let cut = |seg: &Seg, at: V2| {
        let (center, radius) = if at_start(at) { start } else { end };
        crossing(seg, center, radius)
    };

    let mut spine = ShapeLineChain::new();
    for i in 0..path.segment_count() {
        let seg = path.csegment(i);
        let a_in = at_start(seg.a) || at_end(seg.a);
        let b_in = at_start(seg.b) || at_end(seg.b);
        if !a_in && spine.point_count() == 0 {
            spine.append(seg.a, false);
        }
        if a_in && !b_in {
            spine.append(cut(&seg, seg.a), false);
        }
        if !a_in && b_in {
            spine.append(cut(&seg, seg.b), false);
            break;
        }
        if !b_in {
            spine.append(seg.b, false);
        }
    }
    if spine.point_count() < 2 || spine.length() < 2 * i64::from(pitch) { path.clone() } else { spine }
}

impl SketchRouter<'_> {
    fn footprint_of(&self, world: &World<'_>, item: ItemId) -> Option<usize> {
        self.pad_footprints.get(&world.item(item).parent()?.uuid).copied()
    }

    pub(super) fn fit_guide(&mut self, world: &World<'_>, conns: &[Connection]) -> Bundle {
        let members: Vec<usize> = (0..conns.len()).collect();
        let mut guide = self.options.guide.clone();
        let pitch = self.bundle_pitch(world, conns, &members);

        if pitch > 0 {
            let width = (members.len() as i32 + 1) * pitch;
            let ends = width / 2 + 2 * pitch;
            guide = cut_tight_loops(&guide, width);
            let snapped = octilinear_guide(&guide, self.orthogonal, pitch.max(300000));

            for (half_width, center_cost) in [(width / 2 + 2 * pitch, 4.0), ((2 * width).max(3000000), 2.0)] {
                if snapped.point_count() < 2 || self.cancelled() {
                    break;
                }
                let ends = SpineEnds { from: snapped.cpoint(0), to: snapped.clast_point(), free_from: ends, free_to: ends };
                let band = Band { corridor: &snapped, half_width, center_cost };
                let fitted = self.search_spine(world, conns, &members, &ends, pitch, Some(&band));
                trace(|| format!("sketch fit, band {half_width}: {}", if fitted.is_some() { "found" } else { "blocked" }));
                if let Some(fitted) = fitted {
                    guide = fitted;
                    break;
                }
            }
        }
        Bundle { guide, lane_pitch: 0, members }
    }

    pub(super) fn form_bundles(&mut self, world: &World<'_>, conns: &mut [Connection]) {
        let mut groups: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
        for (i, conn) in conns.iter().enumerate() {
            if let (Some(a), Some(b)) = (self.footprint_of(world, conn.start), self.footprint_of(world, conn.end)) {
                if a != b {
                    groups.entry((a.min(b), a.max(b))).or_default().push(i);
                }
            }
        }

        for ((first, _), members) in groups {
            if self.cancelled() {
                break;
            }
            if members.len() < 3 {
                continue;
            }
            for &i in &members {
                if self.footprint_of(world, conns[i].start) != Some(first) {
                    conns[i] = conns[i].turned();
                }
            }

            let count = members.len() as f64;
            let middle = |at: fn(&Connection) -> V2| {
                let sum = members.iter().fold(V2D::new(0.0, 0.0), |sum, i| sum + at(&conns[*i]).to_v2d());
                let center = sum / count;
                let spread = members.iter().map(|i| (at(&conns[*i]).to_v2d() - center).euclidean_norm()).fold(0.0, f64::max);
                (center, spread)
            };
            let (start_center, start_spread) = middle(|conn| conn.start_pos);
            let (end_center, end_spread) = middle(|conn| conn.end_pos);

            if (end_center - start_center).euclidean_norm() < 1.5 * (start_spread + end_spread) {
                continue;
            }
            let pitch = self.bundle_pitch(world, conns, &members);
            if pitch <= 0 {
                continue;
            }

            let ends = SpineEnds {
                from: start_center.round(),
                to: end_center.round(),
                free_from: start_spread as i32 + 2 * pitch,
                free_to: end_spread as i32 + 2 * pitch,
            };
            let Some(guide) = self.search_spine(world, conns, &members, &ends, pitch, None).filter(|spine| spine.point_count() >= 2) else {
                trace(|| format!("no path for a bundle of {}", members.len()));
                continue;
            };
            trace(|| format!("bundle of {} along {} points", members.len(), guide.point_count()));
            self.bundles.push(Bundle { guide, lane_pitch: 0, members });
        }
    }

    fn search_spine(
        &mut self,
        world: &World<'_>,
        conns: &[Connection],
        members: &[usize],
        ends: &SpineEnds,
        bundle_pitch: i32,
        band: Option<&Band<'_>>,
    ) -> Option<ShapeLineChain> {
        let layer = self.options.preferred_layer.unwrap_or_else(|| {
            let range = world.item(conns[members[0]].start).layers();
            if range.start() == range.end() { range.start() } else { self.layers[0] }
        });
        let nets: BTreeSet<NetHandle> = members.iter().map(|i| conns[*i].net).collect();
        let width = (members.len() as i32 + 1) * bundle_pitch;
        let half_width = band.map_or(0, |band| band.half_width);

        let mut window = Box2I::from_size(ends.from, V2::ZERO);
        window.merge_point(ends.to);
        if let Some(band) = band {
            window.merge(&band.corridor.bbox(0));
        }
        let span = (ends.to - ends.from).euclidean_norm();
        window.inflate_by((span / 2).max(5000000).max(half_width));
        if self.options.boundary.width() > 0 && window.intersects(&self.options.boundary) {
            window = window.intersect(&self.options.boundary);
        }
        window.merge_point(ends.from);
        window.merge_point(ends.to);

        let mut pitch = bundle_pitch.max(width / 4);
        let cells = GridSearch::cell_count(&window, pitch);
        if cells > self.options.max_cells {
            pitch = (f64::from(pitch) * (cells as f64 / self.options.max_cells as f64).sqrt()) as i32 + 1;
        }

        let layers = [layer];
        let mut search = GridSearch::new(Params {
            net: NetHandle::NULL,
            width,
            pitch,
            via_kinds: &[],
            no_tracks: &[false],
            layers: &layers,
            start_layers: &[true],
            end_layers: &[true],
            start_exits: &[],
            end_exits: &[],
            start: ends.from,
            end: ends.to,
            end_radius: 3 * pitch,
            min_via_spacing: 0,
            hole_to_hole: 0,
            via_zone_radius: 0,
            preferred_layer: None,
            off_layer_cost: 0.0,
            window,
            corridor: band.map(|band| band.corridor),
            corridor_half_width: half_width,
            center_cost: band.map_or(0.0, |band| band.center_cost),
            follow_order: band.is_some(),
            guard_left: false,
            guard_right: false,
            free_radius_start: ends.free_from,
            free_radius_end: ends.free_to,
            corridor_start_room: 0,
            corridor_end_room: 0,
            ignore_nets: Some(&nets),
            via_field: true,
            soft_cost: 10.0,
            orthogonal: self.orthogonal,
            allow_vias: false,
            bend_cost: self.options.bend_cost,
            wrong_way_cost: 0.0,
            heuristic_weight: 1.5,
            max_expansions: 400000,
            deadline: self.deadline,
        });

        let outcome = search.run(&mut Context {
            world,
            node: World::ROOT,
            field: None,
            soft: None,
            stats: &mut self.stats,
            via_allowed: None,
            keep_going: &mut || self.progress.keep_going(),
        });
        let Outcome::Found(found) = outcome else { return None };
        Some(clear_of_ends(found.runs.first()?, ends, bundle_pitch)).filter(|spine| spine.point_count() >= 2)
    }

    pub(super) fn activate_bundle(&mut self, bundle: Option<usize>) {
        match bundle.map(|bundle| &self.bundles[bundle]) {
            Some(bundle) => {
                self.guide = bundle.guide.clone();
                self.lane_pitch = bundle.lane_pitch;
            }
            None => {
                self.guide.clear();
                self.lane_pitch = 0;
            }
        }
    }

    fn bundle_pitch(&self, world: &World<'_>, conns: &[Connection], members: &[usize]) -> i32 {
        let pitches = members.iter().filter_map(|member| {
            let sizes = self.import_sizes(world, &conns[*member])?;
            Some(sizes.track_width + sizes.clearance.max(sizes.min_clearance))
        });
        pitches.fold(0, i32::max)
    }

    pub(super) fn assign_lanes(&mut self, world: &World<'_>, conns: &[Connection], index: usize) {
        let members = self.bundles[index].members.clone();
        self.lane_pitch = self.bundle_pitch(world, conns, &members);
        self.guide = octilinear_guide(&self.bundles[index].guide, self.orthogonal, self.lane_pitch.max(300000));
        self.bundles[index].guide = self.guide.clone();
        self.bundles[index].lane_pitch = self.lane_pitch;

        if self.guide.point_count() < 2 || self.lane_pitch <= 0 || members.len() < 2 {
            return;
        }

        let first = (self.guide.cpoint(1) - self.guide.cpoint(0)).to_v2d();
        let last = (self.guide.clast_point() - self.guide.cpoint(-2)).to_v2d();
        if first.euclidean_norm() == 0.0 || last.euclidean_norm() == 0.0 {
            return;
        }
        let first = first / first.euclidean_norm();
        let last = last / last.euclidean_norm();
        let guide_start = self.guide.cpoint(0).to_v2d();
        let guide_end = self.guide.clast_point().to_v2d();
        let pitch = f64::from(self.lane_pitch);

        let mut rank: Vec<(usize, [f64; 3])> = members
            .iter()
            .map(|&i| {
                let conn = if self.guide_reversed(&conns[i]) { conns[i].turned() } else { conns[i] };
                let a = conn.start_pos.to_v2d() - guide_start;
                let b = conn.end_pos.to_v2d() - guide_end;
                let lateral_a = first.cross(a);
                let lateral_b = last.cross(b);
                let start = lateral_a.atan2(pitch.max(-first.dot(a)));
                let end = lateral_b.atan2(pitch.max(last.dot(b)));
                (i, [start + end, lateral_a + lateral_b, start])
            })
            .collect();
        rank.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));

        let center = (rank.len() - 1) as f64 / 2.0;
        for (r, (i, _)) in rank.iter().enumerate() {
            self.lane_offsets[*i] = (r as f64 - center) * pitch;
        }
    }
}
