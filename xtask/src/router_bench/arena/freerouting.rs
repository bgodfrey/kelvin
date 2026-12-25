use std::env;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use kelvin_engine::core::Engine;
use kelvin_engine::geom::V2;
use kelvin_engine::geom::corner_strategy::CornerStrategy;
use kelvin_engine::geom::shape_line_chain::ShapeLineChain;
use kelvin_engine::geom::shape_poly_set::ShapePolySet;
use kelvin_engine::pcb::track::{BoardTrack, UNDEFINED_DRILL_DIAMETER};
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::design_settings::BoardDesignSettings;
use kelvin_engine::pcb::layer::F_CU;
use kelvin_engine::pcb::pad::PadAttrib;
use kelvin_engine::pcb::units::IU_PER_MM;
use kelvin_engine::pcb::write_board;
use kelvin_engine::pcb::net_settings::NetSettings;
use kelvin_engine::project::project_file::ProjectFile;
use kelvin_engine::specctra::export::export_board_to_specctra_file;
use kelvin_engine::specctra::import::import_specctra_session;
use serde_json::{Value, json};

use super::entrant::{Program, Routed, create, last_line, run_measured};
use super::input::{Prepared, read, write};

pub(super) const JAR: &str = "freerouting-2.6.0.jar";
const JAR_SHA256: &str = "a2929fe37767a71d119f52ac99a1615a9aa2b0538742fa514ddafd72a7785729";
const MOST_COMPLETE: [&str; 4] = [
    "--router.autorouter.plane_as_priority=true", "--router.autorouter.stagnation_pass_limit=40", "--router.optimizer.patience=patient", "--router.optimizer.improvement_threshold=0.5",
];
const EDGE_ERROR: i32 = 5_000;
const GRACE: Duration = Duration::from_secs(600);

fn at_least(value: &mut Value, floor: f64) {
    if value.as_f64().is_some_and(|size| size < floor) {
        *value = json!(floor);
    }
}

fn with_board_minimums(project: &str, board: &Board) -> Result<String, String> {
    let settings = BoardDesignSettings::load(ProjectFile::parse(project).ok().as_ref(), board);
    let mut project: Value = serde_json::from_str(project).map_err(|e| format!("the project file: {e}"))?;
    let effective = [
        ("min_clearance", settings.min_clearance), ("min_connection", settings.min_conn), ("min_track_width", settings.track_min_width),
        ("min_via_annular_width", settings.vias_min_annular_width), ("min_via_diameter", settings.vias_min_size), ("min_through_hole_diameter", settings.min_through_drill),
        ("min_hole_to_hole", settings.hole_to_hole_min), ("min_hole_clearance", settings.hole_clearance), ("min_copper_edge_clearance", settings.copper_edge_clearance),
    ];
    for (name, value) in effective {
        project["board"]["design_settings"]["rules"][name] = json!(f64::from(value) / IU_PER_MM);
    }
    let rules = project["board"]["design_settings"]["rules"].clone();
    let minimum = |name: &str| rules[name].as_f64().unwrap_or(0.0);
    for class in project["net_settings"]["classes"].as_array_mut().into_iter().flatten() {
        at_least(&mut class["clearance"], minimum("min_clearance"));
        at_least(&mut class["track_width"], minimum("min_track_width"));
        at_least(&mut class["via_drill"], minimum("min_through_hole_diameter"));
        let ring = class["via_drill"].as_f64().unwrap_or(0.0) + 2.0 * minimum("min_via_annular_width");
        at_least(&mut class["via_diameter"], minimum("min_via_diameter").max(ring));
    }
    Ok(project.to_string())
}

fn with_wide_hole_keepouts(mut board: Board, project: Option<&ProjectFile>) -> Board {
    let hole_clearance = BoardDesignSettings::load(project, &board).hole_clearance;
    let class_clearance = NetSettings::load(project, &board.legacy).default_net_class.clearance.value.unwrap_or(0);
    for footprint in &mut board.footprints {
        let whole = footprint.clearance;
        for pad in footprint.pads.iter_mut().filter(|pad| pad.attribute == PadAttrib::Npth) {
            let own = pad.padstack.copper_layer(F_CU).clearance.or(whole).unwrap_or(0);
            pad.padstack.drill.size.x += 2 * (own - class_clearance - hole_clearance).max(0);
        }
    }
    board
}

