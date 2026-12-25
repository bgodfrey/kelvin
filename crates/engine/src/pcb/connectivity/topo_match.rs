// Port of KiCad 10.0.8 pcbnew/connectivity/topo_match.cpp, with UTIL::GetRefDesPrefix from common/refdes_utils.cpp.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::geom::stl_sort;
use crate::pcb::board::Board;
use crate::pcb::footprint::LibId;

const ITER_LIMIT: i32 = 10000;
const NIL_UUID: &str = "00000000-0000-0000-0000-000000000000";

#[derive(Clone, Debug, Default)]
pub struct TopologyMismatchReason {
    pub reference: String,
    pub candidate: String,
    pub reason: String,
}

pub type ComponentMatches = BTreeMap<usize, usize>;

#[derive(Clone, Copy, PartialEq)]
struct PinId {
    component: usize,
    pin: usize,
}

#[derive(Clone)]
struct Pin {
    reference: String,
    netcode: i32,
    net_name: String,
    conns: Vec<PinId>,
}

#[derive(Clone)]
struct Component {
    reference: String,
    prefix: String,
    footprint: usize,
    fpid: LibId,
    value: String,
    symbol_uuid: Option<String>,
    pins: Vec<Pin>,
}

#[derive(Clone)]
struct BacktrackStage {
    reference: usize,
    current_match: i32,
    matches: Vec<usize>,
    locked: BTreeMap<usize, usize>,
}

#[derive(Default)]
pub struct ConnectionGraph {
    components: Vec<Component>,
    external_nets: HashSet<i32>,
}

fn ref_des_prefix(ref_des: &str) -> &str {
    let end = ref_des.char_indices().rev().find(|&(_, c)| c != '?' && !c.is_ascii_digit()).map_or(0, |(i, c)| i + c.len_utf8());
    &ref_des[..end]
}

fn is_channel_suffix(suffix: &[char]) -> bool {
    !suffix.iter().any(char::is_ascii_alphabetic)
}

fn prefixes_share_common_base(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let common_len = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    common_len != 0 && is_channel_suffix(&a[common_len..]) && is_channel_suffix(&b[common_len..])
}

fn is_unannotated_ref(reference: &str) -> bool {
    ref_des_prefix(reference).chars().last().is_some_and(|c| c == '*' || c == '?')
}

fn symbol_instance_uuid(path: &str) -> Option<String> {
    let last = path.split('/').filter(|step| !step.is_empty()).last()?.to_ascii_lowercase();
    (last != NIL_UUID).then_some(last)
}

impl Component {
    fn new(board: &Board, footprint: usize) -> Component {
        let fp = &board.footprints[footprint];
        let net_name = |code: i32| usize::try_from(code).ok().and_then(|c| board.nets.get(c)).cloned().unwrap_or_default();
        let pins = fp
            .pads
            .iter()
            .map(|pad| Pin { reference: pad.number.clone(), netcode: pad.net, net_name: net_name(pad.net), conns: Vec::new() })
            .collect();
        Component {
            reference: fp.reference().to_string(),
            prefix: ref_des_prefix(fp.reference()).to_string(),
            footprint,
            fpid: fp.fpid.clone(),
            value: fp.value().to_string(),
            symbol_uuid: symbol_instance_uuid(&fp.path),
            pins,
        }
    }

    fn is_same_kind(&self, b: &Component) -> bool {
        if !is_unannotated_ref(&self.reference) && !is_unannotated_ref(&b.reference) && !prefixes_share_common_base(&self.prefix, &b.prefix) {
            return false;
        }
        self.fpid == b.fpid
    }

    fn sort_pins_by_name(&mut self) {
        stl_sort::sort_by(&mut self.pins, |a, b| a.reference < b.reference);
    }

    fn fpid_shown(&self) -> String {
        let id = self.fpid.format();
        if id.is_empty() { "(no library ID)".to_string() } else { id }
    }
}

fn mismatch(reference: &Component, candidate: &Component, reason: String) -> TopologyMismatchReason {
    TopologyMismatchReason { reference: reference.reference.clone(), candidate: candidate.reference.clone(), reason }
}

