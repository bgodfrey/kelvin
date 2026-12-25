use std::collections::{BTreeMap, HashSet};
use std::fmt::Write as _;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, ExitCode};
use std::sync::Arc;
use std::time::Instant;

use kelvin_engine::geom::memo::{Hasher, Memo};
use kelvin_engine::geom::shape_poly_set::{ShapePolySet, Threads};
use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::item::Drawing;
use kelvin_engine::pcb::layer::{Lset, PcbLayerId, EDGE_CUTS};
use kelvin_engine::pcb::polyline::LineChain;
use kelvin_engine::pcb::shape::ShapeType;
use kelvin_engine::pcb::track::BoardTrack;
use kelvin_engine::pcb::zone::{CornerSmoothing, IslandRemovalMode, Zone, ZoneConnection, ZoneFillMode};
use kelvin_engine::pcb::zone_fill::{fill_board_zones, fill_memo_for_board, fill_memo_stats, release_all_fill_memos, release_idle_fill_memos, set_fill_memo_enabled, set_fill_memo_min_vertices};

use crate::fs_util::kicad_ref;

fn scratch() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("zones-attack-{}", std::process::id()));
    let _ = fs::create_dir_all(&dir);
    dir
}

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3))
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound.max(1) as u64) as usize
    }
    fn delta(&mut self, span: i32) -> i32 {
        (self.next() % (2 * span as u64 + 1)) as i32 - span
    }
}

fn private_bytes() -> usize {
    let pid = std::process::id();
    let output = if cfg!(windows) {
        Command::new("powershell").args(["-NoProfile", "-Command", &format!("(Get-Process -Id {pid}).PrivateMemorySize64")]).output()
    } else {
        Command::new("ps").args(["-o", "rss=", "-p", &pid.to_string()]).output()
    };
    let text = output.map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string()).unwrap_or_default();
    let value: usize = text.parse().unwrap_or(0);
    if cfg!(windows) { value } else { value * 1024 }
}

fn live_bytes() -> usize {
    #[cfg(feature = "alloc-count")]
    {
        crate::alloc_count::live_bytes()
    }
    #[cfg(not(feature = "alloc-count"))]
    {
        0
    }
}

fn mb(bytes: usize) -> f64 {
    bytes as f64 / 1048576.0
}

fn tri_text(poly: &ShapePolySet) -> String {
    let mut text = String::new();
    let _ = writeln!(text, "valid {} polys {}", poly.is_triangulation_up_to_date(), poly.triangulated_poly_count());
    for index in 0..poly.triangulated_poly_count() as i32 {
        let tri = poly.triangulated_polygon(index);
        let _ = write!(text, "src {} v{} t{}:", tri.get_source_outline_index(), tri.get_vertex_count(), tri.get_triangle_count());
        for v in tri.vertices() {
            let _ = write!(text, " {},{}", v.x, v.y);
        }
        for t in tri.triangles() {
            let _ = write!(text, " [{} {} {}]", t.a, t.b, t.c);
        }
        text.push('\n');
    }
    text
}

struct State {
    board: Board,
    pro: Option<String>,
    dru: Option<String>,
}

impl Clone for State {
    fn clone(&self) -> State {
        State { board: self.board.clone(), pro: self.pro.clone(), dru: self.dru.clone() }
    }
}

struct Work {
    dir: PathBuf,
    pcb: PathBuf,
}

