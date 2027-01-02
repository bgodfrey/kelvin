use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use kelvin_engine::core::{Call, Engine};
use kelvin_engine::geom::V2;
use kelvin_engine::geom::shape_arc::ShapeArc;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::layer::PcbLayerId;
use kelvin_engine::pcb::pad::PadAttrib;
use kelvin_engine::pcb::track::BoardTrack;
use kelvin_engine::router::pns_kicad_iface::PreviewShape;
use kelvin_engine::router::{pns_counters, time_limit};
use serde_json::{Value, json};

const WOBBLE: f64 = 350_000.0;
const SAME_LENGTH: f64 = 2e-3;
const SAME_PLACE: f64 = 0.1;
const REACHED: f64 = 2_000.0;

struct Options {
    board: String,
    gesture: String,
    mode: String,
    paths: usize,
    step: f64,
    radius: f64,
    pads: usize,
    strands: usize,
    repeat: usize,
    push_parts: bool,
    bare: bool,
    ghost: bool,
    save: Option<PathBuf>,
    draw: Option<PathBuf>,
    digest: bool,
    prove: bool,
    worst: usize,
}

#[derive(Clone, Copy)]
struct Waypoint {
    at: V2,
    layer: PcbLayerId,
}

struct HandPath {
    net: String,
    points: Vec<Waypoint>,
}

struct Replay {
    digest: Option<u64>,
    moves: Vec<(f64, String)>,
    refused: usize,
    blocked: BTreeMap<String, usize>,
    finished: usize,
    ghosts: Vec<f64>,
    shown: usize,
    stalls: Vec<(f64, String)>,
    short: usize,
    pushing: usize,
    nets_of: Option<HashMap<Kiid, i32>>,
    proof: Option<Proof>,
    last: Option<Shown>,
}

#[derive(Default)]
struct Proof {
    gestures: usize,
    pushed: usize,
    differs: Vec<String>,
    not_undone: Vec<String>,
}

type Sum = BTreeMap<(i32, i32, i32), [f64; 3]>;

struct Shown {
    change: Sum,
    origin: V2,
    vias: BTreeSet<(i32, i32)>,
}

fn net_of(track: &BoardTrack) -> i32 {
    match track {
        BoardTrack::Track(track) => track.net,
        BoardTrack::Via(via) => via.net,
    }
}

fn add(sum: &mut Sum, key: (i32, i32, i32), origin: V2, points: &[V2], sign: f64) {
    for pair in points.windows(2) {
        let length = distance(pair[0], pair[1]) / 1e6 * sign;
        let middle = |a: i32, b: i32, o: i32| (f64::from(a) / 2.0 + f64::from(b) / 2.0 - f64::from(o)) / 1e6;
        let entry = sum.entry(key).or_default();
        entry[0] += length;
        entry[1] += length * middle(pair[0].x, pair[1].x, origin.x);
        entry[2] += length * middle(pair[0].y, pair[1].y, origin.y);
    }
}

fn add_tracks<'a>(sum: &mut Sum, origin: V2, tracks: impl Iterator<Item = &'a BoardTrack>, sign: f64) {
    for track in tracks {
        if let BoardTrack::Track(track) = track {
            let points = match track.mid {
                Some(mid) => ShapeArc::new(track.start, mid, track.end, track.width).convert_to_polyline(500, None).cpoints().to_vec(),
                None => vec![track.start, track.end],
            };
            add(sum, (track.net, track.layer.0, track.width), origin, &points, sign);
        }
    }
}

fn via_places<'a>(tracks: impl Iterator<Item = &'a BoardTrack>) -> BTreeSet<(i32, i32)> {
    tracks.filter_map(|track| if let BoardTrack::Via(via) = track { Some((via.pos.x, via.pos.y)) } else { None }).collect()
}

impl Shown {
    fn of(engine: &Engine) -> Shown {
        let preview = engine.route_preview().unwrap_or_default();
        let origin = preview.items.iter().find_map(|item| if let PreviewShape::Chain { points, .. } = &item.shape { points.first().copied() } else { None }).unwrap_or_default();
        let hidden: BTreeSet<Kiid> = preview.hidden.iter().copied().collect();
        let tracks = &engine.design().pcb().tracks;
        let mut shown = Shown { change: Sum::new(), origin, vias: via_places(tracks.iter().filter(|track| !hidden.contains(&track.uuid()))) };
        add_tracks(&mut shown.change, origin, tracks.iter().filter(|track| hidden.contains(&track.uuid())), -1.0);
        for item in preview.items {
            match item.shape {
                PreviewShape::Chain { points, width } => add(&mut shown.change, (item.net, item.layer.0, width), origin, &points, 1.0),
                PreviewShape::Via { center, .. } => drop(shown.vias.insert((center.x, center.y))),
                PreviewShape::Solid { .. } => {}
            }
        }
        shown
    }

