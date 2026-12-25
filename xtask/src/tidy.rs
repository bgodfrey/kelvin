use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use std::{env, fs, thread};

use kelvin_engine::core::design::DocId;
use kelvin_engine::core::{Call, Engine, crowded_texts};
use kelvin_engine::sch::bounding_box::symbol_body_bbox;
use kelvin_engine::sch::screen::SchItem;
use kelvin_engine::sexpr;
use serde_json::{Value, json};

use crate::{corpus, fs_util, oracle_run};

type Nets = BTreeMap<BTreeSet<(String, String)>, String>;
type Faults = BTreeMap<String, usize>;

fn work() -> PathBuf {
    env::temp_dir().join(format!("kelvin-tidy-{}", std::process::id()))
}

fn kicad(args: &[&str], out: &Path, sheet: &Path) -> Result<String, String> {
    let mut command = crate::kicad_cli::command();
    command.args(args).arg("--output").arg(out).arg(sheet).stdout(Stdio::null()).stderr(Stdio::null());
    oracle_run::run_oracle(&mut command, Duration::from_secs(300), &[0])?;
    fs::read_to_string(out).map_err(|error| format!("{}: {error}", out.display()))
}

fn upgrade(sheet: &Path) -> Result<(), String> {
    let mut command = crate::kicad_cli::command();
    command.args(["sch", "upgrade", "--force"]).arg(sheet).stdout(Stdio::null()).stderr(Stdio::null());
    oracle_run::run_oracle(&mut command, Duration::from_secs(300), &[0]).map(|_| ())
}

fn netlist(sheet: &Path) -> Result<Nets, String> {
    let text = kicad(&["sch", "export", "netlist"], &sheet.with_extension("net"), sheet)?;
    let root = sexpr::parse(&text).map_err(|error| format!("netlist: {error:?}"))?;
    let word = |list: &sexpr::List, name: &str| list.child(name).and_then(|child| child.atom(0)).map(|atom| atom.text().into_owned()).unwrap_or_default();
    let nets = root.child("nets").ok_or("the netlist has no nets")?;
    Ok(nets
        .children()
        .map(|net| (net.children().filter(|child| child.name() == "node").map(|node| (word(node, "ref"), word(node, "pin"))).collect::<BTreeSet<_>>(), word(net, "name")))
        .filter(|(pins, _)| !pins.is_empty())
        .collect())
}

fn erc(sheet: &Path) -> Result<Faults, String> {
    let text = kicad(&["sch", "erc", "--format", "json", "--severity-all"], &sheet.with_extension("erc.json"), sheet)?;
    let report: Value = serde_json::from_str(&text).map_err(|error| format!("erc: {error}"))?;
    let mut faults = Faults::new();
    for violation in report["sheets"].as_array().into_iter().flatten().flat_map(|sheet| sheet["violations"].as_array().into_iter().flatten()) {
        let kind = violation["type"].as_str().unwrap_or("unknown").to_owned();
        *faults.entry(kind).or_default() += 1;
    }
    Ok(faults)
}

fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let next = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_tree(&entry.path(), &next)?;
        } else {
            fs::copy(entry.path(), next)?;
        }
    }
    Ok(())
}

fn lasting_faults(before: &Path, after: &Path, mut low: Faults, mut high: Faults) -> Option<String> {
    for _ in 0..8 {
        new_faults(&high, &low)?;
        for (kind, count) in erc(before).ok()? {
            let held = high.entry(kind).or_default();
            *held = count.max(*held);
        }
        let now = erc(after).ok()?;
        for (kind, count) in &mut low {
            *count = now.get(kind).copied().unwrap_or(0).min(*count);
        }
    }
    new_faults(&high, &low)
}

fn net_change(before: &Nets, after: &Nets) -> Option<String> {
    let shown = |pins: &BTreeSet<(String, String)>| pins.iter().take(4).map(|(part, pin)| format!("{part}.{pin}")).collect::<Vec<_>>().join(" ");
    for (pins, name) in before {
        match after.get(pins) {
            None => return Some(format!("the pins of {name} ({}) are not one net any more", shown(pins))),
            Some(now) if now != name => return Some(format!("{name} is named {now}")),
            Some(_) => {}
        }
    }
    after.iter().find(|(pins, _)| !before.contains_key(*pins)).map(|(pins, name)| format!("a new net {name} ({})", shown(pins)))
}

