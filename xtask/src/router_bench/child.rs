use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use kelvin_engine::core::job::Job;
use kelvin_engine::core::{Autorouted, Engine};
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::track::BoardTrack;
use kelvin_engine::project::backup::sha256_hex;
use serde_json::{Value, json};

use super::record::{self, Designer, Existing, Input, Kicad, Length, NetRatio, Nudge, Record, Spread, Stop, Time, Vias};
use super::rows::{Row, Scope};
use super::{Options, reasons, score, strip};

const ROUTER_STACK: usize = 8 << 20;
const GRACE: Duration = Duration::from_secs(60);
const NUDGE_NM: i64 = 2_000_000;

pub(super) struct Run<'a> {
    pub row: &'static Row,
    pub options: &'a Options,
    pub source: PathBuf,
    pub dir: PathBuf,
    pub cache: PathBuf,
    pub expected_input: &'a str,
}

struct Routed {
    done: Option<Result<Autorouted, String>>,
    seconds: f64,
    peak: u64,
    alloc_bytes: u64,
    first_copper_s: Option<f64>,
    stop: Option<Stop>,
    timed_out: bool,
}

struct Waits {
    timeout: Duration,
    cancel_after: Option<Duration>,
    discard_after: Option<Duration>,
}

fn route(engine: &Engine, args: &Value, waits: &Waits, options: &Options) -> Result<Routed, String> {
    let input = engine.autoroute_input(args).map_err(|e| e.to_string())?;
    let force_rebuild = options.force_rebuild;
    let (direction, turns, shove_first) = (options.direction, options.turns, options.shove_first);
    let job = Arc::new(Job::default());
    job.bound(waits.timeout);
    let (send, result) = channel();
    let running = job.clone();
    crate::route_bench::counting(true);
    crate::route_bench::peak_reset();
    let mark = crate::route_bench::alloc_mark();
    let started = Instant::now();
    std::thread::Builder::new()
        .name("kelvin-autoroute".into())
        .stack_size(ROUTER_STACK)
        .spawn(move || send.send(input.run_experiment(&running, direction, turns, shove_first, force_rebuild).map_err(|e| e.to_string())))
        .map_err(|e| format!("start the router thread: {e}"))?;
    let stop_after = [waits.cancel_after, waits.discard_after].into_iter().flatten().min();
    let mut first_copper_s = None;
    let discard = waits.discard_after.is_some() && waits.cancel_after.is_none_or(|cancel| waits.discard_after.is_some_and(|discard| discard <= cancel));
    let mut cancelled_at = None;
    let mut timed_out = false;
    let done = loop {
        match result.recv_timeout(Duration::from_millis(1)) {
            Ok(done) => break Some(done),
            Err(RecvTimeoutError::Disconnected) => break Some(Err("the router thread ended without a result".to_string())),
            Err(RecvTimeoutError::Timeout) => {}
        }
        let elapsed = started.elapsed();
        if first_copper_s.is_none() {
            first_copper_s = job.latest().map(|checkpoint| checkpoint.elapsed_ms as f64 / 1000.0);
        }
        if cancelled_at.is_none() && stop_after.is_some_and(|after| elapsed >= after) {
            if discard {
                job.discard();
            } else {
                job.cancel();
            }
            cancelled_at = Some(Instant::now());
        }
        if !timed_out && elapsed >= waits.timeout {
            timed_out = true;
            job.finish_on_timeout();
        }
        if elapsed >= waits.timeout + GRACE {
            break None;
        }
    };
    let seconds = started.elapsed().as_secs_f64();
    let first_copper_s = first_copper_s.or_else(|| job.latest().map(|checkpoint| checkpoint.elapsed_ms as f64 / 1000.0));
    let latency_ms = cancelled_at.map(|at: Instant| at.elapsed().as_secs_f64() * 1000.0);
    let peak = crate::route_bench::peak_bytes();
    let alloc_bytes = crate::route_bench::alloc_since(mark)["bytes"].as_u64().unwrap_or(0);
    crate::route_bench::counting(false);
    let stop = cancelled_at.map(|_| {
        let mut stop = Stop { stopped: true, ..Stop::default() };
        if discard {
            stop.discard_latency_ms = latency_ms;
        } else {
            stop.cancel_latency_ms = latency_ms;
        }
        stop
    });
    let done = match done {
        Some(_) if discard && cancelled_at.is_some() => None,
        done => done,
    };
    Ok(Routed { done, seconds, peak, alloc_bytes, first_copper_s, stop, timed_out })
}

