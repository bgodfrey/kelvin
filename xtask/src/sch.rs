use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};
use std::fs;

use kelvin_engine::kiid::Kiid;
use kelvin_engine::richio::text_mode;
use kelvin_engine::sch::{self, SchError};
use kelvin_engine::sexpr;

use crate::fs_util::{copy_writable, kicad_ref, oracle_root};

enum Outcome {
    Identical,
    Different(String),
    Error(String),
    Rejected,
}

pub fn roundtrip(filter: Option<&str>) -> ExitCode {
    let mut files = super::corpus(&["kicad_sch", "kicad_sym"]);
    files.extend(stock_libraries());
    let (mut identical, mut rejected) = (0, 0);
    let mut tally = Tally::default();
    let mut projects = Projects::default();
    let (mut different, mut errors) = (Vec::new(), Vec::new());
    for path in files {
        let display = path.to_string_lossy().replace('\\', "/");
        if filter.is_some_and(|f| !display.contains(f)) {
            continue;
        }
        let Ok(source) = fs::read_to_string(&path) else {
            errors.push((display, "not UTF-8".to_string()));
            continue;
        };
        let source = source.replace("\r\n", "\n");
        let outcome = match path.extension().and_then(|e| e.to_str()) {
            Some("kicad_sym") => check_library(&path, &source),
            _ => check_schematic(&path, &source, &mut projects, &mut tally),
        };
        match outcome {
            Outcome::Identical => identical += 1,
            Outcome::Rejected => rejected += 1,
            Outcome::Different(reason) => different.push((display, reason)),
            Outcome::Error(reason) => errors.push((display, reason)),
        }
    }
    println!(
        "identical: {identical}, different: {}, error: {}, rejected as newer than KiCad 10: {rejected}",
        different.len(),
        errors.len()
    );
    println!(
        "of the identical: {} matched the kicad-cli re-save, {} were compared with generated identifiers masked",
        tally.resaved, tally.masked
    );
    if filter.is_none_or(|f| f.starts_with("demos") || "demos".contains(f)) {
        errors.extend(demo_sheet_counts());
    }
    let stock: Vec<PathBuf> = stock_libraries()
        .into_iter()
        .filter(|path| filter.is_none_or(|f| path.to_string_lossy().replace('\\', "/").contains(f)))
        .collect();
    if !stock.is_empty() {
        let (read, write) = time_libraries(&stock);
        println!(
            "stock libraries: {} files read in {:.2} s and written in {:.2} s",
            stock.len(),
            read.as_secs_f64(),
            write.as_secs_f64()
        );
    }
    for (path, reason) in &different {
        println!("DIFF {path}: {reason}");
    }
    for (path, reason) in &errors {
        println!("ERROR {path}: {reason}");
    }
    if different.is_empty() && errors.is_empty() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

pub fn write_one(path: &Path) -> ExitCode {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let written = fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|source| {
        let source = source.replace("\r\n", "\n");
        if file_version(&source)? == sch::SEXPR_SCHEMATIC_FILE_VERSION {
            editor_written(&path, &mut Projects::default())
        } else {
            upgrade_written(&path, &source)
        }
    });
    match written {
        Ok(text) => {
            print!("{text}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn time_libraries(files: &[PathBuf]) -> (Duration, Duration) {
    let sources: Vec<String> = files.iter().filter_map(|path| fs::read_to_string(path).ok()).collect();
    let start = Instant::now();
    let libs: Vec<sch::SymbolLib> = sources.iter().filter_map(|source| sch::parse_symbol_lib(source).ok()).collect();
    let read = start.elapsed();
    let start = Instant::now();
    for lib in &libs {
        sch::write_symbol_lib(lib);
    }
    (read, start.elapsed())
}

fn stock_libraries() -> Vec<PathBuf> {
    let dir = crate::kicad_cli::install().join("share/kicad/symbols");
    let mut files: Vec<PathBuf> = fs::read_dir(&dir)
        .map(|entries| entries.flatten().map(|entry| entry.path()).filter(|p| p.extension().is_some_and(|e| e == "kicad_sym")).collect())
        .unwrap_or_default();
    files.sort();
    files
}

fn check_library(path: &Path, source: &str) -> Outcome {
    let lib = match sch::parse_symbol_lib(source) {
        Ok(lib) => lib,
        Err(SchError::FutureFormat { .. }) => return Outcome::Rejected,
        Err(error) => return Outcome::Error(error.to_string()),
    };
    let written = text_mode(&sch::write_symbol_lib(&lib)).into_owned();
    let stock = !path.starts_with(kicad_ref());
    let expected = if lib.version == sch::SEXPR_SYMBOL_LIB_FILE_VERSION && !stock {
        text_mode(source).into_owned()
    } else {
        match upgraded(path, &["sym", "upgrade"]) {
            Ok(expected) => expected,
            Err(error) => return Outcome::Error(error),
        }
    };
    compare(&written, &expected)
}

#[derive(Default)]
struct Projects(HashMap<PathBuf, Option<sch::Schematic>>);

#[derive(Default)]
struct Tally {
    masked: usize,
    resaved: usize,
}

fn check_schematic(path: &Path, source: &str, projects: &mut Projects, tally: &mut Tally) -> Outcome {
    let version = match file_version(source) {
        Ok(version) => version,
        Err(error) => return Outcome::Error(error),
    };
    if version > sch::SEXPR_SCHEMATIC_FILE_VERSION {
        return Outcome::Rejected;
    }
    let editor_outcome = if version == sch::SEXPR_SCHEMATIC_FILE_VERSION {
        match editor_written(path, projects) {
            Ok(written) => compare(&text_mode(&written), &text_mode(source)),
            Err(error) => return Outcome::Error(error),
        }
    } else {
        Outcome::Different(String::new())
    };
    let Outcome::Different(editor_reason) = editor_outcome else {
        return editor_outcome;
    };
    let expected = match upgraded_schematic(path) {
        Ok(expected) => expected,
        Err(error) => return Outcome::Error(error),
    };
    let written = match upgrade_written(path, source) {
        Ok(written) => text_mode(&written).into_owned(),
        Err(error) => return Outcome::Error(error),
    };
    match compare_upgraded(&written, &expected, source, tally) {
        Outcome::Identical if !editor_reason.is_empty() => {
            tally.resaved += 1;
            Outcome::Identical
        }
        Outcome::Different(reason) if !editor_reason.is_empty() => {
            Outcome::Different(format!("{editor_reason}; against the kicad-cli re-save: {reason}"))
        }
        other => other,
    }
}

pub(crate) fn stem(path: &Path) -> String {
    path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default()
}

fn editor_written(path: &Path, projects: &mut Projects) -> Result<String, String> {
    for pro in project_candidates(path) {
        let schematic = projects.0.entry(pro.clone()).or_insert_with(|| editor_project(&pro));
        if let Some(schematic) = schematic
            && let Some(index) = schematic.screens.iter().position(|loaded| loaded.file == path)
        {
            return Ok(sch::write_screen(&schematic.screens[index].screen, &schematic.save_context(index)));
        }
    }
    let schematic = sch::load_schematic(path, "").map_err(|error| error.to_string())?;
    Ok(sch::write_screen(&schematic.screens[0].screen, &schematic.save_context(0)))
}

pub(crate) fn project_candidates(path: &Path) -> Vec<PathBuf> {
    let own = path.with_extension("kicad_pro");
    let mut candidates = Vec::new();
    if own.exists() {
        candidates.push(own.clone());
    }
    for dir in path.ancestors().skip(1).take(2) {
        let mut found: Vec<PathBuf> = fs::read_dir(dir)
            .map(|entries| {
                entries
                    .flatten()
                    .map(|entry| entry.path())
                    .filter(|p| p.extension().is_some_and(|e| e == "kicad_pro") && *p != own)
                    .collect()
            })
            .unwrap_or_default();
        found.sort();
        candidates.extend(found);
    }
    candidates
}

pub(crate) fn editor_project(pro: &Path) -> Option<sch::Schematic> {
    let dir = pro.parent()?;
    let name = stem(pro);
    let sheets = sch::project_top_level_sheets(&fs::read_to_string(pro).ok()?, dir, &name);
    let files: Vec<(PathBuf, Kiid)> =
        sheets.iter().map(|sheet| (dir.join(&sheet.file_name), sheet.uuid)).filter(|(file, _)| file.exists()).collect();
    if files.is_empty() {
        return None;
    }
    sch::load_top_level_sheets(&files, &name).ok()
}

pub(crate) fn upgrade_written(path: &Path, source: &str) -> Result<String, String> {
    let pro = path.with_extension("kicad_pro");
    let dir = path.parent().ok_or("a file has a directory")?;
    let alone = vec![(path.to_path_buf(), Kiid::NIL)];
    let (name, files) = if pro.exists() {
        let name = stem(path);
        let sheets = sch::project_top_level_sheets(&fs::read_to_string(&pro).map_err(|e| e.to_string())?, dir, &name);
        let named = sheets.iter().any(|sheet| dir.join(&sheet.file_name) == path);
        let files = if sheets.len() > 1 && named {
            sheets.iter().map(|sheet| (dir.join(&sheet.file_name), sheet.uuid)).filter(|(file, _)| file.exists()).collect()
        } else {
            alone
        };
        (name, files)
    } else {
        (String::new(), alone)
    };
    let schematic = sch::load_top_level_sheets(&files, &name).map_err(|error| error.to_string())?;
    let screen = sch::parse_schematic(source).map_err(|error| error.to_string())?;
    let index = schematic.screens.iter().position(|loaded| loaded.file == path).unwrap_or(0);
    let mut context = schematic.save_context(index);
    context.ordinal_path = None;
    context.embedded = None;
    context.root_page = screen.root_page.clone();
    Ok(sch::write_screen(&screen, &context))
}

pub(crate) fn matches_upgraded(written: &str, expected: &str, source: &str) -> Result<(), String> {
    match compare_upgraded(written, expected, source, &mut Tally::default()) {
        Outcome::Identical => Ok(()),
        Outcome::Different(reason) | Outcome::Error(reason) => Err(reason),
        Outcome::Rejected => Err("rejected as newer than KiCad 10".to_string()),
    }
}

fn compare_upgraded(written: &str, expected: &str, source: &str, tally: &mut Tally) -> Outcome {
    if written == expected {
        return Outcome::Identical;
    }
    let crlf = |text: &str| text.matches("\r\n").count() == text.matches('\n').count();
    if crlf(written) != crlf(expected) {
        let style = |text: &str| if crlf(text) { "CR LF" } else { "not all CR LF" };
        return Outcome::Different(format!("line ends: wrote {}, expected {}", style(written), style(expected)));
    }
    let (written_masked, written_count) = mask_generated_uuids(written, source);
    let (expected_masked, expected_count) = mask_generated_uuids(expected, source);
    if written_count == 0 && expected_count == 0 {
        return compare(written, expected);
    }
    tally.masked += 1;
    let mut written_items = top_level_items(&written_masked);
    let mut expected_items = top_level_items(&expected_masked);
    written_items.sort_unstable();
    expected_items.sort_unstable();
    let written_only: Vec<&String> = written_items.iter().filter(|item| !expected_items.contains(item)).collect();
    let expected_only: Vec<&String> = expected_items.iter().filter(|item| !written_items.contains(item)).collect();
    match (written_only.first(), expected_only.first()) {
        (None, None) if written_items.len() == expected_items.len() => Outcome::Identical,
        (Some(a), Some(b)) => match compare(a, b) {
            Outcome::Different(reason) => Outcome::Different(format!("unordered items: {reason}")),
            other => other,
        },
        (a, b) => Outcome::Different(format!(
            "unordered items: wrote {} items, expected {}; first unmatched {:?}",
            written_items.len(),
            expected_items.len(),
            a.or(b).map(|item| item.lines().next().unwrap_or_default().trim())
        )),
    }
}

fn mask_generated_uuids(text: &str, source: &str) -> (String, usize) {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let (mut count, mut at, mut copied) = (0, 0, 0);
    while at + 38 <= bytes.len() {
        let candidate = &bytes[at..at + 38];
        let is_uuid = candidate[0] == b'"'
            && candidate[37] == b'"'
            && candidate[1..37]
                .iter()
                .enumerate()
                .all(|(i, &b)| if [8, 13, 18, 23].contains(&i) { b == b'-' } else { b.is_ascii_hexdigit() });
        if is_uuid && !source.contains(&text[at + 1..at + 37]) {
            out.push_str(&text[copied..at]);
            out.push_str("\"generated\"");
            count += 1;
            at += 38;
            copied = at;
        } else {
            at += 1;
        }
    }
    out.push_str(&text[copied..]);
    (out, count)
}

fn top_level_items(text: &str) -> Vec<String> {
    let mut items: Vec<Vec<String>> = Vec::new();
    for line in text.lines() {
        if line.starts_with("\t(") || items.is_empty() {
            items.push(Vec::new());
        }
        let item = items.last_mut().expect("an item is open");
        if line.starts_with("\t\t(") || line == "\t)" || item.is_empty() {
            item.push(String::new());
        }
        let block = item.last_mut().expect("a block is open");
        block.push_str(line);
        block.push('\n');
    }
    let is_generated_pin = |block: &String| block.starts_with("\t\t(pin ") && block.contains("\"generated\"");
    items
        .into_iter()
        .map(|mut blocks| {
            let mut start = 0;
            while start < blocks.len() {
                let length = blocks[start..].iter().take_while(|block| is_generated_pin(block)).count();
                blocks[start..start + length].sort_unstable();
                start += length.max(1);
            }
            blocks.concat()
        })
        .collect()
}

fn demo_sheet_counts() -> Vec<(String, String)> {
    let mut failures = Vec::new();
    let (mut checked, mut matched) = (0, 0);
    for pro in super::corpus(&["kicad_pro"]).into_iter().filter(|p| p.starts_with(kicad_ref().join("demos"))) {
        let Some(expected) = fs::read_to_string(&pro).ok().and_then(|text| project_sheet_count(&text)) else {
            continue;
        };
        checked += 1;
        let display = pro.to_string_lossy().replace('\\', "/");
        match editor_project(&pro) {
            Some(schematic) if schematic.sheet_count() == expected && schematic.errors.is_empty() => matched += 1,
            Some(schematic) => failures.push((
                display,
                format!("{} sheets, the project lists {expected}; load errors: {:?}", schematic.sheet_count(), schematic.errors),
            )),
            None if expected == 0 => matched += 1,
            None => failures.push((display, "the project's top-level sheets did not load".to_string())),
        }
    }
    println!("demo projects: {checked} loaded, {matched} with the sheet count of their project file");
    failures
}

fn project_sheet_count(text: &str) -> Option<usize> {
    let start = text.find("\"sheets\": [")? + "\"sheets\": [".len();
    let (mut depth, mut count) = (1, 0);
    let (mut in_string, mut escaped) = (false, false);
    for c in text[start..].chars() {
        if in_string {
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '"' => in_string = false,
                _ => {}
            }
            continue;
        }
        match c {
            '"' => in_string = true,
            '[' => {
                depth += 1;
                if depth == 2 {
                    count += 1;
                }
            }
            ']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(count);
                }
            }
            _ => {}
        }
    }
    None
}

