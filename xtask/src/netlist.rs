use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::Duration;
use std::fs;

use kelvin_engine::jobs::SchNetlistFormat;
use crate::fs_util::{corpus_name, copy_writable, kicad_ref, oracle_dir};
use crate::oracle_run::{is_known_failure, run_logged};
use kelvin_engine::sch;

const PYTHON_BOM: &str = "pythonbom";

const FORMATS: [(&str, Option<SchNetlistFormat>); 9] = [
    ("kicadsexpr", Some(SchNetlistFormat::KicadSexpr)),
    ("kicadxml", Some(SchNetlistFormat::KicadXml)),
    ("orcadpcb2", Some(SchNetlistFormat::OrcadPcb2)),
    ("cadstar", Some(SchNetlistFormat::Cadstar)),
    ("pads", Some(SchNetlistFormat::Pads)),
    ("allegro", Some(SchNetlistFormat::Allegro)),
    ("spice", Some(SchNetlistFormat::Spice)),
    ("spicemodel", Some(SchNetlistFormat::SpiceModel)),
    (PYTHON_BOM, None),
];

fn export(root: &Path, format: Option<SchNetlistFormat>) -> Result<String, String> {
    match format {
        Some(format) => sch::netlist::export_file(root, format, &[]),
        None => sch::netlist::export_python_bom(root),
    }
}

const SKIPPED_EXTENSIONS: [&str; 22] = [
    "kicad_pcb", "kicad_pcb-bak", "kicad_mod", "step", "stp", "wrl", "gbr", "gbrjob", "drl", "png", "jpg", "jpeg", "pdf",
    "svg", "zip", "gz", "7z", "ps", "dxf", "idf", "emn", "kicad_dru",
];

#[derive(Default)]
struct Tally {
    equal: usize,
    different: Vec<(String, String)>,
    kicad_failed: Vec<String>,
    kelvin_failed: Vec<(String, String)>,
}

impl Tally {
    fn new_kicad_failures(&self, format: &str) -> Vec<&String> {
        self.kicad_failed.iter().filter(|path| !is_known_failure(&format!("netlist {format}"), path)).collect()
    }
}

fn failure_reason(path: &str, format: &str) -> String {
    let failed = oracle_dir("netlist").join(format).join(path).with_extension(format!("kicad_sch.{format}.failed"));
    fs::read_to_string(failed).ok().and_then(|text| text.lines().find(|line| !line.trim().is_empty()).map(|line| line.trim().to_owned())).unwrap_or_default()
}

pub fn compare(args: &[&str]) -> ExitCode {
    let (formats, filter) = select(args);
    let roots = project_roots();
    let mut failed = false;
    for (name, format) in formats {
        let mut tally = Tally::default();
        for root in roots.iter().filter(|root| filter.is_none_or(|f| corpus_name(root).contains(f))) {
            let expected = match oracle(root, name) {
                Ok(Some(text)) => text,
                Ok(None) => {
                    tally.kicad_failed.push(corpus_name(root));
                    continue;
                }
                Err(error) => {
                    tally.kelvin_failed.push((corpus_name(root), format!("oracle: {error}")));
                    continue;
                }
            };
            match export(root, format) {
                Ok(written) => {
                    let written = normalize(&written, &kicad_ref());
                    let expected = normalize(&expected, &shared_work());
                    match first_difference(&written, &expected) {
                        None => tally.equal += 1,
                        Some(reason) => tally.different.push((corpus_name(root), reason)),
                    }
                }
                Err(error) => tally.kelvin_failed.push((corpus_name(root), error.to_string())),
            }
        }
        println!(
            "{name}: equal {}, different {}, kicad failed {} ({} not known), kelvin failed {}",
            tally.equal,
            tally.different.len(),
            tally.kicad_failed.len(),
            tally.new_kicad_failures(name).len(),
            tally.kelvin_failed.len()
        );
        for (path, reason) in &tally.different {
            println!("  DIFF {path}: {reason}");
        }
        for (path, reason) in &tally.kelvin_failed {
            println!("  KELVIN {path}: {reason}");
        }
        for path in &tally.kicad_failed {
            let known = if is_known_failure(&format!("netlist {name}"), path) { "known" } else { "NEW" };
            println!("  KICAD {known} {path}: {}", failure_reason(path, name));
        }
        failed |= !tally.different.is_empty() || !tally.kelvin_failed.is_empty() || !tally.new_kicad_failures(name).is_empty();
    }
    println!("{}", crate::oracle_run::child_process_line());
    if failed { ExitCode::FAILURE } else { ExitCode::SUCCESS }
}

