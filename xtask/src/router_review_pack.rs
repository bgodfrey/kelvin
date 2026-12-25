use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::Duration;
use std::{env, fs};

use kelvin_engine::core::Engine;
use kelvin_engine::geom::V2;
use kelvin_engine::geom::box2::Box2I;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::connectivity::ConnectivityData;
use kelvin_engine::pcb::item_bbox::{drawing_bbox, footprint_bbox, track_bbox};
use kelvin_engine::pcb::layer::{Lset, PcbLayerId};
use kelvin_engine::pcb::track::BoardTrack;
use kelvin_engine::pcb::zone::TeardropType;
use kelvin_engine::settings::layer_ids::EDGE_CUTS;
use kelvin_render::Camera;
use kelvin_render::Headless;
use kelvin_render::pcb::{BoardScene, Inputs, Opacities, Palette, ViewOptions, Visibility};
use serde_json::json;

use crate::router_bench::child;
use crate::router_bench::rows::{Row, ROWS};
use crate::router_bench::score;
use crate::router_bench::strip;
use crate::router_vs_freerouting::{copy_board_with_project, prepare_stripped, require_jar_and_java, route_freerouting_board};

const USAGE: &str = "usage: router-review-pack --stage B|C --out DIR [--boards ROW,ROW] [--seed NUMBER] [--timeout SECONDS]";
const IMAGE_SIZE: (u32, u32) = (1600, 1000);
const CROP_MARGIN_NM: i32 = 2_000_000;
const BUILD_ZOOM: f64 = 1e-5;
const CELL_NM: i32 = 5_000_000;
const STAGE_B_COUNTED: [&str; 2] = ["sonde", "pic"];
const STAGE_B_SHOWN: [&str; 2] = ["stickhub", "onair"];
const STAGE_C: [&str; 8] = ["sonde", "pic", "stickhub", "mixer", "onair", "cm5", "royalblue", "vme.ddr4_24"];
const TAGS: &str = "diagonal_slashes, swiss_cheese_vias, split_return_plane, thin_power_or_decap, bad_diff_pair_or_skew, acid_trap_or_pad_entry, tight_dfm_hugging, bga_choke, crosstalk_or_analog, weird_detour, other";

struct Options {
    stage: String,
    out: PathBuf,
    boards: Option<Vec<String>>,
    seed: u64,
    timeout: Option<u64>,
}

fn parse(args: &[&str]) -> Result<Options, String> {
    let mut options = Options { stage: String::new(), out: PathBuf::new(), boards: None, seed: 1, timeout: None };
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let mut value = |name: &str| iter.next().map(|v| v.to_string()).ok_or_else(|| format!("{name} needs a value"));
        match *arg {
            "--stage" => options.stage = value("--stage")?,
            "--out" => options.out = PathBuf::from(value("--out")?),
            "--boards" => options.boards = Some(value("--boards")?.split(',').map(|name| name.trim().to_string()).filter(|name| !name.is_empty()).collect()),
            "--seed" => options.seed = value("--seed")?.parse().map_err(|_| "--seed is a whole number")?,
            "--timeout" => options.timeout = Some(value("--timeout")?.parse().map_err(|_| "--timeout is a whole number of seconds")?),
            other => return Err(format!("unknown option {other}")),
        }
    }
    if !matches!(options.stage.as_str(), "B" | "C") {
        return Err("--stage B or C is required".to_string());
    }
    if options.out.as_os_str().is_empty() {
        return Err("--out DIR is required".to_string());
    }
    Ok(options)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Source {
    Designer,
    Kelvin,
    Freerouting,
}

impl Source {
    fn label(self) -> &'static str {
        match self {
            Source::Designer => "designer",
            Source::Kelvin => "kelvin",
            Source::Freerouting => "freerouting",
        }
    }
}

struct Images {
    main: Vec<u8>,
    layers: Vec<(String, Vec<u8>)>,
    zooms: [Vec<u8>; 2],
}

struct VariantPack {
    source: Source,
    header: String,
    images: Images,
}

struct BoardPack {
    board: String,
    counted: bool,
    variants: Vec<VariantPack>,
}

fn splitmix(mut state: u64) -> impl FnMut() -> u64 {
    move || {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

fn board_hash(board: &str) -> u64 {
    let mut hash: u64 = 0xCBF2_9CE4_8422_2325;
    for byte in board.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01B3);
    }
    hash
}

