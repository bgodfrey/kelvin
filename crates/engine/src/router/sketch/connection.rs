// Port of Backplane KiCad bp.17.3 pcbnew/router/pns_sketch_router.cpp (SKETCH_ROUTER::routeConnection: the vias,
// layers and exits of a connection, and its direct trace).

use crate::geom::seg::Seg;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::vector2d::V2;
use crate::pcb::layer::{B_CU, F_CU};
use crate::router::pns_item::{ItemId, ItemRef, SOLID_T, VIA_T};
use crate::router::pns_layerset::PnsLayerRange;
use crate::router::pns_node::{NodeId, World};
use crate::router::pns_sizes_settings::SizesSettings;
use crate::router::pns_via::{Via, ViaType};

use super::commit::{FoundRoute, Track};
use super::geometry::{approach_paths, direction_of, exits_respected, simplify_exact};
use super::lanes::exit_tip;
use super::search::{line_blocked, ViaKind};
use super::{iface, Connection, Routed, SketchExit, SketchRouter};

pub(super) struct Exits {
    pub start: Vec<SketchExit>,
    pub end: Vec<SketchExit>,
}

pub(super) struct Job {
    pub conn: Connection,
    pub track: Track,
    pub via_kinds: Vec<ViaKind>,
    pub via_diameter: i32,
    pub layers: Vec<i32>,
    pub no_tracks: Vec<bool>,
    pub start_layers: Vec<bool>,
    pub end_layers: Vec<bool>,
    pub preferred: Option<usize>,
    pub strict: Exits,
    pub relaxed: Exits,
    pub start_radius: i32,
    pub end_radius: i32,
}

fn flashed_layers(world: &World<'_>, id: ItemId) -> Vec<i32> {
    let item = world.item(id);
    let iface = iface(world);
    let range = item.layers();
    (range.start()..=range.end())
        .filter(|layer| iface.is_pns_copper_layer(*layer) && (!item.of_kind(SOLID_T | VIA_T) || iface.is_flashed_on_layer(item, *layer)))
        .collect()
}

fn reach_radius(world: &World<'_>, id: ItemId, layer: i32, at: V2, spacing: i32) -> i32 {
    let corner = world.item(id).shape(layer).map_or(V2::ZERO, |shape| {
        let area = shape.bbox(0);
        let far = |a: i32, b: i32, center: i32| (a - center).abs().max((b - center).abs());
        V2::new(far(area.left(), area.right(), at.x), far(area.top(), area.bottom(), at.y))
    });
    corner.euclidean_norm() + 2 * spacing
}

fn exit_penalty(exits: &[SketchExit], out: Seg) -> i64 {
    let dir = direction_of(out.b - out.a);
    exits.iter().find(|exit| Some(exit.dir) == dir).map_or(0, |exit| i64::from(exit.penalty))
}