fn build_base_net_mapping(reference: &ConnectionGraph, target: &ConnectionGraph, stage: &BacktrackStage) -> HashMap<i32, i32> {
    let mut mapping = HashMap::new();
    for (&tgt, &r) in &stage.locked {
        for (ref_pin, tgt_pin) in reference.components[r].pins.iter().zip(&target.components[tgt].pins) {
            mapping.insert(ref_pin.netcode, tgt_pin.netcode);
        }
    }
    mapping
}

fn check_candidate_net_consistency(
    base_mapping: &HashMap<i32, i32>,
    r: &Component,
    tgt: &Component,
    reason: &mut TopologyMismatchReason,
    external_nets: &HashSet<i32>,
) -> bool {
    if r.pins.len() != tgt.pins.len() {
        *reason = mismatch(
            r,
            tgt,
            format!("Component {} expects {} matching pads but candidate {} provides {}.", r.reference, r.pins.len(), tgt.reference, tgt.pins.len()),
        );
        return false;
    }
    let mut candidate_additions: HashMap<i32, i32> = HashMap::new();
    for (ref_pin, tgt_pin) in r.pins.iter().zip(&tgt.pins) {
        let (ref_net, tgt_net) = (ref_pin.netcode, tgt_pin.netcode);
        if external_nets.contains(&ref_net) || external_nets.contains(&tgt_net) {
            continue;
        }
        if let Some(&mapped) = base_mapping.get(&ref_net) {
            if mapped != tgt_net {
                let name = |pin: &Pin| if pin.net_name.is_empty() { format!("net {}", pin.netcode) } else { pin.net_name.clone() };
                *reason = mismatch(
                    r,
                    tgt,
                    format!(
                        "Pad {} of {} is on net {} but its match in candidate {} is on net {}.",
                        ref_pin.reference,
                        r.reference,
                        name(ref_pin),
                        tgt.reference,
                        name(tgt_pin)
                    ),
                );
                return false;
            }
            continue;
        }
        if let Some(&added) = candidate_additions.get(&ref_net) {
            if added != tgt_net {
                *reason = mismatch(
                    r,
                    tgt,
                    format!("Pad {} of {} has inconsistent net mapping in candidate {}.", ref_pin.reference, r.reference, tgt.reference),
                );
                return false;
            }
            continue;
        }
        candidate_additions.insert(ref_net, tgt_net);
    }
    true
}

fn break_tie(r: &Component, matches: &mut [usize], target: &ConnectionGraph) {
    let unique = |same: &dyn Fn(&Component) -> bool| {
        let hits: Vec<usize> = (0..matches.len()).filter(|&i| same(&target.components[matches[i]])).collect();
        (hits.len() == 1).then(|| hits[0])
    };
    let by_symbol = r.symbol_uuid.as_ref().and_then(|uuid| unique(&|c: &Component| c.symbol_uuid.as_ref() == Some(uuid)));
    let by_value = || (!r.value.is_empty()).then(|| unique(&|c: &Component| c.value == r.value)).flatten();
    if let Some(index) = by_symbol.or_else(by_value) {
        matches[..=index].rotate_right(1);
    }
}

impl ConnectionGraph {
    fn add_footprint(&mut self, board: &Board, footprint: usize) {
        self.components.push(Component::new(board, footprint));
    }

    fn build_connectivity(&mut self, external_nets: HashSet<i32>) {
        self.external_nets = external_nets;
        stl_sort::sort_by(&mut self.components, |a, b| {
            if a.pins.len() != b.pins.len() {
                return a.pins.len() > b.pins.len();
            }
            a.reference < b.reference
        });
        let mut nets: BTreeMap<i32, Vec<PinId>> = BTreeMap::new();
        for (ci, component) in self.components.iter_mut().enumerate() {
            component.sort_pins_by_name();
            for (pi, pin) in component.pins.iter().enumerate() {
                if pin.netcode > 0 {
                    nets.entry(pin.netcode).or_default().push(PinId { component: ci, pin: pi });
                }
            }
        }
        for (netcode, pins) in &nets {
            if self.external_nets.contains(netcode) {
                continue;
            }
            for &p in pins {
                let others = pins.iter().copied().filter(|&p2| p2 != p);
                self.components[p.component].pins[p.pin].conns.extend(others);
            }
        }
    }

