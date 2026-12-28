use std::hash::{DefaultHasher, Hash, Hasher};

use kelvin_engine::core::Engine;
use kelvin_engine::core::sync::{netlist_of_loaded, schematic_for_netlist};
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::board_bbox::board_edges_bbox;
use kelvin_engine::pcb::netlist_reader::Component;
use kelvin_engine::pcb::track::BoardTrack;

pub(super) const PARTS: [(&str, &str); 3] = [("Conn_01x02", "a 2-pin connector"), ("R", "a resistor"), ("LED", "an LED")];

#[derive(Clone, Default)]
pub(super) struct Facts {
    pub missing: Vec<&'static str>,
    pub wired: bool,
    pub assigned: usize,
    pub on_board: bool,
    pub arranged: bool,
    pub routed: bool,
    pub board: u64,
}

fn net_of<'a>(component: &'a Component, pin: &str) -> Option<&'a str> {
    let net = component.nets.iter().find(|net| net.pin_name == pin)?;
    Some(net.net_name.as_str()).filter(|name| !name.starts_with("unconnected-"))
}

fn joined([connector, resistor, led]: [&Component; 3]) -> bool {
    let (Some(plug_1), Some(plug_2), Some(cathode), Some(anode)) = (net_of(connector, "1"), net_of(connector, "2"), net_of(led, "1"), net_of(led, "2")) else { return false };
    let (Some(first), Some(second)) = (net_of(resistor, "1"), net_of(resistor, "2")) else { return false };
    let far = if first == anode { second } else if second == anode { first } else { return false };
    let plugs = [plug_1, plug_2];
    plug_1 != plug_2 && anode != cathode && !plugs.contains(&anode) && plugs.contains(&far) && plugs.contains(&cathode) && far != cathode
}

fn signature(board: &Board) -> u64 {
    let mut footprints: Vec<_> = board.footprints.iter().map(|footprint| (footprint.uuid.to_string(), footprint.pos.x, footprint.pos.y, footprint.orient.degrees().to_bits())).collect();
    let mut tracks: Vec<_> = board.tracks.iter().filter_map(|item| if let BoardTrack::Track(track) = item { Some((track.start.x, track.start.y, track.end.x, track.end.y)) } else { None }).collect();
    footprints.sort();
    tracks.sort();
    let mut hash = DefaultHasher::new();
    (footprints, tracks).hash(&mut hash);
    hash.finish()
}

pub(super) fn read(engine: &Engine) -> Facts {
    let mut facts = Facts { missing: PARTS.iter().map(|(_, words)| *words).collect(), ..Facts::default() };
    let netlist = schematic_for_netlist(engine).and_then(|loaded| netlist_of_loaded(&loaded));
    let parts: Vec<Option<&Component>> = PARTS.iter().map(|(name, _)| netlist.as_ref().ok()?.components.iter().find(|component| component.name == *name)).collect();
    facts.missing = PARTS.iter().zip(&parts).filter(|(_, part)| part.is_none()).map(|((_, words), _)| *words).collect();
    let [Some(connector), Some(resistor), Some(led)] = parts[..] else { return facts };
    let parts = [connector, resistor, led];
    facts.wired = joined(parts);
    facts.assigned = parts.iter().filter(|part| !part.fpid.item.is_empty()).count();
    let Some((_, board)) = engine.design().board.as_ref() else { return facts };
    facts.board = signature(board);
    let placed: Vec<_> = parts.iter().filter_map(|part| board.footprints.iter().find(|footprint| footprint.reference() == part.reference)).collect();
    facts.on_board = placed.len() == parts.len() && placed.iter().all(|footprint| footprint.pads.iter().all(|pad| pad.net > 0));
    let edges = board_edges_bbox(board);
    facts.arranged = facts.on_board && placed.iter().all(|footprint| footprint.pads.iter().all(|pad| edges.contains(pad.pos)));
    facts.routed = facts.arranged && engine.design().connectivity().is_some_and(|connectivity| connectivity.unconnected_count(false) == 0);
    facts
}