fn lengths(board: &Board, names: Option<&BTreeSet<String>>) -> (f64, usize, BTreeMap<String, f64>) {
    let nets = names.map(|names| score::codes(board, names));
    let mut per_net: BTreeMap<String, f64> = BTreeMap::new();
    let (mut total, mut vias) = (0.0, 0);
    for track in &board.tracks {
        let net = crate::route_bench::track_net(track);
        if nets.as_ref().is_some_and(|nets| !nets.contains(&net)) {
            continue;
        }
        if matches!(track, BoardTrack::Via(_)) {
            vias += 1;
        } else {
            let length = crate::route_bench::track_length(track);
            total += length;
            *per_net.entry(board.nets[net as usize].clone()).or_default() += length;
        }
    }
    (total, vias, per_net)
}

pub(crate) fn open_nets(board: &Board, report: &Value) -> BTreeSet<String> {
    let ids: BTreeSet<&str> = report["unconnected_items"].as_array().into_iter().flatten().flat_map(|item| item["items"].as_array().into_iter().flatten()).filter_map(|item| item["uuid"].as_str()).collect();
    let mut nets = BTreeSet::new();
    for footprint in &board.footprints {
        nets.extend(footprint.pads.iter().filter(|pad| ids.contains(pad.uuid.to_string().as_str())).map(|pad| pad.net));
    }
    nets.extend(board.tracks.iter().filter(|track| ids.contains(track.uuid().to_string().as_str())).map(crate::route_bench::track_net));
    nets.extend(board.zones.iter().filter(|zone| ids.contains(zone.uuid.to_string().as_str())).map(|zone| zone.net));
    nets.into_iter().map(|net| board.nets[net as usize].clone()).collect()
}

fn worst_net(routed: &BTreeMap<String, f64>, designer: &BTreeMap<String, f64>, open: &BTreeSet<String>) -> Option<NetRatio> {
    routed
        .iter()
        .filter(|(net, _)| !open.contains(*net))
        .filter_map(|(net, length)| Some((record::ratio(*length, *designer.get(net)?)?, net)))
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(ratio, net)| NetRatio { ratio, net: net.clone() })
}

fn write(run: &Run, record: &Record) -> Result<(), String> {
    let text = serde_json::to_string(record).map_err(|e| e.to_string())?;
    std::fs::write(run.dir.join("record.json"), text).map_err(|e| format!("write the record: {e}"))
}

fn fingerprint(board: &Path) -> Result<(String, String), String> {
    let digest = |file: &Path| std::fs::read(file).map(|bytes| sha256_hex(&bytes)).map_err(|e| format!("read {}: {e}",file.display()));
    let pcb = digest(board)?;
    let mut project = pcb.clone();
    for ext in ["kicad_pro", "kicad_prl", "kicad_dru"] {
        let file = board.with_extension(ext);
        if file.try_exists().map_err(|e| e.to_string())? {
            project.push_str(ext);
            project.push_str(&digest(&file)?);
        }
    }
    Ok((sha256_hex(project.as_bytes()), pcb))
}