pub(crate) fn file_version(source: &str) -> Result<i32, String> {
    let root = sexpr::parse(source).map_err(|e| e.to_string())?;
    let version = root.child("version").and_then(|v| v.atom(0)).and_then(kelvin_engine::sexpr::Atom::i64).unwrap_or(20200310);
    Ok(version as i32)
}

fn compare(written: &str, expected: &str) -> Outcome {
    if written == expected {
        return Outcome::Identical;
    }
    let mut written_lines = written.split('\n');
    let mut expected_lines = expected.split('\n');
    let mut line = 1;
    loop {
        match (written_lines.next(), expected_lines.next()) {
            (Some(a), Some(b)) if a == b => line += 1,
            (a, b) => {
                return Outcome::Different(format!(
                    "line {line}: wrote {:?}, expected {:?}",
                    a.unwrap_or("<end>").trim(),
                    b.unwrap_or("<end>").trim()
                ));
            }
        }
    }
}

fn upgraded(path: &Path, subcommand: &[&str]) -> Result<String, String> {
    let oracle = oracle_root().join("upgrade");
    let relative = match path.strip_prefix(kicad_ref()) {
        Ok(relative) => relative.to_path_buf(),
        Err(_) => Path::new("stock").join(path.file_name().expect("a file has a name")),
    };
    let expected = oracle.join(&relative).with_extension(format!(
        "{}.expected",
        path.extension().and_then(|e| e.to_str()).unwrap_or_default()
    ));
    if !expected.exists() {
        let work = crate::private_work(oracle.join("work")).join(&relative);
        fs::create_dir_all(work.parent().expect("a file has a parent")).map_err(|e| e.to_string())?;
        copy_writable(path, &work).map_err(|e| e.to_string())?;
        let output = crate::kicad_cli::command().args(subcommand).arg("--force").arg(&work).output().map_err(|e| e.to_string())?;
        if !output.status.success() {
            return Err(format!("kicad-cli failed: {}", String::from_utf8_lossy(&output.stderr).trim()));
        }
        fs::create_dir_all(expected.parent().expect("a file has a parent")).map_err(|e| e.to_string())?;
        fs::rename(&work, &expected).map_err(|e| e.to_string())?;
    }
    fs::read_to_string(&expected).map_err(|e| e.to_string())
}

