use std::collections::BTreeMap;

use super::super::lattice::Lattice;
use super::{B_CU, BoardTrack, Desk, Draft, F_CU, ItemRef, Joins, MAX_LINK, PcbLayerId, RouterTool, STEP, V2, fine, nearby::reachable, segment};
use crate::geom::box2::Box2I;
use crate::pcb::connectivity::UnconnectedEdge;
use crate::router::pns_kicad_iface::net_handle;

const VIA_REACH: i32 = 2_700_000;
const MAX_EXIT: usize = 12;
const MARGIN: i32 = 6_000_000;

#[derive(Clone, Copy, PartialEq)]
enum Span {
    Pads,
    Lifted,
    Aligned,
    Existing(Option<PcbLayerId>),
}
impl Span {
    fn pitch(self, area: &Box2I, d: i64) -> i32 {
        match self {
            Self::Existing(_) if d < 12_000_000 => STEP,
            Self::Existing(_) if d >= 40_000_000 => 100_000,
            Self::Aligned if d <= 9_000_000 => fine::PITCH,
            Self::Aligned if area.size_max() <= 43_000_000 => STEP,
            Self::Aligned if area.size_max() >= 110_000_000 => 100_000,
            Self::Pads if area.size_max() > 70_000_000 => 100_000,
            _ => 50_000,
        }
    }
}

struct Exit {
    at: V2,
    copper: Vec<BoardTrack>,
}