fn with_edge_clearance_round_cutouts(design: &str, extra: i32) -> String {
    const CUTOUT: &str = "(keepout \"\" (polygon signal 0";
    let mut parts = design.split(CUTOUT);
    let mut out = parts.next().unwrap_or_default().to_string();
    for part in parts {
        let (corners, rest) = part.split_once(')').unwrap_or((part, ""));
        let numbers: Vec<i32> = corners.split_whitespace().filter_map(|number| number.parse::<f64>().ok()).map(|um| (um * IU_PER_MM / 1000.0) as i32).collect();
        let points: Vec<V2> = numbers.chunks_exact(2).map(|pair| V2::new(pair[0], pair[1])).collect();
        let mut cutout = ShapePolySet::from_outline(&ShapeLineChain::from_points(&points, true));
        cutout.inflate(extra, CornerStrategy::RoundAllCorners, EDGE_ERROR, true);
        out.push_str(CUTOUT);
        for point in cutout.coutline(0).cpoints() {
            out.push_str(&format!(" {} {}", f64::from(point.x) * 1000.0 / IU_PER_MM, f64::from(point.y) * 1000.0 / IU_PER_MM));
        }
        out.push(')');
        out.push_str(rest);
    }
    out
}

fn with_drawn_copper_as_obstacle(board: &str) -> String {
    let mut drawn = false;
    let mut out = String::with_capacity(board.len());
    for line in board.lines() {
        if line.starts_with("\t(") {
            drawn = line.starts_with("\t(gr_");
        }
        if !(drawn && line.starts_with("\t\t(net ")) {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

fn java() -> PathBuf {
    env::var_os("JAVA_HOME").map_or_else(|| PathBuf::from("java"), |home| Path::new(&home).join("bin/java"))
}

fn with_standard_layer_names(board: &Board) -> Board {
    let mut board = board.clone();
    for layer in &mut board.layers {
        layer.user_name.clear();
    }
    board
}

fn with_flat_pads_undrilled(design: &str) -> String {
    let mut out = String::with_capacity(design.len());
    for line in design.lines() {
        out.push_str(line);
        if line.trim_start().strip_prefix("(padstack ").is_some_and(|name| name.contains("Pad_") && !name.contains("[A]")) {
            out.push_str(" (freerouting_drill_diameter 0)");
        }
        out.push('\n');
    }
    out
}

fn footprint_clearances(board: &Board, project: &Value) -> String {
    let floor = project["board"]["design_settings"]["rules"]["min_clearance"].as_f64().unwrap_or(0.0);
    let plain = |name: &str| !name.is_empty() && !name.contains(['*', '?', '\'', '"', '\\']);
    let own = board.footprints.iter().filter(|part| plain(part.reference())).filter_map(|part| Some((part.reference(), part.clearance?)));
    own.map(|(name, clearance)| {
        let clearance = (f64::from(clearance) / IU_PER_MM).max(floor);
        format!("(rule \"own clearance of {name}\" (condition \"A.memberOfFootprint('{name}')\") (constraint clearance (min {clearance}mm)))\n")
    })
    .collect()
}

fn rules_unread(log: &str) -> Vec<&str> {
    log.lines().filter(|line| line.contains("not translated") || line.contains("cannot be evaluated")).filter_map(|line| line.split_once("KiCad design rules: ")).map(|(_, told)| told).collect()
}

fn seconds_of_day(line: &str) -> Option<f64> {
    let clock = line.split(' ').nth(1)?;
    clock.split(':').try_fold(0.0, |sum, part| Some(sum * 60.0 + part.parse::<f64>().ok()?))
}

fn last_gain_s(log: &str) -> Option<f64> {
    let begun = log.lines().find_map(seconds_of_day)?;
    let mut best: Option<(u64, f64)> = None;
    for line in log.lines().filter(|line| line.contains("Auto-routing pass #")) {
        let open = line.split_once(" unrouted").and_then(|(before, _)| before.rsplit_once('(')).and_then(|(_, open)| open.parse().ok());
        if let (Some(open), Some(at)) = (open, seconds_of_day(line))
            && best.is_none_or(|(fewest, _)| open < fewest)
        {
            best = Some((open, (at - begun).rem_euclid(86400.0)));
        }
    }
    best.map(|(_, at)| at)
}

pub(super) fn said(dir: &Path) -> Value {
    let mut said: Value = read(&dir.join("said.json")).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_else(|| json!({}));
    let log = read(&dir.join("log.txt")).unwrap_or_default();
    said["rules_unread"] = json!(rules_unread(&log));
    said["last_gain_s"] = json!(last_gain_s(&log));
    said
}

fn import(board: &Path, session: &Path, result: &Path) -> Result<PathBuf, String> {
    let engine = Engine::open(board).map_err(|e| format!("open {}: {e}", board.display()))?;
    let mut routed = with_standard_layer_names(engine.design().pcb());
    let project = ProjectFile::parse(&read(&board.with_extension("kicad_pro"))?).ok();
    import_specctra_session(&mut routed, project.as_ref(), &read(session)?).map_err(|e| format!("import Freerouting's session: {e}"))?;
    let class_drill = NetSettings::load(project.as_ref(), &routed.legacy).default_net_class.via_drill.value;
    for track in &mut routed.tracks {
        if let (BoardTrack::Via(via), Some(drill)) = (track, class_drill)
            && via.padstack.drill.size.x == UNDEFINED_DRILL_DIAMETER
        {
            via.padstack.drill.size = V2::new(drill, drill);
        }
    }
    write(result, &write_board(&routed))?;
    Ok(result.to_path_buf())
}

pub(super) fn route(program: &Program, prepared: &Prepared, dir: &Path, cores: usize) -> Result<Routed, String> {
    let found = program.sha256()?;
    if found != JAR_SHA256 {
        return Err(format!("{} is not the published Freerouting 2.6.0: its SHA-256 is {found}", program.file.display()));
    }
    let board = prepared.copy_input(dir, "board")?;
    let project_file = board.with_extension("kicad_pro");
    let engine = Engine::open(&board).map_err(|e| format!("open {}: {e}", board.display()))?;
    write(&project_file, &with_board_minimums(&read(&project_file)?, engine.design().pcb())?)?;
    let project = ProjectFile::parse(&read(&project_file)?).map_err(|e| format!("the project file: {e}"))?;
    let (design, session, told, log) = (dir.join("board.dsn"), dir.join("board.ses"), dir.join("said.json"), dir.join("log.txt"));
    let told_board = with_wide_hole_keepouts(with_standard_layer_names(engine.design().pcb()), Some(&project));
    let to_edge = BoardDesignSettings::load(Some(&project), &told_board).copper_edge_clearance - NetSettings::load(Some(&project), &told_board.legacy).default_net_class.clearance.value.unwrap_or(0);
    let exported = export_board_to_specctra_file(&told_board, Some(&project), "board.dsn").text;
    write(&design, &with_flat_pads_undrilled(&with_edge_clearance_round_cutouts(&exported, to_edge.max(0))))?;
    write(&board, &with_drawn_copper_as_obstacle(&read(&board)?))?;
    let custom_rules = board.with_extension("kicad_dru");
    let own = footprint_clearances(engine.design().pcb(), &serde_json::from_str(&read(&project_file)?).map_err(|e| format!("the project file: {e}"))?);
    if custom_rules.is_file() || !own.is_empty() {
        let given = if custom_rules.is_file() { read(&custom_rules)?.replace("constraint physical_clearance", "constraint clearance") } else { "(version 1)\n".to_string() };
        write(&custom_rules, &format!("{given}\n{own}"))?;
    }
    drop(engine);
    let mut command = Command::new(java());
    command.args(["-Xmx6g", "-Djava.awt.headless=true"]);
    command.args(["-Dhttp.proxyHost=127.0.0.1", "-Dhttp.proxyPort=9", "-Dhttps.proxyHost=127.0.0.1", "-Dhttps.proxyPort=9"]);
    command.arg("-jar").arg(&program.file).arg("-de").arg(&design).arg(&project_file).arg(&board);
    if custom_rules.is_file() {
        command.arg(&custom_rules);
    }
    command.arg("-do").arg(&session);
    command.arg(format!("--user_data_path={}", dir.join("data").display()));
    command.arg(format!("--router.result_json={}", told.display())).arg(format!("--router.max_threads={cores}"));
    command.args(["--gui.enabled=false", "--usage_and_diagnostic_data.disable_analytics=true", "--logging.file.enabled=false"]);
    if let Some(limit) = program.limit_s {
        command.arg(format!("--router.job_timeout={:02}:{:02}:{:02}", limit / 3600, limit / 60 % 60, limit % 60));
    }
    command.args(if program.args.is_empty() { MOST_COMPLETE.map(str::to_string).to_vec() } else { program.args.clone() }).stdin(Stdio::null()).stdout(create(&log)?).stderr(create(&dir.join("errors.txt"))?);
    let mut ended = run_measured(&mut command, program.limit_s.map(|limit| Duration::from_secs(limit + limit / 2) + GRACE))?;
    ended.cost.hit_limit |= program.limit_s.is_some_and(|limit| ended.cost.wall_s >= limit as f64);
    let routed = if session.is_file() {
        import(&board, &session, &dir.join("routed.kicad_pcb"))
    } else {
        Err(format!("Freerouting gave no session (exit code {:?}): {}", ended.code, last_line(&log)))
    };
    Ok(Routed { board: routed, cost: ended.cost, said: said(dir) })
}
