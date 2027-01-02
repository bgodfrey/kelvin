use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use serde_json::{Value, json};

use crate::ax::pad_label;
use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::{Item, ItemRef};
use crate::pcb::connectivity::UnconnectedEdge;

use super::pcb_route_auto::{Plan, layers_of};
use super::pcb_route_couple::groups;
use super::pcb_route_spec::Spec;

const ENDS_IN_ZONE: &str = "the connection ends in a copper zone: add a via or a track to the pour";

#[derive(Clone, Serialize)]
pub(super) struct Skipped {
    #[serde(skip)]
    pub(super) copper_area: Option<i32>,
    #[serde(flatten)]
    diagnostic: super::pcb_route_report::FailureDiagnostic,
    pub(super) net: String,
    from: [i32; 2],
    to: [i32; 2],
    from_name: String,
    to_name: String,
    reason: &'static str,
}

pub(super) fn end_name(board: &Board, item: ItemRef) -> String {
    let net = |net: i32| usize::try_from(net).ok().and_then(|net| board.nets.get(net)).map_or("", String::as_str);
    match item {
        ItemRef::Pad { footprint, pad } => pad_label(&board.footprints[footprint as usize], pad as usize),
        ItemRef::Track(index) => match board.item(ItemRef::Track(index)) {
            Item::Via(via) => format!("via of {}", net(via.net)),
            Item::Track(track) => format!("track of {}", net(track.net)),
            _ => unreachable!("a track slot holds a track or a via"),
        },
        ItemRef::Zone(index) => {
            let zone = &board.zones[index as usize];
            if zone.name.is_empty() {
                let layers: Vec<String> = zone.layers.seq().into_iter().take(2).map(|layer| board.layer_name(layer)).collect();
                format!("zone {}", layers.join("+"))
            } else {
                zone.name.clone()
            }
        }
        ItemRef::Shape(_) => "drawing".to_string(),
    }
}

pub(super) fn skipped(board: &Board, edges: &[UnconnectedEdge], nets: &Option<BTreeSet<i32>>, items: &[ItemRef]) -> Vec<Skipped> {
    let ends_in_copper_area = |item: ItemRef| matches!(item, ItemRef::Zone(_) | ItemRef::Shape(_));
    let mut found: Vec<&UnconnectedEdge> = edges
        .iter()
        .filter(|edge| super::pcb_route_auto::planes::drop_ends(board,edge.source,edge.target).is_none())
        .filter(|edge| ends_in_copper_area(edge.source) || ends_in_copper_area(edge.target))
        .filter(|edge| nets.as_ref().is_none_or(|nets| nets.contains(&edge.net)))
        .filter(|edge| items.is_empty() || items.contains(&edge.source) || items.contains(&edge.target))
        .collect();
    found.sort_by_key(|edge| (edge.net, edge.source_pos.x, edge.source_pos.y, edge.target_pos.x, edge.target_pos.y));
    let point = |at: V2| [at.x, at.y];
    found
        .into_iter()
        .map(|edge| {
            let reason = match (board.item(edge.source), board.item(edge.target)) {
                (Item::Zone(zone), Item::Pad(pad)) | (Item::Pad(pad), Item::Zone(zone))
                    if zone.outline.first().is_some_and(|outline| crate::pcb::shape_geom::geom_chain(outline).point_inside(pad.pos, 0, false)) =>
                {
                    "ZoneKeepsPadOut: check the zone connection and pad clearance"
                }
                _ => ENDS_IN_ZONE,
            };
            let zone = if matches!(edge.source, ItemRef::Zone(_)) { edge.source } else { edge.target };
            let layer = layers_of(board, zone).first().map(|&layer| board.layer_name(layer));
            let mut diagnostic = super::pcb_route_report::FailureDiagnostic::new(reason, &Value::Null, edge.source_pos, layer);
            diagnostic.zone(board, zone);
            Skipped {
                copper_area: Some(edge.net),
                diagnostic,
                reason,
                net: board.nets[edge.net as usize].clone(),
                from: point(edge.source_pos),
                to: point(edge.target_pos),
                from_name: end_name(board, edge.source),
                to_name: end_name(board, edge.target),
            }
        })
        .collect()
}

pub(super) fn fixed_mates(board: &Board, edges: &[UnconnectedEdge], connections: &[super::pcb_route_auto::Connection], intent: Option<&super::pcb_route_intent::DesignIntent>, pairs: bool) -> BTreeSet<i32> {
    let (true, Some(intent)) = (pairs, intent) else { return BTreeSet::new() };
    let mut mates: BTreeSet<_> = connections.iter().filter_map(|c| {
        let mate = intent.get(c.net)?.pair_mate?;
        (intent.get(mate)?.pair_mate == Some(c.net)).then_some(mate)
    }).collect();
    for edge in edges {
        mates.remove(&edge.net);
    }
    mates.retain(|&mate| board.tracks.iter().any(|track| matches!(track, crate::pcb::track::BoardTrack::Track(t) if t.net == mate)));
    mates
}

