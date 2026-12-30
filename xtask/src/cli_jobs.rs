use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant};
use std::{env, fs, thread};

use crate::fs_util::{copy_writable, oracle_dir};

mod cases;

const TIMEOUT: Duration = Duration::from_secs(900);
const SKIPPED_DIRECTORIES: [&str; 8] = ["3d_shapes", "3dmodels", "3d_lib", "img", "doc", "pcba", "CM5IO.3dshapes", "prj.3dshapes"];
const BUILD_VERSION_KICAD: &str = "10.0.8";
const BUILD_VERSION_KELVIN: &str = "10.0.8-kelvin";

#[derive(Clone, Copy, PartialEq)]
enum Source {
    Pcb,
    Sch,
    FpLibrary,
    SymLibrary,
}

struct Input {
    name: String,
    source_directory: PathBuf,
    file: String,
}

struct Case {
    id: String,
    job: String,
    arguments: Vec<String>,
    input: Input,
    jobset: Option<String>,
}

#[derive(Default)]
struct Run {
    code: i32,
    stdout: String,
    stderr: String,
    changed: BTreeMap<String, Vec<u8>>,
    deleted: Vec<String>,
}

pub(crate) fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)?.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            if !SKIPPED_DIRECTORIES.contains(&name.as_str()) {
                copy_tree(&path, &to.join(&name))?;
            }
        } else {
            let target = to.join(&name);
            copy_writable(&path, &target)?;
        }
    }
    Ok(())
}

fn prepare(case: &Case, work: &Path) -> std::io::Result<()> {
    let _ = fs::remove_dir_all(work);
    if case.input.file.ends_with(".pretty") {
        copy_tree(&case.input.source_directory.join(&case.input.file), &work.join(&case.input.file))
    } else if case.input.source_directory.ends_with("symbols") {
        fs::create_dir_all(work)?;
        fs::copy(case.input.source_directory.join(&case.input.file), work.join(&case.input.file)).map(|_| ())
    } else {
        copy_tree(&case.input.source_directory, work)
    }
}

fn snapshot(directory: &Path, prefix: &str, files: &mut BTreeMap<String, Vec<u8>>) {
    for entry in fs::read_dir(directory).into_iter().flatten().flatten() {
        let path = entry.path();
        let relative = format!("{prefix}{}", entry.file_name().to_string_lossy());
        if path.is_dir() {
            snapshot(&path, &format!("{relative}/"), files);
        } else if let Ok(bytes) = fs::read(&path) {
            files.insert(relative, bytes);
        }
    }
}

fn spawn_with_timeout(mut program: Command, arguments: &[String], work: &Path, temporary: &Path) -> Option<(i32, Vec<u8>, Vec<u8>)> {
    let mut child = program
        .args(arguments)
        .current_dir(work)
        .env("TMP", temporary)
        .env("TEMP", temporary)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .inspect_err(|_| crate::oracle_run::count_child_code(Some(-1)))
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let mut stderr = child.stderr.take()?;
    let out_reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stdout.read_to_end(&mut bytes);
        bytes
    });
    let err_reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stderr.read_to_end(&mut bytes);
        bytes
    });
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() < TIMEOUT => thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                crate::oracle_run::count_child_code(None);
                return None;
            }
        }
    };
    crate::oracle_run::count_child_code(status.code());
    Some((status.code().unwrap_or(-1), out_reader.join().ok()?, err_reader.join().ok()?))
}

