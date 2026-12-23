use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{ExitCode, Stdio};
use std::time::{Duration, Instant};

use kelvin_engine::core::{Call, DocId, Engine};
use kelvin_engine::sch::screen::SchItem;
use kelvin_engine::sexpr::{self, List, Node};
use kelvin_engine::{pcb, sch};
use serde_json::{Value, json};

use crate::kicad11;

const BOARD_10: &str = "(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user)))\n";

#[derive(Default)]
struct Totals {
    files: usize,
    applied: usize,
    refused: BTreeMap<String, usize>,
    loaded: usize,
    compared: usize,
    as_kicad_10: BTreeMap<String, usize>,
    faults: Vec<String>,
}

struct Seed(u64);

struct Change {
    fault: String,
    lost: Vec<String>,
    excusable: bool,
}

fn change(fault: String) -> Change {
    Change { fault, lost: Vec::new(), excusable: true }
}

impl Seed {
    fn of(text: &str) -> Seed {
        Seed(text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)))
    }

    fn below(&mut self, bound: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (self.0 >> 33) as usize % bound.max(1)
    }

    fn pick<T: Clone>(&mut self, from: &[T]) -> Option<T> {
        (!from.is_empty()).then(|| from[self.below(from.len())].clone())
    }
}

struct Op {
    call: Call,
    touched: Vec<String>,
    frame: Option<Frame>,
}

#[derive(Clone, Copy, PartialEq)]
enum Frame {
    Kept,
    Mirrored,
}

fn op(command: &str, args: Value, touched: Vec<String>) -> Op {
    Op { call: Call { command: command.to_owned(), args }, touched, frame: None }
}

pub fn run(filter: Option<&str>) -> ExitCode {
    let root = PathBuf::from(env::var("KELVIN_REF").expect("KELVIN_REF is set in .cargo/config.toml")).join("kicad11");
    let scratch = env::temp_dir().join("kicad11-edit");
    let _ = fs::remove_dir_all(&scratch);
    let cli = kicad_11_version();
    println!("KiCad 11 check: {}", cli.as_deref().unwrap_or("skipped, KICAD_CLI is not KiCad 11"));
    let mut totals: BTreeMap<&str, Totals> = BTreeMap::new();
    let mut sources = Vec::new();
    for path in kicad11::files(&root) {
        let Some(kind) = kicad11::newer(&path) else { continue };
        if kind != "kicad_sym" && !fs::read_to_string(&path).is_ok_and(|text| text.contains("(invalid_content")) {
            let shown = path.strip_prefix(&root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
            sources.push((kind, path, shown, false));
        }
    }
    if cli.is_some() {
        let demos = root.with_file_name("kicad").join("demos");
        let boards = kicad11::files(&root.with_file_name("kicad")).into_iter().filter(|path| path.starts_with(&demos) && path.extension().is_some_and(|e| e == "kicad_pcb"));
        sources.extend(boards.map(|path| {
            let shown = format!("upgraded {}", path.strip_prefix(&demos).unwrap_or(&path).to_string_lossy().replace('\\', "/"));
            ("kicad_pcb", path, shown, true)
        }));
    }
    for (number, (kind, path, shown, upgrade)) in sources.into_iter().enumerate() {
        if filter.is_some_and(|f| !shown.contains(f)) {
            continue;
        }
        let dir = scratch.join(number.to_string());
        let entry = totals.entry(if upgrade { "kicad_pcb upgraded from KiCad 10" } else { kind }).or_default();
        entry.files += 1;
        let before = entry.faults.len();
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let path = if upgrade { upgraded(&path, &dir.join("upgraded"))? } else { path.clone() };
            one(kind, &path, &shown, &dir, cli.is_some(), entry)
        }));
        match outcome {
            Ok(Ok(())) => {}
            Ok(Err(error)) => entry.faults.push(error),
            Err(_) => entry.faults.push("panicked".to_owned()),
        }
        for fault in &mut entry.faults[before..] {
            *fault = format!("{shown}: {fault}");
            println!("FAULT {fault}");
        }
        if entry.faults.len() == before {
            let _ = fs::remove_dir_all(&dir);
        }
    }
    let mut failed = totals.is_empty();
    for (kind, t) in &totals {
        println!("{kind}: {} files, {} commands applied, {} loaded by KiCad 11, {} compared by KiCad 11 checks, {} faults", t.files, t.applied, t.loaded, t.compared, t.faults.len());
        for (change, count) in &t.as_kicad_10 {
            println!("  {count} {change}: the same in the KiCad 10 view");
        }
        for (reason, count) in &t.refused {
            println!("  refused {count}: {reason}");
        }
        failed |= !t.faults.is_empty();
    }
    if failed { ExitCode::FAILURE } else { ExitCode::SUCCESS }
}

