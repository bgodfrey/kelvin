use std::collections::{BTreeSet, HashSet};

use super::CommandError;
use super::args::Args;
use super::pcb_property::layer_by_name;
use super::pcb_route_auto::{Connection, Layers, Plan, RoutedNet, layers_of, planes};
use super::pcb_route_intent::DesignIntent;
use crate::geom::{V2, box2::Box2I};
use crate::pcb::{board::Board, item_bbox::track_bbox, layer::PcbLayerId, track::BoardTrack, units::mm_to_iu};
use crate::router::pns_kicad_iface::BoardChange;

#[derive(Clone, Default)]
pub(super) struct Protect {
    keep_nets: BTreeSet<i32>,
    keep: Vec<Box2I>,
    unlock_nets: BTreeSet<i32>,
    unlock: Vec<Box2I>,
    shove: bool,
    layers: Option<Vec<PcbLayerId>>,
    power: Vec<PcbLayerId>,
}

fn regions(args: &Args, key: &str) -> Result<Vec<Box2I>, CommandError> {
    let Some(value) = args.opt_json(key) else { return Ok(Vec::new()) };
    let invalid = || CommandError::argument(key, "expected a list of [x1, y1, x2, y2] boxes in millimetres within board coordinates".into());
    value.as_array().ok_or_else(invalid)?.iter().map(|row|region(row,key)).collect()
}

pub(super) fn region(row:&serde_json::Value,key:&str)->Result<Box2I,CommandError>{
    let invalid=||CommandError::argument(key,"expected [x1,y1,x2,y2] in millimetres within board coordinates".into());
        let [x1,y1,x2,y2] = row.as_array().ok_or_else(invalid)?.as_slice() else { return Err(invalid()) };
        let coord = |v: &serde_json::Value| v.as_f64().filter(|n| (n * 1e6).abs() <= i32::MAX as f64).map(mm_to_iu).ok_or_else(invalid);
        let mut bbox = Box2I::default();
        bbox.set_origin(V2::new(coord(x1)?, coord(y1)?));
        bbox.set_end(V2::new(coord(x2)?, coord(y2)?));
        bbox.normalize();
        Ok(bbox)

}

pub(super) fn nets(board: &Board, args: &Args, key: &str) -> Result<BTreeSet<i32>, CommandError> {
    args.opt_texts(key).unwrap_or_default().iter().map(|name| {
        super::pcb_net_query::named_net(board, name).ok_or_else(|| super::pcb_net_query::missing_net(board, key, name))
    }).collect()
}

pub(super) fn copper_layers(board: &Board, key: &str, names: &[String]) -> Result<Vec<PcbLayerId>, CommandError> {
    let power = board.power_layers();
    let copper: Vec<_> = board.enabled_layers.cu_stack().into_iter().filter(|layer| !power.contains(layer)).collect();
    if names.is_empty() {
        return Err(CommandError::argument(key, "name at least one copper layer".into()));
    }
    names.iter().map(|name| {
        let found = layer_by_name(board, name);
        found.filter(|layer| copper.contains(layer)).ok_or_else(|| {
            let known = copper.iter().map(|&layer| board.layer_name(layer)).collect::<Vec<_>>().join(", ");
            CommandError::argument(key, if found.is_some_and(|layer| power.contains(&layer)) {
                format!("{name:?} is a power layer, which takes no tracks; the layers for tracks are: {known}")
            } else {
                format!("{name:?} is not a copper layer of the board; the layers for tracks are: {known}")
            })
        })
    }).collect()
}

impl Protect {
    pub(super) fn read(board: &Board, args: &Args) -> Result<Self, CommandError> {
        let mut mask = Self { power: board.power_layers(), ..Self::default() };
        if args.declares("keep_nets") {
            mask.keep_nets = nets(board, args, "keep_nets")?;
            mask.keep = regions(args, "keep_regions_mm")?;
        }
        if args.declares("unlock_nets") {
            mask.unlock_nets = nets(board, args, "unlock_nets")?;
            mask.unlock = regions(args, "unlock_regions_mm")?;
        }
        if args.declares("layers") {
            mask.layers = args.opt_texts("layers").map(|names| copper_layers(board, "layers", names)).transpose()?;
        }
        mask.shove = args.declares("shove") && args.bool("shove");
        Ok(mask)
    }