    pub fn build_from_footprint_set(board: &Board, fps: &[usize], other_channel_fps: &[usize], global_nets: &HashSet<i32>) -> ConnectionGraph {
        let mut cgraph = ConnectionGraph::default();
        for &fp in fps {
            cgraph.add_footprint(board, fp);
        }
        let net_pad_counts = |set: &[usize]| {
            let mut counts: HashMap<i32, i32> = HashMap::new();
            for pad in set.iter().flat_map(|&fp| &board.footprints[fp].pads).filter(|pad| pad.net > 0) {
                *counts.entry(pad.net).or_default() += 1;
            }
            counts
        };
        let other_counts = net_pad_counts(other_channel_fps);
        let mut external_nets = global_nets.clone();
        for (net, local_count) in net_pad_counts(fps) {
            if local_count >= 2 && other_counts.get(&net).is_some_and(|&c| c >= 2) {
                external_nets.insert(net);
            }
        }
        cgraph.build_connectivity(external_nets);
        cgraph
    }

    fn pin(&self, id: PinId) -> &Pin {
        &self.components[id.component].pins[id.pin]
    }

    fn is_topologically_similar(&self, a: PinId, other: &ConnectionGraph, b: PinId) -> bool {
        self.components[a.component].is_same_kind(&other.components[b.component]) && self.pin(a).reference == other.pin(b).reference
    }

    fn is_isomorphic(&self, a: PinId, target: &ConnectionGraph, b: PinId, reason: &mut TopologyMismatchReason) -> bool {
        let (pa, pb) = (self.pin(a), target.pin(b));
        let (ca, cb) = (&self.components[a.component], &target.components[b.component]);
        if pa.conns.len() != pb.conns.len() {
            *reason = mismatch(
                ca,
                cb,
                format!(
                    "Pad {} of {} connects to {} pads, but candidate pad {} of {} connects to {}.",
                    pa.reference,
                    ca.reference,
                    pa.conns.len(),
                    pb.reference,
                    cb.reference,
                    pb.conns.len()
                ),
            );
            return false;
        }
        for &cref in &pa.conns {
            if !pb.conns.iter().any(|&c| target.is_topologically_similar(c, self, cref)) {
                *reason = mismatch(
                    ca,
                    cb,
                    format!(
                        "Pad {} of {} cannot match candidate pad {} of {} due to differing connectivity.",
                        pa.reference, ca.reference, pb.reference, cb.reference
                    ),
                );
                return false;
            }
        }
        true
    }

    fn matches_with(&self, a: usize, target: &ConnectionGraph, b: usize, reason: &mut TopologyMismatchReason) -> bool {
        let (ca, cb) = (&self.components[a], &target.components[b]);
        if ca.pins.len() != cb.pins.len() {
            *reason = mismatch(ca, cb, format!("Component {} has {} pads but candidate {} has {}.", ca.reference, ca.pins.len(), cb.reference, cb.pins.len()));
            return false;
        }
        if !ca.is_same_kind(cb) {
            let text = if !is_unannotated_ref(&ca.reference) && !is_unannotated_ref(&cb.reference) && !prefixes_share_common_base(&ca.prefix, &cb.prefix) {
                format!("Reference prefix mismatch: {} uses prefix '{}' but candidate {} uses '{}'.", ca.reference, ca.prefix, cb.reference, cb.prefix)
            } else {
                format!("Library link mismatch: {} expects '{}' but candidate {} is '{}'.", ca.reference, ca.fpid_shown(), cb.reference, cb.fpid_shown())
            };
            *reason = mismatch(ca, cb, text);
            return false;
        }
        for pin in 0..cb.pins.len() {
            if !self.is_isomorphic(PinId { component: a, pin }, target, PinId { component: b, pin }, reason) {
                return false;
            }
        }
        true
    }