fn upgraded(path: &Path, dir: &Path) -> Result<PathBuf, String> {
    let stem = path.file_stem().expect("a KiCad file has a name").to_string_lossy().into_owned();
    let (_, copy) = prepare("kicad_pcb", path, &stem, dir)?;
    if !kicad(&["pcb", "upgrade", "--force"], &copy)? {
        return Err("KiCad 11 does not upgrade the KiCad 10 board".to_owned());
    }
    Ok(copy)
}

fn one(kind: &str, path: &Path, shown: &str, dir: &Path, cli: bool, totals: &mut Totals) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let stem = path.file_stem().expect("a KiCad file has a name").to_string_lossy().into_owned();
    let (open, edited) = prepare(kind, path, &stem, dir)?;
    let original = read(&edited)?;
    let started = parsed_view(kind, first_list(&original))?;
    let mut engine = Engine::open(&open).map_err(|e| format!("open: {e}"))?;
    let mut seed = Seed::of(shown);
    let document = (kind == "kicad_mod").then(|| format!("t:{stem}"));
    if let Some(name) = &document {
        engine.apply_batch(&[Call { command: "footprint.edit".to_owned(), args: json!({ "footprint": name }) }]).map_err(|e| format!("footprint.edit: {e:?}"))?;
    }
    let opened = engine.undo_depth();
    let mut ops = match kind {
        "kicad_pcb" => board_ops(&engine, &mut seed),
        "kicad_sch" => sheet_ops(&engine, &mut seed),
        _ => footprint_ops(&engine, document.as_deref().expect("a footprint document"), &mut seed),
    };
    for at in (1..ops.len()).rev() {
        ops.swap(at, seed.below(at + 1));
    }
    ops.sort_by_key(|op| op.frame.is_none());
    let mut applied = Vec::new();
    for op in ops {
        match engine.apply_batch(std::slice::from_ref(&op.call)) {
            Ok(_) => applied.push(op),
            Err(error) => {
                let mut reason = format!("{}: {:?}", op.call.command, error.error);
                reason.truncate(110);
                *totals.refused.entry(reason).or_default() += 1;
            }
        }
    }
    totals.applied += applied.len();
    let undone = applied.len() / 2;
    for _ in 0..undone {
        engine.undo().ok_or("undo stopped early")?;
    }
    applied.truncate(applied.len() - undone);
    let labels: Vec<&str> = applied.iter().map(|op| op.call.command.as_str()).collect();
    let did = labels.join(", ");
    save(&mut engine, kind)?;
    let saved = read(&edited)?;
    if saved.contains('\r') {
        totals.faults.push(format!("saved with doubled carriage returns [{did}]"));
    }
    let held = view(kind, &engine).ok_or("the edited document is gone")?;
    let held = parsed_view(kind, &held).map_err(|e| format!("Kelvin's own view does not parse: {e}"))?;
    let touched: BTreeSet<&str> = applied.iter().flat_map(|op| op.touched.iter().map(String::as_str)).collect();
    let framed: BTreeMap<&str, Frame> = applied.iter().filter_map(|op| Some((op.touched.first()?.as_str(), op.frame?))).collect();
    let expected = compare(kind, &started, &held, &touched, &framed)?;
    let (faults, same) = new_in_11(compare(kind, &original, &saved, &touched, &framed)?, &expected);
    totals.faults.extend(faults.into_iter().map(|fault| format!("{fault} [{did}]")));
    for what in same {
        *totals.as_kicad_10.entry(what).or_default() += 1;
    }
    for fault in reread(kind, &held, first_list(&saved))? {
        totals.faults.push(format!("{fault} [{did}]"));
    }
    if cli {
        kicad_checks(kind, path, &stem, dir, [&original, &saved, &started, &held], totals).map_err(|e| format!("{e} [{did}]"))?;
    }
    while engine.undo_depth() > opened {
        engine.undo().ok_or("undo stopped early")?;
    }
    save(&mut engine, kind)?;
    let back = read(&edited)?;
    if back != original {
        let undone = parsed_view(kind, &view(kind, &engine).ok_or("the edited document is gone")?)?;
        let (none, unframed) = (BTreeSet::new(), BTreeMap::new());
        let expected = compare(kind, &started, &undone, &none, &unframed)?;
        let (lost, _) = new_in_11(compare(kind, &original, &back, &none, &unframed)?, &expected);
        if lost.is_empty() {
            *totals.as_kicad_10.entry("undo of everything saves what Kelvin writes differently from the file".to_owned()).or_default() += 1;
        } else {
            totals.faults.push(format!("undo of everything does not save the original: {}; {} [{did}]", first_difference(&original, &back), lost[0]));
        }
    }
    Ok(())
}

