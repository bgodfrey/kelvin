use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{ExitCode, Stdio};
use std::time::Duration;

use serde_json::{json, Value};

use kelvin_engine::core::project::project_op;
use kelvin_engine::core::Engine;
use kelvin_engine::import::common::string_utils::replace_illegal_file_name_chars;
use kelvin_engine::pcb::{parse_footprint, write_footprint};
use kelvin_engine::project::library_table::{LibraryTable, LibraryTableType};
use kelvin_engine::sch::field::FieldId;
use kelvin_engine::sch::parse_schematic;
use kelvin_engine::sch::screen::SchItem;
use kelvin_engine::sexpr;

use crate::fs_util::{oracle_dir, ref_dir};
use crate::import_compare::{canonical_children, multiset_difference, shorten};
use crate::import_eagle::{kicad_resave, safe_name, CORPUS_DIRS};
use crate::import_gate::{file_name, file_stem, resave_page, Tally};

fn corpus() -> Vec<PathBuf> {
    let mut inputs: BTreeMap<PathBuf, PathBuf> = BTreeMap::new();
    let mut dirs: Vec<PathBuf> = CORPUS_DIRS.iter().map(|dir| ref_dir().join(dir)).collect();
    while let Some(dir) = dirs.pop() {
        let Ok(entries) = fs::read_dir(&dir) else { continue };
        for path in entries.flatten().map(|entry| entry.path()) {
            let extension = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
            match extension.as_deref() {
                _ if path.is_dir() => dirs.push(path),
                Some("sch") => {
                    inputs.insert(path.with_extension(""), path);
                }
                Some("brd") => {
                    inputs.entry(path.with_extension("")).or_insert(path);
                }
                _ => {}
            }
        }
    }
    inputs.into_values().collect()
}

fn read_text(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_default()
}

fn undefined_spans(list: &sexpr::List, spans: &mut Vec<std::ops::Range<usize>>) {
    for child in list.children() {
        if child.children().any(|inner| inner.name() == "layer" && inner.atom(0).is_some_and(|atom| atom.text() == "UNDEFINED")) {
            spans.push(child.span.clone());
        } else {
            undefined_spans(child, spans);
        }
    }
}

fn without_undefined_items(text: &str) -> String {
    let Ok(root) = sexpr::parse(text) else { return text.to_string() };
    let mut spans = Vec::new();
    undefined_spans(&root, &mut spans);
    let mut kept = text.to_string();
    for span in spans.into_iter().rev() {
        kept.replace_range(span, "");
    }
    kept
}

const ORACLE_LIMIT: Duration = Duration::from_secs(600);

fn fp_check(library: &Path, private: &Path) -> (usize, usize, Vec<String>) {
    let copy = private.join(library.file_name().expect("a library folder has a name"));
    let _ = fs::remove_dir_all(&copy);
    fs::create_dir_all(&copy).expect("create a private directory");
    let files: Vec<PathBuf> = fs::read_dir(library).into_iter().flatten().flatten().map(|entry| entry.path()).collect();
    for file in &files {
        fs::copy(file, copy.join(file.file_name().expect("a file has a name"))).expect("copy a footprint");
    }
    let mut problems = Vec::new();
    let mut command = crate::kicad_cli::command();
    command.args(["fp", "upgrade", "--force"]).arg(&copy).stdout(Stdio::null()).stderr(Stdio::null());
    if let Err(reason) = crate::oracle_run::run_oracle(&mut command, ORACLE_LIMIT, &[0]) {
        problems.push(format!("kicad-cli fp upgrade: {reason}"));
    }
    let (mut read_back, mut normalized) = (0, 0);
    for file in &files {
        let name = file.file_name().expect("a file has a name").to_string_lossy().into_owned();
        let text = read_text(file);
        match parse_footprint(&text) {
            Ok(footprint) => read_back += usize::from(write_footprint(&footprint) == text),
            Err(error) => problems.push(format!("Kelvin cannot read {name}: {error}")),
        }
        if read_text(&copy.join(&name)) != text {
            normalized += 1;
        }
    }
    (read_back, normalized, problems)
}