    fn find_matching_components(
        &self,
        reference: &ConnectionGraph,
        r: usize,
        structural_matches: &[usize],
        structural_reason: &TopologyMismatchReason,
        partial_matches: &BacktrackStage,
        mismatch_reasons: &mut Vec<TopologyMismatchReason>,
    ) -> Vec<usize> {
        mismatch_reasons.clear();
        let ref_cmp = &reference.components[r];
        let base_net_mapping = build_base_net_mapping(reference, self, partial_matches);
        let mut matches = Vec::new();
        for &target in structural_matches {
            if partial_matches.locked.contains_key(&target) {
                continue;
            }
            let mut local_reason = mismatch(ref_cmp, &self.components[target], String::new());
            if check_candidate_net_consistency(&base_net_mapping, ref_cmp, &self.components[target], &mut local_reason, &self.external_nets) {
                matches.push(target);
            } else {
                mismatch_reasons.push(local_reason);
            }
        }
        let sim_scores: HashMap<usize, f64> = matches
            .iter()
            .map(|&m| {
                let same = ref_cmp.pins.iter().zip(&self.components[m].pins).filter(|(a, b)| a.netcode == b.netcode).count();
                (m, same as f64 / ref_cmp.pins.len() as f64)
            })
            .collect();
        stl_sort::sort_by(&mut matches, |a, b| {
            let (sim_a, sim_b) = (sim_scores[a], sim_scores[b]);
            if sim_a != sim_b {
                return sim_a > sim_b;
            }
            self.components[*a].reference < self.components[*b].reference
        });
        if matches.is_empty() && mismatch_reasons.is_empty() {
            if !structural_reason.reason.is_empty() {
                mismatch_reasons.push(structural_reason.clone());
            } else {
                mismatch_reasons.push(TopologyMismatchReason {
                    reference: ref_cmp.reference.clone(),
                    candidate: String::new(),
                    reason: "No compatible component found in the target area.".to_string(),
                });
            }
        }
        matches
    }

