use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

use kelvin_engine::ax::pad_label;
use kelvin_engine::core::Engine;
use kelvin_engine::geom::V2;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::layer::PcbLayerId;
use kelvin_engine::pcb::net_settings::NetSettings;
use kelvin_engine::pcb::pad::{Pad, PadAttrib};
use kelvin_engine::pcb::track::{BoardTrack, Track, Via};
use serde_json::{Value, json};

use super::{track_length, via_layers};

type Node = (i32, i32, PcbLayerId);
type Copper = BTreeMap<Node, Vec<(Node, u64)>>;

fn graph(board: &Board, net: i32) -> Copper {
    let mut endpoints = BTreeMap::<PcbLayerId, BTreeSet<(i32, i32)>>::new();
    for item in board.tracks.iter().filter(|item| item.net() == net) {
        match item {
            BoardTrack::Track(t) => endpoints.entry(t.layer).or_default().extend([(t.start.x, t.start.y), (t.end.x, t.end.y)]),
            BoardTrack::Via(v) => {
                for layer in via_layers(board, item) {
                    endpoints.entry(layer).or_default().insert((v.pos.x, v.pos.y));
                }
            }
        }
    }
    let mut paths = Copper::new();
    let mut link = |a, b, length| {
        paths.entry(a).or_default().push((b, length));
        paths.entry(b).or_default().push((a, length));
    };
    for pad in board.footprints.iter().flat_map(|fp| &fp.pads).filter(|pad| pad.net == net && pad.attribute == PadAttrib::Pth) {
        let mut first = None;
        for (&layer, points) in &mut endpoints {
            if !pad.is_on_layer(layer) {
                continue;
            }
            points.insert((pad.pos.x, pad.pos.y));
            let here = (pad.pos.x, pad.pos.y, layer);
            if let Some(previous) = first {
                link(previous, here, 0);
            } else {
                first = Some(here);
            }
        }
    }
    for item in board.tracks.iter().filter(|item| item.net() == net) {
        match item {
            BoardTrack::Track(t) if t.mid.is_some() => link((t.start.x, t.start.y, t.layer), (t.end.x, t.end.y, t.layer), track_length(item).round() as u64),
            BoardTrack::Track(t) => {
                let line = kelvin_engine::geom::seg::Seg::new(t.start, t.end);
                let a = (t.start.x, t.start.y);
                let b = (t.end.x, t.end.y);
                let mut last: Option<V2> = None;
                for &(x, y) in endpoints[&t.layer].range(a.min(b)..=a.max(b)) {
                    let p = V2::new(x, y);
                    if !line.contains(p) {
                        continue;
                    }
                    if let Some(prev) = last {
                        let d = p - prev;
                        link((prev.x, prev.y, t.layer), (x, y, t.layer), d.euclidean_norm() as u64);
                    }
                    last = Some(p);
                }
            }
            BoardTrack::Via(v) => {
                for l in via_layers(board, item).windows(2) {
                    link((v.pos.x, v.pos.y, l[0]), (v.pos.x, v.pos.y, l[1]), 0);
                }
            }
        }
    }
    paths
}

fn path(paths: &Copper, source: &Pad, target: &Pad, error: i32) -> Option<f64> {
    let on = |pad: &Pad, (x, y, layer): Node| pad.is_on_layer(layer) && pad.hit_test(V2::new(x, y), 0, error);
    let mut open: BinaryHeap<_> = paths.keys().filter(|&&node| on(source, node)).map(|&node| Reverse((0_u64, node))).collect();
    let mut seen = BTreeSet::new();
    while let Some(Reverse((length, node))) = open.pop() {
        if !seen.insert(node) {
            continue;
        }
        if on(target, node) {
            return Some(length as f64);
        }
        for &(next, cost) in &paths[&node] {
            if !seen.contains(&next) {
                open.push(Reverse((length + cost, next)));
            }
        }
    }
    None
}

fn plane_sites(board: &Board, net: i32) -> Vec<V2> {
    let fills: Vec<_> = board
        .zones
        .iter()
        .filter(|zone| zone.net == net && zone.is_filled && !zone.is_rule_area)
        .flat_map(|z| z.fills.keys().map(|&layer| (layer, z.fill_poly_set(layer))))
        .collect();
    board
        .tracks
        .iter()
        .filter_map(|item| {
            let BoardTrack::Via(v) = item else { return None };
            (v.net == net && fills.iter().any(|(layer, fill)| v.is_on_layer(*layer, board) && fill.contains(v.pos, -1, 0, false))).then_some(v.pos)
        })
        .collect()
}

