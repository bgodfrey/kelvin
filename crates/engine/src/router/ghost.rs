use crate::geom::box2::Box2I;
use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::layer::PcbLayerId;
use crate::pcb::layer_direction::{Tolls, TrackDirections};
use crate::project::project_file::ProjectFile;

use super::maze::{tidied, Field, Grid, Leg, Patience, LENGTH, TAKEN};
use super::pns_algo_base::AlgoCtx;
use super::pns_item::{ItemId, ItemRef, NetHandle, ANY_T};
use super::pns_layerset::PnsLayerRange;
use super::pns_line::Line;
use super::pns_node::{NodeId, World};
use super::pns_sizes_settings::SizesSettings;
use super::pns_via::Via;

const MARGIN: i32 = 6_000_000;
const CELLS_PER_GAP: [i32; 3] = [4, 8, 16];
const MOST_STATES: i64 = 6_000_000;
const EFFORT: usize = 400_000;
const GLANCE: usize = 8_000;
const OWN: u8 = TAKEN + 1;

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Quest {
    pub(super) net: NetHandle,
    pub(super) target: ItemId,
    pub(super) goal: V2,
    pub(super) goal_layers: PnsLayerRange,
    pub(super) through: PnsLayerRange,
    pub(super) paired: bool,
}

pub(super) struct Head {
    pub(super) end: V2,
    pub(super) layer: i32,
    pub(super) node: NodeId,
}

pub(super) struct Ghost {
    pub(super) node: NodeId,
    pub(super) lines: Vec<Line>,
    pub(super) vias: Vec<Via>,
}

type Sizes = (i32, i32, i32);

#[derive(Default)]
pub(super) struct GhostFinder {
    directions: TrackDirections,
    power: Vec<PcbLayerId>,
    ground: Option<Ground>,
    pub(super) ghost: Option<Ghost>,
}

struct Ground {
    quest: Quest,
    sizes: Sizes,
    fineness: usize,
    grid: Grid,
    sheets: Vec<Vec<u8>>,
    field: Option<Field>,
}

#[derive(Clone, Copy, PartialEq)]
pub enum GhostEffort {
    Glance,
    Full,
}

fn sizes_of(sizes: &SizesSettings) -> Sizes {
    (sizes.track_width, sizes.via_diameter, sizes.via_drill)
}

fn line(net: NetHandle, width: i32, layer: i32, points: &[V2]) -> Line {
    let mut line = Line::default();
    line.base.net = net;
    line.base.set_layer(layer);
    line.set_width(width);
    line.set_shape(crate::geom::shape_line_chain::ShapeLineChain::from_points(points, false));
    line.line.simplify2(true);
    line
}

impl Ground {
    fn new(sizes: &SizesSettings, quest: Quest, head: &Head, fineness: usize) -> Option<Ground> {
        let mut area = Box2I::from_size(quest.goal, V2::ZERO);
        area.merge_point(head.end);
        let area = area.inflated_by(MARGIN);
        let count = i64::from(quest.through.end() - quest.through.start() + 1);
        let mut pitch = (sizes.clearance.max(0) + sizes.track_width) / CELLS_PER_GAP[fineness] + 1;
        while area.width() / i64::from(pitch) * (area.height() / i64::from(pitch)) * count > MOST_STATES {
            pitch = pitch * 5 / 4 + 1;
        }
        Some(Ground { quest, sizes: sizes_of(sizes), fineness, grid: Grid::over(area, pitch, quest.goal)?, sheets: Vec::new(), field: None })
    }

