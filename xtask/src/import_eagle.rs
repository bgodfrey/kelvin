use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::Duration;

use kelvin_engine::import::common::wx_log::WxLog;
use kelvin_engine::import::eagle::sch_io_eagle::{can_read_schematic_file, load_schematic_file};
use kelvin_engine::import::eagle::xml::{parse_document, XmlNode};
use kelvin_engine::sch::items::LineLayer;
use kelvin_engine::sch::screen::SchItem;
use kelvin_engine::sch::hierarchy::Schematic;
use kelvin_engine::sch::{parse_schematic, parse_symbol_lib, write_screen, write_symbol_lib, Screen, SymbolLib};

use crate::fs_util::{files_under, has_extension, oracle_dir, ref_dir};
use crate::import_easyeda::first_line_difference;
use crate::import_gate::{file_name, file_stem, resave_page, Tally};

const RESAVE_LIMIT: Duration = Duration::from_secs(600);

pub(crate) const CORPUS_DIRS: &[&str] = &["kicad/qa/data/eeschema/io/eagle", "kicad/qa/data/pcbnew/plugins/eagle"];

fn corpus() -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = CORPUS_DIRS.iter().flat_map(|dir| files_under(&ref_dir().join(dir))).filter(|path| has_extension(path, &["sch"])).collect();
    files.sort();
    files
}

pub(crate) fn safe_name(name: &str) -> String {
    name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' }).collect()
}

pub fn run(args: &[&str]) -> ExitCode {
    match args {
        ["sch", rest @ ..] if rest.len() <= 1 => sch_compare(rest.first().copied()),
        ["project", rest @ ..] if rest.len() <= 1 => crate::import_eagle_project::project_compare(rest.first().copied()),
        _ => {
            eprintln!("usage: cargo xtask import-eagle (sch | project) [filter]");
            ExitCode::FAILURE
        }
    }
}

pub(crate) type ItemCounts = [usize; 4];

fn children<'a>(node: &'a XmlNode, name: &'a str) -> impl Iterator<Item = &'a XmlNode> {
    node.children.iter().filter(move |child| child.name == name)
}

fn grandchildren<'a>(node: &'a XmlNode, list: &'a str, name: &'a str) -> impl Iterator<Item = &'a XmlNode> {
    children(node, list).flat_map(move |list| children(list, name))
}

fn source_counts(file: &Path) -> Result<Vec<ItemCounts>, String> {
    let text = String::from_utf8_lossy(&fs::read(file).map_err(|error| error.to_string())?).into_owned();
    let root = parse_document(&text).map_err(|error| error.to_string())?;
    let schematic = root.child("drawing").and_then(|drawing| drawing.child("schematic")).ok_or("no schematic")?;
    let mut pages = Vec::new();
    for sheet in grandchildren(schematic, "sheets", "sheet") {
        let segments: Vec<&XmlNode> = grandchildren(sheet, "nets", "net")
            .chain(grandchildren(sheet, "busses", "bus"))
            .flat_map(|net| children(net, "segment"))
            .collect();
        let lines = segments
            .iter()
            .flat_map(|segment| children(segment, "wire"))
            .filter(|wire| matches!(wire.attr("layer"), "91" | "92"))
            .count();
        let junctions = segments.iter().map(|segment| children(segment, "junction").count()).sum();
        let labels = segments.iter().map(|segment| children(segment, "label").count()).sum();
        pages.push([grandchildren(sheet, "instances", "instance").count(), lines, junctions, labels]);
    }
    Ok(pages)
}

pub(crate) fn screen_counts(screen: &Screen) -> ItemCounts {
    let mut counts = [0; 4];
    for item in &screen.items {
        match item {
            SchItem::Symbol(_) => counts[0] += 1,
            SchItem::Line(line) if line.layer != LineLayer::Notes => counts[1] += 1,
            SchItem::Junction(_) => counts[2] += 1,
            SchItem::Label(_) => counts[3] += 1,
            _ => {}
        }
    }
    counts
}

pub(crate) fn kicad_resave(kind: &str, dir: &Path, name: &str, text: &str, expected: &str) -> Option<String> {
    fs::create_dir_all(dir).expect("create a private directory");
    let copy = dir.join(name);
    fs::write(&copy, text).expect("write the copy for KiCad");
    let written = fs::metadata(&copy).and_then(|meta| meta.modified()).ok();
    let log = dir.join(format!("{name}.log"));
    let mut command = crate::kicad_cli::command();
    command.args([kind, "upgrade", "--force"]).arg(&copy);
    resave(command, &copy, &log, written, name, expected, RESAVE_LIMIT)
}

fn resave(mut command: Command, copy: &Path, log: &Path, written: Option<std::time::SystemTime>, name: &str, expected: &str, limit: Duration) -> Option<String> {
    command.stdout(Stdio::from(fs::File::create(log).expect("create the log"))).stderr(Stdio::null());
    if let Err(reason) = crate::oracle_run::run_oracle_writing(&mut command, limit, copy) {
        return Some(format!("kicad-cli upgrade of {name}: {reason}"));
    }
    if fs::metadata(copy).and_then(|meta| meta.modified()).ok() == written {
        return Some(format!("KiCad did not re-save {name}: {}", fs::read_to_string(log).unwrap_or_default().trim()));
    }
    let resaved = fs::read_to_string(copy).unwrap_or_default();
    first_line_difference(expected, &resaved)
        .map(|(line, ours, theirs)| format!("KiCad's re-save of {name} differs at line {line}: ours {ours:?}, KiCad {theirs:?}"))
}