fn save(engine: &mut Engine, kind: &str) -> Result<(), String> {
    if kind == "kicad_mod" {
        engine.save_footprint(DocId::Footprint(0)).map(drop)
    } else {
        engine.save().map(drop)
    }
    .map_err(|e| format!("save: {e}"))
}

fn read(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map(|text| text.replace("\r\n", "\n")).map_err(|e| format!("{}: {e}", path.display()))
}

fn first_list(text: &str) -> &str {
    match sexpr::parse(text) {
        Err(_) => text.find("\n)\n").map_or(text, |at| &text[..at + 3]),
        Ok(_) => text,
    }
}

fn first_difference(a: &str, b: &str) -> String {
    let line = a.lines().zip(b.lines()).position(|(x, y)| x != y).unwrap_or_else(|| a.lines().count().min(b.lines().count()));
    format!("line {}: {:?} became {:?}", line + 1, a.lines().nth(line).unwrap_or(""), b.lines().nth(line).unwrap_or(""))
}

fn prepare(kind: &str, path: &Path, stem: &str, dir: &Path) -> Result<(PathBuf, PathBuf), String> {
    let copy = |from: &Path, to: PathBuf| -> Result<(), String> {
        fs::create_dir_all(to.parent().expect("a file has a folder")).and_then(|()| fs::copy(from, &to).map(drop)).map_err(|e| format!("copy {}: {e}", from.display()))
    };
    let name = path.file_name().expect("a KiCad file has a name");
    if kind == "kicad_mod" {
        copy(path, dir.join("t.pretty").join(name))?;
        let table = "(fp_lib_table (version 7) (lib (name \"t\") (type \"KiCad\") (uri \"${KIPRJMOD}/t.pretty\") (options \"\") (descr \"\")))\n";
        for (file, text) in [("fp-lib-table", table), ("b.kicad_pro", "{}"), ("b.kicad_pcb", BOARD_10)] {
            fs::write(dir.join(file), text).map_err(|e| e.to_string())?;
        }
        return Ok((dir.join("b.kicad_pcb"), dir.join("t.pretty").join(name)));
    }
    for extension in ["kicad_pro", "kicad_dru", "kicad_prl"] {
        let sibling = path.with_extension(extension);
        if sibling.is_file() {
            copy(&sibling, dir.join(format!("{stem}.{extension}")))?;
        }
    }
    copy(path, dir.join(name))?;
    if kind == "kicad_sch" {
        let source = path.parent().expect("a file has a folder");
        let mut pending = vec![PathBuf::from(name)];
        let mut seen = BTreeSet::new();
        while let Some(sheet) = pending.pop() {
            let text = fs::read_to_string(source.join(&sheet)).unwrap_or_default();
            for part in text.split("\"Sheetfile\" \"").skip(1).chain(text.split("\"Sheet file\" \"").skip(1)) {
                let child = sheet.parent().unwrap_or(Path::new("")).join(part.split('"').next().unwrap_or_default());
                if source.join(&child).is_file() && !child.is_absolute() && !child.to_string_lossy().contains("..") && seen.insert(child.clone()) {
                    copy(&source.join(&child), dir.join(&child))?;
                    pending.push(child);
                }
            }
        }
    }
    Ok((dir.join(name), dir.join(name)))
}

