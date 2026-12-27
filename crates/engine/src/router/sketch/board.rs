// Port of Backplane KiCad bp.17.3 pcbnew/router/pns_sketch_router.cpp (SKETCH_ROUTER::RoutableLayers,
// BoardConventions and CollectConnections).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::geom::vector2d::V2;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::ItemRef as BoardRef;
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::layer::{copper_stack, LayerType, Lset, PcbLayerId, B_CU, F_CU};
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::track::{BoardTrack, Via, ViaType as BoardViaType};
use crate::router::pns_item::{BoardItemKind, BoardItemRef, ItemId};
use crate::router::pns_kicad_iface::{net_handle, KicadIface};
use crate::router::pns_node::World;
use crate::router::pns_router::RouterIface;
use crate::router::pns_via::ViaType;

use super::{Connection, SketchOptions, SketchViaKind};

struct Size {
    diameter: i32,
    drill: i32,
    count: usize,
    first: Kiid,
    in_pads: usize,
}

pub fn routable_layers(board: &Board, iface: &KicadIface<'_>) -> Vec<i32> {
    let usable = |layer: &PcbLayerId| board.enabled_layers.contains(*layer) && board.layer_type(*layer) != LayerType::Power;
    let mut layers: Vec<i32> =
        copper_stack(board.copper_layer_count).into_iter().filter(usable).map(|layer| iface.get_pns_layer_from_board_layer(layer.0)).collect();
    if layers.is_empty() {
        layers = (0..board.copper_layer_count).collect();
    }
    layers.sort_unstable();
    layers
}

type PadHit<'a> = (&'a Pad, Box<dyn Fn(V2, i32) -> bool + 'a>);

fn pad_hits(board: &Board) -> Vec<PadHit<'_>> {
    let hit = |pad| -> PadHit<'_> { (pad, Box::new(pad.hit_tester(board.design.max_error))) };
    board.footprints.iter().flat_map(|footprint| &footprint.pads).map(hit).collect()
}

