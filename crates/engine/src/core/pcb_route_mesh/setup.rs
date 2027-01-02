use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::board_outline::update_board_outline;
use crate::pcb::layer::PcbLayerId;
use crate::router::pns_kicad_iface::net_handle;

use super::super::CommandError;
use super::super::job::Job;
use super::super::pcb_route::RouterInputs;
use super::super::pcb_route_auto::{ClockRoom, Plan, planes::{self, CUTS_A_RETURN_PATH}};
use super::super::pcb_route_spec::Spec;
use super::crew::Crew;
use super::ground::fill_rows;
use super::lattice::{self, Lattice, SIDE, TILE_NODES};
use super::negotiate::{BATCH, Mesh};
use super::nets::{Mate, Net};
use super::pours::Pours;
use super::style::{self, Gaps, Style};
use super::walls::{Mason, SHUT, Ties};
use super::{Recipe, couples, openings, search, stubs};

const FEW_CELLS: i32 = 2;
const MOST_NODES: i64 = 10_000_000;
const STYLE_BYTES: usize = 10;
const SHARED_BYTES: usize = 8;
const COVER_BYTES: usize = 6;
const TILE_BYTES: usize = 12;
const SEARCH_BYTES: usize = 16;
const MOST_BYTES: usize = 16 << 30;
const FINEST: i32 = 25_000;
const COARSEST: i32 = 200_000;
const PLANE_COST: u32 = 6 * search::STEP;
const OPENING: u16 = 3_000;
const CUT: u16 = CUTS_A_RETURN_PATH as u16 * search::STEP as u16;
const NO_RETURN: u16 = search::STEP as u16;
const OVER_A_GAP: u16 = 4 * NO_RETURN;

#[derive(Default)]
pub(super) struct Styles {
    pub(super) all: Vec<Style>,
    pub(super) members: Vec<Vec<i32>>,
    of: BTreeMap<i32, usize>,
}

pub(super) struct Survey<'a> {
    pub(super) plan: &'a Plan,
    pub(super) base: &'a Board,
    pub(super) inputs: &'a RouterInputs,
    pub(super) starts: &'a BTreeMap<i32, V2>,
    pub(super) trapped: &'a BTreeSet<i32>,
    pub(super) recipe: Recipe,
    pub(super) coupled: usize,
    pub(super) job: &'a Job,
}

