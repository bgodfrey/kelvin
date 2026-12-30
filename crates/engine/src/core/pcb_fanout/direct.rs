use std::borrow::Cow;
use std::collections::BTreeMap;

use crate::geom::V2;
use crate::geom::seg::Seg;
use crate::pcb::board_connected_item::ItemRef;
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::item_bbox::pad_bbox;
use crate::pcb::layer::PcbLayerId;
use crate::pcb::pad::Pad;
use crate::router::pns_kicad_iface::net_handle;

use super::super::CommandError;
use super::super::pcb_route_mesh::blind::{Blind, Drilled};
use super::super::pcb_route_spec::Beside;
use super::place::{Addition, Placer, Refusals, STEP, Stub, VIA_PAD_GAP, sites};
use super::reach::{copper, stub_layers};

const RIM: usize = 16;
const INSET: i32 = 50_000;
const FARTHEST_CLEARANCE: i32 = 2_000_000;

struct Placed {
    net: i32,
    low: usize,
    high: usize,
    line: Seg,
    half: i32,
    hole: Option<i32>,
}

pub(super) struct Kinds {
    pub blinds: Vec<Blind>,
    pub in_pad: bool,
}

impl Kinds {
    pub(super) fn any(&self) -> bool {
        self.in_pad || !self.blinds.is_empty()
    }
}

struct Spot<'s> {
    item: ItemRef,
    pad: &'s Pad,
    from: V2,
    layer: PcbLayerId,
    start: usize,
    inside: bool,
}

struct Direct<'p, 'a, 'k> {
    placer: &'p mut Placer<'a>,
    kinds: &'k Kinds,
    layers: Vec<PcbLayerId>,
    drilled: Drilled,
    pads: Vec<(V2, f64, ItemRef)>,
    placed: Vec<Placed>,
    hole_to_hole: i32,
    hole_clearance: i32,
}

pub(super) type Refused = Vec<(ItemRef, Cow<'static, str>)>;

pub(super) fn place(placer: &mut Placer, open: &[ItemRef], kinds: &Kinds) -> Result<(Vec<Addition>, Refused), CommandError> {
    let layers = placer.board.enabled_layers.cu_stack();
    let max_error = placer.board.design.max_error;
    let pads = (0..).zip(placer.board.footprints.iter()).flat_map(|(footprint, owner)| {
        (0..).zip(owner.pads.iter()).map(move |(pad, item)| (item.pos, f64::from(item.bounding_radius(max_error)), ItemRef::Pad { footprint, pad }))
    }).collect();
    let mut direct = Direct {
        drilled: Drilled::of(&placer.board, &layers),
        hole_to_hole: placer.tool()?.hole_to_hole_min(),
        hole_clearance: BoardDesignSettings::load(placer.context.inputs.project_file(), &placer.board).hole_clearance,
        placer,
        kinds,
        layers,
        pads,
        placed: Vec::new(),
    };
    let mut units = Vec::new();
    let mut left: Vec<ItemRef> = open.to_vec();
    let mut refusals: BTreeMap<ItemRef, Refusals> = BTreeMap::new();
    for inside in [true, false] {
        if inside && !kinds.in_pad {
            continue;
        }
        for item in std::mem::take(&mut left) {
            direct.placer.context.running()?;
            match direct.path(item, inside, refusals.entry(item).or_default())? {
                Some(unit) => units.push(unit),
                None => left.push(item),
            }
        }
    }
    Ok((units, left.into_iter().map(|item| (item, refusals.remove(&item).unwrap_or_default().why)).collect()))
}

fn apart(a: V2, b: V2) -> f64 {
    f64::from(a.x - b.x).hypot(f64::from(a.y - b.y))
}

fn stacks<'k>(kinds: &'k [Blind], from: usize) -> Vec<Vec<&'k Blind>> {
    let mut found: Vec<Vec<&Blind>> = kinds.iter().filter(|kind| kind.low == from || kind.high == from).map(|kind| vec![kind]).collect();
    let mut next = 0;
    while next < found.len() {
        let stack = found[next].clone();
        let last = stack[stack.len() - 1];
        let grown = kinds.iter().filter(|kind| if last.low >= from { kind.low == last.high } else { kind.high == last.low });
        found.extend(grown.map(|kind| stack.iter().copied().chain([kind]).collect()));
        next += 1;
    }
    found.sort_by_key(|stack| (stack.iter().map(|kind| kind.layers().count()).sum::<usize>() - stack.len(), stack.len()));
    found
}