pub(super) fn describe(board: &Board, plan: &Plan, spec: &mut Spec) -> Value {
    let name = |net: i32| plan.net_names[net as usize].clone();
    let mut counts: BTreeMap<i32, (usize, usize)> = BTreeMap::new();
    for (index, connection) in plan.connections.iter().enumerate() {
        counts.entry(connection.net).or_insert((0, index)).0 += 1;
    }
    let nets: Vec<Value> = counts
        .into_iter()
        .map(|(net, (connections, first))| {
            let at = plan.connections[first].from;
            let layer = plan.layers_for[first].source.first().or_else(|| plan.layers_for[first].middle.first()).copied().unwrap_or(crate::pcb::layer::F_CU);
            let sizes = spec.sizes(net, layer, at);
            let described = spec.net(net);
            json!({
                "net": name(net),
                "connections": connections,
                "class": described.map(|net| net.class.as_str()),
                "width_nm": plan.net_intent(net).map_or(sizes.width, |i| if sizes.explicit_width { i.width(sizes.width) } else { i.preferred(layer, sizes.width) }),
                "via_nm": sizes.via_diameter,
                "partner": described.and_then(|net| net.partner).map(name),
            })
        })
        .collect();
    let planes = plan.planes();
    let layers: Vec<Value> = board
        .enabled_layers
        .cu_stack()
        .into_iter()
        .map(|layer| json!({ "layer": board.layer_name(layer), "searched": plan.layers_for.iter().any(|layers| layers.middle.contains(&layer)), "why_not": Value::Null, "plane": planes.contains(&layer) }))
        .collect();
    let pairs: Vec<Value> = groups(plan).into_iter().map(|group| json!([name(group.nets[0]), name(group.nets[1])])).collect();
    let length_rules = plan.connections.iter().map(|connection| connection.net).collect::<BTreeSet<_>>().into_iter().filter(|&net| spec.net(net).is_some_and(|net| !net.length.is_empty())).count();
    let no_copper = plan.connections.iter().flat_map(|connection| [connection.source, connection.target]).filter(|&item| layers_of(board, item).is_empty()).count();
    let mut result = json!({
        "plan_only": true,
        "intent": plan.intent.as_ref().map(|i| i.table(board)),
        "intent_summary": plan.intent.as_ref().map(|i| i.summary()),
        "blocking": plan.intent.as_ref().map_or_else(Vec::new, |i| i.blocking()),
        "connections": plan.connections.len(),
        "nets": nets,
        "layers": layers,
        "pairs": pairs,
        "skipped": plan.skipped,
        "length_rules": length_rules,
        "unrouted_pads_without_copper_layer": no_copper,
    });
    if let Some(scope) = &plan.repair { result["repair"] = scope.report(); }
    result
}

impl Plan {
    pub(super) fn net_intent(&self, net: i32) -> Option<&super::pcb_route_intent::NetIntent> {
        self.intent.as_ref()?.get(net)
    }

    pub(super) fn set_intent(&mut self, board: &Board, intent: Option<std::sync::Arc<super::pcb_route_intent::DesignIntent>>) {
        let Some(intent) = intent else { return };
        if self.plane_cost && crate::backplane::compatible() {
            self.map = std::sync::Arc::new(super::pcb_route_auto::planes::PlaneMap::shaded(board, &intent));
        }
        let mut kept = Vec::new();
        for (index, connection) in self.connections.iter().enumerate() {
            if intent.get(connection.net).is_some_and(|net| net.skip) {
                let reason = "skipped by you";
                let layer = self.layers_for[index].source.first().map(|&layer| board.layer_name(layer));
                let mut diagnostic = super::pcb_route_report::FailureDiagnostic::new(reason, &Value::Null, connection.from, layer);
                diagnostic.blocker_reason = Some("the net was excluded before the search");
                diagnostic.fix_reason = Some("the skip was requested");
                self.skipped.push(Skipped {
                    copper_area: None,
                    diagnostic,
                    net: board.net_name(connection.net).into(),
                    from: [connection.from.x, connection.from.y], to: [connection.to.x, connection.to.y],
                    from_name: end_name(board, connection.source), to_name: end_name(board, connection.target),
                    reason,
                });
            } else {
                kept.push(index);
            }
        }
        if kept.len() != self.connections.len() {
            self.connections = kept.iter().map(|&i| self.connections[i]).collect();
            self.layers_for = kept.iter().map(|&i| self.layers_for[i].clone()).collect();
        }
        self.intent = Some(intent);
    }
}