fn board_ops(engine: &Engine, seed: &mut Seed) -> Vec<Op> {
    let Some((_, board)) = &engine.design().board else { return Vec::new() };
    let mut free: Vec<usize> = (0..board.footprints.len()).filter(|&i| !board.footprints[i].locked).collect();
    let mut take = |seed: &mut Seed, prefer: &dyn Fn(usize) -> bool| {
        let preferred: Vec<usize> = free.iter().copied().filter(|&i| prefer(i)).collect();
        let chosen = seed.pick(&preferred).or_else(|| seed.pick(&free))?;
        free.retain(|&i| i != chosen);
        Some(board.footprints[chosen].uuid.to_string())
    };
    let has_frame = |i: usize| !board.footprints[i].zones.is_empty() || !board.footprints[i].points.is_empty();
    let framed_ids: BTreeSet<String> = (0..board.footprints.len()).filter(|&i| has_frame(i)).map(|i| board.footprints[i].uuid.to_string()).collect();
    let any = |_: usize| true;
    let mut ops = Vec::new();
    if let Some(id) = take(seed, &has_frame) {
        let args = json!({ "ids": [id], "direction": if seed.below(2) == 0 { "left_right" } else { "top_bottom" } });
        ops.push(Op { frame: Some(Frame::Mirrored), ..op("board_item.flip", args, vec![id]) });
    }
    if let Some(id) = take(seed, &has_frame) {
        ops.push(Op { frame: Some(Frame::Kept), ..op("board_item.rotate", json!({ "ids": [id], "angle": 37.5 }), vec![id]) });
    }
    if let Some(id) = take(seed, &has_frame) {
        ops.push(Op { frame: Some(Frame::Kept), ..op("board_item.move_exact", json!({ "ids": [id], "dx": 1_270_000, "dy": -635_000 }), vec![id]) });
    }
    if let Some(id) = take(seed, &any) {
        ops.push(op("board_item.delete", json!({ "ids": [id] }), vec![id]));
    }
    if let Some(id) = take(seed, &any) {
        let found = engine.query("board.footprint_field_table", &json!({ "footprint": id }));
        let mut rows = found.ok().and_then(|reply| reply.get("fields").cloned()).unwrap_or_default();
        if let Some(row) = rows.as_array_mut().and_then(|rows| rows.get_mut(1)) {
            row["text"] = json!("KELVIN-VALUE");
        }
        ops.push(op("board.edit_footprint_fields", json!({ "footprint": id, "rows": rows }), vec![id]));
    }
    let far = 400_000_000 + 1_000_000 * seed.below(50) as i64;
    ops.push(op("board.add_track", json!({ "layer": "F.Cu", "start": [far, far], "end": [far + 5_000_000, far] }), Vec::new()));
    ops.push(op("board.add_via", json!({ "at": [far, far + 5_000_000], "allow_drc_violations": true }), Vec::new()));
    ops.push(op("board.add_text", json!({ "layer": "F.Cu", "at": [far, far + 10_000_000], "text": "KELVIN" }), Vec::new()));
    for op in &mut ops {
        op.frame = op.frame.filter(|_| op.touched.iter().any(|id| framed_ids.contains(id)));
    }
    ops
}

fn footprint_ops(engine: &Engine, document: &str, seed: &mut Seed) -> Vec<Op> {
    let Some(footprint) = engine.design().library_footprints.first().and_then(|entry| entry.footprint.as_ref()) else { return Vec::new() };
    let mut items: Vec<String> = footprint.pads.iter().map(|pad| pad.uuid.to_string()).collect();
    items.extend(footprint.drawings.iter().map(|drawing| drawing.uuid().to_string()));
    items.extend(footprint.zones.iter().map(|zone| zone.uuid.to_string()));
    items.extend(footprint.points.iter().map(|point| point.uuid.to_string()));
    let mut take = |seed: &mut Seed| {
        let chosen = seed.pick(&items)?;
        items.retain(|id| *id != chosen);
        Some(chosen)
    };
    let mut ops = Vec::new();
    if let Some(id) = take(seed) {
        ops.push(op("footprint_item.move", json!({ "ids": [id], "dx": 1_270_000, "dy": -635_000 }), vec![id]));
    }
    if let Some(id) = take(seed) {
        ops.push(op("footprint_item.rotate", json!({ "ids": [id], "angle": 37.5 }), vec![id]));
    }
    if let Some(id) = take(seed) {
        ops.push(op("footprint_item.delete", json!({ "ids": [id] }), vec![id]));
    }
    if let Some(id) = take(seed) {
        ops.push(op("footprint_item.flip", json!({ "ids": [id] }), vec![id]));
    }
    ops.push(op("board.add_text", json!({ "document": document, "layer": "F.SilkS", "at": [3_000_000, 3_000_000], "text": "KELVIN" }), Vec::new()));
    ops.push(op("footprint.set_properties", json!({ "document": document, "description": "KELVIN" }), vec!["descr".to_owned()]));
    ops
}