    fn against(mut self, before: &Board, board: &Board) -> Option<String> {
        add_tracks(&mut self.change, self.origin, before.tracks.iter(), 1.0);
        add_tracks(&mut self.change, self.origin, board.tracks.iter(), -1.0);
        let off = self.change.iter().find(|(_, sum)| sum[0].abs() > SAME_LENGTH || sum[1].abs().max(sum[2].abs()) > SAME_PLACE);
        match off {
            Some((key, sum)) => Some(format!("net {} layer {} width {}: shown minus laid {:.4} mm, moment {:.4} {:.4} mm2", key.0, key.1, key.2, sum[0], sum[1], sum[2])),
            None => (via_places(board.tracks.iter()) != self.vias).then(|| "a via landed beside the one shown".to_string()),
        }
    }
}

impl Replay {
    fn step(&mut self, engine: &mut Engine, name: &str, args: Value, what: impl FnOnce() -> String) -> bool {
        let fixes = matches!(name, "route.fix" | "route.drag_fix" | "route.take_ghost");
        let last = (fixes && self.proof.is_some()).then(|| Shown::of(engine));
        pns_counters::reset();
        let started = Instant::now();
        let result = engine.route_step(name, &args);
        let ms = started.elapsed().as_secs_f64() * 1000.0;
        if name == "route.move" {
            let what = what();
            self.moves.push((ms, what.clone()));
            let preview = engine.route_preview().unwrap_or_default();
            engine.route_meter();
            self.stalls.push((started.elapsed().as_secs_f64() * 1000.0, what));
            if let (Ok(step), Some([x, y])) = (&result, point_of(&args)) {
                self.short += usize::from(distance(V2::new(step.end[0], step.end[1]), V2::new(x, y)) > REACHED);
                let nets_of = self.nets_of.get_or_insert_with(|| engine.design().pcb().tracks.iter().map(|track| (track.uuid(), net_of(track))).collect());
                let own: Vec<i32> = step.nets.clone();
                self.pushing += usize::from(preview.hidden.iter().any(|id| nets_of.get(id).is_some_and(|net| !own.contains(net))));
            }
        }
        if let Some(hash) = self.digest.as_mut() {
            let shown = format!("{:?}{:?}", engine.route_preview(), result.as_ref().map(|step| (step.routing, step.end)).ok());
            for byte in shown.bytes() {
                *hash = (*hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3);
            }
        }
        if fixes || name == "route.cancel" {
            self.last = last.filter(|_| result.as_ref().is_ok_and(|step| !step.routing));
        }
        match result {
            Ok(step) => {
                if let Some(note) = step.note {
                    *self.blocked.entry(note.to_string()).or_default() += 1;
                }
                step.routing
            }
            Err(error) => {
                *self.blocked.entry(format!("{name}: {error}")).or_default() += 1;
                self.refused += 1;
                false
            }
        }
    }
}

impl Replay {
    fn prove(&mut self, engine: &mut Engine, what: &str, own: &BTreeSet<i32>, before: &Board) {
        self.nets_of = None;
        let last = self.last.take();
        let Some(proof) = self.proof.as_mut() else { return };
        let old = copper(before);
        if copper(engine.design().pcb()) == old {
            return;
        }
        proof.gestures += 1;
        if let Some(why) = last.and_then(|last| last.against(before, engine.design().pcb())) {
            proof.differs.push(format!("{what}: {why}"));
        }
        let place = |track: &&BoardTrack| match track {
            BoardTrack::Track(track) => (track.net, track.layer.0, track.start.x, track.start.y, track.end.x, track.end.y),
            BoardTrack::Via(via) => (via.net, -1, via.pos.x, via.pos.y, 0, 0),
        };
        let places: BTreeSet<_> = engine.design().pcb().tracks.iter().map(|track| place(&track)).collect();
        proof.pushed += before.tracks.iter().filter(|track| !own.contains(&net_of(track)) && !places.contains(&place(track))).count();
        if engine.undo().is_none() || copper(engine.design().pcb()) != old {
            proof.not_undone.push(what.to_string());
        } else {
            engine.redo();
        }
    }

    fn settle(&mut self, engine: &mut Engine) {
        let started = Instant::now();
        let settled = engine.route_step("route.settle", &json!({}));
        self.ghosts.push(started.elapsed().as_secs_f64() * 1000.0);
        self.shown += usize::from(settled.is_ok_and(|step| step.note.is_none()));
    }

    fn ghost(&mut self, engine: &mut Engine) -> bool {
        let started = Instant::now();
        let found = engine.route_step("route.ghost", &json!({}));
        self.ghosts.push(started.elapsed().as_secs_f64() * 1000.0);
        let shown = found.is_ok() && !engine.route_ghost().items.is_empty();
        self.shown += usize::from(shown);
        shown
    }
}

fn point_of(args: &Value) -> Option<[i32; 2]> {
    let at = args["at"].as_array()?;
    Some([at.first()?.as_i64()? as i32, at.get(1)?.as_i64()? as i32])
}

fn copper(board: &Board) -> Vec<String> {
    let mut tracks: Vec<String> = board.tracks.iter().map(|track| format!("{track:?}")).collect();
    tracks.sort_unstable();
    tracks
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    sorted.get((sorted.len().saturating_sub(1) as f64 * p).round() as usize).copied().unwrap_or(0.0)
}

