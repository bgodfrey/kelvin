use std::borrow::Cow;
use std::collections::{BTreeSet, HashSet};
use std::f64::consts::FRAC_1_SQRT_2;

use serde_json::{Value, json};

use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::{ItemRef, fill_outlines_poly_set};
use crate::pcb::drc::code::DrcCode;
use crate::pcb::item_bbox::pad_bbox;
use crate::pcb::layer::{B_CU, F_CU, LayerType, PcbLayerId};
use crate::pcb::pad::Pad;
use crate::pcb::track::{BoardTrack, Track, Via};
use crate::router::pns_kicad_iface::net_handle;
use crate::router::router_tool::RouterTool;

use super::super::CommandError;
use super::super::pcb_route_spec::Spec;
use super::super::pcb_route_verify::window::Window;
use super::super::pcb_route_verify::{PLACEMENT, SIZES};
use super::Context;
use super::reach::{Reach, plane_sized, stub_layers};

pub(super) const STEP: i32 = 100_000;
pub(super) const VIA_PAD_GAP: i32 = 150_000;
const WINDOW_CHECKS: usize = 32;
const DIRECTIONS: [(i32, i32); 8] = [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (-1, 1), (1, -1), (-1, -1)];

pub(super) struct Addition {
    pub pad: ItemRef,
    pub(super) tracks: Vec<Track>,
    pub(super) vias: Vec<Via>,
    pub(super) to: &'static str,
    pub(super) at: V2,
}

impl Addition {
    pub(super) fn items(&self) -> impl Iterator<Item = BoardTrack> + '_ {
        self.tracks.iter().cloned().map(BoardTrack::Track).chain(self.vias.iter().cloned().map(BoardTrack::Via))
    }

    pub(super) fn end(&self) -> V2 {
        self.at
    }

    pub(super) fn described(&self) -> Value {
        json!({ "to": self.to, "at": [f64::from(self.at.x) / 1e6, f64::from(self.at.y) / 1e6] })
    }
}

#[derive(Default)]
pub(super) struct Refusals {
    rank: u8,
    pub(super) why: Cow<'static, str>,
}

impl Refusals {
    pub(super) fn note(&mut self, rank: u8, why: impl FnOnce() -> Cow<'static, str>) {
        if rank > self.rank {
            self.rank = rank;
            self.why = why();
        }
    }
}

pub(super) struct Stub {
    net: i32,
    pub(super) layer: PcbLayerId,
    pub(super) width: i32,
    diameter: i32,
    drill: i32,
}

impl Stub {
    pub(super) fn tracks(&self, path: &[V2]) -> Vec<Track> {
        path.windows(2)
            .map(|ends| Track {
                start: ends[0],
                mid: None,
                end: ends[1],
                width: self.width,
                layer: self.layer,
                has_solder_mask: false,
                local_solder_mask_margin: None,
                net: self.net,
                locked: false,
                uuid: Kiid::random(),
            })
            .collect()
    }

    fn via(&self, at: V2) -> Via {
        let mut via = Via::new();
        via.pos = at;
        via.net = self.net;
        via.padstack.copper_layer_mut(F_CU).shape.size = V2::new(self.diameter, self.diameter);
        via.padstack.drill.start = F_CU;
        via.padstack.drill.end = B_CU;
        via.padstack.drill.size = V2::new(self.drill, self.drill);
        via
    }
}

pub(super) struct Placer<'a> {
    pub(super) context: &'a Context,
    pub(super) board: Board,
    pub(super) planes: Vec<(i32, PcbLayerId, ShapePolySet)>,
    pub(super) spec: Spec,
    tool: Option<RouterTool>,
}