pub(super) fn run(run: &Run, record: &mut Record) -> Result<(), String> {
    let Run { row, options, source, dir, cache, expected_input } = run;
    let limit = Duration::from_secs(options.timeout.unwrap_or(row.timeout_s));
    let kicad_limit = limit.max(Duration::from_secs(900));
    let stem = source.file_stem().expect("a board has a name").to_string_lossy();

    let designer_copy = strip::snapshot(source, &dir.join("designer"));
    let designer_report = match options.kicad_drc {
        true => {
            let report = strip::designer_drc(source, &cache.join(format!("{stem}.json")), &dir.join("designer_drc"), kicad_limit)?;
            Some(strip::counts(&report))
        }
        false => None,
    };
    let designer = Engine::open(&designer_copy).map_err(|e| format!("open the designer board: {e}"))?;
    let designer_board = designer.design().pcb();
    let named: Option<BTreeSet<String>> = match row.scope {
        Scope::Partial(names) => {
            if let Some(missing) = names.iter().find(|name| designer_board.find_net_by_name(name).is_none()) {
                return Err(format!("the board has no net {missing}"));
            }
            Some(names.iter().map(std::string::ToString::to_string).collect())
        }
        Scope::Repair { footprint, .. } | Scope::ReroutePart { footprint, .. } => {
            let names = part_nets(designer_board, footprint)?;
            if names.is_empty() {
                return Err(format!("{footprint} has no named nets"));
            }
            Some(names)
        }
        _ => None,
    };
    let (designer_length, designer_vias, designer_nets) = lengths(designer_board, named.as_ref());
    let fixture_dir = options.out_dir.join(row.name).join("0").join("fixture");
    let fixture = if record.identity.repeat == 0 {
        let file = strip::snapshot(source, &fixture_dir);
        let mut engine = Engine::open(&file).map_err(|e| format!("open: {e}"))?;
        match row.scope {
            Scope::Repair { footprint, dx, rotate } => strip::nudge(&mut engine, footprint, dx, rotate)?,
            Scope::ReroutePart { footprint, rotate } => strip::nudge(&mut engine, footprint, 500_000, rotate)?,
            Scope::Nudge { footprint } => strip::nudge(&mut engine, footprint, NUDGE_NM, false)?,
            _ => {}
        }
        let stripped_nets = named.as_ref().map(|names| score::codes(engine.design().pcb(), names));
        if !matches!(row.scope, Scope::Repair { .. }) {
            strip::strip_copper(&mut engine, stripped_nets.as_ref())?;
        }
        strip::apply(&mut engine, "zone.fill", json!({}))?;
        engine.save().map_err(|e| format!("save the stripped board: {e}"))?;
        file
    } else {
        fixture_dir.join(source.file_name().ok_or("missing board name")?)
    };
    let (project_sha256, board_sha256) = fingerprint(&fixture)?;
    if record.identity.repeat != 0 && project_sha256 != *expected_input {
        return Err("the stripped fixture changed between repeats".into());
    }
    let trial = strip::snapshot(&fixture, &dir.join("trial"));
    if fingerprint(&trial)?.0 != project_sha256 {
        return Err("trial project differs from the stripped fixture".into());
    }
    crate::route_bench::counting(true);
    let mut engine = Engine::open(&trial).map_err(|e| format!("open the trial: {e}"))?;
    let board = engine.design().pcb();
    let input = |open_before| Input {
        project_sha256,
        board_sha256,
        nets: board.nets.len().saturating_sub(1),
        pads: board.footprints.iter().map(|footprint| footprint.pads.len()).sum(),
        layers: board.enabled_layers.cu_stack().len(),
        footprints: board.footprints.len(),
        zones: board.zones.len(),
        designer: Designer {
            tracks: designer_board.tracks.iter().filter(|track| matches!(track, BoardTrack::Track(_))).count(),
            vias: designer_vias,
            length_nm: designer_length,
            kicad_drc_errors: designer_report.as_ref().map(|c| strip::Counts::total(&c.errors)),
            kicad_drc_warnings: designer_report.as_ref().map(|c| strip::Counts::total(&c.warnings)),
            kicad_unconnected: designer_report.as_ref().map(|c| c.unconnected),
        },
        open_before,
        connections: None,
    };
    let stripped_board = strip::snapshot(&trial, &dir.join("stripped"));
    let stripped = match options.kicad_drc {
        true => Some(strip::counts(&strip::drc(&stripped_board, &dir.join("stripped.json"), kicad_limit)?)),
        false => None,
    };
    record.input = Some(input(stripped.as_ref().map(|c| c.unconnected)));
    write(run, record)?;

    let mut args: Value = serde_json::from_str(row.args).map_err(|e| e.to_string())?;
    if let Some(extra) = &options.args {
        for (key, value) in extra.as_object().ok_or("--args is a JSON object")? {
            args[key] = value.clone();
        }
    }
    match row.scope {
        Scope::Partial(names) => args["nets"] = json!(names),
        Scope::Repair { footprint, .. } => args["moved"] = json!([footprint]),
        Scope::ReroutePart { .. } => args["nets"] = json!(named),
        _ => {}
    }
    args["timing"] = json!(true);
    record.identity.args = args.clone();
    if options.direction != 0 || options.turns != 0 || options.shove_first || options.force_rebuild {
        record.identity.args["experiment"] = json!({"axis_extra":options.direction, "turn_extra":options.turns, "shove_first":options.shove_first,"force_rebuild":options.force_rebuild});
    }

    let waits = Waits {
        timeout: limit,
        cancel_after: match row.scope {
            Scope::Cancel { after_ms } => Some(Duration::from_millis(after_ms)),
            _ => options.cancel_after,
        },
        discard_after: options.discard_after,
    };
    let routed = route(&engine, &args, &waits, options)?;
    record.timeout = routed.timed_out;
    record.first_copper_s = routed.first_copper_s;
    record.stop = routed.stop;
    let Some(done) = routed.done else {
        record.time = Some(Time { seconds: routed.seconds, seconds_search: None, seconds_check: None, per_connection: None, peak_live_bytes: routed.peak, alloc_bytes: routed.alloc_bytes, lay_ms_per_conn: None });
        if routed.timed_out {
            record.error = Some(format!("no result within {} s", limit.as_secs()));
        }
        return write(run, record);
    };
    let done = done?;
    if !engine.hand_over_autorouted(done) {
        return Err("the board changed while it routed".to_string());
    }
    let repair = matches!(row.scope, Scope::Repair { .. });
    let merge = Instant::now();
    let mut report = strip::apply(&mut engine, "board.merge_autorouted", json!({}))?;
    let repair_seconds = routed.seconds + merge.elapsed().as_secs_f64();
    if !repair {
        strip::apply(&mut engine, "zone.fill", json!({}))?;
    }
    engine.save().map_err(|e| format!("save the routed board: {e}"))?;
    let routed_board = strip::snapshot(&trial, &dir.join("routed"));
    let after_report = match options.kicad_drc {
        true => Some(strip::drc(&routed_board, &dir.join("routed.json"), kicad_limit)?),
        false => None,
    };
    let after = after_report.as_ref().map(strip::counts);
    let board = engine.design().pcb();
    let kelvin_routed = report["repair"]["connections_closed"].as_u64().or_else(|| report["routed"].as_u64()).unwrap_or(0);
    if kelvin_routed > 0 && record.first_copper_s.is_none() {
        record.first_copper_s = Some(routed.seconds);
    }
    let connections = report["connections"].as_u64().map(|n| n + report["skipped"].as_array().map_or(0, Vec::len) as u64);
    if let Some(input) = &mut record.input {
        input.connections = connections;
    }
    record.completion_kelvin = connections.and_then(|n| record::ratio(kelvin_routed as f64, n as f64));
    if let (Some(after), Some(stripped)) = (&after, &stripped) {
        let claim = record::measure(stripped.unconnected, after.unconnected, kelvin_routed);
        record.completion = Some(claim.completion);
        record.overclaim = Some(claim.overclaim);
        record.underclaim = Some(claim.underclaim);
        let against_designer = designer_report.as_ref().map(|d| strip::added(&d.all(), &after.all())).unwrap_or_default();
        record.kicad = Some(Kicad {
            open_after: after.unconnected,
            errors: after.errors.clone(),
            warnings: after.warnings.clone(),
            added_vs_designer: against_designer,
            errors_added: strip::Counts::total(&strip::added(&stripped.errors, &after.errors)),
            drc_new: strip::Counts::total(&strip::added(&stripped.all(), &after.all())),
        });
        if let Some(stop) = &mut record.stop
            && stop.cancel_latency_ms.is_some()
        {
            stop.board_kept = true;
            stop.kept_drc_new = record.kicad.as_ref().map(|k| k.drc_new);
        }
    }
    let (total, vias, nets) = lengths(board, named.as_ref());
    let floor = report["floor"]["length_nm"].as_f64();
    let placed = report["vias"].as_u64().unwrap_or(vias as u64);
    record.vias = Some(Vias { placed, designer: designer_vias, ratio: record::ratio(placed as f64, designer_vias as f64) });
    record.length = Some(Length { total_nm: total, designer_nm: designer_length, ratio: record::ratio(total, designer_length), floor_nm: floor, ratio_to_floor: floor.and_then(|f| record::ratio(total, f)) });
    let open = after_report.as_ref().map(|report| open_nets(board, report));
    if let Some(open) = &open {
        record.worst_net_ratio = worst_net(&nets, &designer_nets, open);
    }
    let stages = report["timing"]["stages"].clone();
    let millis = |key: &str| stages[key].as_f64().map(|ms| ms / 1000.0);
    let search = millis("search_ms").zip(millis("stamp_ms")).map(|(a, b)| a + b);
    let per = &report["timing"]["per_connection"];
    record.time = Some(Time {
        seconds: routed.seconds,
        seconds_search: search,
        seconds_check: search.zip(millis("lay_ms")).map(|(s, lay)| (routed.seconds - s - lay).max(0.0)),
        per_connection: per["median_ms"].as_f64().map(|median| Spread { median: median / 1000.0, p95: per["p95_ms"].as_f64().unwrap_or(0.0) / 1000.0, max: per["max_ms"].as_f64().unwrap_or(0.0) / 1000.0 }),
        peak_live_bytes: routed.peak,
        alloc_bytes: routed.alloc_bytes,
        lay_ms_per_conn: stages["lay_ms"].as_f64().zip(report["field"]["laid"].as_u64()).filter(|(_, laid)| *laid > 0).map(|(ms, laid)| ms / laid as f64),
    });
    record.stage_s = stages;
    let failed = report["failed"].as_array().cloned().unwrap_or_default();
    record.failures_by_reason = reasons::histogram(failed.iter().filter_map(|entry| entry["reason"].as_str()));
    record.elapsed_ms = report["elapsed_ms"].as_f64().or(Some(routed.seconds * 1000.0));
    record.phases = report["phases"].clone();
    record.repeat.result_hash = Some(crate::route_bench::result_hash(board));
    record.repeat.file_sha256 = Some(sha256_hex(&std::fs::read(&routed_board).map_err(|e| e.to_string())?));
    let was = Engine::open(&stripped_board).map_err(|e| format!("open the stripped board: {e}"))?;
    let now = Engine::open(&routed_board).map_err(|e| format!("open the routed board: {e}"))?;
    record.existing = Some(Existing { existing_changed: score::changed(was.design().pcb(), now.design().pcb()) });
    if repair {
        let original = was.design().pcb();
        let saved = now.design().pcb();
        let region = &report["repair"]["region"];
        let coord = |i: usize| region[i].as_i64().and_then(|v| i32::try_from(v).ok()).ok_or("missing repair bounds");
        let mut area = kelvin_engine::geom::box2::Box2I::default();
        area.set_origin(kelvin_engine::geom::V2::new(coord(0)?,coord(1)?));
        area.set_end(kelvin_engine::geom::V2::new(coord(2)?,coord(3)?));
        let protected = |board: &Board| {
            let mut subset = board.clone();
            subset.tracks.retain(|item| {
                let locked = match item { BoardTrack::Track(t) => t.locked, BoardTrack::Via(v) => v.locked };
                locked || !area.contains_box(&kelvin_engine::pcb::item_bbox::track_bbox(board,item))
            });
            subset
        };
        let (prior, current) = (protected(original), protected(saved));
        report["repair"]["protected_changed"] = json!(score::changed(&prior,&current) + score::changed(&current,&prior));
        let mut changed = score::changed(original, saved);
        let old: BTreeSet<_> = original.tracks.iter().map(BoardTrack::uuid).collect();
        changed += saved.tracks.iter().filter(|track| !old.contains(&track.uuid())).count();
        report["repair"]["untouched"] = json!(record::ratio(changed as f64, original.tracks.len() as f64).map(|share| 1.0-share));
        report["repair"]["ms"] = json!(repair_seconds * 1000.0);
        if let (Some(open),Some(moved)) = (&open,&named) {
            let left: Vec<_> = open.intersection(moved).collect();
            report["repair"]["open_nets"] = json!(left.len());
            report["repair"]["unconnected_after"] = json!(left);
        }
    }
    if let Scope::Repair { footprint, .. } | Scope::Nudge { footprint } | Scope::ReroutePart { footprint, .. } = row.scope {
        record.nudge = Some(nudge_report(designer_board, board, footprint, if repair {repair_seconds} else {routed.seconds})?);
    }
    if options.force_rebuild && report["field"]["forced_rebuilds"].as_u64().unwrap_or(0) == 0 {
        record.error = Some("the forced trial rebuilt no routing world".into());
    }
    record.kelvin = report;
    write(run, record)?;
    let mut quality = score::score(&designer, &engine, &designer_copy.with_extension("kicad_pro"), named.as_ref(), open.as_ref().unwrap_or(&BTreeSet::new()));
    if row.name == "synth.hv" && options.kicad_drc {
        score::spacing::creepage(&routed_board, dir, kicad_limit, &mut quality["result"])?;
    }
    if row.name == "synth.mixed" && let Some(open) = &open {
        score::spacing::mixed(now.design().pcb(), open, &mut quality["result"]);
    }
    if let (Some(after), Some(stripped)) = (&after, &stripped) {
        let new = strip::added(&stripped.all(), &after.all());
        for (kind, name) in [("starved_thermal", "starved_thermal_new"), ("isolated_copper", "isolated_copper_new")] {
            quality["result"][name] = json!(new.get(kind).copied().unwrap_or(0));
        }
    }
    record.quality = Some(quality);
    if let Some(keep) = &options.keep {
        strip::snapshot(&routed_board, &keep.join(row.name).join("routed"));
        strip::snapshot(&designer_copy, &keep.join(row.name).join("designer"));
    }
    write(run, record)
}