pub fn fill_oracle(args: &[&str]) -> ExitCode {
    let (formats, filter) = select(args);
    let roots = project_roots();
    for (name, _) in formats {
        let (mut stored, mut failed) = (0, 0);
        for root in roots.iter().filter(|root| filter.is_none_or(|f| corpus_name(root).contains(f))) {
            match oracle(root, name) {
                Ok(Some(_)) => stored += 1,
                Ok(None) => failed += 1,
                Err(error) => {
                    println!("ERROR {}: {error}", corpus_name(root));
                    failed += 1;
                }
            }
        }
        println!("{name}: stored {stored}, kicad failed {failed}");
    }
    ExitCode::SUCCESS
}

pub fn write_one(format: &str, path: &Path) -> ExitCode {
    let Some((_, format)) = FORMATS.iter().find(|(name, _)| *name == format) else {
        eprintln!("unknown format {format}");
        return ExitCode::FAILURE;
    };
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    match export(&path, *format) {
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

fn select<'a>(args: &[&'a str]) -> (Vec<(&'static str, Option<SchNetlistFormat>)>, Option<&'a str>) {
    let mut formats: Vec<(&'static str, Option<SchNetlistFormat>)> = Vec::new();
    let mut filter = None;
    for arg in args {
        match FORMATS.iter().find(|(name, _)| name == arg) {
            Some(format) => formats.push(*format),
            None => filter = Some(*arg),
        }
    }
    if formats.is_empty() {
        formats = FORMATS.to_vec();
    }
    (formats, filter)
}

fn shared_work() -> PathBuf {
    oracle_dir("netlist").join("work")
}

fn work_root() -> PathBuf {
    crate::private_work(shared_work())
}

fn root_forms(root: &Path) -> [String; 3] {
    let root = root.to_string_lossy().to_string();
    [root.replace('/', "\\").replace('\\', "\\\\"), root.replace('/', "\\"), root.replace('\\', "/")]
}

fn shared_paths(text: &str) -> String {
    let (private, shared) = (root_forms(&work_root()), root_forms(&shared_work()));
    private.iter().zip(&shared).fold(text.to_string(), |text, (from, to)| replace_ignore_ascii_case(&text, from, to))
}

fn project_roots() -> Vec<PathBuf> {
    let files = super::corpus(&["kicad_sch"]);
    let mut sub_sheets = BTreeSet::new();
    for file in &files {
        let Ok(source) = fs::read_to_string(file) else { continue };
        let Ok(screen) = sch::parse_schematic(&source) else { continue };
        let dir = file.parent().expect("a file has a directory");
        for sheet in screen.sheets() {
            let child = lexical_normalize(&dir.join(sheet.file_name()));
            if child != *file {
                sub_sheets.insert(child);
            }
        }
    }
    files.into_iter().filter(|file| file.with_extension("kicad_pro").exists() || !sub_sheets.contains(file)).collect()
}

fn lexical_normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

fn oracle(root: &Path, format: &str) -> Result<Option<String>, String> {
    let relative = root.strip_prefix(kicad_ref()).map_err(|_| "not a corpus file".to_string())?;
    let out = oracle_dir("netlist").join(format).join(relative).with_extension(format!("kicad_sch.{format}"));
    let failed = out.with_extension(format!("{format}.failed"));
    if failed.exists() {
        return Ok(None);
    }
    if !out.exists() {
        mirror_corpus()?;
        let work = work_root().join(relative);
        let produced = work.with_extension(format!("kicad_sch.{format}"));
        let _ = fs::remove_file(&produced);
        let mut command = crate::kicad_cli::command();
        if format == PYTHON_BOM {
            command.args(["sch", "export", "python-bom", "--output"]);
        } else {
            command.args(["sch", "export", "netlist", "--format", format, "--output"]);
        }
        command.arg(&produced).arg(&work);
        let report = run_oracle(&mut command, &produced, &work.with_extension("log"), ORACLE_LIMIT);
        fs::create_dir_all(out.parent().expect("a file has a parent")).map_err(|e| e.to_string())?;
        match report {
            Ok(text) => {
                let temporary = out.with_extension(format!("{format}.tmp-{}", std::process::id()));
                fs::write(&temporary, shared_paths(&text)).map_err(|e| e.to_string())?;
                crate::publish_file(&temporary, &out).map_err(|e| e.to_string())?;
                let _ = fs::remove_file(&produced);
            }
            Err(message) => {
                let temporary = failed.with_extension(format!("failed.tmp-{}", std::process::id()));
                fs::write(&temporary, message).map_err(|e| e.to_string())?;
                crate::publish_file(&temporary, &failed).map_err(|e| e.to_string())?;
                return Ok(None);
            }
        }
    }
    let bytes = fs::read(&out).map_err(|e| e.to_string())?;
    Ok(Some(String::from_utf8_lossy(&bytes).replace("\r\n", "\n")))
}

const ORACLE_LIMIT: Duration = Duration::from_secs(180);

pub(crate) fn run_oracle(command: &mut Command, produced: &Path, log: &Path, limit: Duration) -> Result<String, String> {
    run_logged(command, log, limit).map_err(|reason| format!("kicad-cli {reason}"))?;
    match fs::read(produced) {
        Ok(bytes) if !bytes.is_empty() => Ok(String::from_utf8_lossy(&bytes).into_owned()),
        Ok(_) => Err(format!("kicad-cli ended with exit code 0 and left {} empty", produced.display())),
        Err(_) => Err(format!("kicad-cli ended with exit code 0 and wrote no {}", produced.display())),
    }
}

pub(crate) fn run_captured(command: &mut Command, log: &Path, limit: Duration) -> Option<(bool, String)> {
    let file = fs::File::create(log).ok()?;
    let copy = file.try_clone().ok()?;
    command.stdin(Stdio::null()).stdout(file).stderr(copy);
    let mut child = command.spawn().ok()?;
    let started = std::time::Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() < limit => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                crate::count_child_end(None);
                return None;
            }
        }
    };
    crate::count_child_end(Some(status));
    let text = fs::read(log).map(|bytes| String::from_utf8_lossy(&bytes).into_owned()).unwrap_or_default();
    let _ = fs::remove_file(log);
    Some((status.success(), text))
}

