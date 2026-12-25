use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use kelvin_engine::ax::Scope;
use kelvin_engine::core::{Engine, import_any};
use kelvin_engine::gerber::{Circuit, Pad as ReadPad, Side, read_circuit};
use kelvin_engine::geom::V2;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::board_outline::board_polygon_outlines;
use kelvin_engine::pcb::board_connected_item::ItemRef;
use kelvin_engine::pcb::connectivity::ConnectivityData;
use kelvin_engine::pcb::connectivity::algo::ClusterSearchMode;
use kelvin_engine::pcb::item::Drawing;
use kelvin_engine::pcb::layer::{B_CU, F_CU, copper_stack};
use kelvin_engine::pcb::pad::PadAttrib;
use kelvin_engine::pcb::track::BoardTrack;

use crate::fs_util::{kicad_ref, oracle_root};

const BOARDS: [&str; 16] = [
    "demos/microwave/microwave",
    "demos/ecc83/ecc83-pp",
    "demos/ecc83/ecc83-pp_v2",
    "demos/sonde xilinx/sonde xilinx",
    "demos/interf_u/interf_u",
    "demos/pic_programmer/pic_programmer",
    "demos/complex_hierarchy/complex_hierarchy",
    "demos/stickhub/StickHub",
    "demos/multichannel/multichannel_mixer-unrouted",
    "demos/multichannel/multichannel_mixer",
    "demos/openair-max/One-Air-Max",
    "demos/kit-dev-coldfire-xilinx_5213/kit-dev-coldfire-xilinx_5213",
    "demos/cm5_minima/CM5_MINIMA_3",
    "demos/royalblue54L_feather/RoyalBlue54L-Feather",
    "demos/tiny_tapeout/tinytapeout-demo",
    "demos/video/video",
];
const TIMEOUT: Duration = Duration::from_secs(900);
const NEAR: i32 = 5_000;

fn kicad(arguments: &[&str], out: &Path, board: &Path) -> Result<(), String> {
    let mut command = crate::kicad_cli::command();
    command.args(arguments).arg("--output").arg(out).arg(board).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    crate::oracle_run::run_oracle(&mut command, TIMEOUT, &[0]).map_err(|reason| format!("kicad-cli {reason}"))
}

fn export(board: &Board, file: &Path, out: &Path, x2: bool) -> Result<(), String> {
    let _ = fs::remove_dir_all(out);
    fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let mut layers: Vec<String> = copper_stack(board.copper_layer_count).into_iter().map(|layer| layer.name()).collect();
    layers.extend(["F.Paste", "B.Paste", "F.Mask", "B.Mask", "F.SilkS", "B.SilkS", "Edge.Cuts"].map(str::to_owned));
    let layers = layers.join(",");
    let mut arguments = vec!["pcb", "export", "gerbers", "--layers", layers.as_str()];
    if !x2 {
        arguments.extend(["--no-x2", "--no-netlist"]);
    }
    kicad(&arguments, out, file)?;
    let drill = ["pcb", "export", "drill"];
    if x2 { kicad(&[&drill[..], &["--excellon-separate-th"]].concat(), out, file) } else { kicad(&drill, out, file) }
}

struct BoardPad {
    item: ItemRef,
    name: String,
    at: V2,
    side: Side,
    net: String,
}

fn board_pads(board: &Board) -> Vec<BoardPad> {
    let mut pads = Vec::new();
    for (footprint, f) in board.footprints.iter().enumerate() {
        for (number, pad) in f.pads.iter().enumerate() {
            if !pad.is_on_copper_layer() || pad.attribute == PadAttrib::Npth {
                continue;
            }
            let (side, at) = if pad.padstack.drill.size.x > 0 && pad.attribute == PadAttrib::Pth {
                (Side::Through, pad.pos)
            } else if pad.is_on_layer(F_CU) {
                (Side::Top, pad.shape_pos(F_CU))
            } else if pad.is_on_layer(B_CU) {
                (Side::Bottom, pad.shape_pos(B_CU))
            } else {
                continue;
            };
            let name = format!("{}.{}", f.fields.first().map_or("", |field| field.text.base.text.as_str()), pad.number);
            let net = board.nets.get(pad.net.max(0) as usize).cloned().unwrap_or_default();
            pads.push(BoardPad { item: ItemRef::Pad { footprint: footprint as u32, pad: number as u32 }, name, at, side, net });
        }
    }
    pads
}