fn copy_project(board: &Path, dir: &Path) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    for extension in ["kicad_pcb", "kicad_pro", "kicad_prl", "kicad_dru"] {
        let file = board.with_extension(extension);
        if file.exists() {
            std::fs::copy(&file, dir.join(file.file_name().expect("a project file has a name")))?;
        }
    }
    Ok(dir.join(board.file_name().expect("a board has a name")))
}

fn at(point: V2) -> Value {
    json!([point.x, point.y])
}

fn distance(a: V2, b: V2) -> f64 {
    f64::from(a.x - b.x).hypot(f64::from(a.y - b.y))
}

fn designer_path(board: &Board, net: i32) -> Option<HandPath> {
    let pads: Vec<_> = board.footprints.iter().flat_map(|footprint| footprint.pads.iter()).filter(|pad| pad.net == net && pad.attribute != PadAttrib::Npth).collect();
    let [from, to] = pads[..] else { return None };
    let mut joined: BTreeMap<(i32, i32, i32), Vec<(i32, i32, i32)>> = BTreeMap::new();
    let mut link = |a: (i32, i32, i32), b: (i32, i32, i32)| {
        joined.entry(a).or_default().push(b);
        joined.entry(b).or_default().push(a);
    };
    let layers = board.enabled_layers.cu_stack();
    for track in &board.tracks {
        match track {
            BoardTrack::Track(track) if track.net == net => link((track.start.x, track.start.y, track.layer.0), (track.end.x, track.end.y, track.layer.0)),
            BoardTrack::Via(via) if via.net == net => layers.windows(2).for_each(|pair| link((via.pos.x, via.pos.y, pair[0].0), (via.pos.x, via.pos.y, pair[1].0))),
            _ => {}
        }
    }
    let near = |node: &(i32, i32, i32), pad: V2| distance(V2::new(node.0, node.1), pad) < 100_000.0;
    let first = joined.keys().copied().find(|node| near(node, from.pos))?;
    let mut came: BTreeMap<_, _> = BTreeMap::from([(first, first)]);
    let mut queue = VecDeque::from([first]);
    let last = loop {
        let node = queue.pop_front()?;
        if near(&node, to.pos) {
            break node;
        }
        for next in &joined[&node] {
            came.entry(*next).or_insert_with(|| {
                queue.push_back(*next);
                node
            });
        }
    };
    let mut points = vec![last];
    while points[points.len() - 1] != first {
        points.push(came[&points[points.len() - 1]]);
    }
    points.reverse();
    let points = points.into_iter().map(|(x, y, layer)| Waypoint { at: V2::new(x, y), layer: PcbLayerId(layer) }).collect();
    Some(HandPath { net: board.nets[net as usize].clone(), points })
}

fn length(path: &HandPath) -> f64 {
    path.points.windows(2).map(|pair| distance(pair[0].at, pair[1].at)).sum()
}

fn hand_paths(board: &Board, count: usize) -> Vec<HandPath> {
    let zoned: BTreeSet<i32> = board.zones.iter().map(|zone| zone.net).collect();
    let mut paths: Vec<HandPath> = (1..board.nets.len() as i32).filter(|net| !zoned.contains(net)).filter_map(|net| designer_path(board, net)).filter(|path| (8e6..80e6).contains(&length(path))).collect();
    paths.sort_by_key(|path| path.net.bytes().fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)));
    paths.truncate(count);
    paths
}

fn hand_moves(from: V2, to: V2, stride: f64, walked: &mut f64) -> Vec<V2> {
    let length = distance(from, to);
    let (dx, dy) = (f64::from(to.x - from.x) / length.max(1.0), f64::from(to.y - from.y) / length.max(1.0));
    let count = (length / stride).ceil() as usize;
    (1..=count)
        .map(|index| {
            let along = (index as f64 * stride).min(length);
            *walked += stride;
            let off = if index == count { 0.0 } else { WOBBLE * ((*walked / 1.9e6).sin() + 0.5 * (*walked / 0.7e6).sin()) };
            V2::new((f64::from(from.x) + dx * along - dy * off) as i32, (f64::from(from.y) + dy * along + dx * off) as i32)
        })
        .collect()
}

fn partner(board: &Board, net: &str) -> Option<i32> {
    let other = [("+", "-"), ("_P", "_N"), ("P", "N")].iter().find_map(|(p, n)| net.strip_suffix(p).map(|stem| format!("{stem}{n}")))?;
    board.find_net_by_name(&other)
}