pub(crate) fn check_import(schematic: &Schematic, library_name: &str, library: &SymbolLib, private: &Path, problems: &mut Vec<String>) -> Vec<ItemCounts> {
    let mut counts = Vec::new();
    for (index, loaded) in schematic.screens.iter().enumerate() {
        let page_name = file_name(&loaded.file);
        if page_name.is_empty() {
            counts.push(screen_counts(&loaded.screen));
            continue;
        }
        let context = schematic.save_context(index);
        let text = write_screen(&loaded.screen, &context);
        match parse_schematic(&text) {
            Ok(reread) => {
                if let Some((line, a, b)) = first_line_difference(&text, &write_screen(&reread, &context)) {
                    problems.push(format!("Kelvin's re-save of {page_name} differs at line {line}: {a:?} / {b:?}"));
                }
            }
            Err(error) => problems.push(format!("Kelvin cannot read {page_name}: {error}")),
        }
        fs::create_dir_all(private).expect("create a private directory");
        fs::write(private.join(&page_name), &text).expect("write the page");
        problems.extend(resave_page(&private.join(format!("kicad-{}", index + 1)), &schematic.project_name, &page_name, &text));
        counts.push(screen_counts(&loaded.screen));
    }
    let library_file = format!("{library_name}.kicad_sym");
    let library_text = write_symbol_lib(library);
    match parse_symbol_lib(&library_text) {
        Ok(reread) => {
            if let Some((line, a, b)) = first_line_difference(&library_text, &write_symbol_lib(&reread)) {
                problems.push(format!("Kelvin's re-save of {library_file} differs at line {line}: {a:?} / {b:?}"));
            }
        }
        Err(error) => problems.push(format!("Kelvin cannot read {library_file}: {error}")),
    }
    fs::write(private.join(&library_file), &library_text).expect("write the library");
    problems.extend(kicad_resave("sym", &private.join("kicad-lib"), &library_file, &library_text, &library_text));
    counts
}

fn sch_compare(filter: Option<&str>) -> ExitCode {
    let mut tally = Tally::default();
    for file in corpus() {
        let name = file_name(&file);
        if filter.is_some_and(|f| !name.contains(f)) {
            continue;
        }
        if !can_read_schematic_file(&file) {
            tally.refuse(&name, "not an Eagle schematic");
            continue;
        }
        let private = oracle_dir("import-eagle").join(safe_name(&name));
        let _ = fs::remove_dir_all(&private);
        let stem = file_stem(&file);
        let mut log = WxLog::default();
        let imported = match load_schematic_file(&file, &private, &stem, &mut log) {
            Ok(imported) => imported,
            Err(error) => {
                tally.fail(&name, format_args!("the import fails: {error}"));
                continue;
            }
        };
        let mut problems = Vec::new();
        let counts = check_import(&imported.schematic, &imported.library_name, &imported.library, &private, &mut problems);
        match source_counts(&file) {
            Ok(pages) => {
                for (index, ours) in counts.iter().enumerate() {
                    match pages.get(index) {
                        Some(theirs) if ours[..3] == theirs[..3] && ours[3] >= theirs[3] => {}
                        theirs => problems.push(format!("page {}: items {ours:?}, source {theirs:?}", index + 1)),
                    }
                }
            }
            Err(error) => problems.push(format!("source counts: {error}")),
        }
        let markers = imported.bus_entry_needed.len();
        tally.case(&name, &problems, format_args!("pages {}, items {counts:?}, bus entry markers {markers}, log lines {}", counts.len(), log.lines.len()));
    }
    let code = tally.finish("import-eagle sch", "not an Eagle schematic");
    println!("{}", crate::oracle_run::child_process_line());
    code
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::oracle_run::dying::{exits_with, hangs};

    #[test]
    fn a_kicad_resave_that_ends_early_or_leaves_the_file_alone_is_a_named_failure() {
        let folder = crate::oracle_run::fakes::scratch("import-eagle");
        let (copy, log) = (folder.join("page.kicad_sch"), folder.join("page.log"));
        fs::write(&copy, "(kicad_sch)\n").unwrap();
        let written = fs::metadata(&copy).and_then(|meta| meta.modified()).ok();
        let within = |command, limit| resave(command, &copy, &log, written, "page", "(kicad_sch)\n", limit).unwrap();
        let problem = |command| within(command, Duration::from_secs(60));
        assert!(within(hangs(), Duration::from_millis(600)).contains("time limit"));
        assert!(problem(exits_with(2)).contains("exit code 2"));
        assert!(problem(exits_with(0)).contains("did not re-save"));
        fs::write(&copy, "").unwrap();
        assert!(problem(exits_with(0)).contains("is empty"));
        let _ = fs::remove_dir_all(&folder);
    }
}