impl Survey<'_> {
    pub(super) fn prepare(&self, spec: &mut Spec) -> Result<(Crew, Styles), CommandError> {
        let layers = self.base.enabled_layers.cu_stack();
        let mut board = self.plan.world_board(self.base);
        for pad in board.footprints.iter_mut().flat_map(|part| &mut part.pads) {
            if pad.is_free_pad(self.base.net_name(pad.net)) {
                pad.pin_type.clear();
            }
        }
        let mut tool = self.inputs.build(&board)?;
        tool.use_command_settings();
        let board_least = tool.board_min_track_width();
        let vias = style::via_sizes(self.base, self.inputs.project_file());
        let sites = spec.via_rule_sites();
        let mut styles = Styles::default();
        for (&net, &at) in self.starts {
            let narrowest: Vec<i32> = layers.iter().map(|&layer| tool.width_rule_min(at, net_handle(net), layer).unwrap_or(0).max(board_least)).collect();
            let mut style = Style::of(self.plan, spec, &layers, net, at, &narrowest, &vias.presets, &sites);
            if self.trapped.contains(&net) {
                let pads = self.base.footprints.iter().flat_map(|part| &part.pads).filter(|pad| pad.net == net);
                let sizes = pads.flat_map(|pad| pad.padstack.unique_layers().into_iter().map(move |layer| pad.size(layer)));
                let widths = sizes.map(|size| size.x.min(size.y));
                let pad = widths.filter(|&width| width > 0).min().unwrap_or(i32::MAX);
                let least = self.plan.net_intent(net).and_then(|intent| intent.min_width_nm).unwrap_or_default();
                style.escape(pad.max(least), &narrowest, vias.minimum);
            }
            if spec.pair_dimensions(net) {
                style.neck.clone_from(&style.width);
            }
            let index = styles.all.iter().position(|known| *known == style).unwrap_or_else(|| {
                styles.all.push(style);
                styles.members.push(Vec::new());
                styles.all.len() - 1
            });
            styles.members[index].push(net);
            styles.of.insert(net, index);
        }
        Ok((Crew::of(tool, &board, self.inputs)?, styles))
    }

    pub(super) fn lattice(&self, styles: &Styles) -> Option<Lattice> {
        let mut area = update_board_outline(self.base).bbox(0);
        for pad in self.base.footprints.iter().flat_map(|footprint| &footprint.pads) {
            area.merge_point(pad.pos);
        }
        self.lattice_in(styles, area, COARSEST)
    }

    pub(super) fn lattice_in(&self, styles: &Styles, area: Box2I, max_pitch: i32) -> Option<Lattice> {
        let layers = self.base.enabled_layers.cu_stack();
        let common = styles.all.iter().zip(&styles.members).filter(|(_, nets)| 20 * nets.len() >= self.starts.len());
        let unit = common.map(|(style, _)| style.unit).min().unwrap_or(COARSEST);
        let pitch_at = |cells: i32| (unit / cells.max((unit + COARSEST - 1) / COARSEST)).max(FINEST);
        let nodes = |pitch: i32| area.width() / i64::from(pitch) * (area.height() / i64::from(pitch)) * layers.len() as i64;
        let pitch = Some(pitch_at(self.recipe.cells)).filter(|&pitch| nodes(pitch) < MOST_NODES).unwrap_or(pitch_at(FEW_CELLS));
        let pitch = pitch.min(max_pitch);
        let lattice = Lattice { blinds: self.plan.blinds.clone(), ..Lattice::over(&area, pitch, lattice::phase(self.base, pitch, unit), layers) };
        let held = styles.all.len() * STYLE_BYTES + SHARED_BYTES + BATCH * SEARCH_BYTES;
        let poured = self.base.zones.iter().filter(|zone| self.starts.contains_key(&zone.net)).flat_map(|zone| zone.fills.values());
        let covers: usize = poured.map(|fill| {
            let spots = || fill.outlines.iter().flat_map(|edge| &edge.points).map(|&point| lattice.nearest(point));
            let across = |along: fn((i32, i32)) -> i32| spots().map(along).max().zip(spots().map(along).min()).map_or(0, |(most, least)| (most - least) as usize + 2 * SIDE);
            lattice.flat / TILE_NODES * TILE_BYTES + (across(|spot| spot.0) * across(|spot| spot.1)).min(lattice.flat) * COVER_BYTES
        }).sum();
        let fits = lattice.cells() < search::MOST_NODES && lattice.cells().saturating_mul(held).saturating_add(covers) < MOST_BYTES;
        fits.then_some(lattice)
    }

    pub(super) fn mesh<'l>(&'l self, lattice: &'l Lattice, styles: Styles, crew: &mut Crew, spec: &RefCell<Spec>, bridged: &BTreeSet<Kiid>) -> Mesh<'l> {
        let Survey { plan, base, inputs, starts, recipe, coupled, job, .. } = *self;
        let mason = Mason { ties: Ties::of(base), lattice, board: base, styles: &styles, job };
        let mut walls = mason.build(crew, spec);
        for (style, walls) in styles.all.iter().zip(&mut walls) {
            openings::give_openings(base, bridged, lattice, style, walls);
        }
        let poured: BTreeSet<i32> = base.zones.iter().filter(|zone| !zone.is_rule_area).map(|zone| zone.net).collect();
        let spares = base.footprints.iter().map(|part| part.pads.iter().filter(|pad| pad.is_free_pad(base.net_name(pad.net))).collect()).collect();
        let surveyor = stubs::Surveyor { lattice, board: base, tips: couples::tips(base, coupled), spares, job };
        let codes: Vec<i32> = starts.keys().copied().collect();
        let allowed: Vec<u32> = codes.iter().map(|&code| lattice.layers.iter().enumerate().filter(|&(_, &layer)| plan.allows(code, layer)).fold(0, |mask, (index, _)| mask | 1 << index)).collect();
        let returns: Vec<bool> = codes.iter().map(|&code| planes::returns(plan, code)).collect();
        let paired: Vec<bool> = codes.iter().map(|&code| spec.borrow().net(code).is_some_and(|net| net.partner.is_some())).collect();
        let nets = crew.each(codes.len(), |tool, at| {
            let code = codes[at];
            let style = styles.of[&code];
            let allowed = allowed[at];
            let stubs = surveyor.stubs(tool, (code, allowed), &styles.all[style], &walls[style]);
            Net { returns: returns[at], ..Net::unset(code, style, allowed, paired[at], poured.contains(&code), stubs) }
        });
        let via_costs = [recipe.first_via_length, recipe.via_length].map(|length| (length / lattice.pitch) as u32 * search::STEP);
        let room = [|style: &Style| style.width[0], |style: &Style| style.via.0].map(|size| styles.all.iter().map(size).max().unwrap_or(0) / 2);
        let mut mesh = Mesh::new(lattice, styles.all, walls, nets, self.layer_costs(lattice), via_costs, &Gaps::of(base, inputs.project_file()), job);
        openings::price_openings(base, lattice, room, OPENING, &mut mesh.history);
        for (index, &layer) in lattice.layers.iter().enumerate().filter(|_| plan.plane_cost) {
            for square in plan.map.return_paths(layer) {
                fill_rows(lattice, &square, |cells| mesh.history[index * lattice.flat..][cells].iter_mut().for_each(|price| *price = CUT.max(*price)));
            }
        }
        if mesh.nets.iter().any(|net| net.returns) {
            let map = &plan.map;
            let wide = plan.clock_room == ClockRoom::Wide;
            mesh.returns = self.by_cell(lattice, |layer, at| match (map.has_gap(layer, at), map.carries_no_return(layer, at)) {
                (true, _) if wide => OVER_A_GAP,
                (true, _) | (_, true) => NO_RETURN,
                _ => 0,
            });
            if plan.clock_room != ClockRoom::Ignored {
                let owners = self.by_cell(lattice, |layer, at| u16::try_from(map.poured(layer, at)).unwrap_or(SHUT));
                mesh.share(Pours::of(lattice, owners, [CUT, NO_RETURN].map(u32::from), wide));
            }
        }
        mesh.calm = mesh.history.clone();
        mesh.clashes_per_blocked = (coupled > 0).then_some(if super::dense_timed(plan) { 4 } else { 16 });
        if plan.connections.len() > super::DENSE {
            self.pair_preferences(&mut mesh, &mut spec.borrow_mut(), false);
        }
        mesh.via_scales = [false, true].map(|paired| plan.via_cost_and_usual(paired));
        mesh.tolls = lattice.layers.iter().map(|&layer| plan.directions.tolls(layer, search::STEP)).collect();
        mesh
    }

    pub(super) fn pair_preferences(&self, mesh: &mut Mesh<'_>, spec: &mut Spec, polishing: bool) {
        let (plan, lattice, starts) = (self.plan, mesh.lattice, self.starts);
        if plan.windows.is_empty() {
            let codes: Vec<_> = mesh.nets.iter().map(|net| net.code).collect();
            for net in &mut mesh.nets {
                if plan.connections.len() <= super::DENSE && !spec.pair_dimensions(net.code) {
                    continue;
                }
                let Some(index) = spec.net(net.code).and_then(|n| n.partner).and_then(|other| codes.binary_search(&other).ok()) else { continue };
                let reach = lattice.layers.iter().zip(&mesh.styles[net.style].width).map(|(&layer, &width)| {
                    let size = spec.sizes(net.code, layer, starts[&net.code]);
                    let gap = size.pair_gap.unwrap_or(size.clearance);
                    width.saturating_add(gap).saturating_add(lattice.pitch / 2).clamp(0, 12 * lattice.pitch)
                }).collect();
                net.mate = Some(Mate { index, reach });
            }
        }
        if polishing && plan.plane_cost && mesh.nets.iter().any(|n| n.paired) {
            let grounded: Vec<_> = lattice.layers.iter().map(|&layer| plan.map.has_ground(layer, &plan.net_names)).collect();
            if grounded.contains(&true) {
                for (cost, covered) in mesh.pair_tolls.iter_mut().zip(grounded) {
                    if !covered {
                        cost.fill(search::STEP / 2);
                    }
                }
            }
        }
    }

    fn by_cell(&self, lattice: &Lattice, value: impl Fn(PcbLayerId, V2) -> u16) -> Vec<u16> {
        let mut cells = vec![0; lattice.nodes()];
        let block = (planes::CELL / lattice.pitch).max(1);
        for (index, &layer) in lattice.layers.iter().enumerate() {
            for (y, x) in (0..lattice.ny as i32).step_by(block as usize).flat_map(|y| (0..lattice.nx as i32).step_by(block as usize).map(move |x| (y, x))) {
                let value = value(layer, lattice.place(x + block / 2, y + block / 2));
                for row in y..(y + block).min(lattice.ny as i32) {
                    for held in lattice.row(row, x, (x + block).min(lattice.nx as i32) - 1) {
                        cells[index * lattice.flat..][held].fill(value);
                    }
                }
            }
        }
        cells
    }

    fn layer_costs(&self, lattice: &Lattice) -> Vec<u32> {
        let outer = [0, lattice.layers.len() - 1];
        lattice.layers.iter().enumerate().map(|(index, layer)| if self.plan.planes().contains(layer) && !outer.contains(&index) { PLANE_COST } else { search::STEP }).collect()
    }
}