fn stands_in_pad(pads: &[PadHit<'_>], via: &Via) -> bool {
    [via.top_layer(), via.bottom_layer()].into_iter().any(|side| {
        let at = pads.iter().find(|(pad, hit)| pad.is_on_layer(side) && hit(via.pos, 0));
        at.is_some_and(|(pad, _)| pad.net == via.net && pad.attribute == PadAttrib::Smd)
    })
}

fn type_order(via_type: BoardViaType) -> i32 {
    match via_type {
        BoardViaType::Through => 4,
        BoardViaType::Buried => 3,
        BoardViaType::Blind => 2,
        BoardViaType::Micro => 1,
    }
}

fn router_type(order: i32) -> ViaType {
    match order {
        4 => ViaType::Through,
        3 => ViaType::Buried,
        2 => ViaType::Blind,
        _ => ViaType::Microvia,
    }
}

pub fn board_conventions(board: &Board, iface: &KicadIface<'_>, options: &mut SketchOptions<'_>) {
    let mut tracks_on: HashMap<PcbLayerId, usize> = HashMap::new();
    let mut spans: BTreeMap<(i32, i32, i32), Vec<Size>> = BTreeMap::new();
    let (mut tracks, mut vias, mut micro) = (0, 0, false);
    let pads = pad_hits(board);

    for track in &board.tracks {
        let via = match track {
            BoardTrack::Track(track) => {
                *tracks_on.entry(track.layer).or_default() += 1;
                tracks += 1;
                continue;
            }
            BoardTrack::Via(via) => via,
        };
        let start = iface.get_pns_layer_from_board_layer(via.top_layer().0);
        let end = iface.get_pns_layer_from_board_layer(via.bottom_layer().0);
        if start < 0 || end <= start {
            continue;
        }

        let sizes = spans.entry((type_order(via.via_type), start, end)).or_default();
        let (diameter, drill) = (via.width(via.top_layer()), iface.via_drill_value(via));
        let same = sizes.iter().position(|size| size.diameter == diameter && size.drill == drill).unwrap_or_else(|| {
            sizes.push(Size { diameter, drill, count: 0, first: via.uuid, in_pads: 0 });
            sizes.len() - 1
        });
        sizes[same].count += 1;
        sizes[same].in_pads += usize::from(stands_in_pad(&pads, via));
        vias += 1;
        micro |= via.via_type == BoardViaType::Micro;
    }

    let poured = board.zones.iter().filter(|zone| !zone.is_rule_area && zone.net > 0).fold(Lset::EMPTY, |all, zone| all.or(zone.layers));
    let preferred = options.preferred_layer;
    let is_plane = |layer: &i32| {
        let id = PcbLayerId(iface.get_board_layer_from_pns_layer(*layer));
        let hardly_routed = if tracks == 0 { preferred != Some(*layer) } else { tracks_on.get(&id).copied().unwrap_or(0) * 50 < tracks };
        id != F_CU && id != B_CU && poured.contains(id) && hardly_routed
    };
    let (planes, routable): (Vec<i32>, Vec<i32>) = if options.layers.is_empty() {
        routable_layers(board, iface).into_iter().partition(is_plane)
    } else {
        (0..board.copper_layer_count).partition(|layer| !options.layers.contains(layer))
    };
    (options.layers, options.transit_layers) = if routable.is_empty() { (planes, Vec::new()) } else { (routable, planes) };

    options.via_kinds.clear();
    for ((order, start, end), sizes) in &spans {
        let most = sizes.iter().map(|size| size.count).max().unwrap_or(0);
        let count: usize = sizes.iter().map(|size| size.count).sum();
        let often = sizes.iter().filter(|size| size.count * 4 >= most);
        let Some(pick) = often.reduce(|pick, size| if size.diameter > pick.diameter { size } else { pick }) else { continue };

        let via_type = router_type(*order);
        let mut cost = 1000000.0 + 400000.0 * f64::from(end - start);
        if micro && via_type != ViaType::Microvia {
            cost += 6000000.0 * (1.0 - count as f64 / vias as f64);
        }
        let kind = |size: &Size, cost: f64| SketchViaKind {
            via_type,
            layers: (*start, *end),
            diameter: size.diameter,
            drill: size.drill,
            cost,
            in_pad: size.in_pads > 0,
            like: Some(size.first),
        };
        options.via_kinds.push(kind(pick, cost));

        let smaller = sizes.iter().filter(|size| size.count >= 2 && size.diameter < pick.diameter);
        if let Some(smallest) = smaller.reduce(|least, size| if size.diameter < least.diameter { size } else { least }) {
            options.via_kinds.push(kind(smallest, cost + 100000.0));
        }
    }
}

fn parent_ref(board: &Board, item: BoardRef) -> BoardItemRef {
    BoardItemRef {
        uuid: board.item_uuid(item),
        kind: BoardItemKind::Other,
        layer: 0,
        net: Some(net_handle(board.item_net(item))),
        has_solder_mask: false,
        local_solder_mask_margin: None,
    }
}

pub fn collect_connections(board: &Board, connectivity: &ConnectivityData, world: &World<'_>, items: &BTreeSet<Kiid>) -> Vec<Connection> {
    let mut between = Vec::new();
    let mut touching = Vec::new();
    let size = |id: ItemId| {
        let item = world.item(id);
        item.shape(item.layers().start()).map_or(0.0, |shape| shape.bbox(0).area() as f64)
    };

    for edge in connectivity.unconnected_edges() {
        let selected = |item: BoardRef| items.contains(&board.item_uuid(item));
        let (has_source, has_target) = (selected(edge.source), selected(edge.target));
        if edge.net <= 0 || !(has_source || has_target) {
            continue;
        }
        let find = |item: BoardRef| world.find_item_by_parent(World::ROOT, &parent_ref(board, item));
        let (Some(source), Some(target)) = (find(edge.source), find(edge.target)) else { continue };

        let conn = Connection { start: source, start_pos: edge.source_pos, end: target, end_pos: edge.target_pos, net: net_handle(edge.net) };
        let both = has_source && has_target;
        let turn = if both { size(target) < size(source) } else { !has_source };
        let conn = if turn { conn.turned() } else { conn };
        if both { between.push(conn) } else { touching.push(conn) }
    }
    if between.is_empty() { touching } else { between }
}