fn new_faults(before: &Faults, after: &Faults) -> Option<String> {
    let more: Vec<String> = after.iter().filter(|(kind, _)| *kind != "lib_symbol_issues" && *kind != "footprint_link_issues").filter_map(|(kind, &count)| {
        let had = before.get(kind).copied().unwrap_or(0);
        (count > had).then(|| format!("{kind} {had} -> {count}"))
    }).collect();
    (!more.is_empty()).then(|| more.join(", "))
}

fn overlap(engine: &Engine, doc: DocId) -> Option<String> {
    let design = engine.design();
    let screen = design.screen(doc);
    let boxes: Vec<(String, i64, i64, i64, i64)> = screen
        .items
        .iter()
        .filter_map(|item| {
            let SchItem::Symbol(symbol) = item else { return None };
            let lib = screen.lib_symbols.get(&symbol.sch_symbol_library_name())?;
            if symbol.prefix.starts_with('#') {
                return None;
            }
            let body = symbol_body_bbox(symbol, Some(lib), false, design.drawing.max_error);
            let (a, b) = (body.origin(), body.end());
            (body.width() != 0 && body.height() != 0).then(|| (format!("{} at {},{}", symbol.prefix, symbol.position.x, symbol.position.y), i64::from(a.x.min(b.x)), i64::from(a.y.min(b.y)), i64::from(a.x.max(b.x)), i64::from(a.y.max(b.y))))
        })
        .collect();
    boxes.iter().enumerate().find_map(|(index, one)| boxes[index + 1..].iter().find(|other| one.1 < other.3 && other.1 < one.3 && one.2 < other.4 && other.2 < one.4).map(|other| format!("{} over {}", one.0, other.0)))
}

#[derive(Default)]
struct Tally {
    drawn: AtomicUsize,
    arranged: AtomicUsize,
    partly: Mutex<Vec<String>>,
    text_before: AtomicUsize,
    text_after: AtomicUsize,
    unreadable: AtomicUsize,
    refused: Mutex<Vec<String>>,
    failed: Mutex<Vec<String>>,
    slowest: Mutex<(Duration, String)>,
}

fn nested_sheets(from: &Path, to: &Path, sheet: &Path) {
    let Ok(text) = fs::read_to_string(from.join(sheet)) else { return };
    for part in text.split("(property \"Sheetfile\" \"").skip(1) {
        let Some((name, _)) = part.split_once('"') else { continue };
        let relative = sheet.parent().unwrap_or(Path::new("")).join(name);
        if relative.components().any(|one| !matches!(one, Component::Normal(_))) || !from.join(&relative).is_file() {
            continue;
        }
        let copy = to.join(&relative);
        if !copy.exists() && copy.parent().is_some_and(|parent| fs::create_dir_all(parent).is_ok()) && fs_util::copy_writable(&from.join(&relative), &copy).is_ok() {
            nested_sheets(from, to, &relative);
        }
    }
}

fn corpus_case(source: &Path, dir: &Path, tally: &Tally) {
    let name = fs_util::corpus_name(source);
    let sheet = match crate::design_blocks::copy_project(source, dir) {
        Ok(sheet) => sheet,
        Err(error) => return tally.failed.lock().expect("no worker panics").push(format!("{name}: {error}")),
    };
    if let (Some(folder), Some(file)) = (source.parent(), source.file_name()) {
        nested_sheets(folder, dir, Path::new(file));
    }
    if upgrade(&sheet).is_err() {
        tally.unreadable.fetch_add(1, Ordering::Relaxed);
        return;
    }
    let kept = dir.with_extension("before");
    let _ = fs::remove_dir_all(&kept);
    let (Ok(()), Some(file)) = (copy_tree(dir, &kept), sheet.file_name()) else {
        tally.unreadable.fetch_add(1, Ordering::Relaxed);
        return;
    };
    let (Ok(nets), Ok(faults), Ok(mut engine)) = (netlist(&sheet), erc(&sheet), Engine::open(&sheet.with_extension("kicad_pro"))) else {
        tally.unreadable.fetch_add(1, Ordering::Relaxed);
        return;
    };
    let docs: Vec<DocId> = engine.design().documents().into_iter().filter(|doc| matches!(doc, DocId::Screen(_))).collect();
    let mut drawn = Vec::new();
    for doc in docs {
        let held = crowded_texts(engine.design(), doc).len();
        let document = engine.design().name(doc);
        let start = Instant::now();
        let applied = engine.apply_batch(&[Call { command: "schematic.tidy".into(), args: json!({ "document": document }) }]);
        let took = start.elapsed();
        let mut slowest = tally.slowest.lock().expect("no worker panics");
        if took > slowest.0 {
            *slowest = (took, format!("{name} {document}"));
        }
        drop(slowest);
        match applied {
            Ok(done) => {
                drawn.push(doc);
                match done.output.first().filter(|report| report["kept_as_drawn"].as_array().is_some_and(|list| !list.is_empty())) {
                    Some(report) => tally.partly.lock().expect("no worker panics").push(format!("{name} {document}: {}", report["because"].as_str().unwrap_or_default())),
                    None => {
                        tally.arranged.fetch_add(1, Ordering::Relaxed);
                    }
                }
                tally.text_before.fetch_add(held, Ordering::Relaxed);
                tally.text_after.fetch_add(crowded_texts(engine.design(), doc).len(), Ordering::Relaxed);
            }
            Err(error) => tally.refused.lock().expect("no worker panics").push(format!("{name} {document}: {error}")),
        }
    }
    if engine.save().is_err() {
        tally.unreadable.fetch_add(1, Ordering::Relaxed);
        return;
    }
    let fault = match (netlist(&sheet), erc(&sheet)) {
        (Ok(after), Ok(now)) => net_change(&nets, &after).or_else(|| lasting_faults(&kept.join(file), &sheet, now, faults)).or_else(|| drawn.iter().find_map(|&doc| overlap(&engine, doc))),
        (Err(error), _) | (_, Err(error)) => Some(error),
    };
    match fault {
        Some(fault) => tally.failed.lock().expect("no worker panics").push(format!("{name}: {fault}")),
        None => {
            tally.drawn.fetch_add(1, Ordering::Relaxed);
        }
    }
}