impl Draft<'_> {
    pub(super) fn trace_width(&self, desk: &Desk<'_>, tool: &mut RouterTool, net: i32, layer: PcbLayerId, a: V2, b: V2) -> Option<i32> {
        let plan = desk.request.plan;
        if !plan.allows(net, layer) {
            return None;
        }
        let [class, _] = self.widths(net, layer)?;
        let handle = net_handle(net);
        let width = tool
            .board_min_track_width()
            .max((class + 1) / 2)
            .max(plan.net_intent(net).and_then(|i| i.width_nm.or(i.min_width_nm)).unwrap_or_default())
            .max(tool.width_rule_min(a, handle, layer).unwrap_or_default())
            .max(tool.width_rule_min(b, handle, layer).unwrap_or_default());
        (width > 0).then_some(width)
    }

    fn via_exits(
        &self,
        desk: &Desk<'_>,
        tool: &mut RouterTool,
        net: i32,
        layer: PcbLayerId,
        a: V2,
        b: V2,
        pitch: i32,
        aligned: bool,
    ) -> Option<Vec<Exit>> {
        let width = self.trace_width(desk, tool, net, layer, a, a)?;
        let (radius, step, phase) = if aligned { (3_000_000, pitch, self.mesh.lattice.origin) } else { (VIA_REACH, STEP, V2::new(0, 0)) };
        let (divide, separation, attempts_limit, exits_limit) = if aligned { (3, 200_000, 45, 14) } else { (2, 250_000, 32, MAX_EXIT) };
        let area = Box2I::by_corners(a, a).inflated_by(radius);
        let grid = Lattice::over(&area, step, phase, vec![layer]);
        let steps = reachable(desk, tool, &grid, layer, a, net, width)?;
        let mut choices = Vec::new();
        for (node, count) in steps.into_iter().enumerate() {
            if count == u32::MAX || count == 0 {
                continue;
            }
            let p = grid.at(node as u32);
            if (aligned || p.x % pitch == 0 && p.y % pitch == 0) && (p - a).euclidean_norm() <= radius {
                choices.push((count * step as u32 + (p - b).euclidean_norm() as u32 / divide, p));
            }
        }
        choices.sort_unstable();
        let mut out: Vec<Exit> = Vec::new();
        let mut mask = fine::ViaMask::default();
        let mut bans = BTreeMap::new();
        let mut attempts = 0;
        for (_, at) in choices {
            if desk.request.job.cancelled() {
                return None;
            }
            if out.iter().any(|e| (e.at - at).euclidean_norm() < separation) {
                continue;
            }
            if mask.blocked(desk, tool, &grid, net, at) {
                continue;
            }
            let Some(via) = self.drill(desk, tool, &mut bans, net, at) else { continue };
            attempts += 1;
            if attempts > attempts_limit {
                break;
            }
            let Some(mut copper) = self.links(desk, tool, &segment(net, layer, width, at, a), 800_000) else { continue };
            copper.push(via);
            out.push(Exit { at, copper });
            if out.len() == exits_limit {
                break;
            }
        }
        (!out.is_empty()).then_some(out)
    }

    fn group_exits(
        &self,
        desk: &Desk<'_>,
        tool: &mut RouterTool,
        joins: &Joins,
        net: i32,
        item: ItemRef,
        a: V2,
        b: V2,
        step: i32,
    ) -> Option<Vec<Exit>> {
        let own = joins.group_of(item).filter(|&g| g != 0)?;
        let mut found = Vec::new();
        for (i, t) in self.board.tracks.iter().enumerate() {
            let BoardTrack::Via(v) = t else { continue };
            if v.net == net
                && v.layer_pair() == (F_CU, B_CU)
                && (v.pos - a).euclidean_norm() <= 6_000_000
                && joins.group_of(ItemRef::Track(i as u32)) == Some(own)
            {
                found.push(v.pos);
            }
        }
        if !found.is_empty() {
            found.sort_by_key(|&p| ((p - a).squared_euclidean_norm(), p));
            return Some(found.into_iter().take(MAX_EXIT).map(|at| Exit { at, copper: Vec::new() }).collect());
        }
        let layer = [F_CU, B_CU].into_iter().find(|&l| self.board.item_layer_set(item).contains(l))?;
        self.via_exits(desk, tool, net, layer, a, b, step, true)
    }

    pub(super) fn rejoin(&self, desk: &Desk<'_>, tool: &mut RouterTool, edge: &UnconnectedEdge, joins: &Joins) -> Option<Vec<BoardTrack>> {
        let net = edge.net;
        if !self.can_drill(desk, net) || desk.request.plan.plane_nets.contains(&net) {
            return None;
        }
        let (a, b) = (edge.source_pos, edge.target_pos);
        let d = (a - b).euclidean_norm();
        let step = if d < 9_000_000 { fine::PITCH } else { STEP };
        let left = self.group_exits(desk, tool, joins, net, edge.source, a, b, step)?;
        let right = self.group_exits(desk, tool, joins, net, edge.target, b, a, step)?;
        self.trunk(desk, tool, net, [a, b], &left, &right, Span::Aligned)
    }

    pub(super) fn inner_link(&self, desk: &Desk<'_>, tool: &mut RouterTool, edge: &UnconnectedEdge) -> Option<Vec<BoardTrack>> {
        let net = edge.net;
        if !self.can_drill(desk, net) || desk.request.plan.plane_nets.contains(&net) {
            return None;
        }
        let (a, b) = (edge.source_pos, edge.target_pos);
        let face = |item| [F_CU, B_CU].into_iter().find(|&layer| self.board.item_layer_set(item).contains(layer));
        let (from, to) = (face(edge.source)?, face(edge.target)?);
        self.span(desk, tool, net, (a, Some(from)), (b, to))
    }

    pub(super) fn span(
        &self,
        desk: &Desk<'_>,
        tool: &mut RouterTool,
        net: i32,
        (a, from): (V2, Option<PcbLayerId>),
        (b, to): (V2, PcbLayerId),
    ) -> Option<Vec<BoardTrack>> {
        let fixed = from.is_none();
        let pitch = if fixed { STEP } else { Span::Pads.pitch(&Box2I::by_corners(a, b).inflated_by(MARGIN), i64::from((a - b).euclidean_norm())) };
        let left = match from {
            Some(layer) => self.via_exits(desk, tool, net, layer, a, b, pitch, false)?,
            None => vec![Exit { at: a, copper: Vec::new() }],
        };
        let right = self.via_exits(desk, tool, net, to, b, a, pitch, false)?;
        self.trunk(desk, tool, net, [a, b], &left, &right, if fixed { Span::Lifted } else { Span::Pads })
    }

    pub(super) fn existing_link(
        &self,
        desk: &Desk<'_>,
        tool: &mut RouterTool,
        net: i32,
        ends: [V2; 2],
        face: Option<PcbLayerId>,
    ) -> Option<Vec<BoardTrack>> {
        let [left, right] = ends.map(|at| [Exit { at, copper: Vec::new() }]);
        self.trunk(desk, tool, net, ends, &left, &right, Span::Existing(face))
    }

    fn trunk(
        &self,
        desk: &Desk<'_>,
        tool: &mut RouterTool,
        net: i32,
        [a, b]: [V2; 2],
        left: &[Exit],
        right: &[Exit],
        mode: Span,
    ) -> Option<Vec<BoardTrack>> {
        let d = i64::from((a - b).euclidean_norm());
        let (margin, limit, length) = match mode {
            Span::Lifted => (25_000_000, 4_700_000, 3 * d),
            Span::Existing(_) => (if d < 12_000_000 { 3_000_000 } else { 7_000_000 }, 2_600_000, (3 * d).max(MAX_LINK)),
            Span::Pads => (MARGIN, 3_000_000, 2 * d),
            Span::Aligned => (if d <= 9_000_000 { 7_000_000 } else { 11_000_000 }, 5_300_000, (2 * d).max(MAX_LINK)),
        };
        let area = Box2I::by_corners(a, b).inflated_by(margin);
        let pitch = mode.pitch(&area, d);
        let mut layers = self.mesh.lattice.layers.clone();
        let (phase, separation) = match mode {
            Span::Existing(face) => {
                layers.retain(|&l| face.is_none_or(|side| side == l));
                layers.sort_by_key(|&l| l == F_CU || l == B_CU);
                (a, 0)
            }
            Span::Aligned => (self.mesh.lattice.origin, 500_000),
            _ => (V2::new(0, 0), 1_000_000),
        };
        for layer in layers {
            if desk.request.job.cancelled() {
                return None;
            }
            if !matches!(mode, Span::Existing(_)) && (layer == F_CU || layer == B_CU) || desk.request.plan.planes().contains(&layer) {
                continue;
            }
            let Some(width) = self.trace_width(desk, tool, net, layer, a, b) else { continue };
            let grid = Lattice::over(&area, pitch, phase, vec![layer]);
            if grid.flat > limit {
                continue;
            }
            let node = |e: &Exit| {
                let (x, y) = grid.nearest(e.at);
                grid.node(0, x, y)
            };
            let sources: Vec<_> = left.iter().map(|e| (node(e), 0)).collect();
            let goals: Vec<_> = right.iter().map(node).collect();
            let Some(path) = fine::find(desk, tool, &grid, net, layer, width, &sources, &goals) else { continue };
            if path.len() < 2 || path.windows(2).map(|p| i64::from((p[0] - p[1]).euclidean_norm())).sum::<i64>() > length {
                continue;
            }
            let mut spec = desk.request.spec.borrow_mut();
            if !path.iter().all(|&at| spec.permits_track(net, layer, at, width)) {
                continue;
            }
            let source = left.iter().find(|e| grid.at(node(e)) == path[0])?;
            let dest = right.iter().find(|e| grid.at(node(e)) == path[path.len() - 1])?;
            if (source.at - dest.at).euclidean_norm() < separation {
                continue;
            }
            let mut copper = source.copper.clone();
            copper.extend(dest.copper.iter().cloned());
            copper.extend(path.windows(2).map(|p| BoardTrack::Track(segment(net, layer, width, p[0], p[1]))));
            if !copper.iter().any(|item| desk.request.plan.protect.kept(&self.board, item)) {
                return Some(copper);
            }
        }
        None
    }
}