fn trace(engine: &mut Engine, options: &Options, replay: &mut Replay, pairs: bool) -> Result<(), String> {
    let board = engine.design().pcb();
    let mut paths = hand_paths(board, if pairs { usize::MAX } else { options.paths });
    if pairs {
        let halfway = |path: HandPath| {
            let other = designer_path(board, partner(board, &path.net)?)?;
            let middle = |point: &Waypoint| {
                let near = other.points.iter().map(|q| q.at).min_by(|a, b| distance(*a, point.at).total_cmp(&distance(*b, point.at))).filter(|at| distance(*at, point.at) < 3e6);
                Waypoint { at: near.map_or(point.at, |near| V2::new(near.x.midpoint(point.at.x), near.y.midpoint(point.at.y))), layer: point.layer }
            };
            let points = path.points.iter().enumerate().map(|(index, point)| if index == 0 || index + 1 == path.points.len() { *point } else { middle(point) }).collect();
            Some(HandPath { net: path.net, points })
        };
        paths = paths.into_iter().filter_map(halfway).collect();
        paths.truncate(options.paths);
    }
    let own = |path: &HandPath| -> BTreeSet<i32> { board.find_net_by_name(&path.net).into_iter().chain(partner(board, &path.net).filter(|_| pairs)).collect() };
    let own: Vec<BTreeSet<i32>> = paths.iter().map(own).collect();
    let nets: BTreeSet<i32> = own.iter().flatten().copied().collect();
    let ids: Vec<String> = engine
        .design()
        .pcb()
        .tracks
        .iter()
        .filter(|track| match track {
            BoardTrack::Track(track) => nets.contains(&track.net),
            BoardTrack::Via(via) => nets.contains(&via.net),
        })
        .map(|track| track.uuid().to_string())
        .collect();
    engine.apply_batch(&[Call { command: "item.delete".into(), args: json!({ "ids": ids }) }]).map_err(|e| format!("delete: {}", e.error))?;
    for (path, own) in paths.iter().zip(&own) {
        let before = engine.design().pcb().clone();
        let layer = |layer: PcbLayerId| engine.design().pcb().layer_name(layer);
        let names: Vec<String> = path.points.iter().map(|point| layer(point.layer)).collect();
        if !replay.step(engine, "route.start", json!({ "at": at(path.points[0].at), "net": path.net, "layer": names[0], "mode": options.mode, "diff_pair": pairs }), String::new) {
            continue;
        }
        let mut walked = 0.0;
        let mut routing = true;
        let mut left = if options.ghost { (length(path) / options.step / 2.0) as usize } else { usize::MAX };
        for (index, pair) in path.points.windows(2).enumerate() {
            if pair[0].at == pair[1].at {
                let landed = path.points[index + 1..].iter().zip(&names[index + 1..]).take_while(|(point, _)| point.at == pair[0].at).last();
                if index == 0 || path.points[index - 1].at != pair[0].at {
                    let name = landed.map_or(&names[index + 1], |(_, name)| name);
                    replay.step(engine, "route.place_via", json!({ "layer": name }), String::new);
                    routing = replay.step(engine, "route.fix", json!({ "at": at(pair[0].at) }), String::new);
                }
                continue;
            }
            for (step, point) in hand_moves(pair[0].at, pair[1].at, options.step, &mut walked).into_iter().enumerate() {
                routing = routing && replay.step(engine, "route.move", json!({ "at": at(point) }), || format!("{} leg {index} step {step}", path.net));
                if pairs && routing && options.prove && step % 5 == 4 && engine.route_unfinished() {
                    replay.settle(engine);
                }
                if routing && options.ghost {
                    left = left.saturating_sub(1);
                    let shown = replay.ghost(engine);
                    if left == 0 && shown {
                        draw(engine, path.points[index].layer.0, &format!("ghost-{}", path.net.replace('/', "_")), options, &[path.points[0].at, path.points[path.points.len() - 1].at]);
                        routing = replay.step(engine, "route.take_ghost", json!({}), String::new);
                        replay.finished += usize::from(!routing);
                    }
                }
            }
            if routing && !pairs && index + 2 < path.points.len() && path.points[index + 2].at != pair[1].at {
                routing = replay.step(engine, "route.fix", json!({ "at": at(pair[1].at) }), String::new);
            }
        }
        if !routing && options.ghost {
            continue;
        }
        let end = path.points[path.points.len() - 1].at;
        if routing && !replay.step(engine, "route.fix", json!({ "at": at(end) }), String::new) {
            replay.finished += 1;
        } else {
            replay.step(engine, "route.cancel", json!({}), String::new);
        }
        replay.prove(engine, &path.net, own, &before);
    }
    Ok(())
}