fn sheet_ops(engine: &Engine, seed: &mut Seed) -> Vec<Op> {
    let Some(schematic) = &engine.design().schematic else { return Vec::new() };
    let top = &schematic.screens[schematic.top_levels[0].screen];
    let document = top.file.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let screen = &top.screen;
    let mut symbols: Vec<(String, String)> = screen
        .items
        .iter()
        .filter_map(|item| match item {
            SchItem::Symbol(symbol) => Some((symbol.uuid.to_string(), symbol.instances.first().map(|i| i.reference.clone()).unwrap_or_default())),
            _ => None,
        })
        .collect();
    let mut take = |seed: &mut Seed| {
        let chosen = seed.pick(&symbols)?;
        symbols.retain(|symbol| *symbol != chosen);
        Some(chosen)
    };
    let mut ops = Vec::new();
    if let Some((id, _)) = take(seed) {
        ops.push(op("item.move", json!({ "ids": [id], "dx": 2_540_000, "dy": 1_270_000 }), vec![id]));
    }
    if let Some((id, reference)) = take(seed) {
        ops.push(op("symbol.set_fields", json!({ "edits": [{ "reference": reference, "field": "Value", "value": "KELVIN" }] }), vec![id]));
    }
    if let Some((id, _)) = take(seed) {
        ops.push(op("item.delete", json!({ "ids": [id] }), vec![id]));
    }
    let far = 508_000_000 + 2_540_000 * seed.below(20) as i64;
    ops.push(op("wire.add", json!({ "document": document, "points": [[far, far], [far + 12_700_000, far]] }), Vec::new()));
    ops.push(op("label.add", json!({ "document": document, "text": "KELVIN", "at": [far, far] }), Vec::new()));
    ops
}

fn flat(list: &List, out: &mut String) {
    out.push('(');
    for node in &list.items {
        match node {
            Node::Atom(atom) => {
                if atom.quoted {
                    out.push('"');
                }
                out.push_str(atom.raw);
            }
            Node::List(child) if matches!(child.name(), "filled_polygon" | "filled_areas_thickness") => continue,
            Node::List(child) => flat(child, out),
        }
        out.push(' ');
    }
    out.push(')');
}

fn text_of(list: &List) -> String {
    let mut out = String::new();
    flat(list, &mut out);
    out
}

fn uuid_of<'a>(list: &List<'a>) -> Option<&'a str> {
    list.child("uuid").and_then(|id| id.atom(0)).map(|atom| atom.raw)
}

fn key(list: &List) -> String {
    if list.child("attr").is_some_and(|attr| attr.child("teardrop").is_some()) {
        let outline: String = ["layer", "polygon"].iter().filter_map(|name| list.child(name)).map(text_of).collect();
        return format!("teardrop {outline}");
    }
    if let Some(id) = uuid_of(list) {
        return format!("{} {id}", list.name());
    }
    let first = list.atom(0).map_or("", |atom| atom.raw);
    format!("{} {first}", list.name())
}

fn items<'a, 's>(root: &'a List<'s>) -> BTreeMap<String, Vec<&'a List<'s>>> {
    let mut items: BTreeMap<String, Vec<&List>> = BTreeMap::new();
    for child in root.children() {
        items.entry(key(child)).or_default().push(child);
    }
    items
}

fn heads(list: &List, found: &mut BTreeMap<String, usize>) {
    for child in list.children().filter(|child| child.name() != "filled_polygon") {
        *found.entry(child.name().to_owned()).or_default() += 1;
        heads(child, found);
    }
}

fn uuids<'a>(list: &List<'a>, found: &mut BTreeMap<&'a str, usize>) {
    if list.name() == "uuid" {
        if let Some(atom) = list.atom(0) {
            *found.entry(atom.raw).or_default() += 1;
        }
    }
    list.children().for_each(|child| uuids(child, found));
}

fn numbers(list: &List, found: &mut Vec<f64>) {
    found.extend(list.items.iter().filter_map(Node::as_atom).filter_map(|atom| atom.f64()));
    list.children().for_each(|child| numbers(child, found));
}

fn frame(footprint: &List) -> Vec<f64> {
    let mut found = Vec::new();
    for child in footprint.children() {
        match child.name() {
            "zone" => child.children().filter(|list| list.name() == "polygon").for_each(|polygon| numbers(polygon, &mut found)),
            "point" => child.child("at").into_iter().for_each(|at| numbers(at, &mut found)),
            _ => {}
        }
    }
    found
}

fn lost_heads(old: &[&List], new: &[&List]) -> Vec<String> {
    let (mut had, mut has) = (BTreeMap::new(), BTreeMap::new());
    old.iter().for_each(|list| heads(list, &mut had));
    new.iter().for_each(|list| heads(list, &mut has));
    had.into_iter().filter(|(head, count)| has.get(head).copied().unwrap_or(0) < *count).map(|(head, _)| head).collect()
}