impl Direct<'_, '_, '_> {
    fn path(&mut self, item: ItemRef, inside: bool, refusals: &mut Refusals) -> Result<Option<Addition>, CommandError> {
        let ItemRef::Pad { footprint, .. } = item else { unreachable!("only pads are fanned out") };
        let board = &self.placer.board;
        let pad = super::is_pad(board, item).expect("an open item is a pad").clone();
        let outward = pad.pos - board.footprint(footprint).pos;
        if inside && copper(board, &pad).count() > 1 {
            return Ok(None);
        }
        let max_error = board.design.max_error;
        let from = if pad.hit_test(pad.pos, 0, max_error) { pad.pos } else { pad_bbox(&pad, max_error).centre() };
        for layer in stub_layers(board, &pad) {
            let Some(start) = self.layers.iter().position(|&own| own == layer) else { continue };
            if !self.placer.planes.iter().any(|(net, plane, fill)| *net == pad.net && *plane != layer && fill.outline_count() > 0) {
                refusals.note(1, || format!("{} has no filled zone on another copper layer", self.placer.board.net_name(pad.net)).into());
                continue;
            }
            let sizes = self.placer.spec.sizes(pad.net, layer, from);
            let kinds: Vec<Blind> = self.kinds.blinds.iter().cloned().chain([Blind::through(self.layers.len(), sizes.via_diameter, sizes.via_drill)]).collect();
            let spot = Spot { item, pad: &pad, from, layer, start, inside };
            for stack in stacks(&kinds, start) {
                let ring = stack[0].diameter;
                for at in if inside { self.inside(&pad, from, ring) } else { self.outside(&pad, from, outward, ring) } {
                    if let Some(unit) = self.at(&spot, at, &stack, refusals)? {
                        return Ok(Some(unit));
                    }
                }
            }
            if !inside {
                refusals.note(2, || "no via site outside the pad is within reach".into());
            }
        }
        Ok(None)
    }

    fn inside(&self, pad: &Pad, from: V2, diameter: i32) -> Vec<V2> {
        let max_error = self.placer.board.design.max_error;
        let radius = f64::from(diameter) / 2.0;
        let holds = |at: V2| {
            (0..RIM).map(|step| step as f64 * std::f64::consts::TAU / RIM as f64).all(|angle| {
                pad.hit_test(V2::new(at.x + (radius * angle.cos()) as i32, at.y + (radius * angle.sin()) as i32), max_error, max_error)
            })
        };
        let bbox = pad_bbox(pad, max_error);
        let steps = |length: i64| i32::try_from((length / 2 - i64::from(diameter) / 2) / i64::from(INSET)).unwrap_or(0).clamp(0, 10);
        let (across, down) = (steps(bbox.width()), steps(bbox.height()));
        let mut places: Vec<V2> = (-across..=across).flat_map(|x| (-down..=down).map(move |y| V2::new(from.x + x * INSET, from.y + y * INSET))).collect();
        places.sort_by_key(|&at| (apart(at, from) as i64, at.x, at.y));
        places.retain(|&at| holds(at));
        places
    }

    fn outside(&self, pad: &Pad, from: V2, outward: V2, diameter: i32) -> Vec<V2> {
        let (board, reach) = (&self.placer.board, self.placer.context.reach);
        let max_error = board.design.max_error;
        let gap = diameter / 2 + VIA_PAD_GAP;
        let bbox = pad_bbox(pad, max_error);
        let limit = i32::try_from(bbox.width().max(bbox.height()) + i64::from(reach)).unwrap_or(i32::MAX - STEP);
        let far = f64::from(limit) + f64::from(gap);
        let near: Vec<_> = self.pads.iter().filter(|(centre, radius, _)| apart(*centre, from) < radius + far).collect();
        let mut places = sites(from, outward, limit);
        places.retain(|&at| {
            pad.hit_test(at, reach, max_error)
                && !near.iter().any(|(centre, radius, other)| apart(*centre, at) < radius + f64::from(gap) && super::is_pad(board, *other).is_some_and(|other| other.hit_test(at, gap, max_error)))
        });
        places
    }

    fn at(&mut self, spot: &Spot, at: V2, stack: &[&Blind], refusals: &mut Refusals) -> Result<Option<Addition>, CommandError> {
        let &Spot { item, pad, from, layer, start, inside } = spot;
        let last = stack[stack.len() - 1];
        let reached = |plane: PcbLayerId| last.layers().any(|index| index != start && self.layers[index] == plane);
        if !self.placer.planes.iter().any(|(net, plane, fill)| *net == pad.net && reached(*plane) && fill.contains(at, -1, 0, false)) {
            refusals.note(3, || "no filled plane copper of the net within reach".into());
            return Ok(None);
        }
        let stack: Vec<&Blind> = stack.iter().copied().filter(|kind| !self.shares(pad.net, at, kind)).collect();
        let mut wanted: Vec<Placed> = stack.iter().map(|kind| Placed { net: pad.net, low: kind.low, high: kind.high, line: Seg::new(at, at), half: kind.diameter / 2, hole: Some(kind.drill / 2) }).collect();
        let stub = if inside { None } else { Some(self.placer.stub(pad, layer, from)?) };
        if let Some(stub) = &stub {
            wanted.push(Placed { net: pad.net, low: start, high: start, line: Seg::new(from, at), half: stub.width / 2, hole: None });
        }
        if !self.free(pad.net, at, &stack, stub.as_ref().map(|stub| (stub, from)))? || wanted.iter().any(|new| self.crossed(new)) {
            refusals.note(5, || "other copper, holes, a keepout or a rule blocks every short path".into());
            return Ok(None);
        }
        self.placed.extend(wanted);
        let vias = stack.iter().map(|kind| kind.via(&self.layers, at, pad.net)).collect();
        let to = if stack.len() > 1 { "stacked vias" } else { "new via" };
        Ok(Some(Addition { pad: item, tracks: stub.map(|stub| stub.tracks(&[from, at])).unwrap_or_default(), vias, to, at }))
    }

    fn shares(&self, net: i32, at: V2, kind: &Blind) -> bool {
        self.placed.iter().any(|old| old.net == net && old.hole.is_some() && old.line.a == at && (old.low, old.high) == (kind.low, kind.high))
    }

    fn free(&mut self, net: i32, at: V2, stack: &[&Blind], stub: Option<(&Stub, V2)>) -> Result<bool, CommandError> {
        let holes = stack.iter().all(|kind| {
            self.drilled.beside(kind, self.hole_to_hole).all(|(other, least, shares_one)| {
                let gap = apart(at, other);
                gap >= f64::from(least) || (shares_one && gap == 0.0)
            }) && self.placer.spec.permits_via(net, at, kind.diameter, kind.drill)
        });
        if !holes {
            return Ok(false);
        }
        if let Some((stub, from)) = stub
            && (!self.placer.spec.allows_track(net, stub.layer, from) || !self.placer.spec.allows_track(net, stub.layer, at))
        {
            return Ok(false);
        }
        let tool = self.placer.tool()?;
        let handle = net_handle(net);
        Ok(stub.is_none_or(|(stub, from)| tool.segment_free(from, at, stub.layer, handle, stub.width))
            && stack.iter().all(|kind| tool.hole_free(at, handle, [self.layers[kind.low], self.layers[kind.high]], kind.diameter, kind.drill)))
    }

    fn crossed(&mut self, new: &Placed) -> bool {
        let Direct { placer, layers, placed, hole_to_hole, hole_clearance, .. } = self;
        placed.iter().any(|old| {
            let shared = new.low.max(old.low)..=new.high.min(old.high);
            let gap = new.line.distance_seg(&old.line);
            if shared.is_empty() || gap >= new.half + old.half + FARTHEST_CLEARANCE {
                return false;
            }
            if let (Some(a), Some(b)) = (new.hole, old.hole)
                && gap < a + b + *hole_to_hole
                && (gap > 0 || shared.clone().count() > 1 || new.net != old.net)
            {
                return true;
            }
            if new.net == old.net {
                return false;
            }
            let beside = if old.hole.is_some() { Beside::Via } else { Beside::Track };
            let clearance = shared.map(|layer| placer.spec.clearance_to(new.net, layers[layer], new.line.b, (old.net, beside))).max().unwrap_or(0);
            let holes = [new.hole.map(|hole| hole + old.half), old.hole.map(|hole| hole + new.half)].into_iter().flatten().max().map_or(0, |reach| reach + *hole_clearance);
            gap < (new.half + old.half + clearance).max(holes)
        })
    }
}