fn part(engine: &mut Engine, options: &Options, replay: &mut Replay) -> Result<(), String> {
    let board = engine.design().pcb();
    let mut parts: Vec<_> = board.footprints.iter().filter(|footprint| footprint.pads.len() >= 2 && footprint.pads.len() <= options.pads).collect();
    parts.sort_by_key(|footprint| (std::cmp::Reverse(footprint.pads.len()), footprint.uuid));
    let parts: Vec<_> = parts.into_iter().take(options.paths).map(|footprint| (footprint.uuid, footprint.pos, footprint.pads.len())).collect();
    for (uuid, pos, pads) in parts {
        if !replay.step(engine, "route.drag", json!({ "at": at(pos), "items": [uuid.to_string()], "layer": "F.Cu", "mode": options.mode, "warp_cursor": true }), String::new) {
            continue;
        }
        for step in 0..120 {
            let turn = f64::from(step) / 120.0 * std::f64::consts::TAU * 2.0;
            let radius = options.radius * f64::from(step) / 120.0;
            let point = V2::new(pos.x + (radius * turn.cos()) as i32, pos.y + (radius * turn.sin()) as i32);
            replay.step(engine, "route.move", json!({ "at": at(point), "push_parts": options.push_parts }), || format!("{uuid} ({pads} pads) step {step}"));
            if engine.route_unfinished() {
                *replay.blocked.entry("unfinished".to_string()).or_default() += 1;
                if options.ghost {
                    let started = Instant::now();
                    let settled = engine.route_step("route.settle", &json!({}));
                    replay.ghosts.push(started.elapsed().as_secs_f64() * 1000.0);
                    replay.shown += usize::from(settled.is_ok_and(|step| step.note.is_none()));
                }
            }
        }
        if options.save.is_some() {
            replay.step(engine, "route.drag_fix", json!({ "at": at(V2::new(pos.x + options.radius as i32, pos.y)) }), String::new);
        } else {
            replay.step(engine, "route.cancel", json!({}), String::new);
        }
    }
    Ok(())
}

fn vias(board: &Board) -> Vec<(Kiid, V2, PcbLayerId)> {
    let poured: BTreeSet<i32> = board.zones.iter().map(|zone| zone.net).collect();
    let mut vias: Vec<_> = board.tracks.iter().filter_map(|track| if let BoardTrack::Via(via) = track { Some(via) } else { None }).filter(|via| via.net > 0 && !via.locked && !poured.contains(&via.net)).collect();
    vias.sort_by_key(|via| via.uuid);
    let mut seen = BTreeSet::new();
    vias.into_iter().filter(|via| seen.insert(via.net)).map(|via| (via.uuid, via.pos, PcbLayerId(0))).collect()
}

fn track(engine: &mut Engine, options: &Options, replay: &mut Replay, pairs: bool) -> Result<(), String> {
    let board = engine.design().pcb();
    let names: BTreeSet<&str> = board.nets.iter().map(String::as_str).collect();
    let paired = |net: i32| [("P", "N"), ("+", "-")].iter().any(|(one, other)| board.net_name(net).strip_suffix(one).is_some_and(|stem| names.contains(format!("{stem}{other}").as_str())));
    let ordinary = 3e6..12e6;
    let mut tracks: Vec<_> = board.tracks.iter().filter_map(|track| if let BoardTrack::Track(track) = track { Some(track) } else { None }).filter(|track| (!pairs || paired(track.net)) && ordinary.contains(&(track.end - track.start).euclidean_norm().into())).collect();
    tracks.sort_by_key(|track| track.uuid);
    let mut seen = BTreeSet::new();
    let middles = tracks.into_iter().filter(|track| seen.insert(track.net)).map(|track| (track.uuid, track.start + (track.end - track.start) / 2.0, track.layer));
    let dragged: Vec<_> = if options.gesture == "via" { vias(board) } else { middles.collect() };
    let nets: HashMap<Kiid, i32> = board.tracks.iter().map(|track| (track.uuid(), net_of(track))).collect();
    for (uuid, middle, layer) in dragged.into_iter().take(options.paths) {
        let before = engine.design().pcb().clone();
        let board_layer = layer;
        let layer = engine.design().pcb().layer_name(layer);
        let mut args = json!({ "at": at(middle), "items": [uuid.to_string()], "layer": layer, "mode": options.mode });
        if pairs {
            args["pair"] = true.into();
        }
        if !replay.step(engine, "route.drag", args, String::new) {
            continue;
        }
        for step in 0..60 {
            let far = options.radius * (f64::from(step) / 30.0 * std::f64::consts::PI).sin();
            replay.step(engine, "route.move", json!({ "at": at(middle + V2::new((far * 0.6) as i32, far as i32)) }), || format!("{uuid} step {step}"));
            if step % 5 == 4 && engine.route_unfinished() {
                replay.settle(engine);
            }
            if [9, 14].contains(&step) {
                draw(engine, board_layer.0, &format!("pair-{}-{step:02}", &uuid.to_string()[..8]), options, &[middle]);
            }
        }
        if options.save.is_some() || options.prove {
            let drop = json!({ "at": at(middle + V2::new((options.radius * 0.3) as i32, (options.radius * 0.5) as i32)) });
            replay.step(engine, "route.move", drop.clone(), || format!("{uuid} drop"));
            if engine.route_unfinished() {
                replay.step(engine, "route.settle", json!({}), String::new);
            }
            let own = BTreeSet::from([nets[&uuid]]);
            replay.step(engine, "route.drag_fix", drop, String::new);
            replay.prove(engine, &uuid.to_string(), &own, &before);
        } else {
            replay.step(engine, "route.cancel", json!({}), String::new);
        }
    }
    Ok(())
}