fn mirror_corpus() -> Result<(), String> {
    let marker = work_root().join(".mirrored");
    if marker.exists() {
        return Ok(());
    }
    let root = kicad_ref();
    let mut pending = vec![root.join("demos"), root.join("qa/data")];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?.flatten() {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
                continue;
            }
            let extension = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
            let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
            if SKIPPED_EXTENSIONS.contains(&extension.as_str()) || size > 8_000_000 {
                continue;
            }
            let copy = work_root().join(path.strip_prefix(&root).expect("corpus files are under the reference root"));
            fs::create_dir_all(copy.parent().expect("a file has a parent")).map_err(|e| e.to_string())?;
            copy_writable(&path, &copy).map_err(|e| e.to_string())?;
        }
    }
    fs::write(&marker, "").map_err(|e| e.to_string())
}

pub(crate) fn normalize(text: &str, root: &Path) -> String {
    let root = root.to_string_lossy().to_string();
    let forms = [root.replace('/', "\\").replace('\\', "\\\\"), root.replace('/', "\\"), root.replace('\\', "/")];
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let mut line = line.to_string();
        for form in &forms {
            line = replace_ignore_ascii_case(&line, form, "<ROOT>");
        }
        let trimmed = line.trim_start();
        if trimmed.starts_with("(date ") || trimmed.starts_with("(tool ") || trimmed.starts_with("<date>") || trimmed.starts_with("<tool>") {
            line = format!("{}<run>", &line[..line.len() - trimmed.len()]);
        }
        out.push_str(&mask_timestamps(&mask_cache_folder(&line)));
        out.push('\n');
    }
    out
}

fn mask_cache_folder(line: &str) -> String {
    const MARK: &str = "/KiCad/10.0/ibis/";
    let slashed = line.replace('\\', "/");
    match (slashed.find(MARK), slashed.find('"')) {
        (Some(at), Some(quote)) if quote < at => format!("{}<CACHE>{}", &slashed[..=quote], &slashed[at..]),
        _ => line.to_string(),
    }
}

fn replace_ignore_ascii_case(text: &str, from: &str, to: &str) -> String {
    let lower_text = text.to_ascii_lowercase();
    let lower_from = from.to_ascii_lowercase();
    let mut out = String::new();
    let mut at = 0;
    while let Some(found) = lower_text[at..].find(&lower_from) {
        out.push_str(&text[at..at + found]);
        out.push_str(to);
        at += found + from.len();
    }
    out.push_str(&text[at..]);
    out
}

fn mask_timestamps(line: &str) -> String {
    let bytes = line.as_bytes();
    let pattern = b"dddd-dd-ddTdd:dd:dd";
    let mut out = String::new();
    let mut at = 0;
    let mut copied = 0;
    while at + pattern.len() <= bytes.len() {
        let matches = pattern.iter().zip(&bytes[at..]).all(|(p, b)| if *p == b'd' { b.is_ascii_digit() } else { p == b });
        if matches {
            out.push_str(&line[copied..at]);
            out.push_str("<time>");
            at += pattern.len();
            copied = at;
        } else {
            at += 1;
        }
    }
    out.push_str(&line[copied..]);
    out
}

pub(crate) fn first_difference(written: &str, expected: &str) -> Option<String> {
    if written == expected {
        return None;
    }
    let mut written_lines = written.lines();
    let mut expected_lines = expected.lines();
    let mut line = 1;
    loop {
        match (written_lines.next(), expected_lines.next()) {
            (Some(a), Some(b)) if a == b => line += 1,
            (a, b) => {
                return Some(format!(
                    "line {line}: wrote {:?}, expected {:?}",
                    a.unwrap_or("<end>").trim(),
                    b.unwrap_or("<end>").trim()
                ));
            }
        }
    }
}