impl<'a> Placer<'a> {
    pub(super) fn new(context: &'a Context, board: Board, nets: &BTreeSet<i32>) -> Placer<'a> {
        let planes = board
            .zones
            .iter()
            .filter(|zone| !zone.is_rule_area && !zone.is_teardrop_area() && nets.contains(&zone.net))
            .flat_map(|zone| {
                zone.fills.keys().map(move |&layer| {
                    let islands: Vec<_> = {
                        let outlines = &zone.fills[&layer].outlines;
                        (0..outlines.len()).filter(|&index| plane_sized(outlines, index)).map(|index| outlines[index].clone()).collect()
                    };
                    (zone.net, layer, fill_outlines_poly_set(&islands))
                })
            })
            .collect();
        let inputs = &context.inputs;
        let spec = Spec::read(&board, inputs.board_file(), inputs.project_file(), inputs.rules(), nets, Some(&context.job));
        Placer { context, board, planes, spec, tool: None }
    }

    pub(super) fn place(&mut self, item: ItemRef) -> Result<Result<Option<Addition>, Cow<'static, str>>, CommandError> {
        let (pad, outward, layers) = {
            if Reach::new(&self.board, self.context.reach).covered(item) {
                return Ok(Ok(None));
            }
            let ItemRef::Pad { footprint, .. } = item else { unreachable!("only pads are fanned out") };
            let pad = super::is_pad(&self.board, item).expect("an open item is a pad").clone();
            let outward = pad.pos - self.board.footprint(footprint).pos;
            let layers = stub_layers(&self.board, &pad);
            (pad, outward, layers)
        };
        let mut refusals = Refusals::default();
        let name = self.board.net_name(pad.net).to_string();
        for layer in layers {
            if self.board.layer_type(layer) == LayerType::Power {
                refusals.note(1, || format!("{} is a power layer, which takes no tracks", self.board.layer_name(layer)).into());
                continue;
            }
            if !self.planes.iter().any(|(net, plane, fill)| *net == pad.net && *plane != layer && fill.outline_count() > 0) {
                refusals.note(1, || format!("{name} has no filled zone on another copper layer").into());
                continue;
            }
            if let Some(unit) = self.on_layer(item, &pad, outward, layer, &mut refusals)? {
                self.board.tracks.extend(unit.items());
                self.tool = None;
                return Ok(Ok(Some(unit)));
            }
        }
        Ok(Err(refusals.why))
    }

    pub(super) fn stub(&mut self, pad: &Pad, layer: PcbLayerId, from: V2) -> Result<Stub, CommandError> {
        let sizes = self.spec.sizes(pad.net, layer, from);
        let size = pad.size(layer);
        let narrowest = self.tool()?.board_min_track_width();
        let width = if sizes.explicit_width { sizes.width } else { sizes.width.min(size.x.min(size.y)).max(narrowest) };
        Ok(Stub { net: pad.net, layer, width, diameter: sizes.via_diameter, drill: sizes.via_drill })
    }

    fn on_layer(&mut self, item: ItemRef, pad: &Pad, outward: V2, layer: PcbLayerId, refusals: &mut Refusals) -> Result<Option<Addition>, CommandError> {
        let max_error = self.board.design.max_error;
        let from = if pad.hit_test(pad.pos, 0, max_error) { pad.pos } else { pad_bbox(pad, max_error).centre() };
        let stub = self.stub(pad, layer, from)?;
        let mut checks = WINDOW_CHECKS;

        let drops = Reach::new(&self.board, self.context.reach).drops(item, layer);
        for (at, to) in drops {
            for path in paths(from, at) {
                let unit = Addition { pad: item, tracks: stub.tracks(&path), vias: Vec::new(), to, at };
                if self.legal(&stub, &unit, &mut checks, refusals)? {
                    return Ok(Some(unit));
                }
            }
        }

        let gap = stub.diameter / 2 + VIA_PAD_GAP;
        let bbox = pad_bbox(pad, max_error);
        let limit = i32::try_from(bbox.width().max(bbox.height()) + i64::from(self.context.reach)).unwrap_or(i32::MAX);
        for at in sites(from, outward, limit) {
            if pad.hit_test(at, gap, max_error) || !pad.hit_test(at, self.context.reach, max_error) {
                refusals.note(2, || "no via site outside the pad is within reach".into());
                continue;
            }
            if !self.planes.iter().any(|(net, plane, fill)| *net == pad.net && *plane != layer && fill.contains(at, -1, 0, false)) {
                refusals.note(3, || "no filled plane copper of the net within reach".into());
                continue;
            }
            if self.crowded(&stub, at) {
                refusals.note(4, || "every site within reach is taken by a pad or via".into());
                continue;
            }
            let unit = Addition { pad: item, tracks: stub.tracks(&[from, at]), vias: vec![stub.via(at)], to: "new via", at };
            if self.legal(&stub, &unit, &mut checks, refusals)? {
                return Ok(Some(unit));
            }
            if checks == 0 {
                break;
            }
        }
        Ok(None)
    }