fn board_holes(board: &Board) -> Vec<(i32, i32, i32, i32, bool)> {
    let mut holes = Vec::new();
    for footprint in &board.footprints {
        for pad in &footprint.pads {
            let drill = pad.padstack.drill.size;
            if drill.x > 0 && matches!(pad.attribute, PadAttrib::Pth | PadAttrib::Npth) {
                let other = if drill.y > 0 { drill.y } else { drill.x };
                holes.push((pad.pos.x, pad.pos.y, drill.x.min(other), drill.x.max(other), pad.attribute == PadAttrib::Pth));
            }
        }
    }
    for track in board.tracks.iter() {
        if let BoardTrack::Via(via) = track {
            let name = board.nets.get(via.net.max(0) as usize).map_or("", String::as_str);
            let drill = via.drill_value(&board.legacy, name);
            holes.push((via.pos.x, via.pos.y, drill, drill, true));
        }
    }
    holes.retain(|hole| hole.2 > 0);
    holes
}

fn hole_differences(board: &Board, circuit: &Circuit) -> (usize, usize) {
    let mut ours: BTreeMap<(i32, i32), Vec<(i32, i32, i32, i32, bool)>> = BTreeMap::new();
    for hole in &circuit.holes {
        let at = hole.centre();
        let length = hole.slot_length().unwrap_or(hole.drill);
        ours.entry((at.x / 20_000, at.y / 20_000)).or_default().push((at.x, at.y, hole.drill, length, hole.plated));
    }
    let mut missing = 0;
    for wanted in board_holes(board) {
        let mut found = false;
        'cells: for dx in -1..=1 {
            for dy in -1..=1 {
                let Some(list) = ours.get_mut(&(wanted.0 / 20_000 + dx, wanted.1 / 20_000 + dy)) else { continue };
                let close = |a: i32, b: i32| (a - b).abs() <= NEAR;
                if let Some(at) = list.iter().position(|h| close(h.0, wanted.0) && close(h.1, wanted.1) && close(h.2, wanted.2) && close(h.3, wanted.3) && h.4 == wanted.4) {
                    list.swap_remove(at);
                    found = true;
                    break 'cells;
                }
            }
        }
        if !found {
            if missing < 3 {
                println!("      hole not read: at ({:.4}, {:.4}) drill {:.3} x {:.3} plated {}", f64::from(wanted.0) / 1e6, f64::from(wanted.1) / 1e6, f64::from(wanted.2) / 1e6, f64::from(wanted.3) / 1e6, wanted.4);
            }
            missing += 1;
        }
    }
    let extra: Vec<_> = ours.values().flatten().collect();
    for h in extra.iter().take(3) {
        println!("      hole extra: at ({:.4}, {:.4}) drill {:.3} x {:.3} plated {}", f64::from(h.0) / 1e6, f64::from(h.1) / 1e6, f64::from(h.2) / 1e6, f64::from(h.3) / 1e6, h.4);
    }
    (missing, extra.len())
}

fn matching<'a>(circuit: &Circuit, index: &'a BTreeMap<(i32, i32), Vec<&'a ReadPad>>, wanted: &BoardPad) -> Option<&'a ReadPad> {
    let cell = |v: i32| v.div_euclid(100_000);
    let mut best: Option<(i32, &ReadPad)> = None;
    for dx in -1..=1 {
        for dy in -1..=1 {
            for &pad in index.get(&(cell(wanted.at.x) + dx, cell(wanted.at.y) + dy)).into_iter().flatten() {
                if pad.side != wanted.side {
                    continue;
                }
                let at = match (wanted.side, pad.hole) {
                    (Side::Through, Some(hole)) => circuit.holes[hole].centre(),
                    _ => pad.at,
                };
                let distance = (at - wanted.at).euclidean_norm();
                if distance <= NEAR && best.is_none_or(|(least, _)| distance < least) {
                    best = Some((distance, pad));
                }
            }
        }
    }
    best.map(|(_, pad)| pad)
}

struct Compared {
    size_off: f64,
    holes: usize,
    missing_holes: usize,
    extra_holes: usize,
    pads: usize,
    unmatched: usize,
    clusters: usize,
    split: usize,
    merged: usize,
    names: usize,
}