fn run_in_copy(program: Command, case: &Case, work: &Path, before: &BTreeMap<String, Vec<u8>>) -> Option<Run> {
    if let Some(text) = &case.jobset {
        fs::write(work.join(cases::JOBSET_FILE), text).ok()?;
    }
    let temporary = oracle_dir("cli-jobs").join(own_scratch()).join("tmp");
    let _ = fs::remove_dir_all(&temporary);
    fs::create_dir_all(&temporary).ok()?;
    let own_temporary = env::var("LOCALAPPDATA").map(|directory| PathBuf::from(directory).join("Temp")).ok();
    let spawned = spawn_with_timeout(program, &case.arguments, work, &temporary);
    let _ = fs::remove_dir_all(&temporary);
    let (code, stdout, stderr) = spawned?;
    if let Some(directory) = &own_temporary {
        let said = [String::from_utf8_lossy(&stdout), String::from_utf8_lossy(&stderr)];
        for named in identifier_directories(directory).iter().filter(|name| said.iter().any(|text| text.contains(name.as_str()))) {
            let _ = fs::remove_dir_all(directory.join(named));
        }
    }
    let mut after = BTreeMap::new();
    snapshot(work, "", &mut after);
    let deleted = before.keys().filter(|path| !after.contains_key(*path)).cloned().collect();
    after.retain(|path, bytes| before.get(path) != Some(bytes));
    let work_text = work.to_string_lossy().into_owned();
    let temporary_names: Vec<String> = [Some(temporary), own_temporary].into_iter().flatten().map(|path| path.to_string_lossy().into_owned()).collect();
    let clean = |bytes: Vec<u8>| {
        let mut text = String::from_utf8_lossy(&bytes).replace("\r\n", "\n");
        for name in std::iter::once(&work_text).chain(&temporary_names) {
            let label = if *name == work_text { "<WORK>" } else { "<TEMP>" };
            text = text.replace(&name.replace('/', "\\"), label).replace(&name.replace('\\', "/"), label);
        }
        mask_uuids(&text).split('\n').map(|line| if line.starts_with("Export time ") { "Export time <SECONDS> s" } else { line }).collect::<Vec<_>>().join("\n")
    };
    Some(Run { code, stdout: clean(stdout), stderr: clean(stderr), changed: after, deleted })
}

fn identifier_directories(directory: &Path) -> std::collections::BTreeSet<String> {
    fs::read_dir(directory)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| name.len() == 36 && mask_uuids(name) == "<UUID>")
        .collect()
}

fn mask_uuids(text: &str) -> String {
    let bytes = text.as_bytes();
    let is_uuid_at = |at: usize| {
        at + 36 <= bytes.len()
            && bytes[at..at + 36].iter().enumerate().all(|(i, b)| if [8, 13, 18, 23].contains(&i) { *b == b'-' } else { b.is_ascii_hexdigit() })
    };
    let mut result = String::new();
    let mut at = 0;
    while at < bytes.len() {
        if is_uuid_at(at) {
            result.push_str("<UUID>");
            at += 36;
        } else {
            let next = (at + 1..=bytes.len()).find(|&end| text.is_char_boundary(end)).unwrap_or(bytes.len());
            result.push_str(&text[at..next]);
            at = next;
        }
    }
    result
}

fn store(directory: &Path, run: &Run) -> std::io::Result<()> {
    let _ = fs::remove_dir_all(directory);
    fs::create_dir_all(directory.join("changed"))?;
    fs::write(directory.join("code"), run.code.to_string())?;
    fs::write(directory.join("stdout"), &run.stdout)?;
    fs::write(directory.join("stderr"), &run.stderr)?;
    fs::write(directory.join("deleted"), run.deleted.join("\n"))?;
    for (path, bytes) in &run.changed {
        let target = directory.join("changed").join(path);
        fs::create_dir_all(target.parent().expect("a stored file has a directory"))?;
        fs::write(target, bytes)?;
    }
    fs::write(directory.join("done"), "")
}

fn publish(cache: &Path, staged: &Path, run: &Run) -> std::io::Result<()> {
    let outcome = store(staged, run).and_then(|()| {
        if cache.join("done").exists() {
            Ok(())
        } else {
            let _ = fs::remove_dir_all(cache);
            fs::create_dir_all(cache.parent().expect("a cached run has a directory"))?;
            fs::rename(staged, cache).or_else(|error| if cache.join("done").exists() { Ok(()) } else { Err(error) })
        }
    });
    let _ = fs::remove_dir_all(staged);
    outcome
}

