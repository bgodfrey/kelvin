use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use kelvin_engine::core::Engine;
use kelvin_engine::sch;
use serde_json::Value;

use crate::fs_util::{copy_writable, kicad_ref};
use crate::sch::{file_version, matches_upgraded, upgraded_schematic};

struct Checked {
    root: bool,
    text: Result<(), String>,
    aliases: Aliases,
}

enum Aliases {
    None,
    Kept { written: bool },
    Lost(String),
}

#[derive(Default)]
struct Tally {
    same: [usize; 2],
    different: [Vec<(String, String)>; 2],
    errors: Vec<(String, String)>,
    kept: usize,
    projects_written: usize,
    lost: Vec<(String, String)>,
    skipped: usize,
}

const KNOWN: &str = include_str!("../fixtures/sch-open-save/known.txt");

pub fn run(filter: Option<&str>) -> ExitCode {
    let work_root = std::env::temp_dir().join(format!("kelvin-open-save-{}", std::process::id()));
    let mut tally = Tally::default();
    for (path, display) in crate::corpus_cases(&["kicad_sch"], filter) {
        let old = fs::read_to_string(&path).map_err(|error| error.to_string()).and_then(|source| file_version(&source.replace("\r\n", "\n")));
        match old {
            Ok(version) if version < sch::SEXPR_SCHEMATIC_FILE_VERSION => {}
            Ok(_) => {
                tally.skipped += 1;
                continue;
            }
            Err(error) => {
                tally.errors.push((display, error));
                continue;
            }
        }
        let work = work_root.join(&display);
        let top = work_root.join(display.split('/').next().unwrap_or_default());
        match check(&path, &work_root, &work) {
            Ok(checked) => {
                let kind = usize::from(!checked.root);
                match checked.text {
                    Ok(()) => tally.same[kind] += 1,
                    Err(reason) => tally.different[kind].push((display.clone(), reason)),
                }
                match checked.aliases {
                    Aliases::None => {}
                    Aliases::Kept { written } => {
                        tally.kept += 1;
                        tally.projects_written += usize::from(written);
                    }
                    Aliases::Lost(reason) => tally.lost.push((display, reason)),
                }
            }
            Err(reason) => tally.errors.push((display, reason)),
        }
        let _ = fs::remove_dir_all(top);
    }
    report(&tally, filter.is_none())
}