    fn crowded(&self, stub: &Stub, at: V2) -> bool {
        let max_error = self.board.design.max_error;
        let gap = stub.diameter / 2 + VIA_PAD_GAP;
        self.board.footprints.iter().flat_map(|footprint| &footprint.pads).any(|pad| pad.hit_test(at, gap, max_error))
            || self.board.tracks.iter().any(|item| {
                let BoardTrack::Via(via) = item else { return false };
                let apart = f64::from(via.pos.x - at.x).hypot(f64::from(via.pos.y - at.y));
                apart < f64::from((stub.diameter + via.width(F_CU)) / 2)
            })
    }

    pub(super) fn tool(&mut self) -> Result<&mut RouterTool, CommandError> {
        if self.tool.is_none() {
            self.tool = Some(self.context.inputs.build(&self.board)?);
        }
        Ok(self.tool.as_mut().expect("the router tool was just built"))
    }

    fn legal(&mut self, stub: &Stub, unit: &Addition, checks: &mut usize, refusals: &mut Refusals) -> Result<bool, CommandError> {
        if *checks == 0 {
            return Ok(false);
        }
        self.context.running()?;
        let net = net_handle(stub.net);
        let ruled_out = unit.tracks.iter().any(|track| !self.spec.allows_track(stub.net, track.layer, track.start) || !self.spec.allows_track(stub.net, track.layer, track.end))
            || unit.vias.iter().any(|via| !self.spec.allows_via(stub.net, via.pos));
        let tool = self.tool()?;
        let blocked = ruled_out
            || unit.tracks.iter().any(|track| !tool.segment_free(track.start, track.end, track.layer, net, track.width))
            || unit.vias.iter().any(|via| !tool.via_free(via.pos, net, stub.diameter, stub.drill));
        if blocked {
            refusals.note(5, || "other copper, holes, a keepout or a rule blocks every short path".into());
            return Ok(false);
        }
        *checks -= 1;
        let mut trial = self.board.clone();
        trial.zones.retain(|zone| zone.is_rule_area);
        trial.tracks.extend(unit.items());
        let mut rect = Box2I::by_corners(unit.at, unit.at);
        for track in &unit.tracks {
            rect.merge(&Box2I::by_corners(track.start, track.end));
        }
        let codes: Vec<DrcCode> = PLACEMENT.into_iter().chain(SIZES).filter(|&code| code != DrcCode::SoldermaskBridge).collect();
        let found = Window::new(&trial, &self.context.inputs)
            .check_edit(rect.inflated_by(stub.diameter.max(stub.width)), &codes, &self.context.job)
            .map_err(CommandError::Refused)?;
        let added: HashSet<Kiid> = unit.items().map(|item| item.uuid()).collect();
        match found.iter().find(|violation| violation.items.iter().any(|id| added.contains(id))) {
            Some(violation) => {
                refusals.note(6, || format!("DRC refuses every short path: {}", violation.code.title()).into());
                Ok(false)
            }
            None => Ok(true),
        }
    }
}

fn paths(from: V2, to: V2) -> Vec<Vec<V2>> {
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    let slant = dx.abs().min(dy.abs());
    let lean = V2::new(slant * dx.signum(), slant * dy.signum());
    if slant == 0 || dx.abs() == dy.abs() {
        return vec![vec![from, to]];
    }
    vec![vec![from, from + lean, to], vec![from, to - lean, to]]
}

pub(super) fn sites(from: V2, outward: V2, limit: i32) -> Vec<V2> {
    let mut sites = Vec::new();
    for (dx, dy) in DIRECTIONS {
        let diagonal = dx != 0 && dy != 0;
        let inward = -(i64::from(dx) * i64::from(outward.x) + i64::from(dy) * i64::from(outward.y)).signum();
        let unit = if diagonal { FRAC_1_SQRT_2 } else { 1.0 };
        for step in 1..=limit / STEP {
            let length = step * STEP;
            let along = (f64::from(length) * unit).round() as i32;
            if let (Some(x), Some(y)) = (from.x.checked_add(dx * along), from.y.checked_add(dy * along)) {
                sites.push(((length, diagonal, inward), V2::new(x, y)));
            }
        }
    }
    sites.sort_by_key(|&(key, _)| key);
    sites.into_iter().map(|(_, at)| at).collect()
}