fn load(directory: &Path) -> Option<Run> {
    if !directory.join("done").exists() {
        return None;
    }
    let mut changed = BTreeMap::new();
    snapshot(&directory.join("changed"), "", &mut changed);
    let deleted = fs::read_to_string(directory.join("deleted")).ok()?.lines().map(String::from).collect();
    Some(Run {
        code: fs::read_to_string(directory.join("code")).ok()?.parse().ok()?,
        stdout: fs::read_to_string(directory.join("stdout")).ok()?,
        stderr: fs::read_to_string(directory.join("stderr")).ok()?,
        changed,
        deleted,
    })
}

const MASKED_LINES: &[(&str, &str)] = &[
    ("netlist date", "(date \""),
    ("netlist date", "<date>"),
    ("statistics report date", "- Date: "),
    ("ERC report date", "ERC report ("),
    ("DRC report date", "** Created on "),
    ("drill report date", "Created on "),
    ("IPC-2581 history date", "<HistoryRecord "),
    ("IPC-2581 BOM date", "<AvlHeader "),
    ("ODB++ EDA data date", "# 20"),
    ("JSON report date", "\"date\": \""),
    ("drill file date", "; DRILL file "),
    ("position file date", "### Footprint positions - created on "),
    ("Gerber creation date", "TF.CreationDate,"),
    ("Gerber creation date", "G04 Created by KiCad ("),
    ("Gerber job file date", "\"CreationDate\": "),
    ("SVG title date", "<title>SVG Image created as "),
    ("PostScript date", "%%CreationDate: "),
];

fn own_scratch() -> String {
    format!("scratch-{}", std::process::id())
}

fn same_run_directory(text: &str) -> String {
    let mut pieces = text.split("scratch-");
    let mut result = pieces.next().unwrap_or_default().to_string();
    for piece in pieces {
        let digits = piece.bytes().take_while(u8::is_ascii_digit).count();
        let rest = &piece[digits..];
        let replaced = ["\\\\\\\\", "\\\\", "\\", "/"].iter().filter(|_| digits > 0).find_map(|separator| {
            let name = rest.strip_prefix(separator)?;
            if let Some(after) = name.strip_prefix("tmp") {
                return Some(format!("tmp{after}"));
            }
            let after = name.strip_prefix("kelvin").or_else(|| name.strip_prefix("kicad"))?;
            Some(format!("scratch{separator}kicad{after}"))
        });
        match replaced {
            Some(replaced) => result.push_str(&replaced),
            None => {
                result.push_str("scratch-");
                result.push_str(piece);
            }
        }
    }
    result
}

fn without_clock(text: &str) -> String {
    let is_clock = |line: &str| {
        let bytes = line.as_bytes();
        bytes.len() >= 10 && bytes[2] == b':' && bytes[5] == b':' && bytes[8] == b':' && bytes[9] == b' ' && [0, 1, 3, 4, 6, 7].iter().all(|&i| bytes[i].is_ascii_digit())
    };
    text.split('\n').map(|line| if is_clock(line) { &line[10..] } else { line }).collect::<Vec<_>>().join("\n")
}

#[derive(Default)]
struct Masks {
    counts: BTreeMap<String, usize>,
}

fn le(bytes: &[u8], at: usize, width: usize) -> Option<usize> {
    let slice = bytes.get(at..at + width)?;
    Some(slice.iter().rev().fold(0usize, |value, byte| (value << 8) | *byte as usize))
}