fn built_case(kelvin: &Path, name: &str, spec: &Value, dir: &Path, pictures: Option<&Path>) -> Result<(Duration, Vec<String>), String> {
    fs::create_dir_all(dir).map_err(|error| error.to_string())?;
    let sheet = dir.join(format!("{name}.kicad_sch"));
    let project = sheet.with_extension("kicad_pro");
    fs::write(&project, "{\"meta\":{\"version\":3}}\n").map_err(|error| error.to_string())?;
    let seed = crate::core::hash(name) & 0xffff_ffff;
    fs::write(&sheet, format!("(kicad_sch (version 20250114) (generator \"eeschema\") (generator_version \"9.0\") (uuid \"{seed:08x}-0000-4000-8000-000000000000\") (paper \"A4\") (lib_symbols) (sheet_instances (path \"/\" (page \"1\"))) (embedded_fonts no))\n")).map_err(|error| error.to_string())?;
    let start = Instant::now();
    let outcome = Command::new(kelvin)
        .arg("do")
        .arg(&project)
        .arg(format!("return kelvin.build({spec})"))
        .args(["--save", "--level", "all"])
        .output()
        .map_err(|error| format!("{}: {error}", kelvin.display()))?;
    let took = start.elapsed();
    let said = String::from_utf8_lossy(&outcome.stdout);
    if !outcome.status.success() {
        return Err(format!("build failed: {said}{}", String::from_utf8_lossy(&outcome.stderr)));
    }
    if let Some(line) = said.lines().find(|line| line.contains("stay in rows")) {
        return Err(line.trim().to_owned());
    }
    if let Some(folder) = pictures {
        let mut command = crate::kicad_cli::command();
        command.args(["sch", "export", "svg", "--exclude-drawing-sheet", "--output"]).arg(folder).arg(&sheet).stdout(Stdio::null()).stderr(Stdio::null());
        oracle_run::run_oracle(&mut command, Duration::from_secs(300), &[0])?;
    }
    let nets = netlist(&sheet)?;
    for (net, pins) in spec["nets"].as_object().into_iter().flatten() {
        let wanted: BTreeSet<(String, String)> = pins.as_array().into_iter().flatten().filter_map(|pin| pin.as_str()?.split_once('.').map(|(part, number)| (part.to_owned(), number.to_owned()))).collect();
        let Some((held, now)) = nets.iter().find(|(held, _)| wanted.iter().any(|pin| held.contains(pin))) else { return Err(format!("net {net} is gone")) };
        if !wanted.is_subset(held) || nets.keys().filter(|other| wanted.iter().any(|pin| other.contains(pin))).count() != 1 {
            return Err(format!("net {net} holds other pins than the spec gives"));
        }
        let rail = now.trim_start_matches('/');
        if rail != net {
            return Err(format!("net {net} is named {now}"));
        }
    }
    if let Some((kind, count)) = erc(&sheet)?.into_iter().find(|(kind, _)| kind == "pin_not_connected" || kind == "label_dangling" || kind == "multiple_net_names" || kind == "unconnected_wire_endpoint") {
        return Err(format!("ERC: {count} {kind}"));
    }
    let engine = Engine::open(&project).map_err(|error| error.to_string())?;
    let docs: Vec<DocId> = engine.design().documents().into_iter().filter(|doc| matches!(doc, DocId::Screen(_))).collect();
    if let Some(fault) = docs.iter().find_map(|&doc| overlap(&engine, doc)) {
        return Err(fault);
    }
    Ok((took, docs.iter().flat_map(|&doc| crowded_texts(engine.design(), doc)).collect()))
}