fn part_nets(board: &Board, reference: &str) -> Result<BTreeSet<String>, String> {
    let part = board.footprints.iter().find(|f| f.reference() == reference).ok_or_else(|| format!("the board has no footprint {reference}"))?;
    Ok(part.pads.iter().filter(|p| p.net > 0).map(|p| board.net_name(p.net)).filter(|name| !name.is_empty()).map(str::to_owned).collect())
}

fn nudge_report(designer: &Board, routed: &Board, reference: &str, repair_s: f64) -> Result<Nudge, String> {
    let moved = part_nets(designer, reference)?;
    let unrelated = |board: &Board| board.tracks.iter().map(|track| (&board.nets[crate::route_bench::track_net(track) as usize], shape(track))).filter(|(net, _)| !moved.contains(*net)).map(|(net, shape)| format!("{net} {shape}")).collect::<BTreeSet<String>>();
    let before = unrelated(designer);
    let after = unrelated(routed);
    let gone = before.difference(&after).count();
    Ok(Nudge { repair_s, unrelated_changed_pct: record::ratio(gone as f64 * 100.0, before.len() as f64).unwrap_or(0.0) })
}

fn shape(track: &BoardTrack) -> String {
    match track {
        BoardTrack::Track(t) => format!("T {} {} {:?} {:?} {:?}", t.layer.0, t.width, t.start, t.mid, t.end),
        BoardTrack::Via(v) => format!("V {:?} {:?}", v.pos, v.via_type),
    }
}

pub(super) fn finish(run: &Run, mut record: Record, outcome: Result<(), String>) -> Result<(), String> {
    if let Err(error) = outcome {
        record.error = Some(error);
        write(run, &record)?;
    }
    Ok(())
}

pub(crate) fn source_of(row: &Row, corpus: &Path) -> PathBuf {
    match row.scope {
        Scope::Synthetic => Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/router").join(row.board),
        _ => corpus.join(row.board),
    }
}