fn make_work(shown: &str, tag: &str) -> Option<(Work, State)> {
    let source = kicad_ref().join(shown);
    let stem = source.file_stem()?.to_string_lossy().into_owned();
    let dir = scratch().join(format!("{tag}-{stem}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).ok()?;
    let parent = source.parent()?;
    for ext in ["kicad_pcb", "kicad_pro", "kicad_prl", "kicad_dru"] {
        let from = parent.join(format!("{stem}.{ext}"));
        if from.exists() {
            let _ = fs::copy(&from, dir.join(format!("{stem}.{ext}")));
        }
    }
    let pcb = dir.join(format!("{stem}.kicad_pcb"));
    let board = kelvin_engine::pcb::parse_board(&fs::read_to_string(&pcb).ok()?).ok()?;
    let pro = fs::read_to_string(pcb.with_extension("kicad_pro")).ok();
    let dru = fs::read_to_string(pcb.with_extension("kicad_dru")).ok();
    Some((Work { dir, pcb }, State { board, pro, dru }))
}

fn write_files(work: &Work, state: &State) {
    for (extension, content) in [("kicad_pro", &state.pro), ("kicad_dru", &state.dru)] {
        let path = work.pcb.with_extension(extension);
        match content {
            Some(text) => {
                if fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
                    let _ = fs::write(&path, text);
                }
            }
            None => {
                if path.exists() {
                    let _ = fs::remove_file(&path);
                }
            }
        }
    }
}

fn fill_state(work: &Work, state: &State, paused: bool) -> (Board, f64) {
    write_files(work, state);
    let mut board = state.board.clone();
    set_fill_memo_enabled(!paused);
    let started = Instant::now();
    fill_board_zones(&mut board, &work.pcb);
    let seconds = started.elapsed().as_secs_f64();
    set_fill_memo_enabled(true);
    (board, seconds)
}

fn compare(source: &str, a: &Board, b: &Board) -> Vec<String> {
    let mut problems = Vec::new();
    if a.zones.len() != b.zones.len() {
        problems.push(format!("zone count {} vs {}", a.zones.len(), b.zones.len()));
        return problems;
    }
    for (index, (x, y)) in a.zones.iter().zip(b.zones.iter()).enumerate() {
        if x.fills != y.fills {
            problems.push(format!("fills of zone {index} differ"));
        }
        if x.is_filled != y.is_filled {
            problems.push(format!("is_filled of zone {index} differs"));
        }
    }
    let ta = crate::zones::without_new_uuids(source, &kelvin_engine::pcb::write_board(a));
    let tb = crate::zones::without_new_uuids(source, &kelvin_engine::pcb::write_board(b));
    if ta != tb {
        problems.push(format!("written boards differ ({:016x} vs {:016x})", fnv1a(ta.as_bytes()), fnv1a(tb.as_bytes())));
    }
    problems
}

fn compare_triangulation(board: &Board, path: &std::path::Path) -> Vec<String> {
    let mut problems = Vec::new();
    let memo: Option<Arc<Memo>> = fill_memo_for_board(path);
    for (zi, zone) in board.zones.iter().enumerate() {
        for layer in board.enabled_layers.and(zone.layers).and(Lset::all_cu()).seq() {
            let points: usize = zone.fills.get(&layer).map_or(0, |fill| fill.outlines.iter().map(|o| o.points.len()).sum());
            if points == 0 {
                continue;
            }
            for (partition, simplify) in [(true, false), (false, false), (true, true)] {
                let mut plain = zone.fill_poly_set(layer);
                plain.cache_triangulation(partition, simplify);
                let expected = tri_text(&plain);
                for pass in 0..2 {
                    let mut with = zone.fill_poly_set(layer);
                    with.cache_triangulation_memo(partition, simplify, Threads::Pool, memo.as_deref());
                    if tri_text(&with) != expected {
                        problems.push(format!("triangulation zone {zi} layer {layer:?} partition {partition} simplify {simplify} pass {pass} differs"));
                    }
                }
            }
        }
    }
    problems
}

fn copper_layers(board: &Board) -> Vec<PcbLayerId> {
    board.enabled_layers.and(Lset::all_cu()).seq().collect()
}

const KINDS: [&str; 31] = [
    "move_track", "add_track", "delete_track", "move_via", "add_via", "delete_via", "move_footprint", "zone_vertex", "zone_priority", "zone_clearance",
    "zone_min_thickness", "zone_thermal_gap", "zone_spoke_width", "zone_pad_connection", "zone_fill_mode", "zone_net", "zone_corner", "zone_island_mode",
    "netclass_clearance", "custom_rule", "board_outline", "add_keepout", "undo", "redo", "zone_layers", "hatch_params", "track_width", "track_layer", "delete_footprint", "zone_island_area", "add_arc_zone",
];

fn apply_edit(kind: usize, state: &mut State, random: &mut Random) -> bool {
    let board = &mut state.board;
    let shift = V2::new(random.delta(1_500_000), random.delta(1_500_000));
    let mm = |v: f64| (v * 1_000_000.0) as i32;
    match kind {
        0 | 1 | 2 | 26 | 27 => {
            let tracks: Vec<usize> = board.tracks.iter().enumerate().filter(|(_, t)| matches!(t, BoardTrack::Track(_))).map(|(i, _)| i).collect();
            if tracks.is_empty() {
                return false;
            }
            let at = tracks[random.below(tracks.len())];
            match kind {
                0 => {
                    if let BoardTrack::Track(track) = &mut board.tracks[at] {
                        track.start = track.start + shift;
                        track.end = track.end + shift;
                        if let Some(mid) = &mut track.mid {
                            *mid = *mid + shift;
                        }
                    }
                }
                1 => {
                    if let BoardTrack::Track(track) = board.tracks[at].clone() {
                        let mut copy = track;
                        copy.uuid = Kiid::random();
                        copy.start = copy.start + shift;
                        copy.end = copy.end + shift;
                        copy.mid = None;
                        board.tracks.push(BoardTrack::Track(copy));
                    }
                }
                2 => {
                    board.tracks.remove(at);
                }
                26 => {
                    if let BoardTrack::Track(track) = &mut board.tracks[at] {
                        track.width = [mm(0.1), mm(0.15), mm(0.25), mm(0.4), mm(0.8)][random.below(5)];
                    }
                }
                _ => {
                    let layers = copper_layers(board);
                    if let BoardTrack::Track(track) = &mut board.tracks[at] {
                        track.layer = layers[random.below(layers.len())];
                    }
                }
            }
            true
        }
        3 | 4 | 5 => {
            let vias: Vec<usize> = board.tracks.iter().enumerate().filter(|(_, t)| matches!(t, BoardTrack::Via(_))).map(|(i, _)| i).collect();
            if vias.is_empty() {
                return false;
            }
            let at = vias[random.below(vias.len())];
            match kind {
                3 => {
                    if let BoardTrack::Via(via) = &mut board.tracks[at] {
                        via.pos = via.pos + shift;
                    }
                }
                4 => {
                    if let BoardTrack::Via(via) = board.tracks[at].clone() {
                        let mut copy = via;
                        copy.uuid = Kiid::random();
                        copy.pos = copy.pos + shift;
                        board.tracks.push(BoardTrack::Via(copy));
                    }
                }
                _ => {
                    board.tracks.remove(at);
                }
            }
            true
        }
        6 | 28 => {
            if board.footprints.is_empty() {
                return false;
            }
            let at = random.below(board.footprints.len());
            if kind == 6 {
                let moved = board.footprints[at].pos + shift;
                board.footprints[at].pos = moved;
            } else {
                board.footprints.remove(at);
            }
            true
        }
        7 | 8 | 9 | 10 | 11 | 12 | 13 | 14 | 15 | 16 | 17 | 24 | 25 | 29 => {
            let candidates: Vec<usize> = (0..board.zones.len()).filter(|&i| !board.zones[i].is_rule_area).collect();
            if candidates.is_empty() {
                return false;
            }
            let at = candidates[random.below(candidates.len())];
            let layers = copper_layers(board);
            let nets: Vec<i32> = board.zones.iter().map(|z| z.net).collect();
            let net = nets[random.below(nets.len())];
            let zone = &mut board.zones[at];
            match kind {
                7 => {
                    if zone.outline.is_empty() || zone.outline[0].points.is_empty() {
                        return false;
                    }
                    let chain = random.below(zone.outline.len());
                    let count = zone.outline[chain].points.len();
                    if count == 0 {
                        return false;
                    }
                    let k = random.below(count);
                    let moved = zone.outline[chain].points[k] + V2::new(random.delta(800_000), random.delta(800_000));
                    zone.outline[chain].set_point(k as i32, moved);
                }
                8 => zone.priority = (i64::from(zone.priority) + i64::from(random.delta(2))).max(0) as u32,
                9 => zone.clearance = (zone.clearance + random.delta(150_000)).max(0),
                10 => zone.min_thickness = [mm(0.1), mm(0.15), mm(0.2), mm(0.25), mm(0.3), mm(0.5)][random.below(6)],
                11 => zone.thermal_gap = [mm(0.2), mm(0.3), mm(0.5), mm(0.8)][random.below(4)],
                12 => zone.thermal_spoke_width = [mm(0.2), mm(0.3), mm(0.5)][random.below(3)],
                13 => zone.pad_connection = [ZoneConnection::None, ZoneConnection::Thermal, ZoneConnection::Full, ZoneConnection::ThtThermal][random.below(4)],
                14 => zone.fill_mode = if zone.fill_mode == ZoneFillMode::Polygons { ZoneFillMode::HatchPattern } else { ZoneFillMode::Polygons },
                15 => zone.net = net,
                16 => {
                    zone.corner_smoothing = [CornerSmoothing::None, CornerSmoothing::Chamfer, CornerSmoothing::Fillet][random.below(3)];
                    zone.corner_radius = [mm(0.5), mm(1.0), mm(2.0)][random.below(3)];
                }
                17 => zone.island_removal_mode = [IslandRemovalMode::Always, IslandRemovalMode::Never, IslandRemovalMode::Area][random.below(3)],
                24 => {
                    let layer = layers[random.below(layers.len())];
                    let mut current: Vec<PcbLayerId> = zone.layers.and(Lset::all_cu()).seq().collect();
                    if current.contains(&layer) && current.len() > 1 {
                        current.retain(|l| *l != layer);
                    } else if !current.contains(&layer) {
                        current.push(layer);
                    }
                    zone.layers = Lset::of(&current);
                }
                25 => {
                    zone.hatch_thickness = [mm(0.1), mm(0.2), mm(0.4)][random.below(3)];
                    zone.hatch_gap = [mm(0.3), mm(0.5), mm(1.0)][random.below(3)];
                    zone.hatch_orientation = [0.0, 45.0, 90.0][random.below(3)];
                }
                _ => zone.min_island_area = [0, 1_000_000_000_000, 100_000_000_000_000][random.below(3)],
            }
            true
        }
        18 => {
            let Some(text) = &state.pro else { return false };
            let Ok(mut value) = serde_json::from_str::<serde_json::Value>(text) else { return false };
            let clearance = [0.1, 0.15, 0.2, 0.3, 0.5][random.below(5)];
            let Some(class) = value.pointer_mut("/net_settings/classes/0") else { return false };
            class["clearance"] = serde_json::json!(clearance);
            state.pro = serde_json::to_string_pretty(&value).ok();
            true
        }
        19 => {
            let min = [0.15, 0.3, 0.6, 1.0][random.below(4)];
            state.dru = if random.below(4) == 0 {
                None
            } else {
                Some(format!("(version 1)\n(rule \"attack\"\n  (constraint clearance (min {min}mm))\n  (condition \"A.NetClass == 'Default'\"))\n"))
            };
            true
        }
        20 => {
            let segments: Vec<usize> = board
                .drawings
                .iter()
                .enumerate()
                .filter(|(_, d)| matches!(d, Drawing::Shape(s) if s.layer == EDGE_CUTS && matches!(s.base.shape, ShapeType::Segment | ShapeType::Rectangle)))
                .map(|(i, _)| i)
                .collect();
            if segments.is_empty() {
                return false;
            }
            let at = segments[random.below(segments.len())];
            if let Drawing::Shape(shape) = &mut board.drawings[at] {
                let small = V2::new(random.delta(500_000), random.delta(500_000));
                if random.below(2) == 0 {
                    shape.base.end = shape.base.end + small;
                } else {
                    shape.base.start = shape.base.start + small;
                }
            }
            true
        }
        21 => {
            let layers = copper_layers(board);
            let tracks: Vec<V2> = board.tracks.iter().filter_map(|t| if let BoardTrack::Track(t) = t { Some(t.start) } else { None }).collect();
            if tracks.is_empty() {
                return false;
            }
            let center = tracks[random.below(tracks.len())];
            let half = mm(3.0);
            let points = vec![
                V2::new(center.x - half, center.y - half),
                V2::new(center.x + half, center.y - half),
                V2::new(center.x + half, center.y + half),
                V2::new(center.x - half, center.y + half),
            ];
            let mut zone = Zone::new();
            zone.is_rule_area = true;
            zone.do_not_allow_zone_fills = true;
            zone.net = 0;
            zone.layers = Lset::of(&[layers[random.below(layers.len())]]);
            zone.outline = vec![LineChain { shapes: kelvin_engine::geom::point_shapes::PointShapes::plain(points.len()), points, arcs: Vec::new(), closed: true }];
            board.zones.push(zone.into());
            true
        }
        30 => {
            let layers = copper_layers(board);
            let tracks: Vec<V2> = board.tracks.iter().filter_map(|t| if let BoardTrack::Track(t) = t { Some(t.start) } else { None }).collect();
            if tracks.is_empty() || board.zones.is_empty() {
                return false;
            }
            let center = tracks[random.below(tracks.len())];
            let half = mm(4.0);
            let net = board.zones[random.below(board.zones.len())].net;
            let mut chain = LineChain { closed: false, ..LineChain::default() };
            chain.append(V2::new(center.x - half, center.y - half));
            chain.append(V2::new(center.x + half, center.y - half));
            chain.append_arc(kelvin_engine::pcb::polyline::ShapeArc::new(V2::new(center.x + half, center.y - half), V2::new(center.x + half + mm(2.0), center.y), V2::new(center.x + half, center.y + half)));
            chain.append(V2::new(center.x - half, center.y + half));
            chain.closed = true;
            let mut zone = Zone::new();
            zone.net = net;
            zone.priority = random.below(3) as u32;
            zone.layers = Lset::of(&[layers[random.below(layers.len())]]);
            zone.outline = vec![chain];
            board.zones.push(zone.into());
            true
        }
        _ => false,
    }
}

struct Run {
    board: &'static str,
    min_vertices: i32,
    steps: usize,
    seed: u64,
}

const GATE_RUNS: [Run; 13] = [
    Run { board: "demos/stickhub/StickHub.kicad_pcb", min_vertices: 1, steps: 25, seed: 7 },
    Run { board: "demos/cm5_minima/CM5_MINIMA_3.kicad_pcb", min_vertices: 1, steps: 25, seed: 7 },
    Run { board: "demos/kit-dev-coldfire-xilinx_5213/kit-dev-coldfire-xilinx_5213.kicad_pcb", min_vertices: 1, steps: 60, seed: 7 },
    Run { board: "demos/video/video.kicad_pcb", min_vertices: 1, steps: 25, seed: 7 },
    Run { board: "qa/data/pcbnew/issue5093.kicad_pcb", min_vertices: 1, steps: 25, seed: 7 },
    Run { board: "qa/data/pcbnew/issue11814.kicad_pcb", min_vertices: 1, steps: 25, seed: 7 },
    Run { board: "qa/data/pcbnew/hatch_thermal_connectivity/hatch_thermal_connectivity.kicad_pcb", min_vertices: 1, steps: 25, seed: 7 },
    Run { board: "qa/data/pcbnew/issue24935/issue24935.kicad_pcb", min_vertices: 1, steps: 25, seed: 7 },
    Run { board: "qa/data/pcbnew/issue18142.kicad_pcb", min_vertices: 1, steps: 25, seed: 7 },
    Run { board: "qa/data/pcbnew/api_kitchen_sink.kicad_pcb", min_vertices: 1, steps: 25, seed: 7 },
    Run { board: "demos/video/video.kicad_pcb", min_vertices: 3000, steps: 20, seed: 11 },
    Run { board: "demos/cm5_minima/CM5_MINIMA_3.kicad_pcb", min_vertices: 3000, steps: 30, seed: 12 },
    Run { board: "demos/jetson-agx-thor-baseboard/jetson-agx-thor-baseboard.kicad_pcb", min_vertices: 3000, steps: 14, seed: 13 },
];

pub fn run(args: &[&str]) -> ExitCode {
    set_fill_memo_enabled(true);
    match args {
        ["gate"] => gate(&GATE_RUNS.iter().collect::<Vec<_>>()),
        ["gate", filter] => gate(&GATE_RUNS.iter().filter(|run| run.board.contains(filter)).collect::<Vec<_>>()),
        ["repeat", count, board] => repeat(count.parse().unwrap_or(20), board),
        ["mem", mode, board] => mem(*mode == "on", board),
        ["profile", board] => profile(board),
        ["hashes"] => hashes(),
        _ => {
            eprintln!("usage: zones-attack gate [board filter] | repeat <n> <board> | mem on|off <board> | profile <board> | hashes");
            ExitCode::FAILURE
        }
    }
}

struct Outcome {
    steps: usize,
    hits: u64,
    misses: u64,
    mismatches: usize,
    undo_without_hit: usize,
}

fn gate(runs: &[&Run]) -> ExitCode {
    let mut failed = false;
    let mut total = Outcome { steps: 0, hits: 0, misses: 0, mismatches: 0, undo_without_hit: 0 };
    for run in runs {
        let outcome = edits(run);
        println!(
            "{} min {}: steps {}, hits {}, misses {}, mismatches {}, undo without hit {}",
            run.board, run.min_vertices, outcome.steps, outcome.hits, outcome.misses, outcome.mismatches, outcome.undo_without_hit
        );
        if outcome.mismatches > 0 || outcome.undo_without_hit > 0 || outcome.hits == 0 || outcome.steps == 0 {
            failed = true;
        }
        total.steps += outcome.steps;
        total.hits += outcome.hits;
        total.misses += outcome.misses;
        total.mismatches += outcome.mismatches;
        total.undo_without_hit += outcome.undo_without_hit;
    }
    println!("TOTAL steps {} hits {} misses {} mismatches {} undo without hit {}", total.steps, total.hits, total.misses, total.mismatches, total.undo_without_hit);
    if failed || total.hits == 0 { ExitCode::FAILURE } else { ExitCode::SUCCESS }
}

fn edits(run: &Run) -> Outcome {
    let mut outcome = Outcome { steps: 0, hits: 0, misses: 0, mismatches: 0, undo_without_hit: 0 };
    let Some((work, state0)) = make_work(run.board, "edits") else {
        println!("{}: cannot load", run.board);
        outcome.mismatches += 1;
        return outcome;
    };
    set_fill_memo_min_vertices(run.min_vertices);
    release_all_fill_memos();
    let counters = |path: &std::path::Path| fill_memo_stats(path).map_or((0, 0), |(counted, _)| counted);
    let mut random = Random(0x9E37_79B9_7F4A_7C15 ^ run.seed.wrapping_mul(0x2545_F491_4F6C_DD1D) ^ run.board.len() as u64);
    let mut state = state0;
    let mut history: Vec<State> = Vec::new();
    let mut redo: Vec<State> = Vec::new();
    let mut by_kind: BTreeMap<&str, (usize, u64, usize)> = BTreeMap::new();
    {
        let (plain, _) = fill_state(&work, &state, true);
        let (with, _) = fill_state(&work, &state, false);
        let source = kelvin_engine::pcb::write_board(&state.board);
        let problems = compare(&source, &with, &plain);
        if !problems.is_empty() {
            outcome.mismatches += 1;
            println!("{}: initial fill MISMATCH {problems:?}", run.board);
        }
        state.board = with;
    }
    let first = counters(&work.pcb);
    let mut attempts = 0;
    while outcome.steps < run.steps && attempts < run.steps * 6 {
        attempts += 1;
        let kind = random.below(KINDS.len());
        let mut next = state.clone();
        let name = KINDS[kind];
        let mut came_from_undo = false;
        match kind {
            22 => {
                let Some(previous) = history.pop() else { continue };
                redo.push(state);
                next = previous;
                came_from_undo = true;
            }
            23 => {
                let Some(forward) = redo.pop() else { continue };
                history.push(state);
                next = forward;
            }
            _ => {
                if !apply_edit(kind, &mut next, &mut random) {
                    continue;
                }
                history.push(state);
                redo.clear();
            }
        }
        outcome.steps += 1;
        let source = kelvin_engine::pcb::write_board(&next.board);
        let (plain, _) = fill_state(&work, &next, true);
        let before = counters(&work.pcb);
        let (with, _) = fill_state(&work, &next, false);
        let hits = counters(&work.pcb).0 - before.0;
        let entry = by_kind.entry(name).or_insert((0, 0, 0));
        entry.0 += 1;
        entry.1 += hits;
        let mut problems = compare(&source, &with, &plain);
        if outcome.steps % 3 == 0 {
            problems.extend(compare_triangulation(&plain, &work.pcb));
        }
        if came_from_undo && hits == 0 && fill_memo_stats(&work.pcb).is_some_and(|(_, (entries, _))| entries > 0) {
            outcome.undo_without_hit += 1;
        }
        if !problems.is_empty() {
            outcome.mismatches += 1;
            entry.2 += 1;
            println!("{}: step {} {name} MISMATCH {problems:?}", run.board, outcome.steps);
        }
        state = State { board: with, pro: next.pro, dru: next.dru };
    }
    let last = counters(&work.pcb);
    outcome.hits = last.0 - first.0;
    outcome.misses = last.1 - first.1;
    for (name, (count, hits, bad)) in &by_kind {
        println!("    {name:<22} steps {count:>3} hits {hits:>5} mismatches {bad}");
    }
    let _ = fs::remove_dir_all(&work.dir);
    outcome
}

fn repeat(count: usize, shown: &str) -> ExitCode {
    let Some((work, state)) = make_work(shown, "repeat") else { return ExitCode::FAILURE };
    let (_, cold) = fill_state(&work, &state, false);
    println!("cold fill {cold:.3} s");
    let mut warm = Vec::new();
    let mut plain = Vec::new();
    for run in 0..count {
        let (_, w) = fill_state(&work, &state, false);
        let (_, p) = fill_state(&work, &state, true);
        let (hits, misses) = fill_memo_stats(&work.pcb).map_or((0, 0), |(counted, _)| counted);
        println!("run {run}: warm memo {w:.3} s, no memo {p:.3} s (hits {hits} misses {misses})");
        warm.push(w);
        plain.push(p);
    }
    for (name, values) in [("warm", &mut warm), ("plain", &mut plain)] {
        values.sort_by(f64::total_cmp);
        if !values.is_empty() {
            println!("{name}: min {:.3} median {:.3} p90 {:.3} max {:.3}", values[0], values[values.len() / 2], values[values.len() * 9 / 10], values[values.len() - 1]);
        }
    }
    let _ = fs::remove_dir_all(&work.dir);
    ExitCode::SUCCESS
}

fn mem(on: bool, shown: &str) -> ExitCode {
    let Some((work, state)) = make_work(shown, "mem") else { return ExitCode::FAILURE };
    let before = private_bytes();
    let live_before = live_bytes();
    let (_, seconds) = fill_state(&work, &state, !on);
    let after = private_bytes();
    let live_after = live_bytes();
    let (entries, counted) = fill_memo_stats(&work.pcb).map_or((0, 0), |(_, size)| size);
    release_all_fill_memos();
    let live_released = live_bytes();
    println!(
        "memo {} fill {seconds:.2} s: private {:.0} -> {:.0} MB (+{:.0}), live {:.0} MB (+{:.0}), memo counted {entries} entries {:.1} MB, live after release {:+.0} MB",
        if on { "on" } else { "off" },
        mb(before),
        mb(after),
        mb(after.saturating_sub(before)),
        mb(live_after),
        mb(live_after.saturating_sub(live_before)),
        mb(counted),
        live_released as f64 / 1048576.0 - live_before as f64 / 1048576.0
    );
    let _ = fs::remove_dir_all(&work.dir);
    ExitCode::SUCCESS
}

fn profile(shown: &str) -> ExitCode {
    let Some((work, mut state)) = make_work(shown, "profile") else { return ExitCode::FAILURE };
    set_fill_memo_min_vertices(3000);
    release_all_fill_memos();
    let held = |work: &Work| -> (usize, usize, usize, u64, u64) {
        let ((hits, misses), (entries, counted)) = fill_memo_stats(&work.pcb).unwrap_or(((0, 0), (0, 0)));
        let put = fill_memo_for_board(&work.pcb).map_or(0, |memo| memo.put_bytes());
        (entries, counted, put, hits, misses)
    };
    let live_before = live_bytes();
    let private_before = private_bytes();
    let (_, cold) = fill_state(&work, &state, false);
    let (entries, counted, put, hits, misses) = held(&work);
    println!(
        "first fill {cold:.2} s: memo {entries} entries, counted {:.1} MB, ever stored {:.1} MB, hits {hits}, misses {misses}, live +{:.0} MB, private +{:.0} MB",
        mb(counted),
        mb(put),
        mb(live_bytes().saturating_sub(live_before)),
        mb(private_bytes().saturating_sub(private_before))
    );
    let mut off = Vec::new();
    for _ in 0..3 {
        off.push(fill_state(&work, &state, true).1);
    }
    off.sort_by(f64::total_cmp);
    println!("fill without the memo: {:.2} s (median of 3)", off[1]);
    let mut random = Random(0x9E37_79B9_7F4A_7C15 ^ shown.len() as u64);
    let (mut edits, mut total_hits, mut total_misses) = (0, 0u64, 0u64);
    let mut refill_seconds = Vec::new();
    while edits < 10 {
        let kind = random.below(KINDS.len());
        if kind == 22 || kind == 23 {
            continue;
        }
        let mut next = state.clone();
        if !apply_edit(kind, &mut next, &mut random) {
            continue;
        }
        let before = held(&work);
        let (board, seconds) = fill_state(&work, &next, false);
        let after = held(&work);
        edits += 1;
        total_hits += after.3 - before.3;
        total_misses += after.4 - before.4;
        refill_seconds.push(seconds);
        println!("edit {edits:>2} {:<18} refill {seconds:.2} s, hits {:>4} misses {:>4}, memo {:.1} MB", KINDS[kind], after.3 - before.3, after.4 - before.4, mb(after.1));
        state = State { board, pro: next.pro, dru: next.dru };
    }
    let (entries, counted, put, _, _) = held(&work);
    refill_seconds.sort_by(f64::total_cmp);
    println!(
        "after 10 edits: memo {entries} entries, counted {:.1} MB (a flat 192 MB budget would hold {:.1} MB), hit rate {:.1} % ({total_hits} of {}), refill median {:.2} s, live +{:.0} MB, private +{:.0} MB",
        mb(counted),
        mb(put.min(192 << 20)),
        100.0 * total_hits as f64 / (total_hits + total_misses).max(1) as f64,
        total_hits + total_misses,
        refill_seconds[refill_seconds.len() / 2],
        mb(live_bytes().saturating_sub(live_before)),
        mb(private_bytes().saturating_sub(private_before))
    );
    let (_, plain_now) = fill_state(&work, &state, true);
    let live_with_memo = live_bytes();
    release_idle_fill_memos(std::time::Duration::ZERO);
    let freed = live_with_memo.saturating_sub(live_bytes());
    println!(
        "idle release: memo {}, freed {:.1} MB of live heap (counted {:.1} MB, ratio {:.2})",
        if fill_memo_stats(&work.pcb).is_some() { "kept" } else { "released" },
        mb(freed),
        mb(counted),
        freed as f64 / counted.max(1) as f64
    );
    let (_, after_release) = fill_state(&work, &state, false);
    println!("first refill after the release {after_release:.2} s, a fill without the memo of the same state {plain_now:.2} s");
    let _ = fs::remove_dir_all(&work.dir);
    ExitCode::SUCCESS
}

fn hashes() -> ExitCode {
    let mut seen: HashSet<u128> = HashSet::new();
    let mut collisions = 0u64;
    let total: u64 = 1 << 23;
    for i in 0..total {
        let x = (i % 4096) as i32 * 1000;
        let y = (i / 4096) as i32 * 1000;
        let mut hasher = Hasher::new(1);
        hasher.word(1).word(1).word(4).flag(true).int(0).word(u64::from(x as u32) | (u64::from(y as u32) << 32)).word(77);
        if !seen.insert(hasher.finish()) {
            collisions += 1;
        }
    }
    println!("structured grid {total} inputs: collisions {collisions}");
    if collisions == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