fn new_in_11(found: BTreeMap<String, Change>, expected: &BTreeMap<String, Change>) -> (Vec<String>, Vec<String>) {
    let (mut faults, mut same) = (Vec::new(), Vec::new());
    for (key, change) in found {
        if change.excusable && expected.get(&key).is_some_and(|other| change.lost.iter().all(|head| other.lost.contains(head))) {
            same.push(key.split(' ').take(1).chain(change.fault.split(' ').take(2)).collect::<Vec<_>>().join(" "));
        } else {
            faults.push(change.fault);
        }
    }
    (faults, same)
}

fn compare(kind: &str, original: &str, saved: &str, touched: &BTreeSet<&str>, framed: &BTreeMap<&str, Frame>) -> Result<BTreeMap<String, Change>, String> {
    let before = sexpr::parse(first_list(original)).map_err(|e| format!("original: {e}"))?;
    let after = sexpr::parse(first_list(saved)).map_err(|e| format!("saved file does not parse: {e}"))?;
    let mut faults = BTreeMap::new();
    let (mut old_ids, mut new_ids) = (BTreeMap::new(), BTreeMap::new());
    uuids(&before, &mut old_ids);
    uuids(&after, &mut new_ids);
    for (id, count) in &new_ids {
        if *count > old_ids.get(id).copied().unwrap_or(0).max(1) {
            faults.insert(format!("uuid {id}"), change(format!("uuid {id} appears {count} times")));
        }
    }
    let (was, now) = (items(&before), items(&after));
    let named = |list: &List| uuid_of(list).map_or_else(|| list.name() == "descr" && touched.contains("descr"), |id| touched.contains(id));
    let group_of_touched = |list: &List| list.name() == "group" && list.child("members").is_some_and(|m| m.items.iter().filter_map(Node::as_atom).any(|a| touched.contains(a.raw)));
    for (name, old) in &was {
        if name.starts_with("teardrop ") {
            if let Some(new) = now.get(name)
                && old.len() == 1
                && new.len() == 1
                && text_of(old[0]) != text_of(new[0])
            {
                faults.insert(name.clone(), change(format!("teardrop changed: {} -> {}", text_of(old[0]), text_of(new[0])).chars().take(400).collect()));
            }
            continue;
        }
        let new = now.get(name).map(Vec::as_slice).unwrap_or_default();
        let mine = old.iter().any(|list| named(list) || group_of_touched(list));
        if !mine {
            let mut left: Vec<String> = new.iter().map(|list| text_of(list)).collect();
            for list in old {
                let text = text_of(list);
                match left.iter().position(|other| *other == text) {
                    Some(at) => drop(left.swap_remove(at)),
                    None => {
                        let other = left.first().cloned().unwrap_or_default();
                        let at = text.bytes().zip(other.bytes()).position(|(a, b)| a != b).unwrap_or(0).saturating_sub(40);
                        let around = |s: &str| s.chars().skip(at).take(120).collect::<String>();
                        let fault = format!("untouched {} changed or lost: {:?} -> {:?}", name.chars().take(60).collect::<String>(), around(&text), around(&other));
                        let lost = if new.is_empty() { Vec::new() } else { lost_heads(old, new) };
                        faults.insert(name.clone(), Change { fault, lost, excusable: true });
                    }
                }
            }
            continue;
        }
        let ([old], [new]) = (old.as_slice(), new) else { continue };
        let lost = lost_heads(&[old], &[new]);
        if !lost.is_empty() && !(kind == "kicad_mod" && old.name() == "descr") {
            let fault = format!("edited {} lost: {lost:?}", name.chars().take(60).collect::<String>());
            faults.insert(name.clone(), Change { fault, lost, excusable: true });
        }
        if old.name() == "footprint"
            && let Some(&expected_frame) = uuid_of(old).and_then(|id| framed.get(id))
        {
            let (mut a, mut b) = (frame(old), frame(new));
            if expected_frame == Frame::Mirrored {
                for side in [&mut a, &mut b] {
                    side.iter_mut().for_each(|value| *value = value.abs());
                    side.sort_by(f64::total_cmp);
                }
            }
            if a.len() != b.len() || a.iter().zip(&b).any(|(x, y)| (x - y).abs() > 2.5e-6) {
                let fault = format!("{name}: footprint-relative zones or points changed: {:?} -> {:?}", &a[..a.len().min(6)], &b[..b.len().min(6)]);
                faults.insert(format!("{name} frame"), Change { excusable: false, ..change(fault) });
            }
        }
    }
    Ok(faults)
}