    pub fn find_isomorphism(&self, target: &ConnectionGraph) -> Result<ComponentMatches, Vec<TopologyMismatchReason>> {
        let failure = |reason: &str| Err(vec![TopologyMismatchReason { reason: reason.to_string(), ..Default::default() }]);
        if self.components.is_empty() || target.components.is_empty() {
            return failure("One or both of the areas has no components assigned.");
        }
        if self.components.len() != target.components.len() {
            return failure("Component count mismatch");
        }
        let count = self.components.len();
        let mut structural_matches = vec![Vec::new(); count];
        let mut structural_reasons = vec![TopologyMismatchReason::default(); count];
        for i in 0..count {
            let (mut reason, mut best_reason) = (TopologyMismatchReason::default(), TopologyMismatchReason::default());
            for t in 0..target.components.len() {
                if self.matches_with(i, target, t, &mut reason) {
                    structural_matches[i].push(t);
                } else if best_reason.reason.is_empty() || self.components[i].is_same_kind(&target.components[t]) {
                    best_reason = reason.clone();
                }
            }
            if structural_matches[i].is_empty() {
                structural_reasons[i] = best_reason;
            }
        }
        let mut mismatch_reasons = Vec::new();
        let mut local_reasons = Vec::new();
        let mut stack = vec![BacktrackStage { reference: 0, current_match: -1, matches: Vec::new(), locked: BTreeMap::new() }];
        let mut nloops = 0;
        while let Some(current) = stack.last_mut() {
            nloops += 1;
            let r = current.reference;
            current.locked.retain(|_, locked_ref| *locked_ref != r);
            if nloops >= ITER_LIMIT {
                mismatch_reasons.insert(0, TopologyMismatchReason { reason: "Iteration count exceeded (timeout)".to_string(), ..Default::default() });
                return Err(mismatch_reasons);
            }
            if current.current_match < 0 {
                current.matches =
                    target.find_matching_components(self, r, &structural_matches[r], &structural_reasons[r], current, &mut local_reasons);
                if current.matches.is_empty() && mismatch_reasons.is_empty() && !local_reasons.is_empty() {
                    mismatch_reasons = local_reasons.clone();
                }
                current.current_match = 0;
            }
            if current.current_match == 0 && current.matches.len() > 1 {
                break_tie(&self.components[r], &mut current.matches, target);
            }
            if current.current_match as usize >= current.matches.len() {
                stack.pop();
                continue;
            }
            let matched = current.matches[current.current_match as usize];
            current.current_match += 1;
            current.locked.insert(matched, r);
            if current.locked.len() == count {
                return Ok(current.locked.iter().map(|(&t, &cr)| (self.components[cr].footprint, target.components[t].footprint)).collect());
            }
            let locked_refs: HashSet<usize> = current.locked.values().copied().collect();
            let mut min_matches = usize::MAX;
            let (mut alt_next_ref, mut best_next) = (None, None);
            for i in (0..count).filter(|&i| i != r && !locked_refs.contains(&i)) {
                let mut reasons = Vec::new();
                let matches = target.find_matching_components(self, i, &structural_matches[i], &structural_reasons[i], current, &mut reasons);
                if matches.len() == 1 {
                    best_next = Some((i, matches));
                    break;
                } else if matches.is_empty() {
                    alt_next_ref = Some(i);
                    if mismatch_reasons.is_empty() && !reasons.is_empty() {
                        mismatch_reasons = reasons;
                    }
                } else if matches.len() < min_matches {
                    min_matches = matches.len();
                    best_next = Some((i, matches));
                }
            }
            let mut next = current.clone();
            match best_next {
                Some((i, matches)) => {
                    next.reference = i;
                    next.matches = matches;
                    next.current_match = 0;
                }
                None => {
                    next.reference = alt_next_ref.expect("an unlocked component remains while the match is incomplete");
                    next.current_match = -1;
                }
            }
            stack.push(next);
        }
        Err(mismatch_reasons)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::V2;
    use crate::pcb::footprint::Footprint;
    use crate::pcb::pad::Pad;
    use crate::pcb::text::FieldId;

    fn lib_id(library: &str, item: &str) -> LibId {
        LibId { library: library.to_string(), item: item.to_string() }
    }

    fn add_net(board: &mut Board, name: &str) -> i32 {
        board.nets.push(name.to_string());
        board.nets.len() as i32 - 1
    }

    fn add_footprint(board: &mut Board, fpid: &LibId, reference: &str, pads: &[(&str, i32)]) -> usize {
        let mut fp = Footprint::new();
        fp.fpid = fpid.clone();
        fp.fields.iter_mut().find(|f| f.id == FieldId::Reference).expect("a reference field").text.base.text = reference.to_string();
        for &(number, net) in pads {
            let mut pad = Pad::new(V2::default(), 2);
            pad.number = number.to_string();
            pad.net = net;
            fp.pads.push(pad);
        }
        board.footprints.push(fp.into());
        board.footprints.len() - 1
    }

    fn graph_of(board: &Board, footprints: &[usize]) -> ConnectionGraph {
        let mut graph = ConnectionGraph::default();
        for &fp in footprints {
            graph.add_footprint(board, fp);
        }
        graph.build_connectivity(HashSet::new());
        graph
    }

    fn single_pair(reference: &str, target: &str) -> (ConnectionGraph, ConnectionGraph) {
        let mut board = Board::default();
        let fpid = lib_id("Package_SO", "SOIC-8_3.9x4.9mm_P1.27mm");
        let r = add_footprint(&mut board, &fpid, reference, &[("1", 1), ("2", 2)]);
        let t = add_footprint(&mut board, &fpid, target, &[("1", 3), ("2", 4)]);
        (graph_of(&board, &[r]), graph_of(&board, &[t]))
    }

        #[test]
    fn topo_match_refdes_forms() {
        let cases: &[(&str, fn())] = &[
            ("topology_match_dotted_ref_des", || {
        let (cg_ref, cg_target) = single_pair("TRIM_1.1", "TRIM_2.1");
        assert!(cg_ref.components[0].is_same_kind(&cg_target.components[0]));
        assert!(cg_ref.find_isomorphism(&cg_target).is_ok());
    }),
            ("topology_match_unannotated_reference", || {
        let (cg_ref, cg_target) = single_pair("REF**", "SW1");
        assert!(cg_ref.components[0].is_same_kind(&cg_target.components[0]));
        assert!(cg_ref.find_isomorphism(&cg_target).is_ok());
    }),
        ];
        crate::test_ref::run_cases(cases);
    }

    #[test]
    fn topology_match_annotated_references_keep_prefix_check() {
        let mut board = Board::default();
        let (fpid, other_fpid) = (lib_id("_BugFpLib", "SW_Hotswap"), lib_id("_BugFpLib", "R_0402"));
        let target = add_footprint(&mut board, &fpid, "SW1", &[]);
        let unrelated = add_footprint(&mut board, &fpid, "U1A", &[]);
        let placeholder = add_footprint(&mut board, &other_fpid, "REF**", &[]);
        let cmp_target = Component::new(&board, target);
        assert!(!Component::new(&board, unrelated).is_same_kind(&cmp_target));
        assert!(!Component::new(&board, placeholder).is_same_kind(&cmp_target));
    }

    #[test]
    fn topo_match_boundary_signal_net_not_excluded() {
        let mut board = Board::default();
        let gnd = add_net(&mut board, "GND");
        let vcc = add_net(&mut board, "+5VP");
        let chain_in_ref = add_net(&mut board, "Net-(D-RefChainIn)");
        let bridge = add_net(&mut board, "Net-(D38-DOUT)");
        let chain_out_tgt = add_net(&mut board, "Net-(D43-DOUT)");
        let unconnected: Vec<i32> = ["D2", "D3", "D5", "D6"].iter().map(|d| add_net(&mut board, &format!("unconnected-({d}-DOUT)"))).collect();
        let led = lib_id("TestLib", "WS2812");
        let mut make_led =
            |reference: &str, dout: i32, din: i32| add_footprint(&mut board, &led, reference, &[("1", dout), ("2", gnd), ("3", din), ("4", vcc)]);
        let ref_fps = [make_led("D1", bridge, chain_in_ref), make_led("D2", unconnected[0], chain_in_ref), make_led("D3", unconnected[1], chain_in_ref)];
        let tgt_fps = [make_led("D4", chain_out_tgt, bridge), make_led("D5", unconnected[2], bridge), make_led("D6", unconnected[3], bridge)];
        let cg_ref = ConnectionGraph::build_from_footprint_set(&board, &ref_fps, &tgt_fps, &HashSet::new());
        let cg_target = ConnectionGraph::build_from_footprint_set(&board, &tgt_fps, &ref_fps, &HashSet::new());
        let result = cg_ref.find_isomorphism(&cg_target).expect("the boundary net stays in the comparison");
        assert_eq!(result.len(), ref_fps.len());
    }

    #[test]
    fn topo_match_tie_breaks_identical_parts_by_value() {
        let mut board = Board::default();
        let receptacle = lib_id("Don-Con", "Mill-Max-Pin_Receptacle");
        let mut make = |reference: &str, value: &str, with_symbol_path: bool| {
            let net = add_net(&mut board, &format!("net_{reference}"));
            let fp = add_footprint(&mut board, &receptacle, reference, &[("1", net)]);
            let footprint = &mut board.footprints[fp];
            footprint.fields.iter_mut().find(|f| f.id == FieldId::Value).expect("a value field").text.base.text = value.to_string();
            if with_symbol_path {
                footprint.path = format!("/{}", crate::kiid::Kiid::random());
            }
            fp
        };
        let refs = [make("J3", "NC_0", false), make("J5", "NC_1", false), make("J6", "NO_0", false), make("J7", "NO_1", false)];
        let targets = [make("J20", "NO_1", true), make("J21", "NO_0", true), make("J22", "NC_1", true), make("J23", "NC_0", true)];
        let (cg_ref, cg_target) = (graph_of(&board, &refs), graph_of(&board, &targets));
        let result = cg_ref.find_isomorphism(&cg_target).expect("the four receptacles match");
        assert_eq!(result.len(), 4);
        for (&r, &t) in &result {
            assert_eq!(board.footprints[r].value(), board.footprints[t].value());
        }
    }
}