fn zip_entries(bytes: &[u8]) -> Option<BTreeMap<String, Vec<u8>>> {
    let end = bytes.windows(4).rposition(|window| window == [0x50, 0x4b, 0x05, 0x06])?;
    let (count, mut offset) = (le(bytes, end + 10, 2)?, le(bytes, end + 16, 4)?);
    let mut entries = BTreeMap::new();
    for _ in 0..count {
        let (method, size, name_length, extra_length, comment_length, local) =
            (le(bytes, offset + 10, 2)?, le(bytes, offset + 20, 4)?, le(bytes, offset + 28, 2)?, le(bytes, offset + 30, 2)?, le(bytes, offset + 32, 2)?, le(bytes, offset + 42, 4)?);
        let name = String::from_utf8_lossy(bytes.get(offset + 46..offset + 46 + name_length)?).into_owned();
        let data_start = local + 30 + le(bytes, local + 26, 2)? + le(bytes, local + 28, 2)?;
        let stored = bytes.get(data_start..data_start + size)?;
        let content = if method == 8 { miniz_oxide::inflate::decompress_to_vec(stored).ok()? } else { stored.to_vec() };
        entries.insert(name, content);
        offset += 46 + name_length + extra_length + comment_length;
    }
    Some(entries)
}

fn normalized(path: &str, bytes: &[u8], masks: &mut Masks) -> Vec<u8> {
    if path.ends_with(".zip")
        && let Some(entries) = zip_entries(bytes)
    {
        let mut listing = Vec::new();
        for (name, content) in entries {
            let content = normalized(&name, &content, masks);
            listing.extend(format!("zip entry {name} ({} bytes)\n", content.len()).bytes());
            listing.extend(content);
            listing.push(b'\n');
        }
        return listing;
    }
    if path.starts_with("out/3d/") {
        return b"<3D model output>".to_vec();
    }
    if path.ends_with(".png")
        && let Ok(image) = kelvin_engine::plot::png::decode(bytes)
    {
        return format!("PNG {}x{}", image.width, image.height).into_bytes();
    }
    let pdf;
    let bytes = if path.ends_with(".pdf") {
        pdf = crate::plot::pdf_text(bytes);
        pdf.as_bytes()
    } else {
        bytes
    };
    let Ok(text) = std::str::from_utf8(bytes) else { return bytes.to_vec() };
    let mut text = crate::fab_export::canonical_fab_output(text.to_string());
    if text.contains("scratch-") {
        text = same_run_directory(&text);
    }
    if text.contains(BUILD_VERSION_KELVIN) {
        text = text.replace(BUILD_VERSION_KELVIN, BUILD_VERSION_KICAD);
    }
    let markers: Vec<_> = MASKED_LINES.iter().copied().filter(|(_, marker)| text.contains(marker)).collect();
    if markers.is_empty() {
        return text.into_bytes();
    }
    let mut output = String::with_capacity(text.len());
    for (index, line) in text.split('\n').enumerate() {
        if index != 0 {
            output.push('\n');
        }
        if let Some((label, _)) = markers.iter().find(|(_, marker)| line.contains(marker)) {
            let extension = path.rsplit('.').next().unwrap_or_default();
            *masks.counts.entry(format!("{label} (*.{extension})")).or_default() += 1;
            output.push('<');
            output.push_str(label);
            output.push('>');
        } else {
            output.push_str(line);
        }
    }
    output.into_bytes()
}

fn first_difference(a: &[u8], b: &[u8]) -> String {
    let (a, b) = (String::from_utf8_lossy(a), String::from_utf8_lossy(b));
    let (mut left, mut right) = (a.split('\n'), b.split('\n'));
    let shown = |line: Option<&str>| line.map_or_else(|| "<end>".to_string(), |text| format!("{:?}", text.chars().take(120).collect::<String>()));
    let mut number = 1;
    loop {
        let (x, y) = (left.next(), right.next());
        if x != y || x.is_none() {
            return format!("line {number}: kicad {} kelvin {}", shown(x), shown(y));
        }
        number += 1;
    }
}