fn shuffle_letters(seed: u64, board: &str, sources: &[Source]) -> Vec<(String, Source)> {
    let mut next = splitmix(seed.wrapping_add(board_hash(board)));
    let mut order: Vec<usize> = (0..sources.len()).collect();
    for at in (1..order.len()).rev() {
        let pick = (next() % (at as u64 + 1)) as usize;
        order.swap(at, pick);
    }
    order.iter().enumerate().map(|(slot, &source_at)| (format!("{}", (b'A' + slot as u8) as char), sources[source_at])).collect()
}

fn layer_file_name(layer: &str) -> String {
    layer.replace('.', "_")
}

fn assemble_pack(out: &Path, seed: u64, boards: &[BoardPack], missing: &[String]) -> Result<(), String> {
    fs::create_dir_all(out).map_err(|e| format!("create {}: {e}", out.display()))?;
    let mut sheet = String::from("board\timage\tcounted\theader\tverdict\ttags\tsentence\tstart_from\thand_routed\n");
    let mut key_boards = serde_json::Map::new();
    for board in boards {
        let sources: Vec<Source> = board.variants.iter().map(|variant| variant.source).collect();
        let assignment = shuffle_letters(seed, &board.board, &sources);
        let dir = out.join(&board.board);
        fs::create_dir_all(&dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
        let mut entry = serde_json::Map::new();
        entry.insert("counted".to_string(), json!(board.counted));
        for (letter, source) in &assignment {
            entry.insert(letter.clone(), json!(source.label()));
            let variant = board.variants.iter().find(|variant| &variant.source == source).expect("the shuffle only names given sources");
            fs::write(dir.join(format!("{letter}.png")), &variant.images.main).map_err(|e| format!("write {}: {e}", dir.join(format!("{letter}.png")).display()))?;
            fs::write(dir.join(format!("{letter}.header.txt")), format!("{}\n", variant.header)).map_err(|e| format!("write the header: {e}"))?;
            let layer_dir = dir.join(format!("{letter}-layers"));
            fs::create_dir_all(&layer_dir).map_err(|e| format!("create {}: {e}", layer_dir.display()))?;
            for (layer, png) in &variant.images.layers {
                fs::write(layer_dir.join(format!("{}.png", layer_file_name(layer))), png).map_err(|e| format!("write a layer image: {e}"))?;
            }
            fs::write(dir.join(format!("{letter}-zoom1.png")), &variant.images.zooms[0]).map_err(|e| format!("write a zoom image: {e}"))?;
            fs::write(dir.join(format!("{letter}-zoom2.png")), &variant.images.zooms[1]).map_err(|e| format!("write a zoom image: {e}"))?;
            let counted = if board.counted { "yes" } else { "no" };
            sheet.push_str(&format!("{}\t{letter}.png\t{counted}\t{}\t\t\t\t\t\n", board.board, variant.header.replace('\t', " ")));
        }
        key_boards.insert(board.board.clone(), serde_json::Value::Object(entry));
    }
    fs::write(out.join("sheet.tsv"), sheet).map_err(|e| format!("write the sheet: {e}"))?;
    let key = json!({ "seed": seed, "missing": missing, "boards": key_boards });
    fs::write(out.join("key.json"), serde_json::to_string_pretty(&key).map_err(|e| e.to_string())?).map_err(|e| format!("write key.json: {e}"))?;
    Ok(())
}

fn box_corners(area: &Box2I) -> (V2, V2) {
    let centre = area.centre();
    let half = V2::new((area.width() / 2) as i32, (area.height() / 2) as i32);
    (centre - half, centre + half)
}

fn content_box(board: &Board) -> Option<Box2I> {
    let mut boxes: Vec<Box2I> = board.footprints.iter().filter_map(|footprint| footprint_bbox(board, footprint, false)).collect();
    boxes.extend(board.tracks.iter().map(|track| track_bbox(board, track)));
    boxes.extend(board.drawings.iter().filter_map(|drawing| drawing_bbox(board, None, drawing)));
    boxes.into_iter().reduce(|mut hull, next| {
        hull.merge(&next);
        hull
    })
}

fn board_crop(board: &Board) -> Result<Box2I, String> {
    let content = content_box(board).ok_or_else(|| "the designer board draws nothing to crop".to_string())?;
    let (min, max) = box_corners(&content);
    let margin = V2::new(CROP_MARGIN_NM, CROP_MARGIN_NM);
    Ok(Box2I::by_corners(min - margin, max + margin))
}

fn zoom_crops(board: &Board, crop: Box2I) -> [Box2I; 2] {
    let mut counts: BTreeMap<(i32, i32), usize> = BTreeMap::new();
    for track in &board.tracks {
        let BoardTrack::Track(segment) = track else { continue };
        let mid = V2::new((segment.start.x + segment.end.x) / 2, (segment.start.y + segment.end.y) / 2);
        *counts.entry((mid.x.div_euclid(CELL_NM), mid.y.div_euclid(CELL_NM))).or_default() += 1;
    }
    let mut cells: Vec<((i32, i32), usize)> = counts.into_iter().collect();
    cells.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let side = ((crop.width().max(crop.height()) / 4) as i32).max(10_000_000);
    let (crop_min, crop_max) = box_corners(&crop);
    let around = |cell: (i32, i32)| {
        let centre = V2::new(cell.0 * CELL_NM + CELL_NM / 2, cell.1 * CELL_NM + CELL_NM / 2);
        let half = side / 2;
        let lo_x = (centre.x - half).clamp(crop_min.x, (crop_max.x - side).max(crop_min.x));
        let lo_y = (centre.y - half).clamp(crop_min.y, (crop_max.y - side).max(crop_min.y));
        Box2I::by_corners(V2::new(lo_x, lo_y), V2::new(lo_x + side, lo_y + side))
    };
    let first = cells.first().map(|(cell, _)| *cell);
    let second = first.and_then(|head| {
        cells.iter().map(|(cell, _)| *cell).find(|cell| (cell.0 - head.0).abs() > 1 || (cell.1 - head.1).abs() > 1)
    }).or_else(|| cells.get(1).map(|(cell, _)| *cell));
    [first.map_or(crop, around), second.map_or(crop, around)]
}

fn copper_layers(board: &Board) -> Vec<PcbLayerId> {
    board.enabled_layers.cu_stack()
}

fn pack_view(layers: &[PcbLayerId]) -> ViewOptions {
    let mut display = kelvin_render::pcb::DisplayOptions::default();
    display.pad_clearance = false;
    display.show_page_limits = false;
    display.net_names = 0;
    display.pad_numbers = false;
    ViewOptions { display, visibility: Visibility { layers: Lset::of(layers), hidden_elements: std::collections::HashSet::new() }, palette: Palette::Porcelain, opacity: Opacities { zone: 0.4, ..Opacities::default() }, ..ViewOptions::default() }
}

fn render_scene(headless: &mut Headless, board: &Board, inputs: &Inputs, layers: &[PcbLayerId], crop: Box2I) -> Vec<u8> {
    let mut scene = BoardScene::build(board, inputs, pack_view(layers), BUILD_ZOOM);
    let (min, max) = box_corners(&crop);
    let camera = Camera::fit(min, max, IMAGE_SIZE, 0.0);
    scene.set_zoom(camera.pixels_per_nm);
    headless.png(&mut scene.scene, &camera, IMAGE_SIZE)
}

fn render_variant(headless: &mut Headless, board_file: &Path, crop: Box2I, zooms: [Box2I; 2]) -> Result<Images, String> {
    let engine = Engine::open(board_file).map_err(|e| format!("open {}: {e}", board_file.display()))?;
    let mut board = engine.design().pcb().clone();
    for zone in &mut board.zones {
        zone.teardrop_type = TeardropType::None;
    }
    let mut connected = board.clone();
    let connectivity = ConnectivityData::build(&mut connected);
    let inputs = Inputs::from_connectivity(&board, &connectivity);
    let all: Vec<PcbLayerId> = copper_layers(&board).into_iter().chain([PcbLayerId(EDGE_CUTS)]).collect();
    let main = render_scene(headless, &board, &inputs, &all, crop);
    let mut layer_images = Vec::new();
    for layer in copper_layers(&board) {
        let png = render_scene(headless, &board, &inputs, &[layer], crop);
        layer_images.push((board.layer_name(layer), png));
    }
    let zoom_images = [render_scene(headless, &board, &inputs, &all, zooms[0]), render_scene(headless, &board, &inputs, &all, zooms[1])];
    Ok(Images { main, layers: layer_images, zooms: zoom_images })
}

fn header_line(variant: &Path, designer: &Path, scratch: &Path) -> Result<String, String> {
    fs::create_dir_all(scratch).map_err(|e| format!("create {}: {e}", scratch.display()))?;
    let report_path = scratch.join("drc.json");
    let report = strip::drc(variant, &report_path, Duration::from_secs(900))?;
    let counts = strip::counts(&report);
    let designer_engine = Engine::open(designer).map_err(|e| format!("open {}: {e}", designer.display()))?;
    let result_engine = Engine::open(variant).map_err(|e| format!("open {}: {e}", variant.display()))?;
    let open_nets = child::open_nets(result_engine.design().pcb(), &report);
    let quality = score::score(&designer_engine, &result_engine, &designer.with_extension("kicad_pro"), None, &open_nets);
    let result = &quality["result"];
    let skew = result["skew_mm"].as_f64().map_or_else(|| "n/a".to_string(), |value| format!("{value:.2} mm"));
    Ok(format!(
        "Unconnected: {} | KiCad DRC errors: {} | Vias: {} | Length: {:.1} mm | Max pair skew: {}",
        counts.unconnected,
        strip::Counts::total(&counts.errors),
        result["via_count"].as_f64().map_or(0.0, |value| value),
        result["length_mm"].as_f64().unwrap_or(0.0),
        skew
    ))
}

fn refilled(board_file: &Path, dir: &Path) -> Result<PathBuf, String> {
    let target = copy_board_with_project(board_file, dir, "refilled.kicad_pcb")?;
    let mut engine = Engine::open(&target).map_err(|e| format!("open {}: {e}", target.display()))?;
    strip::apply(&mut engine, "zone.fill", serde_json::json!({}))?;
    engine.save().map_err(|e| format!("save the refilled board: {e}"))?;
    Ok(target)
}

fn kelvin_board(row: &Row, work: &Path, timeout_s: u64) -> Result<PathBuf, String> {
    let bench_dir = work.join("kelvin-bench");
    let keep_dir = work.join("keep");
    fs::create_dir_all(&bench_dir).map_err(|e| format!("create {}: {e}", bench_dir.display()))?;
    let exe = env::current_exe().map_err(|e| format!("own program: {e}"))?;
    let log = fs::File::create(bench_dir.join("stdout.txt")).map_err(|e| format!("create the bench log: {e}"))?;
    let mut command = Command::new(exe);
    command.args(["route-bench", "whole", "--row", row.name, "--timeout", &timeout_s.to_string(), "--keep"]).arg(&keep_dir).arg("--out-dir").arg(&bench_dir);
    command.stdin(Stdio::null()).stdout(Stdio::from(log)).stderr(Stdio::inherit());
    let limit = Duration::from_secs(timeout_s) + Duration::from_secs(timeout_s.max(900)) * 3 + Duration::from_secs(1500);
    match crate::oracle_run::run_child(&mut command, limit) {
        Ok(_) => {}
        Err(e) => return Err(format!("the Kelvin bench run for {} ended early: {e}", row.name)),
    }
    let routed_dir = keep_dir.join(row.name).join("routed");
    let mut found: Vec<PathBuf> = fs::read_dir(&routed_dir).map_err(|e| format!("read {}: {e}", routed_dir.display()))?.flatten().map(|entry| entry.path()).filter(|path| path.extension().is_some_and(|ext| ext == "kicad_pcb")).collect();
    found.sort();
    found.into_iter().next().ok_or_else(|| format!("the Kelvin bench run for {} kept no routed board", row.name))
}

fn corpus_dir() -> Result<PathBuf, String> {
    Ok(PathBuf::from(env::var("KELVIN_REF").map_err(|_| "KELVIN_REF is not set")?).join("kicad/demos"))
}

fn pack_board(row: &Row, counted: bool, jar: Option<&Path>, timeout_s: u64, scratch: &Path, headless: &mut Headless) -> Result<BoardPack, String> {
    let source = child::source_of(row, &corpus_dir()?);
    if !source.exists() {
        return Err(format!("{} does not exist", source.display()));
    }
    let work = scratch.join(row.name);
    fs::create_dir_all(&work).map_err(|e| format!("create {}: {e}", work.display()))?;
    let prepared = prepare_stripped(&source, &work)?;
    let designer_board = Engine::open(&prepared.designer).map_err(|e| format!("open {}: {e}", prepared.designer.display()))?;
    let designer_pcb = designer_board.design().pcb().clone();
    drop(designer_board);
    let crop = board_crop(&designer_pcb)?;
    let zooms = zoom_crops(&designer_pcb, crop);
    let mut files: Vec<(Source, PathBuf)> = Vec::new();
    files.push((Source::Designer, refilled(&prepared.designer, &work.join("variant-designer"))?));
    let kelvin_routed = kelvin_board(row, &work, timeout_s)?;
    files.push((Source::Kelvin, refilled(&kelvin_routed, &work.join("variant-kelvin"))?));
    if let Some(jar) = jar {
        let routed = route_freerouting_board(&prepared.stripped, &work.join("freerouting"), jar, Duration::from_secs(timeout_s.max(300)))?;
        files.push((Source::Freerouting, refilled(&routed, &work.join("variant-freerouting"))?));
    }
    let mut variants = Vec::new();
    for (source, file) in &files {
        let header = header_line(file, &prepared.designer, &work.join(format!("header-{}", source.label())))?;
        let images = render_variant(headless, file, crop, zooms)?;
        variants.push(VariantPack { source: *source, header, images });
    }
    Ok(BoardPack { board: row.name.to_string(), counted, variants })
}

fn stage_rows(stage: &str, override_boards: &Option<Vec<String>>) -> Result<Vec<(&'static Row, bool)>, String> {
    let names: Vec<(&str, bool)> = match stage {
        "B" => STAGE_B_COUNTED.iter().map(|name| (*name, true)).chain(STAGE_B_SHOWN.iter().map(|name| (*name, false))).collect(),
        _ => STAGE_C.iter().map(|name| (*name, true)).collect(),
    };
    let wanted = override_boards.as_ref().map(|boards| {
        let counted_of = |name: &str| names.iter().find(|(known, _)| *known == name).map_or(false, |(_, counted)| *counted);
        boards.iter().map(|name| (name.as_str(), counted_of(name))).collect::<Vec<_>>()
    });
    let listed = wanted.unwrap_or_else(|| names.iter().map(|(name, counted)| (*name, *counted)).collect());
    let mut rows: Vec<(&'static Row, bool)> = Vec::new();
    for (name, counted) in listed {
        let row = ROWS.iter().find(|row| row.name == name).ok_or_else(|| format!("no row {name}"))?;
        rows.push((row, counted));
    }
    Ok(rows)
}

pub fn run(args: &[&str]) -> ExitCode {
    let options = match parse(args) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("router-review-pack: {message}\n{USAGE}");
            return ExitCode::FAILURE;
        }
    };
    let rows = match stage_rows(&options.stage, &options.boards) {
        Ok(rows) => rows,
        Err(message) => {
            eprintln!("router-review-pack: {message}");
            return ExitCode::FAILURE;
        }
    };
    let (jar, missing) = match require_jar_and_java() {
        Ok((jar, _java)) => (Some(jar), Vec::new()),
        Err(message) => (None, vec![format!("freerouting: {message}")]),
    };
    let scratch = env::temp_dir().join("router-review-pack");
    if let Err(e) = fs::create_dir_all(&scratch) {
        eprintln!("router-review-pack: create {}: {e}", scratch.display());
        return ExitCode::FAILURE;
    }
    let mut headless = match Headless::new() {
        Ok(headless) => headless,
        Err(message) => {
            eprintln!("router-review-pack: no GPU device for rendering: {message}");
            return ExitCode::FAILURE;
        }
    };
    let mut boards: Vec<BoardPack> = Vec::new();
    for (row, counted) in &rows {
        let timeout_s = options.timeout.unwrap_or((*row).timeout_s);
        match pack_board(row, *counted, jar.as_deref(), timeout_s, &scratch, &mut headless) {
            Ok(board) => boards.push(board),
            Err(message) => {
                eprintln!("router-review-pack: {}: {message}", row.name);
                return ExitCode::FAILURE;
            }
        }
    }
    let verdicts = "Keep (fab as is, or 5 minutes of polish), Fix (10 to 30 minutes), or Redo; every Fix and Redo carries tags from the fixed list and one sentence";
    if let Err(message) = assemble_pack(&options.out, options.seed, &boards, &missing) {
        eprintln!("router-review-pack: {message}");
        return ExitCode::FAILURE;
    }
    for note in &missing {
        println!("not in the pack: {note}");
    }
    println!("pack written to {} ({} boards, seed {} in key.json)", options.out.display(), boards.len(), options.seed);
    println!("key.json names every image source; keep it apart from the pack shown to judges");
    println!("sheets: sheet.tsv per board and image; in each row: {verdicts}; tags: {TAGS}");
    println!("per board, once: start_from (which of the three to start from) and hand_routed (which looks hand-routed)");
    ExitCode::SUCCESS
}

