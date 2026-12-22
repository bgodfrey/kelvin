// Port of Backplane KiCad bp.17.3 pcbnew/router/pns_sketch_router.cpp (SKETCH_ROUTER::routeConnection: the grid
// searches, from the narrow corridor of a bundle's lane out to the whole board).

use std::collections::{BTreeSet, HashMap};
use std::f64::consts::SQRT_2;

use crate::geom::box2::Box2I;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::vector2d::V2;
use crate::router::pns_item::NetHandle;
use crate::router::pns_node::{NodeId, World};
use crate::router::pns_via::Via;

use super::commit::{ActiveCorridor, FoundRoute};
use super::connection::Job;
use super::field::SketchField;
use super::geometry::{exits_respected, simplify_exact};
use super::lanes::Lane;
use super::search::{Context, Found, GridSearch, Outcome, Params};
use super::{iface, trace, Routed, SketchExit, SketchRouter};

const WHOLE_BOARD: i32 = i32::MAX / 4;
const TILE_SHIFT: i32 = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Path {
    Free,
    Corridor,
    Lane,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExitKind {
    Strict,
    Relaxed,
    None,
}

#[derive(Clone, Copy)]
struct Attempt {
    margin: i32,
    path: Path,
    exits: ExitKind,
    group: usize,
}

struct Candidate {
    found: Found,
    attempt: Attempt,
    end_radius: i32,
    pitch: i32,
    cost: f64,
}

struct Guided {
    corridor: ShapeLineChain,
    corridor_half_width: i32,
    lane: Option<Lane>,
    lane_half_width: i32,
    plus_is_right: bool,
}

struct Hunt<'j> {
    job: &'j Job,
    guided: Option<&'j Guided>,
    span: Box2I,
    pitch: i32,
    fine_pitch: i32,
    direct: f64,
    tried: Vec<(Box2I, Path, ExitKind)>,
    exhausted: [bool; 3],
    candidates: Vec<Candidate>,
}

impl Guided {
    fn path(&self, path: Path) -> Option<(&ShapeLineChain, i32)> {
        match path {
            Path::Free => None,
            Path::Corridor => Some((&self.corridor, self.corridor_half_width)),
            Path::Lane => self.lane.as_ref().map(|lane| (&lane.path, self.lane_half_width)),
        }
    }
}

impl Job {
    fn exits(&self, kind: ExitKind) -> (&[SketchExit], &[SketchExit]) {
        match kind {
            ExitKind::Strict => (&self.strict.start, &self.strict.end),
            ExitKind::Relaxed => (&self.relaxed.start, &self.relaxed.end),
            ExitKind::None => (&[], &[]),
        }
    }

    fn spacing(&self) -> i32 {
        self.track.width + self.track.clearance
    }

    fn pitches(&self) -> (i32, i32) {
        ((self.spacing() / 2).max(1000), (self.spacing() / 4).max(1000))
    }

    fn base_margin(&self, span: &Box2I, pitch: i32) -> i32 {
        let quarter = (span.width().max(span.height()) / 4) as i32;
        (3 * (self.via_diameter + self.track.clearance)).max(quarter).max(15 * pitch).max(self.end_radius + 4 * pitch)
    }
}

fn end_reach(radius: i32, exits: &[SketchExit], pitch: i32) -> i32 {
    exits.iter().fold(radius.clamp(3 * pitch, 25 * pitch), |radius, exit| radius.max(exit.length + 4 * pitch))
}

fn turned(mut found: Found) -> Found {
    found.runs.reverse();
    found.run_layers.reverse();
    found.vias.reverse();
    found.via_kinds.reverse();
    for run in &mut found.runs {
        *run = run.reverse();
    }
    found
}