fn mask_pointer_order_items(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Object(map) => {
            let in_pointer_order = map.get("type").and_then(serde_json::Value::as_str).is_some_and(|ty| crate::erc::POINTER_ORDER_TYPES.contains(&ty));
            if in_pointer_order && let Some(items) = map.get_mut("items") {
                *items = serde_json::json!(items.as_array().map_or(0, Vec::len));
            }
            for (key, child) in map.iter_mut() {
                mask_pointer_order_items(child);
                if key == "violations" && let Some(list) = child.as_array_mut() {
                    list.sort_by_key(serde_json::Value::to_string);
                }
            }
        }
        serde_json::Value::Array(list) => list.iter_mut().for_each(mask_pointer_order_items),
        _ => {}
    }
}

fn same_report_in_other_order(path: &str, (kicad, kelvin): (&[u8], &[u8]), normalized: (&[u8], &[u8])) -> bool {
    if path.ends_with(".json") {
        let parse = |bytes: &[u8]| -> Option<serde_json::Value> {
            let mut report: serde_json::Value = serde_json::from_slice(bytes).ok()?;
            report.as_object_mut()?.remove("date");
            mask_pointer_order_items(&mut report);
            for key in ["violations", "unconnected_items", "schematic_parity"] {
                if let Some(list) = report[key].as_array_mut() {
                    list.sort_by_key(serde_json::Value::to_string);
                }
            }
            Some(report)
        };
        return parse(kicad).is_some_and(|report| parse(kelvin) == Some(report));
    }
    if !path.ends_with(".rpt") {
        return false;
    }
    let blocks = |bytes: &[u8]| {
        let text = String::from_utf8_lossy(bytes).into_owned();
        let mut section = 0;
        let mut blocks: Vec<(usize, String)> = Vec::new();
        for line in text.split('\n') {
            if line.starts_with("** Found") {
                section += 1;
            }
            match blocks.last_mut() {
                Some((_, block)) if line.starts_with("    ") => {
                    block.push('\n');
                    block.push_str(line);
                }
                _ => blocks.push((section, line.to_string())),
            }
        }
        for (_, block) in &mut blocks {
            let in_pointer_order = crate::erc::POINTER_ORDER_TYPES.iter().any(|ty| block.starts_with(&format!("[{ty}]")));
            if in_pointer_order {
                let items = block.lines().filter(|line| line.starts_with("    @")).count();
                let kept: Vec<&str> = block.lines().filter(|line| !line.starts_with("    @")).collect();
                *block = format!("{}
{items} items", kept.join("
"));
            }
        }
        blocks.sort();
        blocks
    };
    blocks(normalized.0) == blocks(normalized.1)
}

fn compare(kicad: &Run, kelvin: &Run, masks: &mut Masks, reorderable: &dyn Fn(&str) -> bool, reordered: &mut Vec<String>) -> Vec<String> {
    let mut differences = Vec::new();
    if kicad.code != kelvin.code {
        differences.push(format!("exit code: kicad {} kelvin {}", kicad.code, kelvin.code));
    }
    let without_render_times = |text: String| text.split('\n').map(|line| if line.starts_with("Reload time ") || line.starts_with("Rendering time ") { "<render time>" } else { line }).collect::<Vec<_>>().join("\n");
    let (kicad_stdout, kelvin_stdout) = (without_render_times(same_run_directory(&kicad.stdout)), without_render_times(same_run_directory(&kelvin.stdout)));
    if kicad_stdout != kelvin_stdout {
        differences.push(format!("stdout: {}", first_difference(kicad_stdout.as_bytes(), kelvin_stdout.as_bytes())));
    }
    let (kicad_stderr, kelvin_stderr) = (without_clock(&same_run_directory(&kicad.stderr)), without_clock(&same_run_directory(&kelvin.stderr)));
    if kicad_stderr != kelvin_stderr {
        differences.push(format!("stderr: {}", first_difference(kicad_stderr.as_bytes(), kelvin_stderr.as_bytes())));
    }
    for path in kicad.changed.keys().filter(|path| !kelvin.changed.contains_key(*path)) {
        differences.push(format!("file only kicad: {path}"));
    }
    for path in kelvin.changed.keys().filter(|path| !kicad.changed.contains_key(*path)) {
        differences.push(format!("file only kelvin: {path}"));
    }
    if kicad.deleted != kelvin.deleted {
        differences.push("deleted files differ".to_string());
    }
    for (path, bytes) in &kicad.changed {
        if let Some(other) = kelvin.changed.get(path) {
            let (a, b) = (normalized(path, bytes, masks), normalized(path, other, masks));
            if a != b {
                if reorderable(path) && same_report_in_other_order(path, (bytes, other), (&a, &b)) {
                    reordered.push(format!("{path}: {}", first_difference(&a, &b)));
                } else {
                    differences.push(format!("{path}: {}", first_difference(&a, &b)));
                }
            }
        }
    }
    differences
}

#[derive(Default)]
struct Tally {
    equal: usize,
    order: usize,
    different: usize,
}

pub(crate) fn kelvin_binary() -> Result<PathBuf, String> {
    let exe = env::current_exe().map_err(|e| format!("cannot find the xtask binary: {e}"))?;
    let directory = exe.parent().ok_or("the xtask binary has no directory")?;
    let kelvin = directory.join(if cfg!(windows) { "kelvin.exe" } else { "kelvin" });
    let profile = directory.display();
    let rebuild = format!("build both with the profile of this xtask: cargo build -j 4 --profile <that profile> -p kelvin-cli -p xtask (directory {profile})");
    let kelvin_time = fs::metadata(&kelvin).and_then(|m| m.modified()).map_err(|_| format!("{} is missing; {rebuild}", kelvin.display()))?;
    let library_time = fs::metadata(directory.join("libkelvin_ax.rlib")).and_then(|m| m.modified()).ok();
    if library_time.is_some_and(|library| library > kelvin_time) {
        return Err(format!("{} is older than libkelvin_ax.rlib, so it is stale; {rebuild}", kelvin.display()));
    }
    Ok(kelvin)
}

pub fn compare_all(arguments: &[&str]) -> ExitCode {
    let kelvin = match kelvin_binary() {
        Ok(path) => path,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::FAILURE;
        }
    };
    let root = oracle_dir("cli-jobs");
    let cases = cases::cases(arguments.first().copied(), arguments.get(1).copied());
    let mut previous = None;
    let mut before = BTreeMap::new();
    let mut tallies: BTreeMap<String, Tally> = BTreeMap::new();
    let mut masks = Masks::default();
    let mut failures = Vec::new();
    let mut orders = Vec::new();
    for (index, case) in cases.iter().enumerate() {
        let started = Instant::now();
        let work = root.join(own_scratch()).join("kelvin");
        if prepare(case, &work).is_err() {
            failures.push(format!("{}: cannot copy the input", case.id));
            continue;
        }
        let input = (&case.input.source_directory, &case.input.file);
        if previous != Some(input) {
            before.clear();
            snapshot(&work, "", &mut before);
            previous = Some(input);
        }
        let cache = root.join("cache").join(&case.id);
        let kicad_run = match load(&cache) {
            Some(run) => run,
            None => {
                let work = root.join(own_scratch()).join("kicad");
                if prepare(case, &work).is_err() {
                    failures.push(format!("{}: cannot copy the input", case.id));
                    continue;
                }
                let Some(run) = run_in_copy(crate::kicad_cli::command(), case, &work, &before) else {
                    failures.push(format!("{}: kicad-cli did not finish", case.id));
                    continue;
                };
                if let Err(error) = publish(&cache, &root.join(own_scratch()).join("store"), &run) {
                    failures.push(format!("{}: cannot store the kicad run: {error}", case.id));
                    let _ = fs::remove_dir_all(&work);
                    continue;
                }
                let _ = fs::remove_dir_all(&work);
                run
            }
        };
        let Some(kelvin_run) = run_in_copy(Command::new(&kelvin), case, &work, &before) else {
            failures.push(format!("{}: kelvin did not finish", case.id));
            continue;
        };
        let _ = fs::remove_dir_all(&work);
        let mut reordered = Vec::new();
        let in_jobset = case.job == "jobset run";
        let reorderable = |path: &str| case.job == "pcb drc" || case.job == "sch erc" || in_jobset && (path.starts_with("out/drc/") || path == "out/erc.rpt");
        let differences = compare(&kicad_run, &kelvin_run, &mut masks, &reorderable, &mut reordered);
        let tally = tallies.entry(case.job.clone()).or_default();
        if differences.is_empty() && reordered.is_empty() {
            tally.equal += 1;
        } else if differences.is_empty() {
            tally.order += 1;
            orders.push(format!("{}: {}", case.id, reordered.join("; ")));
        } else {
            tally.different += 1;
            let diff_dir = root.join("diff").join(&case.id);
            if let Err(error) = store(&diff_dir.join("kicad"), &kicad_run) {
                failures.push(format!("{}: cannot store the kicad run: {error}", case.id));
            }
            if let Err(error) = store(&diff_dir.join("kelvin"), &kelvin_run) {
                failures.push(format!("{}: cannot store the kelvin run: {error}", case.id));
            }
            failures.push(format!("{} [{}]: {}", case.id, case.arguments.join(" "), differences.join("; ")));
            eprintln!("DIFF {}", failures.last().expect("a failure was just pushed"));
        }
        eprintln!("[{}/{}] {} {:.1?}", index + 1, cases.len(), case.id, started.elapsed());
    }
    let (mut equal, mut order, mut different) = (0, 0, 0);
    for (job, tally) in &tallies {
        if tally.order > 0 {
            println!("{job}: equal {}, equal apart from the violation order {}, different {}", tally.equal, tally.order, tally.different);
        } else {
            println!("{job}: equal {}, different {}", tally.equal, tally.different);
        }
        equal += tally.equal;
        order += tally.order;
        different += tally.different;
    }
    let _ = fs::remove_dir_all(root.join(own_scratch()));
    for (label, count) in &masks.counts {
        println!("masked lines: {label}: {count}");
    }
    for case in &orders {
        println!("ORDER {case}");
    }
    for failure in &failures {
        println!("DIFF {failure}");
    }
    let order_text = if order > 0 { format!(", equal apart from the violation order: {order}") } else { String::new() };
    println!("cases: {}, equal: {equal}{order_text}, different: {different}, not run: {}", cases.len(), cases.len() - equal - order - different);
    println!("{}", crate::oracle_run::child_process_line());
    if different == 0 && equal + order == cases.len() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

#[cfg(test)]
mod pointer_order_tests {
    use super::*;

    fn erc_report(kind: &str, item: &str) -> Vec<u8> {
        serde_json::json!({
            "date": "x",
            "sheets": [{ "path": "/", "violations": [
                { "type": kind, "severity": "error", "description": "d", "items": [{ "description": item, "pos": { "x": 1, "y": 2 } }] },
                { "type": "label_dangling", "severity": "error", "description": "e", "items": [{ "description": "label", "pos": { "x": 3, "y": 4 } }] }
            ] }]
        })
        .to_string()
        .into_bytes()
    }

    #[test]
    fn an_erc_report_that_names_another_item_for_a_pointer_order_type_is_the_same_report_and_for_another_type_it_is_not() {
        let (a, b) = (erc_report("multiple_net_names", "#PWR066"), erc_report("multiple_net_names", "#PWR091"));
        assert!(same_report_in_other_order("r.json", (&a, &b), (&a, &b)));
        let (c, d) = (erc_report("label_dangling", "#PWR066"), erc_report("label_dangling", "#PWR091"));
        assert!(!same_report_in_other_order("r.json", (&c, &d), (&c, &d)), "a type that is not in pointer order keeps its items");
    }
}