#[derive(Default)]
struct Sample {
    rail: Option<f64>,
    supply_via: Option<f64>,
    ground_via: Option<f64>,
}

impl Sample {
    fn complete(&self) -> Option<f64> {
        Some(self.rail? + self.supply_via? + self.ground_via?)
    }
}

fn samples(board: &Board, pairs: &[Value]) -> Vec<Sample> {
    let mut pads = BTreeMap::new();
    for fp in &board.footprints {
        for (i, pad) in fp.pads.iter().enumerate() {
            pads.entry(pad_label(fp, i)).and_modify(|entry| *entry = None).or_insert(Some((fp, pad)));
        }
    }
    let find = |v: &Value| pads.get(v.as_str()?).copied().flatten();
    let mut paths = BTreeMap::new();
    let mut sites = BTreeMap::new();
    let mut distance = |pad: &Pad| {
        sites.entry(pad.net).or_insert_with(|| plane_sites(board, pad.net)).iter().map(|p| (*p - pad.pos).euclidean_norm()).min().map(|d| f64::from(d) / 1e6)
    };
    pairs
        .iter()
        .map(|pair| {
            let Some((cap, rail)) = find(&pair["cap_pad"]).filter(|(_, p)| pair["rail"] == board.net_name(p.net)) else { return Sample::default() };
            let ground = cap.pads.iter().find(|p| p.net != rail.net && pair["ground"] == board.net_name(p.net));
            let copper = find(&pair["ic_pad"])
                .filter(|(_, ic)| ic.net == rail.net)
                .and_then(|(_, ic)| path(paths.entry(rail.net).or_insert_with(|| graph(board, rail.net)), ic, rail, board.design.max_error));
            Sample { rail: copper.map(|nm| nm / 1e6), supply_via: distance(rail), ground_via: ground.and_then(&mut distance) }
        })
        .collect()
}

pub(super) fn compare_loops(
    designer: &Board,
    routed: &Board,
    pairs: &[Value],
    before: &mut BTreeMap<&'static str, f64>,
    after: &mut BTreeMap<&'static str, f64>,
) -> [Vec<Value>; 2] {
    let reference = samples(designer, pairs);
    let result = samples(routed, pairs);
    let describe = |own: &[Sample], other: &[Sample], out: &mut BTreeMap<&'static str, f64>| {
        let mut rails = Vec::new();
        let mut loops = Vec::new();
        let mut rows = Vec::new();
        for ((a, b), pair) in own.iter().zip(other).zip(pairs) {
            if let (Some(length), Some(_)) = (a.rail, b.rail) {
                rails.push(length);
            }
            if let (Some(length), Some(_)) = (a.complete(), b.complete()) {
                loops.push(length);
            }
            rows.push(json!({"ic_pad":pair["ic_pad"],"cap_pad":pair["cap_pad"],"rail":pair["rail"],"ground":pair["ground"],
                "rail_mm":a.rail,"supply_via_mm":a.supply_via,"ground_via_mm":a.ground_via,"loop_mm":a.complete()}));
        }
        out.insert("decap_pairs", own.len() as f64);
        out.insert("decap_rail_paths", own.iter().filter(|s| s.rail.is_some()).count() as f64);
        out.insert("decap_missing_supply_vias", own.iter().filter(|s| s.supply_via.is_none()).count() as f64);
        out.insert("decap_missing_ground_vias", own.iter().filter(|s| s.ground_via.is_none()).count() as f64);
        out.insert("decap_loops_measured", own.iter().filter(|s| s.complete().is_some()).count() as f64);
        out.insert("decap_rails_matched", rails.len() as f64);
        out.insert("decap_loops_matched", loops.len() as f64);
        for (name, values) in [("decap_rail_mm_median", &mut rails), ("decap_loop_mm_median", &mut loops)] {
            if !values.is_empty() {
                values.sort_by(f64::total_cmp);
                out.insert(name, crate::route_bench::percentile(values, 0.5));
            }
        }
        rows
    };
    [describe(&reference, &result, before), describe(&result, &reference, after)]
}