fn board_difference(input: &Path, ours: &str, cache: &str, private: &Path) -> Option<String> {
    fs::create_dir_all(private).expect("create a private directory");
    let copy = private.join("source.brd");
    fs::copy(input, &copy).expect("copy the board");
    let theirs = private.join("oracle.kicad_pcb");
    let _ = fs::remove_file(&theirs);
    let mut command = crate::kicad_cli::command();
    command.args(["pcb", "import", "--format", "eagle", "-o"]).arg(&theirs).arg(&copy);
    command.stdout(Stdio::null()).stderr(Stdio::null());
    if let Err(reason) = crate::oracle_run::run_oracle_writing(&mut command, ORACLE_LIMIT, &theirs) {
        return Some(format!("kicad-cli pcb import: {reason}"));
    }
    let ours = ours.replace(&format!("(footprint \"{cache}:"), "(footprint \"");
    let (only_theirs, only_ours) = multiset_difference(&canonical_children(&without_undefined_items(&read_text(&theirs))), &canonical_children(&ours));
    if only_theirs.is_empty() && only_ours.is_empty() {
        return None;
    }
    let first = |lines: &[String]| lines.first().map(|line| shorten(line)).unwrap_or_default();
    Some(format!(
        "the board differs from KiCad's import: {} items only in KiCad, {} only in ours; KiCad {:?}, ours {:?}",
        only_theirs.len(),
        only_ours.len(),
        first(&only_theirs),
        first(&only_ours)
    ))
}

fn board_footprints(text: &str) -> Vec<String> {
    text.lines().filter_map(|line| line.strip_prefix("\t(footprint \"")).filter_map(|rest| rest.split('"').next().map(str::to_string)).collect()
}

fn resolves(table: &LibraryTable, dir: &Path, nickname: &str, item: &str) -> bool {
    let Some(row) = table.row(nickname) else { return false };
    let Some(folder) = row.uri.strip_prefix("${KIPRJMOD}/") else { return false };
    dir.join(folder).join(format!("{}.kicad_mod", replace_illegal_file_name_chars(item, '_'))).is_file()
}

fn parity_counts(board: &Path, private: &Path) -> Result<BTreeMap<String, usize>, String> {
    let out = private.join("drc.json");
    let _ = fs::remove_file(&out);
    let mut command = crate::kicad_cli::command();
    command.args(["pcb", "drc", "--format", "json", "--severity-all", "--schematic-parity", "--output"]).arg(&out).arg(board);
    command.stdout(Stdio::null()).stderr(Stdio::null());
    crate::oracle_run::run_oracle_writing(&mut command, ORACLE_LIMIT, &out).map_err(|reason| format!("kicad-cli pcb drc: {reason}"))?;
    crate::oracle_run::json_output(&out).map_err(|reason| format!("kicad-cli pcb drc: {reason}"))?;
    let report: Value = serde_json::from_str(&read_text(&out)).map_err(|error| format!("the DRC report is not JSON: {error}"))?;
    let mut counts = BTreeMap::new();
    for list in ["violations", "schematic_parity", "unconnected_items"] {
        for violation in report.get(list).and_then(Value::as_array).into_iter().flatten() {
            let kind = violation.get("type").and_then(Value::as_str).unwrap_or("unknown").to_string();
            *counts.entry(kind).or_insert(0) += 1;
        }
    }
    Ok(counts)
}