fn compare(board: &mut Board, circuit: &Circuit) -> Compared {
    let (closed, outline) = board_polygon_outlines(board, false);
    let size_off = match (closed && outline.outline_count() > 0, circuit.outline) {
        (true, Some((min, max))) => {
            let points: Vec<V2> = (0..outline.outline_count()).flat_map(|i| outline.coutline(i).cpoints().to_vec()).collect();
            let low = points.iter().fold(V2::new(i32::MAX, i32::MAX), |a, p| V2::new(a.x.min(p.x), a.y.min(p.y)));
            let high = points.iter().fold(V2::new(i32::MIN, i32::MIN), |a, p| V2::new(a.x.max(p.x), a.y.max(p.y)));
            [low.x - min.x, low.y - min.y, high.x - max.x, high.y - max.y].into_iter().map(i32::abs).max().map_or(0.0, |off| f64::from(off) / 1e6)
        }
        _ => f64::NAN,
    };
    let (missing_holes, extra_holes) = hole_differences(board, circuit);
    let wanted = board_pads(board);
    let inside: Vec<Drawing> = board.footprints.iter().flat_map(|f| f.drawings.iter()).filter(|d| matches!(d, Drawing::Shape(shape) if shape.layer.is_copper())).cloned().collect();
    let mut joined = board.clone();
    joined.drawings.extend(inside);
    for footprint in joined.footprints.iter_mut() {
        for pad in &mut footprint.pads {
            pad.net = 0;
        }
    }
    for track in joined.tracks.iter_mut() {
        match track {
            BoardTrack::Track(segment) => segment.net = 0,
            BoardTrack::Via(via) => via.net = 0,
        }
    }
    for zone in joined.zones.iter_mut() {
        zone.net = 0;
    }
    let data = ConnectivityData::build(&mut joined);
    let mut truth: BTreeMap<ItemRef, usize> = BTreeMap::new();
    let mut next = 0;
    for pad in &wanted {
        if truth.contains_key(&pad.item) {
            continue;
        }
        for item in data.algo.clean_cluster_parents(pad.item, ClusterSearchMode::Propagate, false, -1) {
            truth.insert(item, next);
        }
        truth.insert(pad.item, next);
        next += 1;
    }
    let mut index: BTreeMap<(i32, i32), Vec<&ReadPad>> = BTreeMap::new();
    for pad in &circuit.pads {
        let at = pad.hole.map_or(pad.at, |hole| circuit.holes[hole].centre());
        index.entry((at.x.div_euclid(100_000), at.y.div_euclid(100_000))).or_default().push(pad);
    }
    let mut of_truth: BTreeMap<usize, BTreeSet<u32>> = BTreeMap::new();
    let mut of_read: BTreeMap<u32, BTreeSet<usize>> = BTreeMap::new();
    let (mut unmatched, mut names, mut shown) = (0, 0, 0);
    for pad in &wanted {
        let Some(found) = matching(circuit, &index, pad) else {
            if unmatched < 3 {
                println!("      pad not read: {} at ({:.4}, {:.4}) {}", pad.name, f64::from(pad.at.x) / 1e6, f64::from(pad.at.y) / 1e6, pad.side.name());
            }
            unmatched += 1;
            continue;
        };
        let cluster = truth[&pad.item];
        of_truth.entry(cluster).or_default().insert(found.net);
        of_read.entry(found.net).or_default().insert(cluster);
        let name = &circuit.nets[found.net as usize - 1].name;
        if !name.is_empty() && *name != pad.net && !pad.net.is_empty() {
            if shown < 3 {
                println!("      name differs: {} is on {} and reads {name}", pad.name, pad.net);
                shown += 1;
            }
            names += 1;
        }
    }
    for (cluster, nets) in of_truth.iter().filter(|(_, nets)| nets.len() > 1).take(3) {
        let pads: Vec<&str> = wanted.iter().filter(|p| truth[&p.item] == *cluster).map(|p| p.name.as_str()).take(6).collect();
        println!("      split into {} nets: {}", nets.len(), pads.join(" "));
    }
    for (net, clusters) in of_read.iter().filter(|(_, clusters)| clusters.len() > 1).take(3) {
        let pads: Vec<&str> = clusters.iter().filter_map(|c| wanted.iter().find(|p| truth[&p.item] == *c)).map(|p| p.name.as_str()).take(6).collect();
        println!("      net {net} joins {} clusters: {}", clusters.len(), pads.join(" "));
    }
    Compared {
        size_off,
        holes: circuit.holes.len(),
        missing_holes,
        extra_holes,
        pads: wanted.len(),
        unmatched,
        clusters: of_truth.len(),
        split: of_truth.values().filter(|nets| nets.len() > 1).count(),
        merged: of_read.values().filter(|clusters| clusters.len() > 1).count(),
        names,
    }
}

fn holes_lost(wanted: &Board, got: &Board) -> usize {
    let mut left = board_holes(got);
    let close = |a: i32, b: i32| (a - b).abs() <= NEAR;
    let mut lost = 0;
    for w in board_holes(wanted) {
        match left.iter().position(|h| close(h.0, w.0) && close(h.1, w.1) && close(h.2, w.2) && close(h.3, w.3) && h.4 == w.4) {
            Some(at) => {
                left.swap_remove(at);
            }
            None => lost += 1,
        }
    }
    lost + left.len()
}

