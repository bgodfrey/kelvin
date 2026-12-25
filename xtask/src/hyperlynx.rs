use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::process::ExitCode;

use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::export::export_hyperlynx::write_hyperlynx;
use kelvin_engine::pcb::layer::{Lset, MAX_CU_LAYERS};
use kelvin_engine::pcb::track::BoardTrack;

const TOLERANCE_IN: f64 = 1e-6;
const PRINT_TOLERANCE_IN: f64 = 1e-8;
const ARC_END_TOLERANCE_IN: f64 = 1e-4;

type Counts = BTreeMap<&'static str, usize>;

struct Expected {
    copper_names: BTreeSet<String>,
    signals: usize,
    counts: Counts,
}

fn expected(board: &Board) -> Expected {
    let copper = Lset::all_cu_mask(board.copper_layer_count).seq();
    let all_cu = Lset::all_cu_mask(MAX_CU_LAYERS);
    let written = |layers: Lset, net: i32| layers.and(all_cu).any() && (net <= 0 || board.nets.get(net as usize).is_some_and(|name| !name.is_empty()));
    let mut counts = Counts::new();
    counts.insert("DEVICE", board.footprints.len());
    let pins = board.footprints.iter().flat_map(|f| &f.pads).filter(|pad| written(pad.padstack.layer_set, pad.net)).count();
    counts.insert("PIN", pins);
    for track in &board.tracks {
        let (kind, layers, net) = match track {
            BoardTrack::Track(track) => (if track.mid.is_some() { "ARC" } else { "SEG" }, track.layer_set(), track.net),
            BoardTrack::Via(via) => ("VIA", via.layer_set(board.copper_layer_count, board.design.tent_vias_front, board.design.tent_vias_back), via.net),
        };
        if written(layers, net) {
            *counts.entry(kind).or_default() += 1;
        }
    }
    Expected { copper_names: copper.clone().map(|layer| board.layer_name(layer)).collect(), signals: copper.len(), counts }
}

fn fields(line: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut rest = line;
    while let Some(eq) = rest.find('=') {
        let key = rest[..eq].rsplit([' ', '(', '{']).next().unwrap_or("").to_string();
        let after = &rest[eq + 1..];
        let (value, next) = if let Some(quoted) = after.strip_prefix('"') {
            let close = quoted.find('"').unwrap_or(quoted.len());
            (quoted[..close].to_string(), &quoted[(close + 1).min(quoted.len())..])
        } else {
            let end = after.find([' ', ')', ',']).unwrap_or(after.len());
            (after[..end].to_string(), &after[end..])
        };
        out.insert(key, value);
        rest = next;
    }
    out
}

fn number(fields: &BTreeMap<String, String>, key: &str) -> Result<f64, String> {
    let text = fields.get(key).ok_or_else(|| format!("no {key}"))?;
    let value: f64 = text.parse().map_err(|_| format!("{key}={text} is not a number"))?;
    if value.is_finite() { Ok(value) } else { Err(format!("{key}={text} is not finite")) }
}

fn point(fields: &BTreeMap<String, String>, x: &str, y: &str) -> Result<(f64, f64), String> {
    Ok((number(fields, x)?, number(fields, y)?))
}

fn close(a: (f64, f64), b: (f64, f64)) -> bool {
    (a.0 - b.0).abs() <= TOLERANCE_IN && (a.1 - b.1).abs() <= TOLERANCE_IN
}

fn copper_layer(fields: &BTreeMap<String, String>, expected: &Expected) -> Result<(), String> {
    let layer = fields.get("L").map_or("", String::as_str);
    if expected.copper_names.contains(layer) { Ok(()) } else { Err(format!("{layer} is not a copper layer of the board")) }
}