    pub(super) fn allows(&self, intent: Option<&DesignIntent>, net: i32, layer: PcbLayerId) -> bool {
        let own = intent.and_then(|intent| intent.get(net)).and_then(|row| row.layers.as_ref());
        !self.power.contains(&layer) && own.or(self.layers.as_ref()).is_none_or(|layers| layers.contains(&layer))
    }

    pub(super) fn off_power(&self, layers: &[PcbLayerId]) -> Option<PcbLayerId> {
        layers.iter().copied().find(|layer| !self.power.contains(layer))
    }

    fn limit(&self, intent: Option<&DesignIntent>, connection: &Connection, layers: &mut Layers) {
        let allowed = |layer: &PcbLayerId| self.allows(intent, connection.net, *layer);
        layers.source.retain(allowed);
        layers.middle.retain(allowed);
        if !planes::is_drop(connection) {
            layers.target.retain(allowed);
        }
    }

    pub(super) fn shove_mode(&self) -> bool {
        self.shove || !self.unlock_nets.is_empty() || !self.unlock.is_empty()
    }

    pub(super) fn selects(&self, board: &Board, entry: &RoutedNet) -> bool {
        if self.keep_nets.contains(&entry.net) {
            return true;
        }
        if self.keep.is_empty() {
            return false;
        }
        self.keep.iter().any(|region| entry.inside(board, region))
    }

    pub(super) fn kept(&self, board: &Board, item: &BoardTrack) -> bool {
        let locked = match item {
            BoardTrack::Track(track) => track.locked,
            BoardTrack::Via(via) => via.locked,
        };
        locked || self.keep_nets.contains(&item.net()) || Self::meets(board,item,&self.keep)
    }

    fn meets(board: &Board, item: &BoardTrack, regions: &[Box2I]) -> bool {
        if regions.is_empty() { return false; }
        let bbox = track_bbox(board,item);
        regions.iter().any(|region| region.intersects(&bbox))
    }

    fn movable(&self, board: &Board, item: &BoardTrack) -> bool {
        !self.kept(board,item) && (self.shove || self.unlock_nets.contains(&item.net()) || Self::meets(board,item,&self.unlock))
    }
}

impl Plan {
    pub(super) fn allows(&self, net: i32, layer: PcbLayerId) -> bool {
        self.protect.allows(self.intent.as_deref(), net, layer)
    }

    pub(super) fn layers_between(&self, board: &Board, connection: &Connection) -> Layers {
        let mut layers = Layers { source: layers_of(board, connection.source), target: layers_of(board, connection.target), middle: self.searched.clone(), planes: self.planes().to_vec(), vias: self.vias, bias: None, avoid_pour: None };
        self.protect.limit(self.intent.as_deref(), connection, &mut layers);
        layers
    }

    pub(super) fn limit_layers(&mut self) {
        let Plan { connections, layers_for, protect, intent, .. } = self;
        for (connection, layers) in connections.iter().zip(layers_for) {
            protect.limit(intent.as_deref(), connection, layers);
        }
    }

    pub(super) fn movable(&self, board: &Board, item: &BoardTrack) -> bool {
        !self.fixed_mates.contains(&item.net()) && self.protect.movable(board, item) && self.repair.as_ref().is_none_or(|scope| scope.region.contains_box(&track_bbox(board,item))) && !self.net_intent(item.net()).is_some_and(|intent| intent.protect || intent.skip)
    }

    pub(super) fn world_board(&self, base: &Board) -> Board {
        let mut board = base.clone();
        for item in board.tracks.iter_mut() {
            if !self.movable(base, item) {
                match item {
                    BoardTrack::Track(track) => track.locked = true,
                    BoardTrack::Via(via) => via.locked = true,
                }
            }
        }
        board
    }
}

impl RoutedNet {
    pub fn inside(&self, board: &Board, region: &Box2I) -> bool {
        let mut seen = HashSet::new();
        let mut bounds = Box2I::default();
        let mut any = false;
        for change in self.changes.iter().rev() {
            match change {
                BoardChange::Remove(id) => {
                    seen.insert(*id);
                }
                BoardChange::Add { item, .. } | BoardChange::Modify(item) => {
                    if seen.insert(item.uuid()) {
                        bounds.merge(&track_bbox(board, item));
                        any = true;
                    }
                }
                BoardChange::MoveFootprint { .. } => return false,
            }
        }
        any && {
            region.left() <= bounds.left() && region.top() <= bounds.top() && region.right() >= bounds.right() && region.bottom() >= bounds.bottom()
        }
    }
}
