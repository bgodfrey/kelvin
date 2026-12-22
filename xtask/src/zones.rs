use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant};
use std::{env, fs};

use kelvin_engine::geom::shape_poly_set::ShapePolySet;
use kelvin_engine::geom::V2;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::layer::PcbLayerId;
use kelvin_engine::pcb::zone::{ptr_cmp_zones, Zone};
use kelvin_engine::pcb::zone_fill::{fill_board_zones, fill_board_zones_subset, FillReport, Memo};

const ORACLE_TIMEOUT: Duration = Duration::from_secs(1800);

const DISTANCE_SAMPLES: usize = 2000;

const OPEN_ZONE_MAX_DISTANCE: f64 = 2.0;

const OPEN_ZONES: [(&str, &str); 0] = [];

fn zone_boards(filter: Option<&str>) -> Vec<(PathBuf, String)> {
    let root = crate::fs_util::kicad_ref();
    let mut boards: Vec<(u64, PathBuf, String)> = Vec::new();
    for path in super::corpus(&["kicad_pcb"]) {
        let shown = path.strip_prefix(&root).expect("corpus files are under the reference root").to_string_lossy().replace('\\', "/");
        if filter.is_some_and(|f| !shown.contains(f)) {
            continue;
        }
        let Ok(bytes) = fs::read(&path) else { continue };
        if bytes.windows(5).any(|w| w == b"(zone") {
            boards.push((bytes.len() as u64, path, shown));
        }
    }
    boards.sort();
    boards.into_iter().map(|(_, path, shown)| (path, shown)).collect()
}