fn kelvin_binary() -> Result<PathBuf, String> {
    let path = env::current_exe().map_err(|error| error.to_string())?.with_file_name(format!("kelvin{}", env::consts::EXE_SUFFIX));
    let folder = path.parent().and_then(Path::file_name).and_then(|name| name.to_str()).ok_or("the gate has no build folder")?;
    let profile = if folder == "debug" { "dev" } else { folder };
    let status = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
        .args(["build", "--quiet", "--package", "kelvin-cli", "--bin", "kelvin", "--profile", profile])
        .status()
        .map_err(|error| error.to_string())?;
    if status.success() { Ok(path) } else { Err("it does not build".to_owned()) }
}

pub(crate) fn gate(args: &[&str]) -> ExitCode {
    let (pictures, filter) = match args {
        ["--pictures", folder, rest @ ..] => (Some(PathBuf::from(folder)), rest.first().copied()),
        rest => (None, rest.first().copied()),
    };
    let circuits: BTreeMap<String, Value> = match serde_json::from_str(include_str!("../tidy/circuits.json")) {
        Ok(circuits) => circuits,
        Err(error) => {
            println!("FAIL circuits.json: {error}");
            return ExitCode::FAILURE;
        }
    };
    let kelvin = match kelvin_binary() {
        Ok(path) => path,
        Err(error) => {
            println!("FAIL kelvin: {error}");
            return ExitCode::FAILURE;
        }
    };
    let (mut built, mut broken, mut slow, mut crowded) = (0, 0, Duration::ZERO, 0);
    let only_built = filter == Some("built");
    for (name, spec) in circuits.iter().filter(|(name, _)| only_built || filter.is_none_or(|filter| name.contains(filter))) {
        match built_case(&kelvin, name, spec, &work().join(name), pictures.as_deref()) {
            Ok((took, texts)) => {
                println!("texts {name}: {} overlapping", texts.len());
                for text in &texts {
                    println!("  {text}");
                }
                crowded += texts.len();
                built += 1;
                slow = slow.max(took);
            }
            Err(error) => {
                broken += 1;
                println!("FAIL {name}: {error}");
            }
        }
    }
    let tally = Tally::default();
    let pending = Mutex::new(corpus(&["kicad_sch"]).into_iter().filter(|path| filter.is_none_or(|filter| path.to_string_lossy().contains(filter))).collect::<Vec<_>>());
    thread::scope(|scope| {
        for worker in 0..8 {
            let (pending, tally) = (&pending, &tally);
            scope.spawn(move || {
                loop {
                    let Some(source) = pending.lock().expect("no worker panics").pop() else { return };
                    corpus_case(&source, &work().join(format!("corpus-{worker}")), tally);
                }
            });
        }
    });
    let _ = fs::remove_dir_all(work());
    let refused = tally.refused.into_inner().expect("no worker panics");
    let failed = tally.failed.into_inner().expect("no worker panics");
    let partly = tally.partly.into_inner().expect("no worker panics");
    for line in &partly {
        println!("PARTLY {line}");
    }
    for line in &refused {
        println!("REFUSED {line}");
    }
    for line in &failed {
        println!("FAIL {line}");
    }
    let (took, sheet) = tally.slowest.into_inner().expect("no worker panics");
    println!("built circuits: {built} good, {broken} failed, slowest build {:.1} s, {crowded} overlapping texts", slow.as_secs_f64());
    println!("corpus texts overlapping on arranged sheets: {} before, {} after", tally.text_before.load(Ordering::Relaxed), tally.text_after.load(Ordering::Relaxed));
    println!("corpus sheets: {} arranged, {} partly kept, {} unchanged", tally.arranged.load(Ordering::Relaxed), partly.len(), refused.len());
    println!("corpus schematics: {} good, {} failed, {} unreadable, slowest sheet {:.1} s ({sheet})", tally.drawn.load(Ordering::Relaxed), failed.len(), tally.unreadable.load(Ordering::Relaxed), took.as_secs_f64());
    if broken == 0 && crowded == 0 && failed.is_empty() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