pub fn project_compare(filter: Option<&str>) -> ExitCode {
    let mut tally = Tally::default();
    for input in corpus() {
        let name = file_stem(&input);
        if filter.is_some_and(|f| !name.contains(f)) {
            continue;
        }
        let private = oracle_dir("import-eagle").join("project").join(safe_name(&name));
        let _ = fs::remove_dir_all(&private);
        let project_file = private.join(format!("{name}.kicad_pro"));
        let mut problems = Vec::new();
        let args = json!({ "format": "eagle", "input": input, "path": project_file, "create_folder": false });
        let result = match project_op("project.import", &args) {
            Ok(result) => result,
            Err(error) => {
                tally.fail(&name, format_args!("the import fails: {error}"));
                continue;
            }
        };
        let log_lines = result["log"].as_array().map_or(0, Vec::len);
        for report in result["reports"].as_array().into_iter().flatten() {
            problems.push(format!("import report: {report}"));
        }

        let resave = private.join("kicad-resave");
        let page_files: Vec<PathBuf> = result["schematics"].as_array().into_iter().flatten().map(|page| PathBuf::from(page.as_str().unwrap_or_default())).collect();
        for (index, page) in page_files.iter().enumerate() {
            problems.extend(resave_page(&resave.join(format!("sch-{index}")), &name, &file_name(page), &read_text(page)));
        }
        if let Some(library) = result["symbol_library"].as_str() {
            let library = PathBuf::from(library);
            let file = file_name(&library);
            let text = read_text(&library);
            problems.extend(kicad_resave("sym", &resave.join("sym"), &file, &text, &text));
        }
        let board_text = result["board"].as_str().map(|board| (PathBuf::from(board), read_text(Path::new(board))));
        let cache = result["footprint_cache"].as_str().unwrap_or_default();
        if let Some((_, text)) = &board_text {
            problems.extend(board_difference(&input.with_extension("brd"), text, cache, &resave.join("pcb")));
        }
        let (mut cache_files, mut normalized) = (0, 0);
        if let Some(library) = result["footprint_library"].as_str() {
            let (read_back, changed, fp_problems) = fp_check(Path::new(library), &resave.join("fp"));
            (cache_files, normalized) = (read_back, changed);
            problems.extend(fp_problems);
        }

        let table = LibraryTable::read(&private.join("fp-lib-table"), LibraryTableType::Footprint).ok();
        let resolved = |nickname: &str, item: &str| table.as_ref().is_some_and(|table| resolves(table, &private, nickname, item));
        let mut footprints = 0;
        if let Some((_, text)) = &board_text {
            for footprint in board_footprints(text) {
                footprints += 1;
                let (nickname, item) = footprint.split_once(':').unwrap_or(("", &footprint));
                if nickname != cache || !resolved(nickname, item) {
                    problems.push(format!("board footprint {footprint:?} does not resolve"));
                }
            }
        }
        let mut assignments = 0;
        for page in &page_files {
            match parse_schematic(&read_text(page)) {
                Ok(screen) => {
                    for item in &screen.items {
                        let SchItem::Symbol(symbol) = item else { continue };
                        let text = symbol.fields.iter().find(|field| field.id == FieldId::Footprint).map(|field| field.text.text.clone()).unwrap_or_default();
                        if text.is_empty() {
                            continue;
                        }
                        assignments += 1;
                        let (nickname, item) = text.split_once(':').unwrap_or(("", &text));
                        if nickname != cache || (board_text.is_some() && !resolved(nickname, item)) {
                            problems.push(format!("footprint assignment {text:?} does not resolve"));
                        }
                    }
                }
                Err(error) => problems.push(format!("Kelvin cannot read a page: {error}")),
            }
        }

        match Engine::open(&project_file) {
            Ok(engine) => problems.extend(engine.load_errors().into_iter().map(|error| format!("Kelvin opens the project with an error: {error}"))),
            Err(error) => problems.push(format!("Kelvin cannot open the project: {error}")),
        }

        let mut parity = "not run".to_string();
        if let (true, Some((board, _))) = (!page_files.is_empty(), &board_text) {
            match parity_counts(board, &resave) {
                Ok(counts) => {
                    for kind in ["lib_footprint_issues", "footprint_link_issues"] {
                        if counts.get(kind).is_some_and(|&count| count > 0) {
                            problems.push(format!("KiCad's DRC reports {} {kind}", counts[kind]));
                        }
                    }
                    parity = format!("{counts:?}");
                }
                Err(error) => problems.push(error),
            }
        }

        tally.case(&name, &problems, format_args!(
            "pages {}, assignments {assignments}, board footprints {footprints}, cache saved {}, cache files that Kelvin re-saves unchanged {cache_files}, KiCad normalizes {normalized}, log lines {log_lines}, DRC {parity}",
            page_files.len(),
            result["footprints_saved_to_cache"],
        ));
    }
    println!("import-eagle project: {} pass, {} failed", tally.passed, tally.failed);
    println!("{}", crate::oracle_run::child_process_line());
    tally.exit_code()
}

