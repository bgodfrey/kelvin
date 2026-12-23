use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use kelvin_engine::kicad11::header_version;
use kelvin_engine::pcb::board::SEXPR_BOARD_FILE_VERSION;
use kelvin_engine::{pcb, sch};

#[derive(Default)]
struct Counts {
    identical: usize,
    edited: usize,
    failed: usize,
    rejected: usize,
}

pub fn roundtrip(filter: Option<&str>) -> ExitCode {
    let root = PathBuf::from(env::var("KELVIN_REF").expect("KELVIN_REF is set in .cargo/config.toml")).join("kicad11");
    let files = files(&root);
    let mut counts: BTreeMap<&str, Counts> = BTreeMap::new();
    let mut failures = Vec::new();
    for path in files {
        let shown = path.strip_prefix(&root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
        if filter.is_some_and(|f| !shown.contains(f)) {
            continue;
        }
        let Some(kind) = newer(&path) else { continue };
        let source = fs::read_to_string(&path).expect("a KiCad file is UTF-8").replace("\r\n", "\n");
        let entry = counts.entry(kind).or_default();
        if source.contains("(invalid_content") {
            match check(kind, &source) {
                Ok(_) => {
                    entry.failed += 1;
                    failures.push(format!("FAIL {shown}: the broken fixture was accepted"));
                }
                Err(_) => entry.rejected += 1,
            }
            continue;
        }
        match check(kind, &source) {
            Ok(edited) => {
                entry.identical += 1;
                entry.edited += usize::from(edited);
            }
            Err(reason) => {
                entry.failed += 1;
                failures.push(format!("FAIL {shown}: {reason}"));
            }
        }
    }
    for (kind, counts) in &counts {
        println!(
            "{kind}: {} byte-identical, {} edited and re-read, {} failed, {} rejected as expected",
            counts.identical, counts.edited, counts.failed, counts.rejected
        );
    }
    for failure in &failures {
        println!("{failure}");
    }
    if failures.is_empty() && !counts.is_empty() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

pub(crate) fn files(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut pending = vec![root.join("demos"), root.join("qa/data")];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())).flatten() {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

pub(crate) fn newer(path: &Path) -> Option<&'static str> {
    let (kind, known) = match path.extension()?.to_str()? {
        "kicad_pcb" => ("kicad_pcb", SEXPR_BOARD_FILE_VERSION),
        "kicad_mod" => ("kicad_mod", SEXPR_BOARD_FILE_VERSION),
        "kicad_sch" => ("kicad_sch", sch::SEXPR_SCHEMATIC_FILE_VERSION),
        "kicad_sym" => ("kicad_sym", sch::SEXPR_SYMBOL_LIB_FILE_VERSION),
        _ => return None,
    };
    let version = header_version(&fs::read_to_string(path).ok()?)?;
    (version > known).then_some(kind)
}

fn check(kind: &str, source: &str) -> Result<bool, String> {
    let written = match kind {
        "kicad_pcb" => {
            let mut board = pcb::parse_board(source).map_err(|e| e.to_string())?;
            let written = pcb::write_board(&board);
            identical(source, &written)?;
            board.title_block.title.push_str(" edited");
            let edited = pcb::write_board(&board);
            pcb::parse_board(&edited).map_err(|e| format!("edited file: {e}"))?;
            edited
        }
        "kicad_mod" => {
            let mut footprint = pcb::parse_footprint(source).map_err(|e| e.to_string())?;
            identical(source, &pcb::write_footprint(&footprint))?;
            footprint.lib_description.push_str(" edited");
            let edited = pcb::write_footprint(&footprint);
            pcb::parse_footprint(&edited).map_err(|e| format!("edited file: {e}"))?;
            edited
        }
        "kicad_sch" => {
            let mut screen = sch::parse_schematic(source).map_err(|e| e.to_string())?;
            identical(source, &sch::write_schematic(&screen))?;
            screen.title_block.title.push_str(" edited");
            let edited = sch::write_schematic(&screen);
            sch::parse_schematic(&edited).map_err(|e| format!("edited file: {e}"))?;
            edited
        }
        _ => {
            let library = sch::parse_symbol_lib(source).map_err(|e| e.to_string())?;
            identical(source, &sch::write_symbol_lib(&library))?;
            return Ok(false);
        }
    };
    kept(source, &written)?;
    Ok(true)
}

fn identical(source: &str, written: &str) -> Result<(), String> {
    if source == written {
        return Ok(());
    }
    let line = source.lines().zip(written.lines()).position(|(a, b)| a != b).map_or_else(|| source.lines().count().min(written.lines().count()), |i| i);
    Err(format!(
        "differs at line {}: {:?} became {:?}",
        line + 1,
        source.lines().nth(line).unwrap_or(""),
        written.lines().nth(line).unwrap_or("")
    ))
}

fn kept(source: &str, edited: &str) -> Result<(), String> {
    let (before, after) = (heads(source), heads(edited));
    let lost: Vec<String> = before.iter().filter(|(name, count)| after.get(*name).copied().unwrap_or(0) < **count).map(|(name, _)| name.clone()).collect();
    if lost.is_empty() { Ok(()) } else { Err(format!("an edit dropped: {}", lost.join(", "))) }
}

fn heads(text: &str) -> BTreeMap<String, usize> {
    let mut heads = BTreeMap::new();
    for part in text.split('(').skip(1) {
        let name: String = part.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
        *heads.entry(name).or_insert(0) += 1;
    }
    heads
}