fn draw(engine: &mut Engine, layer: i32, name: &str, options: &Options, pads: &[V2]) {
    let Some(dir) = &options.draw else { return };
    let preview = engine.route_preview().unwrap_or_default();
    let ghost = engine.route_ghost();
    let points = |shape: &PreviewShape| match shape {
        PreviewShape::Chain { points, .. } => points.clone(),
        PreviewShape::Via { center, .. } => vec![*center],
        PreviewShape::Solid { outlines } => outlines.concat(),
    };
    let all: Vec<V2> = preview.items.iter().chain(&ghost.items).flat_map(|item| points(&item.shape)).chain(pads.iter().copied()).collect();
    let span = |of: fn(&V2) -> i32| (all.iter().map(of).min().unwrap_or(0) - 2_000_000, all.iter().map(of).max().unwrap_or(0) + 2_000_000);
    let ((left, right), (top, bottom)) = (span(|p| p.x), span(|p| p.y));
    let mut svg = format!("<svg xmlns='http://www.w3.org/2000/svg' viewBox='{left} {top} {} {}' width='1400'><rect x='{left}' y='{top}' width='100%' height='100%' fill='#fff'/>", right - left, bottom - top);
    let chain = |points: &[V2], width: i32, color: &str| {
        let path: Vec<String> = points.iter().map(|p| format!("{},{}", p.x, p.y)).collect();
        format!("<polyline points='{}' fill='none' stroke='{color}' stroke-width='{width}' stroke-linecap='round' stroke-linejoin='round'/>", path.join(" "))
    };
    let board = engine.design().pcb();
    for track in &board.tracks {
        match track {
            BoardTrack::Track(track) if !preview.hidden.contains(&track.uuid) => {
                svg += &chain(&[track.start, track.end], track.width, if track.layer.0 == layer { "#b9c4d0" } else { "#eef0f3" });
            }
            BoardTrack::Via(via) if !preview.hidden.contains(&via.uuid) => svg += &format!("<circle cx='{}' cy='{}' r='300000' fill='#9aa6b2'/>", via.pos.x, via.pos.y),
            _ => {}
        }
    }
    for pad in board.footprints.iter().flat_map(|footprint| &footprint.pads).filter(|pad| pad.padstack.layer_set.contains(PcbLayerId(layer))) {
        let size = pad.padstack.copper_layer(PcbLayerId(0)).shape.size;
        svg += &format!("<rect x='{}' y='{}' width='{}' height='{}' fill='{}' transform='rotate({} {} {})'/>", pad.pos.x - size.x / 2, pad.pos.y - size.y / 2, size.x, size.y, if pads.contains(&pad.pos) { "#d2452f" } else { "#caa26a" }, -pad.padstack.orientation.degrees(), pad.pos.x, pad.pos.y);
    }
    for item in &ghost.items {
        match &item.shape {
            PreviewShape::Chain { points, width } => svg += &chain(points, *width, if item.layer.0 != layer { "#8fd0a8" } else { "#1f9d55" }),
            PreviewShape::Via { center, diameter, .. } => svg += &format!("<circle cx='{}' cy='{}' r='{}' fill='#0b5'/>", center.x, center.y, diameter / 2),
            PreviewShape::Solid { .. } => {}
        }
    }
    for item in &preview.items {
        match &item.shape {
            PreviewShape::Chain { points, width } => svg += &chain(points, *width, if item.layer.0 != layer { "#2f6fde" } else { "#d2452f" }),
            PreviewShape::Via { center, diameter, .. } => svg += &format!("<circle cx='{}' cy='{}' r='{}' fill='#333'/>", center.x, center.y, diameter / 2),
            PreviewShape::Solid { outlines } => {
                for outline in outlines {
                    svg += &chain(outline, 30_000, "#7a4");
                }
            }
        }
    }
    std::fs::create_dir_all(dir).and_then(|()| std::fs::write(dir.join(format!("{name}.svg")), svg + "</svg>")).expect("the drawing folder can be written");
}

struct Bundle {
    nets: Vec<i32>,
    from: Vec<(Kiid, V2)>,
    to: V2,
}

fn bundles(board: &Board, strands: usize) -> Vec<Bundle> {
    let mut ends: BTreeMap<i32, Vec<(usize, &kelvin_engine::pcb::pad::Pad)>> = BTreeMap::new();
    for (index, footprint) in board.footprints.iter().enumerate() {
        footprint.pads.iter().filter(|pad| pad.net > 0).for_each(|pad| ends.entry(pad.net).or_default().push((index, pad)));
    }
    let mut between: BTreeMap<(usize, usize), Vec<(i32, Kiid, V2, V2)>> = BTreeMap::new();
    for (net, pads) in ends {
        let [(a, from), (b, to)] = pads[..] else { continue };
        if a != b && [from, to].iter().all(|pad| pad.padstack.layer_set.contains(PcbLayerId(0))) {
            between.entry((a, b)).or_default().push((net, from.uuid, from.pos, to.pos));
        }
    }
    let middle = |points: Vec<V2>| V2::new((points.iter().map(|p| i64::from(p.x)).sum::<i64>() / points.len() as i64) as i32, (points.iter().map(|p| i64::from(p.y)).sum::<i64>() / points.len() as i64) as i32);
    let mut found: Vec<Bundle> = between
        .into_values()
        .flat_map(|mut nets| {
            nets.sort_by_key(|(_, _, from, _)| (from.x + from.y, from.x));
            nets.chunks_exact(strands).map(|nets| Bundle { nets: nets.iter().map(|net| net.0).collect(), from: nets.iter().map(|net| (net.1, net.2)).collect(), to: middle(nets.iter().map(|net| net.3).collect()) }).collect::<Vec<_>>()
        })
        .collect();
    found.sort_by_key(|bundle| bundle.nets.clone());
    found
}