pub(crate) fn upgraded_schematic(path: &Path) -> Result<String, String> {
    let oracle = oracle_root().join("upgrade");
    let relative = path.strip_prefix(kicad_ref()).map_err(|_| "not a corpus file")?;
    let expected = oracle.join(relative).with_extension("kicad_sch.expected");
    if !expected.exists() {
        let work_root = crate::private_work(oracle.join("work"));
        for file in super::corpus(&["kicad_sch", "kicad_pro"]) {
            let copy = work_root.join(file.strip_prefix(kicad_ref()).expect("corpus files are under the reference root"));
            if !copy.exists() {
                fs::create_dir_all(copy.parent().expect("a file has a parent")).map_err(|e| e.to_string())?;
                copy_writable(&file, &copy).map_err(|e| e.to_string())?;
            }
        }
        let work = work_root.join(relative);
        let output = crate::kicad_cli::command().args(["sch", "upgrade", "--force"]).arg(&work).output().map_err(|e| e.to_string())?;
        let result = if output.status.success() {
            fs::create_dir_all(expected.parent().expect("a file has a parent")).map_err(|e| e.to_string())?;
            let temporary = expected.with_extension(format!("expected.tmp-{}", std::process::id()));
            fs::copy(&work, &temporary).map_err(|e| e.to_string()).and_then(|_| crate::publish_file(&temporary, &expected).map_err(|e| e.to_string()))
        } else {
            Err(format!("kicad-cli failed: {}", String::from_utf8_lossy(&output.stderr).trim()))
        };
        copy_writable(path, &work).map_err(|e| e.to_string())?;
        result?;
    }
    fs::read_to_string(&expected).map_err(|e| e.to_string())
}