fn view(kind: &str, engine: &Engine) -> Option<String> {
    match kind {
        "kicad_pcb" => {
            let (_, board) = engine.design().board.as_ref()?;
            let mut board = (**board).clone();
            board.kicad11 = None;
            for footprint in &mut board.footprints {
                footprint.kicad11 = None;
            }
            Some(pcb::write_board(&board))
        }
        "kicad_sch" => {
            let schematic = engine.design().schematic.as_ref()?;
            let mut screen = (*schematic.screens[schematic.top_levels[0].screen].screen).clone();
            screen.kicad11 = None;
            Some(sch::write_schematic(&screen))
        }
        _ => {
            let mut footprint = engine.design().library_footprints.first()?.footprint.clone()?;
            footprint.kicad11 = None;
            Some(pcb::write_footprint(&footprint))
        }
    }
}

fn parsed_view(kind: &str, text: &str) -> Result<String, String> {
    Ok(match kind {
        "kicad_pcb" => {
            let mut board = pcb::parse_board(text).map_err(|e| e.to_string())?;
            board.kicad11 = None;
            board.footprints.iter_mut().for_each(|footprint| footprint.kicad11 = None);
            pcb::write_board(&board)
        }
        "kicad_sch" => {
            let mut screen = sch::parse_schematic(text).map_err(|e| e.to_string())?;
            screen.kicad11 = None;
            sch::write_schematic(&screen)
        }
        _ => {
            let mut footprint = pcb::parse_footprint(text).map_err(|e| e.to_string())?;
            footprint.kicad11 = None;
            pcb::write_footprint(&footprint)
        }
    })
}

fn reread(kind: &str, held: &str, saved: &str) -> Result<Vec<String>, String> {
    let read = parsed_view(kind, saved).and_then(|once| parsed_view(kind, &once)).map_err(|e| format!("Kelvin cannot read its saved file: {e}"))?;
    let kept = sexpr::parse(saved).map_err(|e| e.to_string())?;
    let mut known = BTreeMap::new();
    uuids(&kept, &mut known);
    let masked = |item: String| {
        let mut parts = item.split("(uuid \"");
        let mut out = parts.next().unwrap_or_default().to_owned();
        for part in parts {
            let end = part.find(' ').unwrap_or(part.len());
            out.push_str("(uuid \"");
            out.push_str(if known.contains_key(&part[..end]) { &part[..end] } else { "?" });
            out.push_str(&part[end..]);
        }
        out
    };
    let split = |text: &str| -> Result<Vec<String>, String> {
        let root = sexpr::parse(text).map_err(|e| e.to_string())?;
        let mut found: Vec<String> = root.children().filter(|c| !matches!(c.name(), "version" | "generator" | "generator_version")).map(|c| masked(text_of(c))).collect();
        found.sort();
        Ok(found)
    };
    let (mut held, read) = (split(held)?, split(&read)?);
    let mut extra = Vec::new();
    for item in read {
        match held.binary_search(&item) {
            Ok(at) => drop(held.remove(at)),
            Err(_) => extra.push(item),
        }
    }
    if held.is_empty() && extra.is_empty() {
        return Ok(Vec::new());
    }
    let names = |list: &[String]| list.iter().map(|item| item.chars().take(150).collect::<String>()).collect::<Vec<_>>().join(" | ");
    println!("  held only: {}\n  saved only: {}", names(&held), names(&extra));
    let (a, b) = (held.first().cloned().unwrap_or_default(), extra.first().cloned().unwrap_or_default());
    let at = a.bytes().zip(b.bytes()).position(|(x, y)| x != y).unwrap_or(0).saturating_sub(60);
    let around = |s: &str| s.chars().skip(at).take(160).collect::<String>();
    Ok(vec![format!("read back differs in {} and {} items: held {:?} read {:?}", held.len(), extra.len(), around(&a), around(&b))])
}

fn kicad_11_version() -> Option<String> {
    let output = crate::kicad_cli::command().arg("version").output().ok()?;
    let version = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (version.starts_with("11.") || version.starts_with("10.99")).then_some(version)
}