    fn grow(&mut self, world: &World<'_>, head: &Head, ways: &[Option<Tolls>], patience: &Patience) -> Option<&mut Field> {
        let (quest, first) = (self.quest, self.quest.through.start());
        let count = (quest.through.end() - first + 1) as usize;
        while self.field.is_none() && self.sheets.len() < 2 * count {
            if patience.is_out() {
                return None;
            }
            let (width, layer) = if self.sheets.len() < count { (self.sizes.0, self.sheets.len()) } else { (self.sizes.1, self.sheets.len() - count) };
            let probe = line(NetHandle::default(), width, first + layer as i32, &[quest.goal, quest.goal + V2::new(1, 0)]);
            self.sheets.push(self.grid.sheet(world, World::ROOT, &probe, |net| if net == quest.net { OWN } else { TAKEN }));
        }
        if self.field.is_none() {
            let drops = Grid::drops(&self.sheets.split_off(count));
            let toward = (head.end, (head.layer - first) as usize);
            self.field = Field::new(self.grid.clone(), std::mem::take(&mut self.sheets), drops, ways.to_vec(), quest.goal, |layer| quest.goal_layers.overlaps_layer(first + layer as i32), toward);
        }
        self.field.as_mut()
    }
}

impl GhostFinder {
    pub(super) fn of(board: &Board, project: Option<&ProjectFile>) -> GhostFinder {
        GhostFinder { directions: TrackDirections::read(project).at_usual_extra(), power: board.power_layers(), ..GhostFinder::default() }
    }

    pub(super) fn ways(&self, layer: PcbLayerId, paired: bool) -> Option<Tolls> {
        (!self.power.contains(&layer)).then(|| if paired { [0; 8] } else { self.directions.tolls(layer, LENGTH[0]) })
    }

    fn legs(&mut self, world: &World<'_>, sizes: &SizesSettings, quest: Quest, head: &Head, ways: &[Option<Tolls>], effort: GhostEffort, patience: &Patience) -> Option<Vec<Leg>> {
        if self.ground.as_ref().is_none_or(|ground| ground.quest != quest || ground.sizes != sizes_of(sizes) || ground.grid.cell(head.end).is_none()) {
            self.ground = Ground::new(sizes, quest, head, 0);
        }
        loop {
            let ground = self.ground.as_mut()?;
            if effort == GhostEffort::Glance && ground.field.is_none() {
                return None;
            }
            let field = ground.grow(world, head, ways, patience)?;
            let states = if effort == GhostEffort::Glance { GLANCE } else { EFFORT };
            let legs = field.way_home(head.end, (head.layer - quest.through.start()) as usize, states, patience);
            let finer = ground.fineness + 1;
            if legs.is_some() || !ground.field.as_ref().is_some_and(Field::is_shut_in) || finer == CELLS_PER_GAP.len() || effort == GhostEffort::Glance {
                return legs;
            }
            self.ground = Ground::new(sizes, quest, head, finer);
        }
    }

    pub(super) fn find(&mut self, ctx: &mut AlgoCtx<'_, '_>, sizes: &SizesSettings, quest: Quest, head: &Head, ways: &[Option<Tolls>], effort: GhostEffort, patience: &Patience) {
        self.ghost = None;
        if head.end == quest.goal && quest.goal_layers.overlaps_layer(head.layer) {
            return;
        }
        let first = quest.through.start();
        let Some(legs) = self.legs(ctx.world, sizes, quest, head, ways, effort, patience) else { return };
        let vias: Vec<Via> = legs.windows(2).map(|pair| via(sizes, &quest, pair[1].points[0])).collect();
        let lines: Vec<Line> = legs
            .iter()
            .map(|leg| line(quest.net, sizes.track_width, first + leg.layer as i32, &leg.points))
            .filter(|line| line.segment_count() > 0)
            .map(|line| tidied(ctx, head.node, line))
            .collect();
        let free = |item: ItemRef<'_>| ctx.world.check_colliding(head.node, item, ANY_T).is_none();
        if lines.iter().all(|line| free(ItemRef::from(line))) && vias.iter().all(|via| free(ItemRef::from(via))) {
            self.ghost = Some(Ghost { node: head.node, lines, vias });
        }
    }
}

fn via(sizes: &SizesSettings, quest: &Quest, at: V2) -> Via {
    Via::new(at, quest.through, sizes.via_diameter, sizes.via_drill, quest.net, super::pns_via::ViaType::Through)
}