impl SketchRouter<'_> {
    fn connection_vias(&self, world: &World<'_>, conn: &Connection, sizes: &SizesSettings) -> Vec<ViaKind> {
        if self.options.via_kinds.is_empty() {
            let iface = iface(world);
            let layers = PnsLayerRange::new(iface.get_pns_layer_from_board_layer(F_CU.0), iface.get_pns_layer_from_board_layer(B_CU.0));
            let proto = Via::new(V2::ZERO, layers, sizes.via_diameter, sizes.via_drill, conn.net, ViaType::Through);
            return vec![ViaKind { proto, cost: self.options.via_cost, ends_only: false, in_pad: false }];
        }
        let kind = |kind: &super::SketchViaKind| {
            let ends_only = kind.via_type == ViaType::Microvia;
            let layers = PnsLayerRange::new(kind.layers.0, kind.layers.1);
            let proto = Via::new(V2::ZERO, layers, kind.diameter, kind.drill, conn.net, kind.via_type);
            ViaKind { proto, cost: kind.cost, ends_only, in_pad: ends_only || kind.in_pad }
        };
        self.options.via_kinds.iter().map(kind).collect()
    }

    pub(super) fn job(&self, world: &World<'_>, conn: &Connection, narrow: i32) -> Option<Job> {
        let mut sizes = self.import_sizes(world, conn)?;
        if narrow > 0 {
            sizes.track_width = narrow;
        }
        let track = Track {
            width: sizes.track_width.max(1),
            clearance: sizes.clearance.max(sizes.min_clearance),
            hole_to_hole: sizes.hole_to_hole,
        };
        let via_kinds = self.connection_vias(world, conn, &sizes);
        let via_diameter = via_kinds.iter().map(|kind| kind.proto.diameter(kind.proto.base.layers.start())).fold(0, i32::max);

        let start_layers = flashed_layers(world, conn.start);
        let end_layers = flashed_layers(world, conn.end);
        let mut layers = self.layers.clone();
        for item_layers in [&start_layers, &end_layers] {
            if !item_layers.iter().any(|layer| layers.contains(layer)) {
                layers.extend(item_layers);
                layers.sort_unstable();
                layers.dedup();
            }
        }
        if start_layers.is_empty() || end_layers.is_empty() || layers.is_empty() || conn.start_pos == conn.end_pos {
            return None;
        }

        let transit: Vec<i32> = self.options.transit_layers.iter().copied().filter(|layer| !layers.contains(layer)).collect();
        layers.extend(&transit);
        layers.sort_unstable();
        let local = |layer: i32| layers.iter().position(|known| *known == layer);
        let no_tracks: Vec<bool> = layers.iter().map(|layer| transit.contains(layer)).collect();
        let mask = |wanted: &[i32]| layers.iter().map(|layer| wanted.contains(layer) && !transit.contains(layer)).collect::<Vec<bool>>();
        let single = |layers: &[i32]| if let [only] = layers { local(*only) } else { None };
        let preferred = self.options.preferred_layer.and_then(local).or_else(|| single(&start_layers)).or_else(|| single(&end_layers));

        let exits = |strict: bool| Exits {
            start: self.pad_exits(world, conn.start, conn.start_pos, track.width, strict),
            end: self.pad_exits(world, conn.end, conn.end_pos, track.width, strict),
        };
        let spacing = track.width + track.clearance;
        Some(Job {
            conn: *conn,
            strict: exits(true),
            relaxed: exits(false),
            start_radius: reach_radius(world, conn.start, start_layers[0], conn.start_pos, spacing),
            end_radius: reach_radius(world, conn.end, end_layers[0], conn.end_pos, spacing),
            no_tracks,
            start_layers: mask(&start_layers),
            end_layers: mask(&end_layers),
            preferred,
            track,
            via_kinds,
            via_diameter,
            layers,
        })
    }

    fn shortest_direct(&mut self, world: &World<'_>, node: NodeId, job: &Job, layer: i32) -> Option<ShapeLineChain> {
        let (s, t) = (job.conn.start_pos, job.conn.end_pos);
        let (width, min_segment) = (job.track.width, (job.track.width + job.track.clearance) / 8);
        let starts: Vec<V2> = if job.strict.start.is_empty() { vec![s] } else { job.strict.start.iter().map(|exit| exit_tip(s, exit)).collect() };
        let mut best = None;
        let mut best_score = i64::MAX;

        for from in starts {
            for approach in approach_paths(from, t, &job.strict.end, self.orthogonal, min_segment) {
                let mut path = ShapeLineChain::new();
                path.append(s, false);
                for &pt in approach.cpoints() {
                    path.append(pt, false);
                }
                let path = simplify_exact(&path);
                if !self.is_route_shape_valid(&path) || !exits_respected(&path, Some(&job.strict.start), Some(&job.strict.end)) {
                    continue;
                }
                let score = path.length()
                    + exit_penalty(&job.strict.start, path.csegment(0))
                    + exit_penalty(&job.strict.end, path.csegment(-1).reversed());
                if score >= best_score {
                    continue;
                }
                self.stats.collision_checks += 1;
                if !line_blocked(world, node, &path, width, layer, job.conn.net) {
                    best_score = score;
                    best = Some(path);
                }
            }
        }
        best
    }

    fn direct_trace(&mut self, world: &mut World<'_>, node: NodeId, job: &Job) -> Option<Routed> {
        for (k, layer) in job.layers.iter().enumerate() {
            if !job.start_layers[k] || !job.end_layers[k] {
                continue;
            }
            let Some(path) = self.shortest_direct(world, node, job, *layer) else { continue };
            let cost = path.length() as f64;
            let route = FoundRoute {
                runs: &[path],
                run_layers: &[*layer],
                vias: Vec::new(),
                start_exits: &job.strict.start,
                end_exits: &job.strict.end,
                corridor: None,
            };
            if let Some(routed) = self.commit_path(world, node, &job.conn, &job.track, route) {
                return Some(Routed { cost, ..routed });
            }
        }
        None
    }

    fn narrowest(&self, world: &World<'_>, job: &Job) -> i32 {
        let mut narrow = self.options.min_track_width;
        let resolver = world.get_rule_resolver();
        for (pos, item) in [(job.conn.start_pos, job.conn.start), (job.conn.end_pos, job.conn.end)] {
            let layer = world.item(item).layers().start();
            let probe = super::field::track(job.conn.net, narrow, pos, pos, layer);
            let mut constraint = crate::router::pns_node::Constraint::default();
            let width = crate::router::pns_node::ConstraintType::Width;
            let found = resolver.is_some_and(|rules| rules.query_constraint(width, Some(ItemRef::from(&probe)), None, layer, &mut constraint));
            if found && constraint.value.has_min() {
                narrow = narrow.max(constraint.value.min());
            }
        }
        narrow
    }

    pub(super) fn route_connection(&mut self, world: &mut World<'_>, node: NodeId, conn: &Connection, narrow: i32) -> Option<Routed> {
        let job = self.job(world, conn, narrow)?;
        let guided = self.guide.point_count() >= 2;

        if !guided && self.soft.is_none() {
            if let Some(routed) = self.direct_trace(world, node, &job) {
                return Some(routed);
            }
        }
        let routed = if guided { self.route_guided(world, node, &job) } else { self.route_free(world, node, &job) };
        if routed.is_some() {
            return routed;
        }

        if narrow != 0 || self.options.guide.point_count() >= 2 || self.soft.is_some() || self.options.min_track_width <= 0 || self.cancelled() {
            return None;
        }
        let narrowest = self.narrowest(world, &job);
        if narrowest >= job.track.width {
            return None;
        }
        let routed = self.route_connection(world, node, conn, narrowest)?;
        self.narrowed += 1;
        Some(routed)
    }
}