fn import_check(board: &Board, folder: &Path, to: &Path) -> Result<(usize, usize, usize, String), String> {
    let report = import_any(folder, to, None, true, false).map_err(|error| error.to_string())?;
    let project = PathBuf::from(report["project"].as_str().unwrap_or_default());
    let text = fs::read_to_string(project.with_extension("kicad_pcb")).map_err(|error| error.to_string())?;
    let lost = holes_lost(board, &kelvin_engine::pcb::parse_board(&text).map_err(|error| error.to_string())?);
    let engine = Engine::open(&project).map_err(|error| error.to_string())?;
    let drc = engine.ax().drc(&Scope::Board, 2).map_err(|error| error.to_string())?;
    let count = |rule: &str| drc.rules.iter().filter(|group| group.rule == rule).map(|group| group.count).sum::<usize>();
    let shorts = count("shorting_items") + count("tracks_crossing");
    let unconnected = count("unconnected_items");
    let rules: Vec<String> = drc.rules.iter().filter(|g| g.severity == "error").map(|g| format!("{} {}", g.rule, g.count)).collect();
    Ok((shorts, unconnected, lost, rules.join(", ")))
}

fn run_board(relative: &str, only_x2: Option<bool>) -> Result<bool, String> {
    let source = kicad_ref().join(format!("{relative}.kicad_pcb"));
    let key = relative.rsplit('/').next().unwrap_or(relative);
    let work = oracle_root().join("gerber-read").join(key);
    let _ = fs::remove_dir_all(&work);
    fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let file = work.join("board.kicad_pcb");
    fs::copy(&source, &file).map_err(|e| format!("{}: {e}", source.display()))?;
    let project = source.with_extension("kicad_pro");
    if project.is_file() {
        fs::copy(project, work.join("board.kicad_pro")).map_err(|e| e.to_string())?;
    }
    let text = fs::read_to_string(&file).map_err(|e| e.to_string())?;
    let mut board = kelvin_engine::pcb::parse_board(&text).map_err(|e| e.to_string())?;
    let mut passed = true;
    for x2 in [true, false] {
        if only_x2.is_some_and(|only| only != x2) {
            continue;
        }
        let out = work.join(if x2 { "x2" } else { "plain" });
        export(&board, &file, &out, x2)?;
        let started = Instant::now();
        let circuit = read_circuit(&out).map_err(|e| e.to_string())?;
        let read_ms = started.elapsed().as_millis();
        let c = compare(&mut board, &circuit);
        let started = Instant::now();
        let imported = import_check(&board, &out, &work.join(if x2 { "import-x2/board" } else { "import-plain/board" }));
        let import_ms = started.elapsed().as_millis();
        let good = c.size_off <= 0.01 || c.size_off.is_nan();
        let good = good && c.missing_holes + c.extra_holes + c.unmatched + c.split + c.merged == 0;
        let drc = match &imported {
            Ok((shorts, unconnected, lost, rules)) => format!("DRC shorts {shorts}, unconnected {unconnected}, holes changed by import {lost} [{rules}]"),
            Err(error) => format!("import failed: {error}"),
        };
        let good = good && matches!(imported, Ok((0, 0, 0, _)));
        passed &= good;
        println!(
            "  {} {key} {}: size off {:.4} mm, holes {} (missing {}, extra {}), pads {} (unmatched {}), clusters {} (split {}, merged {}), names differ {}, read {read_ms} ms, import {import_ms} ms, {drc}",
            if good { "ok  " } else { "FAIL" },
            if x2 { "x2" } else { "plain" },
            c.size_off,
            c.holes,
            c.missing_holes,
            c.extra_holes,
            c.pads,
            c.unmatched,
            c.clusters,
            c.split,
            c.merged,
            c.names,
        );
    }
    Ok(passed)
}

pub(crate) fn compare_all(filter: Option<&str>) -> ExitCode {
    let mut failed = Vec::new();
    let mut run = 0;
    for relative in BOARDS.iter().filter(|board| filter.is_none_or(|wanted| board.contains(wanted))) {
        run += 1;
        match run_board(relative, None) {
            Ok(true) => {}
            Ok(false) => failed.push((*relative).to_owned()),
            Err(error) => failed.push(format!("{relative}: {error}")),
        }
    }
    println!("gerber-read: {} of {run} boards pass with and without X2", run - failed.len());
    for name in &failed {
        println!("  failed: {name}");
    }
    if failed.is_empty() && run > 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