impl<'j> Hunt<'j> {
    fn new(job: &'j Job, guided: Option<&'j Guided>) -> Hunt<'j> {
        let (s, t) = (job.conn.start_pos, job.conn.end_pos);
        let mut span = Box2I::from_size(s, V2::ZERO);
        span.merge_point(t);
        if let Some(guided) = guided {
            span.merge(&guided.corridor.bbox(0));
            if let Some(lane) = &guided.lane {
                span.merge(&lane.path.bbox(0));
            }
        }
        let (pitch, fine_pitch) = job.pitches();
        let (dx, dy) = (f64::from((t.x - s.x).abs()), f64::from((t.y - s.y).abs()));
        Hunt {
            job,
            guided,
            span,
            pitch,
            fine_pitch,
            direct: dx.max(dy) + (SQRT_2 - 1.0) * dx.min(dy),
            tried: Vec::new(),
            exhausted: [false; 3],
            candidates: Vec::new(),
        }
    }

    fn window(&self, margin: i32, boundary: &Box2I) -> Box2I {
        let mut window = self.span;
        window.inflate_by(margin.min(2000000000 / 4));
        if boundary.width() > 0 {
            let boundary = boundary.inflated_by(self.pitch);
            if window.intersects(&boundary) {
                window = window.intersect(&boundary);
                window.merge_point(self.job.conn.start_pos);
                window.merge_point(self.job.conn.end_pos);
            }
        }
        window
    }

    fn exit_kind(&self, attempt: &Attempt) -> ExitKind {
        match attempt.exits {
            ExitKind::None => ExitKind::None,
            kind if self.job.exits(kind) == self.job.exits(ExitKind::Strict) => ExitKind::Strict,
            _ => ExitKind::Relaxed,
        }
    }
}

