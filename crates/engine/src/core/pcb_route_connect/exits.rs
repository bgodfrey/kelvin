use crate::geom::V2;
use crate::pcb::board_connected_item::ItemRef;
use crate::pcb::layer::PcbLayerId;
use crate::router::pns_kicad_iface::net_handle;
use crate::router::router_tool::RouterTool;

use super::super::pcb_route_auto::{Connection, Layers};
use super::super::pcb_route_limits::apart;

const EXIT_PROBE: i32 = 1_000;
const EXIT_MARGIN: i32 = 10_000;
const WIDTH_STEP: i32 = 50_000;
const SHORT_LINK: f64 = 5_000_000.0;
const THIN_REACH: f64 = 2_300_000.0;
const MOST_THINNED: i32 = 4;

type Exit = Option<(i32, ItemRef)>;

pub(super) struct ThinEnds([(V2, Exit); 2]);

impl ThinEnds {
    pub(super) fn of(tool: &mut RouterTool, connection: &Connection, layers: &Layers, route_layers: &[PcbLayerId], class_width: i32, floor: i32) -> Option<ThinEnds> {
        let [source, target] = exits(tool, connection, layers, route_layers, class_width, floor.max(class_width / MOST_THINNED));
        (source.is_some() || target.is_some()).then_some(ThinEnds([(connection.from, source), (connection.to, target)]))
    }

    pub(super) fn width(&self, at: V2, width: i32) -> i32 {
        self.0.iter().filter(|(end, _)| apart(*end, at) <= THIN_REACH).filter_map(|(_, exit)| *exit).fold(width, |width, (thin, _)| width.min(thin))
    }

    pub(super) fn narrowest(&self) -> Exit {
        narrower(self.0.map(|(_, exit)| exit))
    }
}

pub(super) fn most_narrowed(connection: &Connection) -> i32 {
    if crate::backplane::compatible() && apart(connection.from, connection.to) <= SHORT_LINK { MOST_THINNED } else { 2 }
}

pub(super) fn exit_width(tool: &mut RouterTool, connection: &Connection, layers: &Layers, route_layers: &[PcbLayerId], class_width: i32, floor: i32) -> Exit {
    narrower(exits(tool, connection, layers, route_layers, class_width, floor))
}

fn narrower([source, target]: [Exit; 2]) -> Exit {
    match (source, target) {
        (Some(source), Some(target)) => Some(if target.0 < source.0 { target } else { source }),
        (source, target) => source.or(target),
    }
}

fn exits(tool: &mut RouterTool, connection: &Connection, layers: &Layers, route_layers: &[PcbLayerId], class_width: i32, floor: i32) -> [Exit; 2] {
    let ends = [(connection.from, connection.to, connection.source, &layers.source), (connection.to, connection.from, connection.target, &layers.target)];
    let floor = ends
        .iter()
        .flat_map(|&(at, _, _, end_layers)| end_layers.iter().filter(|layer| route_layers.contains(layer)).map(move |&layer| (at, layer)))
        .filter_map(|(at, layer)| tool.width_rule_min(at, net_handle(connection.net), layer))
        .fold(floor, i32::max);
    ends.map(|(at, other, item, end_layers)| {
        let along = f64::from(other.x - at.x).hypot(f64::from(other.y - at.y)).max(1.0);
        let step = |from: i32, to: i32| (f64::from(to - from) / along * f64::from(EXIT_PROBE)).round() as i32;
        let toward = V2::new(at.x + step(at.x, other.x), at.y + step(at.y, other.y));
        let mut narrowest: Exit = None;
        for &layer in end_layers.iter().filter(|layer| route_layers.contains(layer)) {
            let widest = std::iter::successors(Some(class_width), |width| Some(width - WIDTH_STEP))
                .take_while(|&width| width >= floor)
                .find(|&width| tool.segment_free(at, toward, layer, net_handle(connection.net), width + EXIT_MARGIN));
            if let Some(width) = widest.filter(|&width| width < narrowest.map_or(class_width, |(narrow, _)| narrow)) {
                narrowest = Some((width, item));
            }
        }
        narrowest
    })
}