fn check_file(text: &str, expected: &Expected, malformed: bool) -> Result<Counts, String> {
    let mut counts = Counts::new();
    let mut block: Option<String> = None;
    let mut pad_stacks = BTreeSet::new();
    let mut references = BTreeSet::new();
    let mut pins: Vec<(String, usize)> = Vec::new();
    let mut loop_start: Option<(f64, f64)> = None;
    let mut previous_end = (0.0, 0.0);
    let mut polygon_id = 0;
    let mut polygon: Vec<(f64, f64)> = Vec::new();
    let mut polygon_start = (0.0, 0.0);
    for (index, line) in text.lines().enumerate() {
        let at = |message: String| format!("line {}: {message}: {line}", index + 1);
        let trimmed = line.trim_start();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed == "{VERSION=2.14}" || trimmed == "{UNITS=ENGLISH LENGTH}" {
            *counts.entry("header").or_default() += 1;
            continue;
        }
        if trimmed == "}" {
            match block.take().as_deref() {
                Some("BOARD") if loop_start.is_some() => return Err(at("the board outline does not close".into())),
                Some("POLYGON" | "POLYVOID") => {
                    if polygon.len() < 4 || !close(polygon[0], polygon_start) || !close(*polygon.last().expect("four points"), polygon_start) {
                        return Err(at("the polygon does not close on its first point".into()));
                    }
                    block = Some("NET".into());
                }
                Some(_) => {}
                None => return Err(at("a closing brace without a block".into())),
            }
            continue;
        }
        if let Some(open) = trimmed.strip_prefix('{') {
            let name = open.split(['=', ' ', '"']).next().unwrap_or("");
            let kind: &'static str = match name {
                "BOARD" => "BOARD",
                "STACKUP" => "STACKUP",
                "DEVICES" => "DEVICES",
                "PADSTACK" => "PADSTACK",
                "NET" => "NET",
                "POLYGON" => "POLYGON",
                "POLYVOID" => "POLYVOID",
                _ => return Err(at(format!("unknown block {name}"))),
            };
            let nested = matches!(kind, "POLYGON" | "POLYVOID");
            match (block.as_deref(), nested) {
                (None, false) | (Some("NET"), true) => {}
                (Some("BOARD"), false) if malformed => {}
                _ => return Err(at(format!("block {kind} inside {block:?}"))),
            }
            let f = fields(trimmed);
            match kind {
                "PADSTACK" => {
                    let mut parts = open["PADSTACK=".len()..].split(", ");
                    let id: usize = parts.next().unwrap_or("").parse().map_err(|_| at("a pad stack without an id".into()))?;
                    parts.next().unwrap_or("").parse::<f64>().map_err(|_| at("the drill is not a number".into()))?;
                    if !pad_stacks.insert(id) {
                        return Err(at(format!("pad stack {id} written twice")));
                    }
                }
                "POLYGON" => {
                    let id = number(&f, "ID").map_err(at)? as i32;
                    if id != polygon_id + 1 {
                        return Err(at(format!("polygon {id} follows {polygon_id}")));
                    }
                    polygon_id = id;
                    copper_layer(&f, expected).map_err(at)?;
                    polygon_start = point(&f, "X", "Y").map_err(at)?;
                    polygon.clear();
                }
                "POLYVOID" => {
                    if number(&f, "ID").map_err(at)? as i32 != polygon_id {
                        return Err(at("the void does not belong to the polygon before it".into()));
                    }
                    polygon_start = point(&f, "X", "Y").map_err(at)?;
                    polygon.clear();
                }
                _ => {}
            }
            *counts.entry(kind).or_default() += 1;
            block = Some(kind.to_string());
            continue;
        }
        let Some(body) = trimmed.strip_prefix('(').and_then(|b| b.strip_suffix(')')) else {
            return Err(at("a line that is neither a block nor a record".into()));
        };
        let keyword = body.split([' ', ',']).next().unwrap_or("");
        let f = fields(trimmed);
        let kind: &'static str = match (block.as_deref(), keyword) {
            (Some("BOARD"), "PERIMETER_SEGMENT") => {
                let (a, b) = (point(&f, "X1", "Y1").map_err(at)?, point(&f, "X2", "Y2").map_err(at)?);
                match loop_start {
                    None => loop_start = Some(a),
                    Some(_) if !close(a, previous_end) => return Err(at("the segment does not start where the last one ended".into())),
                    Some(_) => {}
                }
                previous_end = b;
                if loop_start.is_some_and(|start| close(b, start)) {
                    loop_start = None;
                }
                "PERIMETER_SEGMENT"
            }
            (Some("STACKUP"), "SIGNAL") => {
                for key in ["T", "P", "C"] {
                    number(&f, key).map_err(at)?;
                }
                "SIGNAL"
            }
            (Some("STACKUP"), "DIELECTRIC") => {
                for key in ["T", "C"] {
                    number(&f, key).map_err(at)?;
                }
                "DIELECTRIC"
            }
            (Some("DEVICES"), "?") => {
                references.insert(f.get("REF").cloned().unwrap_or_default());
                "DEVICE"
            }
            (Some("PADSTACK"), _) if body.starts_with('"') => {
                let parts: Vec<&str> = body.rsplitn(6, ", ").collect();
                if parts.len() != 6 || parts[0] != "M" {
                    return Err(at("a pad shape needs a layer, a shape, two sizes, an angle and M".into()));
                }
                let shape: i32 = parts[4].parse().map_err(|_| at("the shape is not a number".into()))?;
                if !(0..=2).contains(&shape) {
                    return Err(at(format!("shape {shape}")));
                }
                for value in &parts[1..4] {
                    value.parse::<f64>().map_err(|_| at(format!("{value} is not a number")))?;
                }
                let layer = parts[5].trim_matches('"');
                if layer != "MDEF" && !expected.copper_names.contains(layer) {
                    return Err(at(format!("{layer} is not a copper layer of the board")));
                }
                "PAD_SHAPE"
            }
            (Some("NET"), "PIN") => {
                point(&f, "X", "Y").map_err(at)?;
                pins.push((f.get("R").cloned().unwrap_or_default(), number(&f, "P").map_err(at)? as usize));
                "PIN"
            }
            (Some("NET"), "VIA") => {
                point(&f, "X", "Y").map_err(at)?;
                pins.push((String::new(), number(&f, "P").map_err(at)? as usize));
                "VIA"
            }
            (Some("NET"), "SEG" | "ARC") => {
                let ends = [point(&f, "X1", "Y1").map_err(at)?, point(&f, "X2", "Y2").map_err(at)?];
                number(&f, "W").map_err(at)?;
                copper_layer(&f, expected).map_err(at)?;
                if keyword == "SEG" {
                    "SEG"
                } else {
                    let c = point(&f, "XC", "YC").map_err(at)?;
                    let r = number(&f, "R").map_err(at)?;
                    let [near, far] = ends.map(|p| (((p.0 - c.0).powi(2) + (p.1 - c.1).powi(2)).sqrt() - r).abs());
                    let (near, far) = (near.min(far), near.max(far));
                    let clamped = (r - f64::from(i32::MAX) / 2.0 / 25.4e6).abs() <= PRINT_TOLERANCE_IN;
                    if !clamped && (near > PRINT_TOLERANCE_IN || far > ARC_END_TOLERANCE_IN) {
                        return Err(at(format!("the ends lie {near} and {far} off the radius {r}")));
                    }
                    "ARC"
                }
            }
            (Some("POLYGON" | "POLYVOID"), "LINE") => {
                polygon.push(point(&f, "X", "Y").map_err(at)?);
                "LINE"
            }
            _ => return Err(at(format!("record {keyword} in block {block:?}"))),
        };
        *counts.entry(kind).or_default() += 1;
    }
    match block.as_deref() {
        None => {}
        Some("BOARD") if malformed => {}
        Some(open) => return Err(format!("block {open} is not closed at the end")),
    }
    if counts.get("SIGNAL").copied().unwrap_or(0) != expected.signals {
        return Err(format!("{:?} signal layers in the stackup, the board has {}", counts.get("SIGNAL"), expected.signals));
    }
    for (kind, want) in &expected.counts {
        let got = counts.get(kind).copied().unwrap_or(0);
        if got != *want {
            return Err(format!("{got} {kind} records, the board has {want}"));
        }
    }
    for (reference, stack) in pins {
        if !pad_stacks.contains(&stack) {
            return Err(format!("pin {reference} uses pad stack {stack}, which the file does not hold"));
        }
        if !reference.is_empty() && !reference.match_indices('.').any(|(i, _)| references.contains(&reference[..i])) {
            return Err(format!("pin {reference} belongs to no device"));
        }
    }
    Ok(counts)
}