fn kicad(args: &[&str], file: &Path) -> Result<bool, String> {
    let mut child = crate::kicad_cli::command().args(args).arg(file).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|e| e.to_string())?;
    let started = Instant::now();
    loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            return Ok(status.success());
        }
        if started.elapsed() > Duration::from_secs(150) {
            child.kill().map_err(|e| e.to_string())?;
            child.wait().map_err(|e| e.to_string())?;
            return Err(format!("KiCad 11 did not finish on {}", file.display()));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn counts(value: &Value, found: &mut BTreeMap<String, i64>) {
    match value {
        Value::Object(map) => {
            if let (Some(Value::String(kind)), Some(_)) = (map.get("type"), map.get("severity")) {
                *found.entry(kind.clone()).or_default() += 1;
            }
            map.values().for_each(|inner| counts(inner, found));
        }
        Value::Array(list) => list.iter().for_each(|inner| counts(inner, found)),
        _ => {}
    }
}

fn report(kind: &str, file: &Path) -> Result<Option<BTreeMap<String, i64>>, String> {
    let out = file.with_extension("json");
    let shown = out.to_string_lossy().into_owned();
    let program = if kind == "kicad_pcb" { ["pcb", "drc"] } else { ["sch", "erc"] };
    let ran = kicad(&[program[0], program[1], "--format", "json", "--severity-all", "-o", &shown], file)?;
    let Ok(text) = fs::read_to_string(&out) else { return Ok(None) };
    if !ran {
        return Ok(None);
    }
    let mut found = BTreeMap::new();
    counts(&serde_json::from_str(&text).map_err(|e| e.to_string())?, &mut found);
    Ok(Some(found))
}

fn delta(before: &BTreeMap<String, i64>, after: &BTreeMap<String, i64>) -> BTreeMap<String, i64> {
    let kinds: BTreeSet<&String> = before.keys().chain(after.keys()).collect();
    kinds.into_iter().map(|k| (k.clone(), after.get(k).copied().unwrap_or(0) - before.get(k).copied().unwrap_or(0))).filter(|(_, d)| *d != 0).collect()
}

fn kicad_checks(kind: &str, path: &Path, stem: &str, dir: &Path, texts: [&str; 4], totals: &mut Totals) -> Result<(), String> {
    let [original, saved, started, held] = texts;
    let name = path.file_name().expect("a KiCad file has a name").to_string_lossy().into_owned();
    if kind == "kicad_mod" {
        let library = dir.join("check.pretty");
        fs::create_dir_all(&library).map_err(|e| e.to_string())?;
        fs::write(library.join(&name), saved).map_err(|e| e.to_string())?;
        let out = dir.join("svg");
        fs::create_dir_all(&out).map_err(|e| e.to_string())?;
        if kicad(&["fp", "export", "svg", "-o", &out.to_string_lossy()], &library)? {
            totals.loaded += 1;
        } else {
            totals.faults.push("KiCad 11 does not load the saved footprint".to_owned());
        }
        return Ok(());
    }
    let mut found = Vec::new();
    for (label, text) in [("original", original), ("saved", saved), ("view-original", started), ("view-edited", held)] {
        let folder = dir.join(label);
        let _ = fs::remove_dir_all(&folder);
        let (file, _) = prepare(kind, &dir.join(&name), stem, &folder)?;
        fs::write(&file, text).map_err(|e| e.to_string())?;
        found.push(report(kind, &file)?);
    }
    let [a, b, c, d] = <[Option<BTreeMap<String, i64>>; 4]>::try_from(found).expect("four reports");
    if a.is_some() && b.is_none() {
        totals.faults.push("KiCad 11 does not load or check the saved file".to_owned());
    }
    totals.loaded += usize::from(b.is_some());
    let missing: Vec<&str> = [("original", &a), ("saved", &b), ("view-original", &c), ("view-edited", &d)].iter().filter(|(_, report)| report.is_none()).map(|(label, _)| *label).collect();
    if !missing.is_empty() {
        println!("not compared: {} has no KiCad 11 report for {missing:?}", path.display());
    }
    if let (Some(a), Some(b), Some(c), Some(d)) = (a, b, c, d) {
        totals.compared += 1;
        let (real, expected) = (delta(&a, &b), delta(&c, &d));
        let explained = delta(&expected, &real).into_iter().all(|(kind, extra)| {
            let only_in_11 = a.get(&kind).copied().unwrap_or(0) - c.get(&kind).copied().unwrap_or(0);
            extra < 0 && -extra <= only_in_11
        });
        if real != expected && explained {
            *totals.as_kicad_10.entry("check only KiCad 11 has, gone with an edited item".to_owned()).or_default() += 1;
        } else if real != expected {
            totals.faults.push(format!("KiCad 11 counts change by {real:?} for the saved file, by {expected:?} for the same edit written as KiCad 10"));
        }
    }
    Ok(())
}