fn ribbon(engine: &mut Engine, options: &Options, replay: &mut Replay) -> Result<(), String> {
    let bundles: Vec<Bundle> = bundles(engine.design().pcb(), options.strands).into_iter().take(options.paths).collect();
    let poured: BTreeSet<i32> = engine.design().pcb().zones.iter().map(|zone| zone.net).collect();
    for bundle in &bundles {
        let tracks = engine.design().pcb().tracks.iter().filter(|track| match track {
            BoardTrack::Track(track) => bundle.nets.contains(&track.net) || options.bare && !poured.contains(&track.net),
            BoardTrack::Via(via) => bundle.nets.contains(&via.net) || options.bare && !poured.contains(&via.net),
        });
        let ids: Vec<String> = tracks.map(|track| track.uuid().to_string()).collect();
        if !ids.is_empty() {
            engine.apply_batch(&[Call { command: "item.delete".into(), args: json!({ "ids": ids }) }]).map_err(|e| format!("delete: {}", e.error))?;
        }
        let before = engine.design().pcb().clone();
        let items: Vec<String> = bundle.from.iter().map(|(id, _)| id.to_string()).collect();
        let start = bundle.from[bundle.from.len() / 2].1;
        if !replay.step(engine, "route.start_ribbon", json!({ "at": at(start), "items": items, "mode": options.mode }), String::new) {
            continue;
        }
        let mut walked = 0.0;
        let (first, last) = (&bundle.nets[0], bundle.nets.len());
        let pads: Vec<V2> = bundle.from.iter().map(|(_, at)| *at).chain([bundle.to]).collect();
        let path = hand_moves(start, bundle.to, options.step, &mut walked);
        let mut ghostly = false;
        let shown_at = [path.len() / 4, path.len() / 2, path.len() * 3 / 4, path.len() - 1];
        for (step, point) in path.into_iter().enumerate() {
            replay.step(engine, "route.move", json!({ "at": at(point) }), || format!("net {first} and {last} step {step}"));
            if step % 10 == 9 && engine.route_unfinished() {
                replay.settle(engine);
            }
            ghostly = options.ghost && replay.ghost(engine);
            if shown_at.contains(&step) {
                draw(engine, 0, &format!("ribbon-{first}-{step:04}"), options, &pads);
            }
        }
        if replay.step(engine, if ghostly { "route.take_ghost" } else { "route.attempt_finish" }, json!({}), String::new) {
            replay.step(engine, "route.cancel", json!({}), String::new);
        } else {
            replay.finished += 1;
        }
        replay.prove(engine, &format!("bundle of net {first}"), &bundle.nets.iter().copied().collect(), &before);
    }
    Ok(())
}

fn parse(args: &[&str]) -> Result<Options, String> {
    let mut options = Options { board: "video/video.kicad_pcb".into(), gesture: "trace".into(), mode: "walkaround".into(), paths: 12, step: 170_000.0, radius: 2.5e6, pads: 110, strands: 8, repeat: 3, push_parts: false, bare: false, ghost: false, save: None, draw: None, digest: false, prove: false, worst: 5 };
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let mut value = || iter.next().map(|v| v.to_string()).ok_or_else(|| format!("{arg} needs a value"));
        match *arg {
            "--board" => options.board = value()?,
            "--gesture" => options.gesture = value()?,
            "--mode" => options.mode = value()?,
            "--paths" => options.paths = value()?.parse().map_err(|_| "--paths is a number")?,
            "--step" => options.step = value()?.parse::<f64>().map_err(|_| "--step is a length in mm")? * 1e6,
            "--radius" => options.radius = value()?.parse::<f64>().map_err(|_| "--radius is a length in mm")? * 1e6,
            "--pads" => options.pads = value()?.parse().map_err(|_| "--pads is a number")?,
            "--strands" => options.strands = value()?.parse().map_err(|_| "--strands is a number")?,
            "--repeat" => options.repeat = value()?.parse().map_err(|_| "--repeat is a number")?,
            "--ghost" => options.ghost = true,
            "--bare" => options.bare = true,
            "--push-parts" => options.push_parts = true,
            "--draw" => options.draw = Some(value()?.into()),
            "--save" => options.save = Some(value()?.into()),
            "--worst" => options.worst = value()?.parse().map_err(|_| "--worst is a number")?,
            "--digest" => options.digest = true,
            "--prove" => options.prove = true,
            other => return Err(format!("unknown option {other}")),
        }
    }
    Ok(options)
}