fn oracle_copy(shown: &str) -> PathBuf {
    crate::fs_util::oracle_dir("zones").join(shown)
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

pub fn oracle(rest: &[&str]) -> ExitCode {
    let (mut done, mut cached, mut failed) = (0, 0, 0);
    for (path, shown) in zone_boards(rest.first().copied()) {
        let copy = oracle_copy(&shown);
        if with_suffix(&copy, ".time").exists() || with_suffix(&copy, ".fail").exists() {
            cached += 1;
            continue;
        }
        match refill_with_kicad(&path, &copy) {
            Ok(seconds) => {
                done += 1;
                println!("{shown}: {seconds:.1} s");
            }
            Err(failure) => {
                failed += 1;
                println!("{shown}: FAILED {failure}");
            }
        }
    }
    println!("zones oracle: refilled {done}, cached {cached}, failed {failed}");
    ExitCode::SUCCESS
}

fn exit_code_with_timeout(command: &mut Command, limit: Duration) -> Option<i32> {
    let mut child = command.spawn().ok()?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.code(),
            Ok(None) if started.elapsed() < limit => std::thread::sleep(Duration::from_millis(200)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

fn refill_with_kicad(board: &Path, copy: &Path) -> Result<f64, String> {
    let dir = copy.parent().expect("a board has a directory");
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let companions: Vec<PathBuf> = ["kicad_pro", "kicad_prl", "kicad_dru"].map(|e| board.with_extension(e)).into_iter().filter(|p| p.exists()).collect();
    fs::copy(board, copy).map_err(|e| e.to_string())?;
    for file in &companions {
        fs::copy(file, copy.with_extension(file.extension().expect("an extension"))).map_err(|e| e.to_string())?;
    }
    let tmp = super::tmp_root();
    let mut command = crate::kicad_cli::command();
    command
        .args(["pcb", "drc", "--refill-zones", "--save-board", "--format", "json", "--severity-all", "--output"])
        .arg(with_suffix(copy, ".json"))
        .arg(copy)
        .env("TMP", &tmp)
        .env("TEMP", &tmp)
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let started = Instant::now();
    let status = exit_code_with_timeout(&mut command, ORACLE_TIMEOUT);
    let seconds = started.elapsed().as_secs_f64();
    for file in &companions {
        let _ = fs::remove_file(copy.with_extension(file.extension().expect("an extension")));
    }
    let stem = copy.file_stem().expect("a board has a name").to_string_lossy();
    for extension in ["kicad_pro", "kicad_pcb"] {
        let _ = fs::remove_file(dir.join(format!("~{stem}.{extension}.lck")));
    }
    match status {
        Some(0) => {
            fs::write(with_suffix(copy, ".time"), format!("{seconds:.1}\n")).map_err(|e| e.to_string())?;
            Ok(seconds)
        }
        other => {
            let failure = match other {
                Some(code) => format!("exit code {code}"),
                None => "timed out or failed to start".to_string(),
            };
            let _ = fs::remove_file(copy);
            let _ = fs::write(with_suffix(copy, ".fail"), &failure);
            Err(failure)
        }
    }
}

fn read_board(path: &Path) -> Result<Board, String> {
    let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
    kelvin_engine::pcb::parse_board(&text).map_err(|e| format!("line {}: {}", e.line, e.message))
}

#[derive(Default)]
struct LayerDiff {
    xor_area: f64,
    max_distance: f64,
    ours_only: Vec<V2>,
    theirs_only: Vec<V2>,
}

fn fill_points(zone: &Zone, layer: PcbLayerId) -> Vec<&[V2]> {
    zone.fills.get(&layer).map(|fill| fill.outlines.iter().map(|o| o.points.as_slice()).collect()).unwrap_or_default()
}

fn lacking_vertices(from: &ShapePolySet, to: &ShapePolySet) -> Vec<V2> {
    let theirs: HashSet<V2> = to.cpolygons().iter().flatten().flat_map(|chain| chain.cpoints().iter().copied()).collect();
    from.cpolygons().iter().flatten().flat_map(|chain| chain.cpoints().iter().copied()).filter(|p| !theirs.contains(p)).collect()
}

fn max_vertex_distance(from: &ShapePolySet, to: &ShapePolySet) -> f64 {
    let lacking = lacking_vertices(from, to);
    if lacking.is_empty() || to.outline_count() == 0 {
        return 0.0;
    }
    let step = lacking.len().div_ceil(DISTANCE_SAMPLES);
    lacking.iter().step_by(step).map(|&p| (to.squared_distance(p, true) as f64).sqrt()).fold(0.0, f64::max)
}

fn compare_layer(ours: &Zone, theirs: &Zone, layer: PcbLayerId) -> Option<LayerDiff> {
    if fill_points(ours, layer) == fill_points(theirs, layer) {
        return None;
    }
    let (a, b) = (ours.fill_poly_set(layer), theirs.fill_poly_set(layer));
    let mut xor = ShapePolySet::new();
    xor.boolean_xor_from(&a, &b);
    Some(LayerDiff {
        xor_area: xor.area(),
        max_distance: max_vertex_distance(&a, &b).max(max_vertex_distance(&b, &a)),
        ours_only: lacking_vertices(&a, &b),
        theirs_only: lacking_vertices(&b, &a),
    })
}

fn zone_pairs<'a>(ours: &'a Board, theirs: &'a Board) -> Vec<(usize, &'a Zone, &'a Zone)> {
    let kicad_pours: HashMap<_, &Zone> = theirs.zones.iter().map(|zone| &**zone).filter(|zone| !zone.is_teardrop_area()).map(|zone| (zone.uuid, zone)).collect();
    let same_outline = |a: &Zone, b: &Zone| a.layers == b.layers && a.outline.iter().map(|chain| &chain.points).eq(b.outline.iter().map(|chain| &chain.points));
    let mut taken: HashSet<_> = HashSet::new();
    let mut pairs: Vec<(usize, &Zone, &Zone)> = Vec::new();
    for (index, zone) in ours.zones.iter().map(|zone| &**zone).enumerate().filter(|(_, zone)| !zone.is_teardrop_area()) {
        let partner = kicad_pours
            .get(&zone.uuid)
            .copied()
            .or_else(|| theirs.zones.iter().map(|zone| &**zone).filter(|other| !other.is_teardrop_area() && !taken.contains(&other.uuid)).find(|other| same_outline(zone, other)));
        if let Some(partner) = partner {
            taken.insert(partner.uuid);
            pairs.push((index, zone, partner));
        }
    }
    let mut our_teardrops: Vec<(usize, &Zone)> = ours.zones.iter().map(|zone| &**zone).enumerate().filter(|(_, zone)| zone.is_teardrop_area()).collect();
    our_teardrops.sort_by(|a, b| {
        if ptr_cmp_zones(&a.1, &b.1) {
            Ordering::Less
        } else if ptr_cmp_zones(&b.1, &a.1) {
            Ordering::Greater
        } else {
            Ordering::Equal
        }
    });
    let kicad_teardrops: Vec<&Zone> = theirs.zones.iter().map(|zone| &**zone).filter(|zone| zone.is_teardrop_area()).collect();
    if our_teardrops.len() == kicad_teardrops.len() {
        pairs.extend(our_teardrops.into_iter().zip(kicad_teardrops).map(|((index, a), b)| (index, a, b)));
    }
    pairs
}

pub fn compare(rest: &[&str]) -> ExitCode {
    let (mut boards_equal, mut boards_different, mut without_oracle) = (0, 0, 0);
    let (mut zones_equal, mut zones_different, mut zones_open) = (0, 0, 0);
    let (mut ours_seconds, mut kicad_seconds) = (0.0, 0.0);
    for (path, shown) in zone_boards(rest.first().copied()) {
        let copy = oracle_copy(&shown);
        let Ok(time) = fs::read_to_string(with_suffix(&copy, ".time")) else {
            without_oracle += 1;
            continue;
        };
        let (mut ours, theirs) = match (read_board(&path), read_board(&copy)) {
            (Ok(ours), Ok(theirs)) => (ours, theirs),
            (Err(e), _) | (_, Err(e)) => {
                boards_different += 1;
                println!("{shown}: does not load: {e}");
                continue;
            }
        };
        let started = Instant::now();
        let report = match gate_fill(&mut ours, &path) {
            Ok(report) => report,
            Err(message) => {
                boards_different += 1;
                println!("{shown}: {message}");
                continue;
            }
        };
        let seconds = started.elapsed().as_secs_f64();
        let kicad: f64 = time.trim().parse().unwrap_or(0.0);
        ours_seconds += seconds;
        kicad_seconds += kicad;
        let pairs = zone_pairs(&ours, &theirs);
        if pairs.len() != ours.zones.len() || pairs.len() != theirs.zones.len() {
            boards_different += 1;
            zones_different += theirs.zones.len();
            let teardrops = |board: &Board| board.zones.iter().filter(|zone| zone.is_teardrop_area()).count();
            println!(
                "{shown}: zone lists differ ({} zones, KiCad {}, {} paired; teardrops {}, KiCad {})",
                ours.zones.len(),
                theirs.zones.len(),
                pairs.len(),
                teardrops(&ours),
                teardrops(&theirs)
            );
            continue;
        }
        let (mut equal, mut different, mut open, mut layers, mut islands) = (0, 0, 0, 0, 0);
        let mut worst = LayerDiff::default();
        let mut xor_area = 0.0;
        let mut details = Vec::new();
        for (index, a, b) in pairs {
            let mut same = a.is_filled == b.is_filled;
            let mut vertices_only = same;
            let mut zone_distance: f64 = 0.0;
            let mut zone_xor = 0.0;
            let outline_points = |zone: &Zone| {
                zone.outline
                    .iter()
                    .map(|chain| match chain.points.split_last() {
                        Some((last, rest)) if rest.first() == Some(last) => rest.to_vec(),
                        _ => chain.points.clone(),
                    })
                    .collect::<Vec<_>>()
            };
            if outline_points(a) != outline_points(b) || a.priority != b.priority {
                same = false;
                vertices_only = false;
                let points = |zone: &Zone| outline_points(zone).iter().map(Vec::len).sum::<usize>();
                details.push(format!(
                    "  zone {index} '{}' {}: outline points {} KiCad {}, priority {} KiCad {}{}",
                    a.name,
                    a.first_layer().name(),
                    points(a),
                    points(b),
                    a.priority,
                    b.priority,
                    if outline_points(a) == outline_points(b) { "" } else { ", outlines differ" }
                ));
                if outline_points(a) != outline_points(b) {
                    let listed = |zone: &Zone| outline_points(zone).iter().flatten().map(|p| format!("({},{})", p.x, p.y)).collect::<Vec<_>>().join(" ");
                    details.push(format!("    Kelvin outline: {}", listed(a)));
                    details.push(format!("    KiCad outline:  {}", listed(b)));
                }
            }
            let fill_layers: std::collections::BTreeSet<PcbLayerId> = a.fills.keys().chain(b.fills.keys()).copied().collect();
            for layer in fill_layers {
                let island_list = |zone: &Zone| -> Vec<usize> {
                    let outlines = zone.fills.get(&layer).map_or(0, |f| f.outlines.len());
                    (0..outlines).filter(|&i| zone.is_island(layer, i)).collect()
                };
                let place = format!("  zone {index} {} '{}' net {} {}", a.uuid, a.name, a.net, layer.name());
                if let Some(diff) = compare_layer(a, b, layer) {
                    same = false;
                    layers += 1;
                    xor_area += diff.xor_area;
                    zone_xor += diff.xor_area;
                    zone_distance = zone_distance.max(diff.max_distance);
                    worst.max_distance = worst.max_distance.max(diff.max_distance);
                    let outlines = |zone: &Zone| zone.fills.get(&layer).map_or(0, |f| f.outlines.len());
                    details.push(format!(
                        "{place}: xor {:.6} mm2, max vertex distance {:.0} nm, outlines {} KiCad {}",
                        diff.xor_area / 1e12,
                        diff.max_distance,
                        outlines(a),
                        outlines(b)
                    ));
                    let shown = |vertices: &[V2]| vertices.iter().take(4).map(|p| format!("({},{})", p.x, p.y)).collect::<Vec<_>>().join(" ");
                    details.push(format!(
                        "    vertices only in Kelvin ({}): {}; only in KiCad ({}): {}",
                        diff.ours_only.len(),
                        shown(&diff.ours_only),
                        diff.theirs_only.len(),
                        shown(&diff.theirs_only)
                    ));
                } else if island_list(a) != island_list(b) {
                    same = false;
                    vertices_only = false;
                    islands += 1;
                    details.push(format!("{place}: islands {:?} KiCad {:?}", island_list(a), island_list(b)));
                }
            }
            if a.is_filled != b.is_filled {
                details.push(format!("  zone {index} '{}': is_filled {} KiCad {}", a.name, a.is_filled, b.is_filled));
            }
            let listed = OPEN_ZONES.contains(&(shown.as_str(), a.uuid.to_string().as_str()));
            if same {
                equal += 1;
                if listed {
                    println!("  listed open zone {} is equal now: remove it from OPEN_ZONES and close the row Zone filler: 1 to 2 nm", a.uuid);
                }
            } else if listed && vertices_only && zone_distance <= OPEN_ZONE_MAX_DISTANCE {
                open += 1;
                println!("  open zone (row Zone filler: 1 to 2 nm) {} {} '{}' net {}: xor {:.6} mm2, max vertex distance {:.0} nm", shown, a.uuid, a.name, a.net, zone_xor / 1e12, zone_distance);
            } else {
                different += 1;
            }
        }
        zones_equal += equal;
        zones_different += different;
        zones_open += open;
        let notes = if report.refill_converged { String::new() } else { " [refill converged false]".to_string() };
        if different == 0 {
            boards_equal += 1;
            println!("{shown}: equal, {equal} zones and {open} open; {seconds:.1} s, KiCad {kicad:.1} s{notes}");
        } else {
            boards_different += 1;
            println!(
                "{shown}: {different} of {} zones differ: {layers} fill layers (xor {:.6} mm2, max vertex distance {:.0} nm), {islands} island lists; {seconds:.1} s, KiCad {kicad:.1} s{notes}",
                equal + different + open,
                xor_area / 1e12,
                worst.max_distance
            );
            if rest.first().is_some() {
                details.iter().for_each(|line| println!("{line}"));
            }
        }
    }
    println!(
        "zones compare: boards {boards_equal} equal, {boards_different} different, {without_oracle} without oracle; zones {zones_equal} equal, {zones_different} different, {zones_open} open (listed by name above); fill {ours_seconds:.1} s, KiCad {kicad_seconds:.1} s"
    );
    if boards_different == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

const DIGEST_BOARDS: [&str; 26] = [
    "demos/jetson-agx-thor-baseboard/jetson-agx-thor-baseboard.kicad_pcb",
    "demos/vme-wren/vme-wren.kicad_pcb",
    "demos/video/video.kicad_pcb",
    "demos/kit-dev-coldfire-xilinx_5213/kit-dev-coldfire-xilinx_5213.kicad_pcb",
    "demos/pic_programmer/pic_programmer.kicad_pcb",
    "demos/complex_hierarchy/complex_hierarchy.kicad_pcb",
    "demos/openair-max/One-Air-Max.kicad_pcb",
    "demos/tiny_tapeout/tinytapeout-demo.kicad_pcb",
    "demos/cm5_minima/CM5_MINIMA_3.kicad_pcb",
    "demos/stickhub/StickHub.kicad_pcb",
    "demos/ecc83/ecc83-pp_v2.kicad_pcb",
    "demos/interf_u/interf_u.kicad_pcb",
    "qa/data/pcbnew/issue14559.kicad_pcb",
    "qa/data/pcbnew/issue11814.kicad_pcb",
    "qa/data/pcbnew/issue5093.kicad_pcb",
    "qa/data/pcbnew/issue8909.kicad_pcb",
    "qa/data/pcbnew/issue3812.kicad_pcb",
    "qa/data/pcbnew/issue2568.kicad_pcb",
    "qa/data/pcbnew/teardrop_qfn_thermal_pad_zone.kicad_pcb",
    "qa/data/pcbnew/large_circle_teardrop.kicad_pcb",
    "qa/data/pcbnew/api_kitchen_sink.kicad_pcb",
    "qa/data/pcbnew/zone_filler.kicad_pcb",
    "qa/data/pcbnew/notched_zones.kicad_pcb",
    "qa/data/pcbnew/stonehenge.kicad_pcb",
    "qa/data/pcbnew/issue23790/issue23790.kicad_pcb",
    "qa/data/pcbnew/issue24758/issue24758.kicad_pcb",
];

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| (hash ^ byte as u64).wrapping_mul(0x0100_0000_01b3))
}

pub(crate) fn quoted_uuids(text: &str) -> impl Iterator<Item = (usize, &str)> {
    text.match_indices("(uuid \"").filter_map(|(at, marker)| {
        let start = at + marker.len();
        text[start..].find('"').map(|length| (start, &text[start..start + length]))
    })
}

pub(crate) fn without_new_uuids(source: &str, written: &str) -> String {
    let known: HashSet<&str> = quoted_uuids(source).map(|(_, uuid)| uuid).collect();
    let mut fresh: HashMap<&str, usize> = HashMap::new();
    let mut out = String::with_capacity(written.len());
    let mut copied = 0;
    for (start, uuid) in quoted_uuids(written) {
        if known.contains(uuid) {
            continue;
        }
        let next = fresh.len();
        let number = *fresh.entry(uuid).or_insert(next);
        out.push_str(&written[copied..start]);
        out.push_str(&format!("new-{number}"));
        copied = start + uuid.len();
    }
    out.push_str(&written[copied..]);
    out
}

pub fn memo_from_env() {
    let on = env::var("KELVIN_FILL_MEMO").is_ok_and(|mode| mode == "on");
    if let Some(min) = env::var("KELVIN_FILL_MEMO_MIN_VERTICES").ok().and_then(|min| min.parse().ok()) {
        kelvin_engine::pcb::zone_fill::set_fill_memo_min_vertices(min);
    }
    kelvin_engine::pcb::zone_fill::set_fill_memo_enabled(on);
}

pub fn gate_memo() -> Option<Memo> {
    let on = env::var("KELVIN_FILL_MEMO").is_ok_and(|mode| mode == "on");
    let min = env::var("KELVIN_FILL_MEMO_MIN_VERTICES").ok().and_then(|min| min.parse().ok()).unwrap_or(3000);
    on.then(|| Memo::new(kelvin_engine::geom::memo::DEFAULT_BUDGET_BYTES, min))
}

fn fill_checked(board: &mut Board, path: &Path) -> Result<FillReport, String> {
    let report = fill_board_zones(board, path);
    match report.rules_refusal("the zones were not refilled") {
        Some(message) => Err(format!("{}: {message}", path.display())),
        None => Ok(report),
    }
}

fn fill_subset_checked(board: &mut Board, path: &Path, zones: &[u32]) -> Result<FillReport, String> {
    let report = fill_board_zones_subset(board, path, zones);
    match report.rules_refusal("the zones were not refilled") {
        Some(message) => Err(format!("{}: {message}", path.display())),
        None => Ok(report),
    }
}

fn gate_fill(board: &mut Board, path: &Path) -> Result<FillReport, String> {
    if !kelvin_engine::pcb::zone_fill::fill_memo_policy() || env::var_os("KELVIN_FILL_MEMO_WARM").is_none() {
        return fill_checked(board, path);
    }
    let mut cold = board.clone();
    fill_checked(&mut cold, path)?;
    let report = fill_checked(board, path)?;
    assert!(
        kelvin_engine::pcb::write_board(&cold) == kelvin_engine::pcb::write_board(board),
        "{}: the fill with a warm memo differs from the fill with a cold memo",
        path.display()
    );
    Ok(report)
}

pub fn digest(rest: &[&str]) -> ExitCode {
    let root = crate::fs_util::kicad_ref();
    let mut failed = false;
    for shown in DIGEST_BOARDS.iter().filter(|shown| rest.first().is_none_or(|filter| shown.contains(filter))) {
        let path = root.join(shown);
        let source = fs::read_to_string(&path).unwrap_or_default();
        let mut board = match read_board(&path) {
            Ok(board) => board,
            Err(e) => {
                println!("{shown}: does not load: {e}");
                failed = true;
                continue;
            }
        };
        let started = Instant::now();
        if let Err(message) = gate_fill(&mut board, &path) {
            println!("{shown}: {message}");
            failed = true;
            continue;
        }
        let seconds = started.elapsed().as_secs_f64();
        let written = without_new_uuids(&source, &kelvin_engine::pcb::write_board(&board));
        println!("{:016x} {seconds:9.3} s {shown}", fnv1a(written.as_bytes()));
        if let Some(((hits, misses), (entries, bytes))) = kelvin_engine::pcb::zone_fill::fill_memo_stats(&path) {
            println!("  memo: {hits} hits, {misses} misses, {entries} entries, {bytes} bytes");
        }
    }
    if failed { ExitCode::FAILURE } else { ExitCode::SUCCESS }
}

fn filled_digest(board: &mut Board, path: &Path, source: &str) -> Result<(u64, f64), String> {
    let started = Instant::now();
    fill_checked(board, path)?;
    let seconds = started.elapsed().as_secs_f64();
    Ok((fnv1a(without_new_uuids(source, &kelvin_engine::pcb::write_board(board)).as_bytes()), seconds))
}

fn move_track(board: &mut Board, index: usize) -> bool {
    let tracks: Vec<usize> = board.tracks.iter().enumerate().filter(|(_, track)| matches!(track, kelvin_engine::pcb::track::BoardTrack::Track(_))).map(|(at, _)| at).collect();
    let Some(&at) = tracks.get(tracks.len() * index / 7 % tracks.len().max(1)) else { return false };
    if let kelvin_engine::pcb::track::BoardTrack::Track(track) = &mut board.tracks[at] {
        let step = V2::new(120_000 + 1_000 * index as i32, 0);
        track.start = track.start + step;
        track.end = track.end + step;
        if let Some(mid) = &mut track.mid {
            *mid = *mid + step;
        }
    }
    true
}

fn moved_layer(board: &Board, index: usize) -> PcbLayerId {
    let tracks: Vec<&kelvin_engine::pcb::track::Track> = board.tracks.iter().filter_map(|track| match track {
        kelvin_engine::pcb::track::BoardTrack::Track(track) => Some(track),
        _ => None,
    }).collect();
    tracks[tracks.len() * index / 7 % tracks.len().max(1)].layer
}

pub fn incremental(rest: &[&str]) -> ExitCode {
    let root = crate::fs_util::kicad_ref();
    kelvin_engine::pcb::zone_fill::set_fill_memo_enabled(true);
    let mut failed = false;
    for shown in DIGEST_BOARDS.iter().filter(|shown| rest.first().is_none_or(|filter| shown.contains(filter))) {
        let path = root.join(shown);
        let source = fs::read_to_string(&path).unwrap_or_default();
        let Ok(base) = read_board(&path) else { continue };
        let mut cold = base.clone();
        let mut warm = base.clone();
        let (Ok((cold_digest, cold_seconds)), Ok((warm_digest, warm_seconds))) = (filled_digest(&mut cold, &path, &source), filled_digest(&mut warm, &path, &source)) else {
            println!("{shown}: the zones were not refilled, the custom rules do not compile");
            failed = true;
            continue;
        };
        println!("{shown}: cold {cold_seconds:.3} s {cold_digest:016x}, same board again {warm_seconds:.3} s {}", if warm_digest == cold_digest { "equal" } else { "DIFFERENT" });
        failed |= warm_digest != cold_digest;
        for edit in 0..3 {
            let mut edited = base.clone();
            if !move_track(&mut edited, edit + 1) {
                break;
            }
            let incremental = filled_digest(&mut edited.clone(), &path, &source);
            kelvin_engine::pcb::zone_fill::set_fill_memo_enabled(false);
            let whole = filled_digest(&mut edited.clone(), &path, &source);
            kelvin_engine::pcb::zone_fill::set_fill_memo_enabled(true);
            let (Ok((incremental_digest, incremental_seconds)), Ok((whole_digest, whole_seconds))) = (incremental, whole) else {
                println!("{shown}: the zones were not refilled, the custom rules do not compile");
                failed = true;
                break;
            };
            let equal = incremental_digest == whole_digest;
            failed |= !equal;
            println!("  edit {edit}: after the edit {incremental_seconds:.3} s, whole refill {whole_seconds:.3} s, {}", if equal { "equal" } else { "DIFFERENT" });
            if let Err(message) = fill_checked(&mut base.clone(), &path) {
                println!("{shown}: {message}");
                failed = true;
                break;
            }
        }
        let mut filled = base.clone();
        if let Err(message) = fill_checked(&mut filled, &path) {
            println!("{shown}: {message}");
            failed = true;
            continue;
        }
        for edit in 0..3 {
            let mut edited = filled.clone();
            if !move_track(&mut edited, edit + 1) {
                break;
            }
            let dirty: Vec<u32> = (0..edited.zones.len() as u32).filter(|&at| !edited.zones[at as usize].is_rule_area && !edited.zones[at as usize].is_teardrop_area() && edited.zones[at as usize].layers.contains(moved_layer(&edited, edit + 1))).collect();
            if let Err(message) = fill_checked(&mut base.clone(), &path) {
                println!("{shown}: {message}");
                failed = true;
                break;
            }
            let started = Instant::now();
            let mut warm = edited.clone();
            let warm_filled = fill_subset_checked(&mut warm, &path, &dirty);
            let warm_seconds = started.elapsed().as_secs_f64();
            kelvin_engine::pcb::zone_fill::set_fill_memo_enabled(false);
            let started = Instant::now();
            let mut cold = edited.clone();
            let cold_filled = fill_subset_checked(&mut cold, &path, &dirty);
            let cold_seconds = started.elapsed().as_secs_f64();
            kelvin_engine::pcb::zone_fill::set_fill_memo_enabled(true);
            if let Some(message) = warm_filled.err().or(cold_filled.err()) {
                println!("{shown}: {message}");
                failed = true;
                break;
            }
            let equal = kelvin_engine::pcb::write_board(&warm) == kelvin_engine::pcb::write_board(&cold);
            failed |= !equal;
            println!("  dirty-zone refill {edit}: {} zones, memo warm {warm_seconds:.3} s, memo off {cold_seconds:.3} s, {}", dirty.len(), if equal { "equal" } else { "DIFFERENT" });
        }
    }
    if failed { ExitCode::FAILURE } else { ExitCode::SUCCESS }
}

#[cfg(feature = "kernel-diff")]
pub fn kernel_diff(rest: &[&str]) -> ExitCode {
    use kelvin_engine::geom::kernel_diff as diff;
    diff::turn_on();
    memo_from_env();
    let (mut boards, mut failed) = (0, false);
    for (path, shown) in zone_boards(rest.first().copied()) {
        let mut board = match read_board(&path) {
            Ok(board) => board,
            Err(e) => {
                println!("{shown}: does not load: {e}");
                failed = true;
                continue;
            }
        };
        let before = diff::report();
        if let Err(message) = gate_fill(&mut board, &path) {
            println!("{shown}: {message}");
            failed = true;
            continue;
        }
        let after = diff::report();
        boards += 1;
        println!(
            "{shown}: {} boolean calls, {} offset calls, {} different",
            after.boolean_calls - before.boolean_calls,
            after.offset_calls - before.offset_calls,
            after.mismatches - before.mismatches
        );
    }
    let report = diff::report();
    for case in &report.first_mismatches {
        println!("different: {case}");
    }
    println!(
        "{boards} boards, {} boolean calls, {} offset calls, {} different, {} reference would overflow, {} split owner guard hits",
        report.boolean_calls, report.offset_calls, report.mismatches, report.reference_would_overflow, report.split_owner_guard_hits
    );
    if failed || report.mismatches > 0 || report.split_owner_guard_hits > 0 || report.boolean_calls + report.offset_calls == 0 { ExitCode::FAILURE } else { ExitCode::SUCCESS }
}

#[cfg(not(feature = "kernel-diff"))]
pub fn kernel_diff(_rest: &[&str]) -> ExitCode {
    eprintln!("kernel-diff needs the build `cargo run -q --bin xtask --features kernel-diff -- kernel-diff`");
    ExitCode::FAILURE
}