pub fn check(filter: Option<&str>) -> ExitCode {
    let (mut boards, mut skipped, mut malformed_outlines) = (0, 0, 0);
    let mut totals = Counts::new();
    let mut failures = Vec::new();
    for path in crate::corpus(&["kicad_pcb"]) {
        let name = path.to_string_lossy().replace('\\', "/");
        if filter.is_some_and(|f| !name.contains(f)) {
            continue;
        }
        let Some(board) = fs::read_to_string(&path).ok().and_then(|text| kelvin_engine::pcb::parse_board(&text).ok()) else {
            skipped += 1;
            continue;
        };
        boards += 1;
        let Ok((hyp, errors)) = catch_unwind(AssertUnwindSafe(|| write_hyperlynx(&board, &name))) else {
            failures.push(format!("{name}: the exporter panicked"));
            continue;
        };
        let malformed = !errors.is_empty();
        malformed_outlines += usize::from(malformed);
        match check_file(&hyp, &expected(&board), malformed) {
            Ok(counts) => counts.into_iter().for_each(|(kind, n)| *totals.entry(kind).or_default() += n),
            Err(error) => failures.push(format!("{name}: {error}")),
        }
    }
    println!("boards: {boards} exported, {skipped} not parsed, {malformed_outlines} with a malformed outline (KiCad logs it and writes the file)");
    println!("records: {}", totals.iter().map(|(k, v)| format!("{k} {v}")).collect::<Vec<_>>().join(", "));
    for failure in &failures {
        println!("FAIL {failure}");
    }
    println!("failed: {}", failures.len());
    if failures.is_empty() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