fn report(tally: &Tally, whole_corpus: bool) -> ExitCode {
    let total = tally.same.iter().sum::<usize>() + tally.different.iter().map(Vec::len).sum::<usize>() + tally.errors.len();
    println!("older than KiCad 10: {total} files (KiCad 10 files skipped: {})", tally.skipped);
    for (kind, name) in ["files with their own project file", "files without a project file"].iter().enumerate() {
        println!("{name}: open and save equal kicad-cli sch upgrade: {}, different: {}", tally.same[kind], tally.different[kind].len());
    }
    println!(
        "files with bus aliases: kept in the project file: {} (project file written: {}), lost: {}; errors: {}",
        tally.kept,
        tally.projects_written,
        tally.lost.len(),
        tally.errors.len()
    );
    let known: BTreeSet<&str> = KNOWN.lines().filter(|line| !line.is_empty()).collect();
    let mut seen = BTreeSet::new();
    let mut new = 0;
    let mut show = |label: &str, path: &str, reason: &str| {
        let entry = format!("{label} {path}");
        let is_known = known.contains(entry.as_str());
        new += usize::from(!is_known && label != "DIFF no-project");
        println!("{}{entry}: {reason}", if is_known { "known " } else { "" });
        seen.insert(entry);
    };
    for (kind, label) in ["DIFF with-project", "DIFF no-project"].iter().enumerate() {
        for (path, reason) in &tally.different[kind] {
            show(label, path, reason);
        }
    }
    for (path, reason) in &tally.lost {
        show("LOST", path, reason);
    }
    for (path, reason) in &tally.errors {
        println!("ERROR {path}: {reason}");
    }
    let gone: Vec<&&str> = known.iter().filter(|entry| whole_corpus && !seen.contains(**entry)).collect();
    for entry in &gone {
        println!("NO LONGER DIFFERENT {entry}");
    }
    println!(
        "against the known list (xtask/fixtures/sch-open-save/known.txt, {} entries): new {new}, no longer different {}{}",
        known.len(),
        gone.len(),
        if whole_corpus { "" } else { " (not counted on a filtered run)" }
    );
    if new == 0 && tally.errors.is_empty() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

fn copy_hierarchy(path: &Path, work_root: &Path) -> Result<Vec<PathBuf>, String> {
    let loaded = sch::eeschema_helpers::load_schematic(path).map_err(|error| error.to_string())?;
    let mut files: Vec<PathBuf> = loaded.schematic.screens.iter().map(|screen| screen.file.clone()).filter(|file| file.is_file()).collect();
    files.push(path.with_extension("kicad_pro"));
    let mut copied = Vec::new();
    for file in files.into_iter().filter(|file| file.is_file()) {
        let relative = file.strip_prefix(kicad_ref()).map_err(|_| format!("{} is outside the corpus", file.display()))?;
        let copy = work_root.join(relative);
        fs::create_dir_all(copy.parent().ok_or("a file has a directory")?).map_err(|error| error.to_string())?;
        copy_writable(&file, &copy).map_err(|error| error.to_string())?;
        copied.push(file);
    }
    Ok(copied)
}

fn alias_names(files: &[PathBuf]) -> BTreeSet<String> {
    let parsed = files.iter().filter(|file| file.extension().is_some_and(|ext| ext == "kicad_sch")).filter_map(|file| fs::read_to_string(file).ok());
    parsed.filter_map(|text| sch::parse_schematic(&text).ok()).flat_map(|screen| screen.bus_aliases).map(|alias| alias.name).collect()
}

fn without_top_level_embedded(text: &str) -> String {
    let mut out = String::new();
    let mut skipping = false;
    for line in text.split_inclusive('\n') {
        if line.starts_with("\t(embedded_fonts ") {
            continue;
        }
        if line.starts_with("\t(embedded_files") {
            skipping = !line.trim_end().ends_with(')');
            continue;
        }
        if skipping {
            skipping = !(line.starts_with("\t)"));
            continue;
        }
        out.push_str(line);
    }
    out
}

fn check(path: &Path, work_root: &Path, work: &Path) -> Result<Checked, String> {
    let copied = copy_hierarchy(path, work_root).map_err(|error| format!("copy: {error}"))?;
    let expected = upgraded_schematic(path).map_err(|error| format!("kicad-cli: {error}"))?;
    let mut engine = Engine::open(work).map_err(|error| format!("open: {error}"))?;
    let written = engine.save().map_err(|error| format!("save: {error}"))?;
    let text = fs::read_to_string(work).map_err(|error| format!("the saved file: {error}"))?;
    let source = fs::read_to_string(path).unwrap_or_default().replace("\r\n", "\n");
    let project = work.with_extension("kicad_pro");
    let text = matches_upgraded(&without_top_level_embedded(&text), &expected, &source);
    let names = alias_names(&copied);
    let aliases = if names.is_empty() {
        Aliases::None
    } else if !project.is_file() {
        Aliases::Lost(format!("{} bus aliases and no project file to keep them in", names.len()))
    } else {
        let saved: Value = serde_json::from_str(&fs::read_to_string(&project).map_err(|error| error.to_string())?).map_err(|error| error.to_string())?;
        let kept: BTreeSet<String> = saved["schematic"]["bus_aliases"].as_object().map(|aliases| aliases.keys().cloned().collect()).unwrap_or_default();
        let lost: Vec<&String> = names.difference(&kept).collect();
        match lost.is_empty() {
            true => Aliases::Kept { written: written.iter().any(|file| file.extension().is_some_and(|ext| ext == "kicad_pro")) },
            false => Aliases::Lost(format!("the project file lost bus aliases {lost:?}")),
        }
    };
    Ok(Checked { root: project.is_file(), text, aliases })
}