impl SketchRouter<'_> {
    fn guided(&mut self, world: &World<'_>, job: &Job) -> Option<Guided> {
        let spacing = job.spacing();
        let (_, fine_pitch) = job.pitches();
        let bundle = self.bundle_of[self.current].map_or(1, |bundle| self.bundles[bundle].members.len()) as i32;
        let offset = self.lane_offsets[self.current];
        let mut half_width = self.options.guide_half_width;
        if half_width <= 0 {
            half_width = (4 * spacing).max(bundle * spacing / 2 + 2 * spacing) + job.via_diameter + job.track.clearance;
        }
        let mut guided = Guided {
            corridor: self.oriented_corridor(&job.conn, 0.0),
            corridor_half_width: half_width,
            lane: None,
            lane_half_width: 0,
            plus_is_right: true,
        };
        if self.lane_pitch <= 0 {
            return Some(guided);
        }

        guided.lane = Some(self.lane_corridor(&job.conn, offset, &job.strict.start, &job.strict.end));
        if self.cancelled() || !self.progress.keep_going() {
            return None;
        }
        guided.lane_half_width = (self.lane_pitch * 3 / 4).max(3 * fine_pitch);

        let own = self.oriented_corridor(&job.conn, offset);
        let plus = self.oriented_corridor(&job.conn, offset + f64::from(self.lane_pitch));
        if own.segment_count() >= 1 && plus.point_count() >= 2 {
            let probe = plus.point_along((plus.length() / 2) as i32);
            let seg = own.csegment(own.nearest_segment(probe).max(0));
            guided.plus_is_right = (seg.b - seg.a).cross(probe - seg.a) > 0;
        }
        trace(|| format!("  {}: lane of {} points", iface(world).get_net_name(job.conn.net), guided.lane.as_ref().map_or(0, |lane| lane.path.point_count())));
        Some(guided)
    }

    fn commit_lane(&mut self, world: &mut World<'_>, node: NodeId, job: &Job, lane: &Lane) -> Option<Routed> {
        let k = job.preferred.filter(|k| self.soft.is_none() && !job.no_tracks[*k] && job.start_layers[*k] && job.end_layers[*k])?;
        let path = simplify_exact(&lane.path);
        let boundary = &self.options.boundary;
        if !self.is_route_shape_valid(&path)
            || path.cpoint(0) != job.conn.start_pos
            || path.clast_point() != job.conn.end_pos
            || !exits_respected(&path, Some(&job.strict.start), Some(&job.strict.end))
            || !(boundary.width() <= 0 || boundary.contains_box(&path.bbox(0)))
            || path.self_intersecting().is_some()
        {
            return None;
        }

        let (_, fine_pitch) = job.pitches();
        let cost = path.length() as f64 + f64::from(path.segment_count() - 1) * self.options.bend_cost * f64::from(fine_pitch);
        let route = FoundRoute {
            runs: &[path],
            run_layers: &[job.layers[k]],
            vias: Vec::new(),
            start_exits: &job.strict.start,
            end_exits: &job.strict.end,
            corridor: Some(ActiveCorridor { path: &lane.path, half_width: fine_pitch, start_room: fine_pitch, end_room: fine_pitch }),
        };
        let routed = self.commit_path(world, node, &job.conn, &job.track, route)?;
        self.stats.direct_lanes += 1;
        Some(Routed { cost, ..routed })
    }

    pub(super) fn route_guided(&mut self, world: &mut World<'_>, node: NodeId, job: &Job) -> Option<Routed> {
        let guided = self.guided(world, job)?;
        if let Some(lane) = &guided.lane {
            if let Some(routed) = self.commit_lane(world, node, job, lane) {
                return Some(routed);
            }
        }

        let mut hunt = Hunt::new(job, Some(&guided));
        let base = job.base_margin(&hunt.span, hunt.pitch);
        let attempts = if self.soft.is_some() {
            self.soft_attempts(base)
        } else {
            let mut plan = Vec::new();
            if guided.lane.is_some() {
                plan.push((base, Path::Lane, ExitKind::Strict));
            }
            plan.push((base, Path::Corridor, ExitKind::Strict));
            plan.push((base, Path::Corridor, ExitKind::Relaxed));
            plan.push((base * 3, Path::Free, ExitKind::Strict));
            plan.push((WHOLE_BOARD, Path::Free, ExitKind::Relaxed));
            if self.options.free_exits {
                plan.push((base * 3, Path::Free, ExitKind::None));
                plan.push((WHOLE_BOARD, Path::Free, ExitKind::None));
            }
            plan.into_iter().enumerate().map(|(group, (margin, path, exits))| Attempt { margin, path, exits, group }).collect()
        };
        self.hunt(world, node, &mut hunt, &attempts)
    }

    fn soft_attempts(&self, base: i32) -> Vec<Attempt> {
        let attempt = |margin: i32, group: usize| Attempt { margin, path: Path::Free, exits: ExitKind::None, group };
        vec![attempt(base * 4, 0), attempt(WHOLE_BOARD, 1)]
    }

    pub(super) fn route_free(&mut self, world: &mut World<'_>, node: NodeId, job: &Job) -> Option<Routed> {
        use ExitKind::{None, Relaxed, Strict};
        let mut hunt = Hunt::new(job, Option::None);
        let base = job.base_margin(&hunt.span, hunt.pitch);
        let attempts = if self.soft.is_some() {
            self.soft_attempts(base)
        } else {
            let plan: &[(i32, ExitKind, usize)] = if self.options.free_exits {
                &[
                    (base, None, 0),
                    (base, Strict, 0),
                    (base * 4, None, 1),
                    (base * 4, Strict, 1),
                    (base * 4, Relaxed, 1),
                    (WHOLE_BOARD, None, 2),
                    (WHOLE_BOARD, Relaxed, 2),
                ]
            } else {
                &[(base, Strict, 0), (base * 4, Strict, 1), (base * 4, Relaxed, 2), (WHOLE_BOARD, Relaxed, 3)]
            };
            plan.iter().map(|(margin, exits, group)| Attempt { margin: *margin, path: Path::Free, exits: *exits, group: *group }).collect()
        };
        self.hunt(world, node, &mut hunt, &attempts)
    }

    fn victims_of(&self, found: &Found) -> Option<BTreeSet<usize>> {
        found.soft_hits.iter().map(|hit| self.item_owner.get(hit).copied()).collect()
    }

    fn commit_cheapest(&mut self, world: &mut World<'_>, node: NodeId, hunt: &mut Hunt<'_>) -> Option<Routed> {
        let mut candidates = std::mem::take(&mut hunt.candidates);
        candidates.sort_by(|a, b| a.cost.partial_cmp(&b.cost).unwrap_or(std::cmp::Ordering::Equal));

        for candidate in candidates {
            if self.soft.is_some() {
                let Some(victims) = self.victims_of(&candidate.found) else { continue };
                for victim in victims {
                    self.rip_up(world, node, victim);
                    self.victims.push(victim);
                }
            }

            let job = hunt.job;
            let (start_exits, end_exits) = job.exits(candidate.attempt.exits);
            let placed = |(pos, kind): (&V2, &usize)| -> Via {
                let mut via = job.via_kinds[*kind].proto.clone();
                via.set_pos(*pos);
                via
            };
            let corridor = hunt.guided.and_then(|guided| guided.path(candidate.attempt.path)).map(|(path, half_width)| {
                let room = half_width.max(candidate.end_radius + 2 * candidate.pitch);
                ActiveCorridor { path, half_width, start_room: room, end_room: room }
            });
            let route = FoundRoute {
                runs: &candidate.found.runs,
                run_layers: &candidate.found.run_layers,
                vias: candidate.found.vias.iter().zip(&candidate.found.via_kinds).map(placed).collect(),
                start_exits,
                end_exits,
                corridor,
            };
            if let Some(routed) = self.commit_path(world, node, &job.conn, &job.track, route) {
                let detoured = hunt.guided.is_some() && candidate.attempt.path == Path::Free;
                return Some(Routed { cost: candidate.found.cost * f64::from(candidate.pitch), detoured, ..routed });
            }
        }
        None
    }

    fn params<'j>(&self, hunt: &Hunt<'j>, attempt: &Attempt, window: Box2I, pitch: i32) -> Params<'j> {
        let job = hunt.job;
        let guided = hunt.guided;
        let on_lane = attempt.path == Path::Lane;
        let lane = guided.and_then(|guided| guided.lane.as_ref()).filter(|_| on_lane);
        let corridor = guided.and_then(|guided| guided.path(attempt.path));
        let plus_is_right = guided.is_none_or(|guided| guided.plus_is_right);
        let (right, left) = if plus_is_right { (self.guard_plus, self.guard_minus) } else { (self.guard_minus, self.guard_plus) };
        let (start_exits, end_exits) = job.exits(attempt.exits);
        let on_preferred = job.preferred.is_some_and(|k| job.start_layers[k] && job.end_layers[k]);
        let ends_need_vias = guided.is_some() && !matches!(attempt.path, Path::Free);

        Params {
            net: job.conn.net,
            width: job.track.width,
            pitch,
            via_kinds: &job.via_kinds,
            no_tracks: &job.no_tracks,
            layers: &job.layers,
            start_layers: &job.start_layers,
            end_layers: &job.end_layers,
            start_exits,
            end_exits,
            start: job.conn.start_pos,
            end: job.conn.end_pos,
            end_radius: end_reach(job.end_radius, end_exits, pitch),
            min_via_spacing: job.via_diameter + job.track.clearance,
            hole_to_hole: job.track.hole_to_hole,
            via_zone_radius: if ends_need_vias { (job.end_radius + 4 * (job.via_diameter + job.track.clearance)).max(3000000) } else { 0 },
            preferred_layer: job.preferred,
            off_layer_cost: if guided.is_some() { 0.5 } else { 0.15 },
            window,
            corridor: corridor.map(|(path, _)| path),
            corridor_half_width: corridor.map_or(0, |(_, half_width)| half_width),
            center_cost: if on_lane { 3.0 } else { 0.0 },
            follow_order: false,
            guard_left: on_lane && left,
            guard_right: on_lane && right,
            free_radius_start: 0,
            free_radius_end: 0,
            corridor_start_room: lane.map_or(0, |lane| lane.start_room),
            corridor_end_room: lane.map_or(0, |lane| lane.end_room),
            ignore_nets: None,
            via_field: true,
            soft_cost: 10.0,
            orthogonal: self.orthogonal,
            allow_vias: self.options.allow_vias && !(on_lane && on_preferred),
            bend_cost: self.options.bend_cost,
            wrong_way_cost: if guided.is_some() || job.preferred.is_some() { 0.0 } else { self.options.wrong_way_cost },
            heuristic_weight: if on_lane { 1.0 } else { self.options.heuristic_weight },
            max_expansions: self.options.max_expansions,
            deadline: self.deadline,
        }
    }

    fn search(&mut self, world: &World<'_>, node: NodeId, hunt: &mut Hunt<'_>, attempt: &Attempt, params: &Params<'_>) -> Option<Found> {
        let key = (params.net, params.width);
        let mut field = self.fields.remove(&key).unwrap_or_else(|| SketchField::new(params.net, params.width));
        let outcome = self.search_both_ways(world, node, hunt, attempt, params, &mut field);
        self.fields.insert(key, field);
        outcome
    }

    fn search_both_ways(
        &mut self,
        world: &World<'_>,
        node: NodeId,
        hunt: &mut Hunt<'_>,
        attempt: &Attempt,
        params: &Params<'_>,
        field: &mut SketchField,
    ) -> Option<Found> {
        let options = &self.options;
        let tiles = &mut self.via_allowed_tiles;
        let progress = &mut self.progress;
        let mut allowed = |kind: usize, pos: V2| via_allowed(options, tiles, params.net, kind, pos);
        let mut ctx = Context {
            world,
            node,
            field: Some(field),
            soft: self.soft.as_ref(),
            stats: &mut self.stats,
            via_allowed: Some(&mut allowed),
            keep_going: &mut || progress.keep_going(),
        };

        let free = attempt.path == Path::Free;
        let exit_kind = hunt.exit_kind(attempt) as usize;
        let mut search = GridSearch::new(params.clone());
        let forward = search.end_reachable(&mut ctx);
        if !forward && (!free || !options.free_exits) {
            trace(|| format!("  {}: end unreachable (pitch {})", iface(world).get_net_name(params.net), params.pitch));
            return None;
        }

        let before = ctx.stats.expansions;
        let mut outcome = Outcome::Budget;
        if free {
            let back = Params {
                start: params.end,
                end: params.start,
                start_layers: params.end_layers,
                end_layers: params.start_layers,
                start_exits: params.end_exits,
                end_exits: params.start_exits,
                end_radius: end_reach(hunt.job.start_radius, params.start_exits, params.pitch),
                max_expansions: if forward { params.max_expansions.min(30000) } else { params.max_expansions },
                ..params.clone()
            };
            let mut back_search = GridSearch::new(back);
            if back_search.end_reachable(&mut ctx) {
                match back_search.run(&mut ctx) {
                    Outcome::Found(found) => outcome = Outcome::Found(turned(found)),
                    Outcome::Unreachable if !back_search.hit_window_edge() => {
                        outcome = Outcome::Unreachable;
                        hunt.exhausted[exit_kind] = true;
                    }
                    _ => {}
                }
            }
        }
        if matches!(outcome, Outcome::Budget) && forward {
            outcome = search.run(&mut ctx);
        }

        let expansions = ctx.stats.expansions - before;
        trace(|| {
            let (s, t) = (params.start, params.end);
            let result = match &outcome {
                Outcome::Found(_) => "found",
                Outcome::Unreachable => "unreachable",
                Outcome::Budget => "over budget",
            };
            format!(
                "  {} ({},{})->({},{}): {result}{}, corridor {}, exits {}, window {} x {}, pitch {}, {expansions} expansions",
                iface(world).get_net_name(params.net),
                s.x,
                s.y,
                t.x,
                t.y,
                if forward { "" } else { " (from the end only)" },
                attempt.path as i32,
                ["strict", "relaxed", "none"][exit_kind],
                params.window.width(),
                params.window.height(),
                params.pitch,
            )
        });

        match outcome {
            Outcome::Found(found) => Some(found),
            Outcome::Unreachable => {
                hunt.exhausted[exit_kind] |= free && !search.hit_window_edge();
                None
            }
            Outcome::Budget => None,
        }
    }

    fn hunt(&mut self, world: &mut World<'_>, node: NodeId, hunt: &mut Hunt<'_>, attempts: &[Attempt]) -> Option<Routed> {
        let guided = hunt.guided.is_some();
        for attempt in attempts {
            if self.cancelled() {
                return None;
            }
            if hunt.candidates.first().is_some_and(|first| first.attempt.group != attempt.group) {
                if let Some(routed) = self.commit_cheapest(world, node, hunt) {
                    return Some(routed);
                }
            }
            if !guided && self.soft.is_none() && self.options.free_exits && attempt.exits != ExitKind::None && hunt.candidates.is_empty() {
                continue;
            }

            let window = hunt.window(attempt.margin, &self.options.boundary);
            let exit_kind = hunt.exit_kind(attempt);
            let key = (window, attempt.path, exit_kind);
            if hunt.tried.contains(&key) || (attempt.path == Path::Free && hunt.exhausted[exit_kind as usize]) {
                continue;
            }
            hunt.tried.push(key);

            let mut pitch = if attempt.path == Path::Lane { hunt.fine_pitch } else { hunt.pitch };
            let cells = GridSearch::cell_count(&window, pitch) * hunt.job.layers.len();
            if cells > self.options.max_cells {
                pitch = (f64::from(pitch) * (cells as f64 / self.options.max_cells as f64).sqrt()) as i32 + 1;
            }

            let params = self.params(hunt, attempt, window, pitch);
            let Some(found) = self.search(world, node, hunt, attempt, &params) else { continue };

            let askew = if attempt.exits == ExitKind::None { 2.0 * f64::from(hunt.job.spacing()) } else { 0.0 };
            let cost = found.cost * f64::from(pitch) + askew;
            hunt.candidates.push(Candidate { found, attempt: *attempt, end_radius: params.end_radius, pitch, cost });

            if (attempt.exits != ExitKind::None || guided) && cost <= 1.15 * hunt.direct + f64::from(hunt.job.spacing()) {
                if let Some(routed) = self.commit_cheapest(world, node, hunt) {
                    return Some(routed);
                }
            }
        }
        if hunt.candidates.is_empty() { None } else { self.commit_cheapest(world, node, hunt) }
    }
}

type Tiles = HashMap<(NetHandle, usize, i32, i32), Option<bool>>;

fn via_allowed(options: &super::SketchOptions<'_>, tiles: &mut Tiles, net: NetHandle, kind: usize, pos: V2) -> bool {
    let (Some(allowed), Some(via)) = (&options.via_allowed, options.via_kinds.get(kind)) else { return true };
    let tile = (pos.x >> TILE_SHIFT, pos.y >> TILE_SHIFT);
    let known = tiles.entry((net, kind, tile.0, tile.1)).or_insert_with(|| {
        let size = 1 << TILE_SHIFT;
        let origin = V2::new(tile.0 * size, tile.1 * size);
        let corners = [(size / 2, size / 2), (0, 0), (size - 1, 0), (0, size - 1), (size - 1, size - 1)];
        let yes = corners.iter().filter(|(x, y)| allowed(via, net, origin + V2::new(*x, *y))).count();
        match yes {
            5 => Some(true),
            0 => Some(false),
            _ => None,
        }
    });
    known.unwrap_or_else(|| allowed(via, net, pos))
}