fn bench(options: &Options) -> Result<Value, String> {
    let source = PathBuf::from(std::env::var_os("KELVIN_REF").ok_or("KELVIN_REF is not set")?).join("kicad/demos").join(&options.board);
    let scratch: PathBuf = std::env::temp_dir().join(format!("hand-bench-{}", std::process::id()));
    let copy = copy_project(&source, &scratch).map_err(|e| format!("copy: {e}"))?;
    let _steady = options.digest.then(time_limit::deterministic);
    let mut best: Option<Replay> = None;
    for _ in 0..options.repeat.max(1) {
        let mut engine = Engine::open(&copy).map_err(|e| format!("open: {e}"))?;
        let mut replay = Replay { digest: options.digest.then_some(0xcbf2_9ce4_8422_2325), moves: Vec::new(), refused: 0, blocked: BTreeMap::new(), finished: 0, ghosts: Vec::new(), shown: 0, stalls: Vec::new(), short: 0, pushing: 0, nets_of: None, proof: options.prove.then(Proof::default), last: None };
        match options.gesture.as_str() {
            "trace" => trace(&mut engine, options, &mut replay, false)?,
            "couple" => trace(&mut engine, options, &mut replay, true)?,
            "via" => track(&mut engine, options, &mut replay, false)?,
            "ribbon" => ribbon(&mut engine, options, &mut replay)?,
            "pair" => track(&mut engine, options, &mut replay, true)?,
            "drag" => track(&mut engine, options, &mut replay, false)?,
            "part" => part(&mut engine, options, &mut replay)?,
            other => return Err(format!("unknown gesture {other}")),
        }
        if let Some(file) = &options.save {
            engine.save_board_copy(file, true).map_err(|e| format!("save: {e}"))?;
        }
        match &mut best {
            Some(best) if best.moves.len() == replay.moves.len() => {
                best.moves.iter_mut().zip(&replay.moves).for_each(|(kept, new)| kept.0 = kept.0.min(new.0));
                best.stalls.iter_mut().zip(&replay.stalls).for_each(|(kept, new)| kept.0 = kept.0.min(new.0));
            }
            _ => best = Some(replay),
        }
    }
    let replay = best.expect("the replay runs at least once");
    if scratch.exists() {
        std::fs::remove_dir_all(&scratch).map_err(|error| error.to_string())?;
    }
    let mut worst = replay.moves.clone();
    worst.sort_by(|a, b| b.0.total_cmp(&a.0));
    let times: Vec<f64> = worst.iter().rev().map(|(ms, _)| *ms).collect();
    let round = |ms: f64| (ms * 100.0).round() / 100.0;
    let mut ghosts = replay.ghosts.clone();
    ghosts.sort_by(f64::total_cmp);
    let mut stalls = replay.stalls.clone();
    stalls.sort_by(|a, b| b.0.total_cmp(&a.0));
    let waits: Vec<f64> = stalls.iter().rev().map(|(ms, _)| *ms).collect();
    let over = |limit: f64| waits.iter().filter(|ms| **ms > limit).count();
    let proof = replay.proof.as_ref().map(|proof| json!({ "gestures": proof.gestures, "pushed_tracks": proof.pushed, "drop_differs_from_preview": proof.differs, "one_undo_does_not_restore": proof.not_undone }));
    Ok(json!({
        "ghosts": { "asked": ghosts.len(), "shown": replay.shown, "p50": round(percentile(&ghosts, 0.5)), "p95": round(percentile(&ghosts, 0.95)), "max": round(percentile(&ghosts, 1.0)) },
        "board": options.board, "gesture": options.gesture, "mode": options.mode, "moves": times.len(),
        "p50": round(percentile(&times, 0.5)), "p95": round(percentile(&times, 0.95)), "p99": round(percentile(&times, 0.99)), "max": round(percentile(&times, 1.0)),
        "shown": { "p50": round(percentile(&waits, 0.5)), "p95": round(percentile(&waits, 0.95)), "p99": round(percentile(&waits, 0.99)), "max": round(percentile(&waits, 1.0)), "over_16_ms": over(16.0), "over_100_ms": over(100.0), "worst": stalls.iter().take(options.worst).map(|(ms, what)| format!("{ms:.1} ms {what}")).collect::<Vec<_>>() },
        "stops_short": replay.short, "pushing_moves": replay.pushing, "proof": proof,
        "refused": replay.refused, "blocked": replay.blocked, "finished": replay.finished,
        "digest": replay.digest.map(|hash| format!("{hash:016x}")),
        "worst": worst.iter().take(options.worst).map(|(ms, what)| format!("{ms:.1} ms {what}")).collect::<Vec<_>>(),
    }))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match parse(&args.iter().map(String::as_str).collect::<Vec<_>>()).and_then(|options| bench(&options)) {
        Ok(report) => {
            println!("{report}");
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("hand-bench: {message}\nusage: hand-bench [--board FILE] [--gesture trace|couple|drag|via|pair|part|ribbon] [--strands N] [--mode walkaround|shove|hug] [--paths N] [--step MM] [--radius MM] [--pads N] [--repeat N] [--push-parts] [--bare] [--save FILE] [--draw DIR] [--digest] [--prove] [--worst N]");
            ExitCode::FAILURE
        }
    }
}