fn pad_limited(board: &Board, track: &Track, preferred: i32, length: f64) -> bool {
    board.footprints.iter().any(|fp| {
        fp.pads.iter().any(|pad| {
            if pad.net != track.net || !pad.is_on_layer(track.layer) || (pad.pos != track.start && pad.pos != track.end) {
                return false;
            }
            let size = pad.size(track.layer);
            let pitch = fp.pads.iter().filter(|other| other.pos != pad.pos).map(|other| (other.pos - pad.pos).euclidean_norm()).min().unwrap_or(1_200_000);
            size.x.min(size.y) < preferred && track.width >= size.x.min(size.y) && length <= 2.0 * f64::from(pitch) + 1.0
        })
    })
}

fn array_ok(via: &Via, others: &[&Via], wanted: usize, gap: i32) -> bool {
    let diameter = via.width(kelvin_engine::pcb::layer::F_CU);
    let pitch = diameter.saturating_add(gap);
    let mut group = vec![via.pos];
    let mut index = 0;
    while index < group.len() && group.len() < wanted {
        for &other in others {
            if !group.contains(&other.pos) && other.padstack == via.padstack && (other.pos - group[index]).euclidean_norm() <= pitch.saturating_add(1) {
                group.push(other.pos);
            }
        }
        index += 1;
    }
    group.len() >= wanted
}

pub(super) fn measure(engine: &Engine, nets: Option<&BTreeSet<i32>>, out: &mut BTreeMap<&'static str, f64>) -> Result<Vec<Value>, String> {
    let board = engine.design().pcb();
    let mut args = json!({"full":true});
    let mut pairs = Vec::new();
    let settings = NetSettings::load(engine.project.as_ref().map(|p| &p.file), &board.legacy);
    let mut rails = 0;
    let mut wide = 0;
    let mut jumps = 0;
    let mut arrays = 0;
    loop {
        let page = engine.query("board.autoroute_intent", &args).map_err(|e| e.to_string())?;
        for row in page["nets"].as_array().ok_or("intent has no net list")? {
            if !matches!(row["role"].as_str(), Some("power" | "ground" | "switch_node")) {
                continue;
            }
            let name = row["net"].as_str().ok_or("intent has no net name")?;
            let net = board.find_net_by_name(name).ok_or_else(|| format!("intent refers to absent net {name}"))?;
            if nets.is_some_and(|codes| !codes.contains(&net)) {
                continue;
            }
            let class = settings.effective_net_class(name);
            let mut widths = Vec::new();
            let mut length = 0.0;
            let mut good = 0.0;
            let mut vias = Vec::new();
            for item in board.tracks.iter().filter(|item| item.net() == net) {
                match item {
                    BoardTrack::Track(t) => {
                        let nm = track_length(item);
                        let preferred =
                            row["preferred_width_mm"][board.layer_name(t.layer)].as_f64().map_or(class.track_width.get(), |mm| (mm * 1e6).round() as i32);
                        widths.push(t.width);
                        if t.width < preferred && pad_limited(board, t, preferred, nm) {
                            continue;
                        }
                        length += nm;
                        if t.width >= preferred {
                            good += nm;
                        }
                    }
                    BoardTrack::Via(v) => vias.push(v),
                }
            }
            if !widths.is_empty() {
                widths.sort_unstable();
                rails += 1;
                wide += usize::from(widths[(widths.len() - 1) / 2] >= class.track_width.get() && good >= 0.8 * length);
            }
            let wanted = row["min_vias_per_jump"].as_u64().unwrap_or(1) as usize;
            if wanted > 1 {
                jumps += vias.len();
                arrays += vias.iter().filter(|v| array_ok(v, &vias, wanted, class.clearance.get())).count();
            }
        }
        pairs.extend(page["decoupling"].as_array().ok_or("intent has no capacitor list")?.iter().cloned());
        if page["next_cursor"].is_null() {
            break;
        }
        if args["cursor"] == page["next_cursor"] {
            return Err("intent cursor stalled".into());
        }
        args["cursor"] = page["next_cursor"].clone();
    }
    out.insert("power_nets_with_tracks", f64::from(rails));
    out.insert("power_vias_requiring_array", jumps as f64);
    if rails > 0 {
        out.insert("power_width_ok", wide as f64 / f64::from(rails));
    }
    if jumps > 0 {
        out.insert("power_vias_ok", arrays as f64 / jumps as f64);
    }
    if let Some(nets) = nets {
        pairs.retain(|pair| pair["rail"].as_str().and_then(|name| board.find_net_by_name(name)).is_some_and(|net| nets.contains(&net)));
    }
    Ok(pairs)
}
