use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use std::{env, fs, thread};

use serde_json::Value;

use crate::fs_util::{copy_tree, relative_files};
use crate::pcb::{mask_new_uuids, same_but_pointer_order, uuids};
use crate::plot::Class;

const KICAD_LIMIT: Duration = Duration::from_secs(180);
const KELVIN_LIMIT: Duration = Duration::from_secs(300);
const PLOT_LAYERS: &str = "F.Cu,In1.Cu,B.Cu,F.SilkS,B.SilkS,F.Mask,B.Mask,F.Paste,Edge.Cuts,F.Fab,B.Fab,Dwgs.User,F.CrtYd";
const GERBER_LAYERS: &str = "F.Cu,In1.Cu,In2.Cu,In30.Cu,B.Cu,F.SilkS,B.SilkS,F.Mask,B.Mask,F.Paste,B.Paste,Edge.Cuts,F.Fab,B.Fab,Dwgs.User";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Board,
    Schematic,
    SymbolLib,
    FootprintLib,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Compare {
    Rewritten,
    DrcReport,
    ErcReport,
    Netlist,
    Fabrication,
    Plot(&'static str),
    Snapshot,
}

struct Job {
    name: &'static str,
    args: &'static [&'static str],
    compare: Compare,
    out: &'static str,
}

const BOARD_JOBS: &[Job] = &[
    Job { name: "upgrade", args: &["pcb", "upgrade", "--force", "{in}"], compare: Compare::Rewritten, out: "" },
    Job { name: "drc", args: &["pcb", "drc", "--severity-all", "--schematic-parity", "--refill-zones", "--save-board", "--format", "json", "--output", "out/drc.json", "{in}"], compare: Compare::DrcReport, out: "out/drc.json" },
    Job { name: "gerbers", args: &["pcb", "export", "gerbers", "--layers", GERBER_LAYERS, "-o", "out/", "{in}"], compare: Compare::Fabrication, out: "out" },
    Job { name: "drill", args: &["pcb", "export", "drill", "-o", "out/", "{in}"], compare: Compare::Fabrication, out: "out" },
    Job { name: "pos", args: &["pcb", "export", "pos", "-o", "out/pos.txt", "{in}"], compare: Compare::Fabrication, out: "out" },
    Job { name: "ipcd356", args: &["pcb", "export", "ipcd356", "-o", "out/netlist.d356", "{in}"], compare: Compare::Fabrication, out: "out" },
    Job { name: "svg", args: &["pcb", "export", "svg", "--mode-multi", "--layers", PLOT_LAYERS, "-o", "out/", "{in}"], compare: Compare::Plot("svg"), out: "out" },
    Job { name: "pdf", args: &["pcb", "export", "pdf", "--mode-separate", "--layers", PLOT_LAYERS, "-o", "out/", "{in}"], compare: Compare::Plot("pdf"), out: "out" },
    Job { name: "snap", args: &[], compare: Compare::Snapshot, out: "" },
];

const SCH_JOBS: &[Job] = &[
    Job { name: "upgrade", args: &["sch", "upgrade", "--force", "{in}"], compare: Compare::Rewritten, out: "" },
    Job { name: "erc", args: &["sch", "erc", "--severity-all", "--format", "json", "--output", "out/erc.json", "{in}"], compare: Compare::ErcReport, out: "out/erc.json" },
    Job { name: "netlist", args: &["sch", "export", "netlist", "-o", "out/netlist.net", "{in}"], compare: Compare::Netlist, out: "out/netlist.net" },
    Job { name: "netlist-xml", args: &["sch", "export", "netlist", "--format", "kicadxml", "-o", "out/netlist.xml", "{in}"], compare: Compare::Netlist, out: "out/netlist.xml" },
    Job { name: "bom", args: &["sch", "export", "bom", "-o", "out/bom.csv", "{in}"], compare: Compare::Fabrication, out: "out" },
    Job { name: "svg", args: &["sch", "export", "svg", "-o", "out/", "{in}"], compare: Compare::Plot("svg"), out: "out" },
    Job { name: "pdf", args: &["sch", "export", "pdf", "-o", "out/plot.pdf", "{in}"], compare: Compare::Plot("pdf"), out: "out" },
    Job { name: "snap", args: &[], compare: Compare::Snapshot, out: "" },
];

const SYMBOL_JOBS: &[Job] = &[
    Job { name: "upgrade", args: &["sym", "upgrade", "--force", "{in}"], compare: Compare::Rewritten, out: "" },
    Job { name: "svg", args: &["sym", "export", "svg", "-o", "out/", "{in}"], compare: Compare::Plot("svg"), out: "out" },
];

const FOOTPRINT_JOBS: &[Job] = &[
    Job { name: "upgrade", args: &["fp", "upgrade", "--force", "{in}"], compare: Compare::Rewritten, out: "" },
    Job { name: "svg", args: &["fp", "export", "svg", "-o", "out/", "{in}"], compare: Compare::Plot("svg"), out: "out" },
];

struct Case {
    id: String,
    group: String,
    work: String,
    folder: PathBuf,
    kind: Kind,
    input: String,
}

fn jobs_of(kind: Kind) -> &'static [Job] {
    match kind {
        Kind::Board => BOARD_JOBS,
        Kind::Schematic => SCH_JOBS,
        Kind::SymbolLib => SYMBOL_JOBS,
        Kind::FootprintLib => FOOTPRINT_JOBS,
    }
}

const COPIED: [&str; 12] = ["kicad_pcb", "kicad_sch", "kicad_pro", "kicad_prl", "kicad_dru", "kicad_sym", "kicad_mod", "kicad_wks", "sch", "pro", "lib", "dcm"];
const LIBRARIES_PER_GROUP: usize = 3;
const LARGEST_LIBRARY: u64 = 2_000_000;

fn extension(path: &Path) -> &str {
    path.extension().and_then(|extension| extension.to_str()).unwrap_or_default()
}

fn sorted_entries(dir: &Path) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = fs::read_dir(dir).into_iter().flatten().flatten().map(|entry| entry.path()).collect();
    paths.sort();
    paths
}

fn root_schematics(files: &[PathBuf]) -> Vec<PathBuf> {
    let sheets: Vec<&PathBuf> = files.iter().filter(|path| extension(path) == "kicad_sch").collect();
    let named: Vec<PathBuf> = sheets
        .iter()
        .filter(|sheet| sheet.with_extension("kicad_pro").is_file() || sheet.with_extension("kicad_pcb").is_file())
        .map(|sheet| (*sheet).clone())
        .collect();
    if !named.is_empty() || files.iter().any(|path| extension(path) == "kicad_pro") {
        return named;
    }
    let texts: Vec<String> = sheets.iter().map(|sheet| String::from_utf8_lossy(&fs::read(sheet).unwrap_or_default()).into_owned()).collect();
    sheets
        .iter()
        .filter(|sheet| {
            let name = sheet.file_name().expect("a sheet has a name").to_string_lossy().into_owned();
            !texts.iter().any(|text| text.contains(&format!("\"{name}\"")))
        })
        .map(|sheet| (*sheet).clone())
        .collect()
}

fn find_cases(corpus: &Path, dir: &Path, libraries: &mut BTreeMap<String, [usize; 2]>, cases: &mut Vec<Case>) {
    let entries = sorted_entries(dir);
    let (folders, files): (Vec<PathBuf>, Vec<PathBuf>) = entries.into_iter().partition(|path| path.is_dir());
    let add = |input: &Path, kind: Kind, cases: &mut Vec<Case>| {
        let relative = input.strip_prefix(corpus).expect("inside the corpus");
        let id = relative.to_string_lossy().replace('\\', "/");
        let parts: Vec<&str> = id.split('/').collect();
        let group = if parts[0] == "net" { parts[..2.min(parts.len())].join("/") } else { parts[0].to_string() };
        let stem = input.file_stem().expect("a file has a name").to_string_lossy();
        let mut hasher = DefaultHasher::new();
        id.hash(&mut hasher);
        let short: String = stem.chars().take(24).collect();
        let work = format!("{group}/{short}-{:08x}-{}", hasher.finish() as u32, extension(input));
        let input_name = input.file_name().expect("a file has a name").to_string_lossy().into_owned();
        cases.push(Case { id, group, work, folder: input.parent().expect("a file has a folder").to_path_buf(), kind, input: input_name });
    };
    let top = || {
        let relative = dir.strip_prefix(corpus).expect("inside the corpus").to_string_lossy().replace('\\', "/");
        relative.split('/').take(2).collect::<Vec<_>>().join("/")
    };
    for board in files.iter().filter(|path| extension(path) == "kicad_pcb") {
        add(board, Kind::Board, cases);
    }
    for sheet in root_schematics(&files) {
        add(&sheet, Kind::Schematic, cases);
    }
    for library in files.iter().filter(|path| extension(path) == "kicad_sym") {
        let seen = &mut libraries.entry(top()).or_default()[0];
        if *seen < LIBRARIES_PER_GROUP && fs::metadata(library).is_ok_and(|meta| meta.len() <= LARGEST_LIBRARY) {
            *seen += 1;
            add(library, Kind::SymbolLib, cases);
        }
    }
    for folder in folders {
        let name = folder.file_name().expect("a folder has a name").to_string_lossy().into_owned();
        if name.starts_with('.') || name.ends_with("-backups") {
            continue;
        }
        if extension(&folder) == "pretty" {
            let seen = &mut libraries.entry(top()).or_default()[1];
            if *seen < LIBRARIES_PER_GROUP && sorted_entries(&folder).len() <= 200 {
                *seen += 1;
                add(&folder, Kind::FootprintLib, cases);
            }
            continue;
        }
        find_cases(corpus, &folder, libraries, cases);
    }
}

fn cases(corpus: &Path) -> Vec<Case> {
    let mut cases = Vec::new();
    find_cases(corpus, corpus, &mut BTreeMap::new(), &mut cases);
    cases
}

fn copy_design(from: &Path, to: &Path, depth: usize) {
    fs::create_dir_all(to).expect("create a work folder");
    for path in sorted_entries(from) {
        let name = path.file_name().expect("an entry has a name");
        let text = name.to_string_lossy();
        if path.is_dir() {
            if depth < 4 && !text.starts_with('.') && !text.ends_with("-backups") {
                copy_design(&path, &to.join(name), depth + 1);
            }
        } else if COPIED.contains(&extension(&path)) || text == "sym-lib-table" || text == "fp-lib-table" {
            fs::copy(&path, to.join(name)).expect("copy a case file");
        }
    }
}

fn prepare(case: &Case, folder: &Path) -> (PathBuf, String) {
    let source = folder.join("src");
    let _ = fs::remove_dir_all(&source);
    if case.kind == Kind::FootprintLib {
        copy_tree(&case.folder.join(&case.input), &source.join(&case.input)).expect("copy a case file");
        return (source, case.input.clone());
    }
    let reaches_up = case.kind == Kind::Schematic
        && sorted_entries(&case.folder)
            .iter()
            .filter(|path| extension(path) == "kicad_sch")
            .any(|path| String::from_utf8_lossy(&fs::read(path).unwrap_or_default()).contains("\"../"));
    match case.folder.parent().filter(|_| reaches_up) {
        Some(parent) => {
            copy_design(parent, &source, 0);
            let inside = case.folder.file_name().expect("a folder has a name").to_string_lossy();
            (source, format!("{inside}/{}", case.input))
        }
        None => {
            copy_design(&case.folder, &source, 0);
            (source, case.input.clone())
        }
    }
}

fn files_below(dir: &Path) -> BTreeSet<String> {
    if dir.is_file() { BTreeSet::from([String::new()]) } else { relative_files(dir) }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Ended {
    Code(i32),
    Limit,
    NotStarted,
}

struct Ran {
    ended: Ended,
    seconds: f64,
    stderr: String,
}

impl Ran {
    fn crashed(&self) -> bool {
        matches!(self.ended, Ended::Code(code) if code < 0 || code == 101 || code > 128) || self.stderr.contains("panicked at") || self.stderr.contains("has overflowed its stack")
    }
}

fn tail(path: &Path) -> String {
    let bytes = fs::read(path).unwrap_or_default();
    String::from_utf8_lossy(&bytes[bytes.len().saturating_sub(4000)..]).into_owned()
}

fn execute(mut command: Command, folder: &Path, limit: Duration, log: &str) -> Ran {
    let create = |name: String| fs::File::create(folder.with_file_name(name)).expect("create a log file");
    command.current_dir(folder).stdin(Stdio::null()).stdout(create(format!("{log}.out"))).stderr(create(format!("{log}.err")));
    let started = Instant::now();
    let ended = match command.spawn() {
        Err(_) => Ended::NotStarted,
        Ok(mut child) => loop {
            match child.try_wait() {
                Ok(Some(status)) => break Ended::Code(status.code().unwrap_or(-1)),
                Ok(None) if started.elapsed() < limit => thread::sleep(Duration::from_millis(20)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break Ended::Limit;
                }
            }
        },
    };
    let mut stderr = tail(&folder.with_file_name(format!("{log}.err")));
    if !matches!(ended, Ended::Code(0)) {
        stderr.push_str(&tail(&folder.with_file_name(format!("{log}.out"))));
    }
    Ran { ended, seconds: started.elapsed().as_secs_f64(), stderr }
}

struct Programs {
    kelvin: PathBuf,
    app: PathBuf,
}

#[derive(Clone)]
struct Verdict {
    job: String,
    class: &'static str,
    detail: String,
}

fn one_line(text: &str) -> String {
    let line: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    line.chars().take(400).collect()
}

fn why(ran: &Ran) -> String {
    let panic = ran.stderr.find("panicked at").map(|at| &ran.stderr[at..]);
    format!("{:?} after {:.1} s: {}", ran.ended, ran.seconds, one_line(panic.unwrap_or(&ran.stderr)))
}

fn argv(job: &Job, input: &str) -> Vec<String> {
    job.args.iter().map(|word| word.replace("{in}", input)).collect()
}

fn fingerprint(folder: &Path, words: &[String]) -> String {
    let mut hasher = DefaultHasher::new();
    words.hash(&mut hasher);
    for name in files_below(folder) {
        name.hash(&mut hasher);
        fs::read(folder.join(&name)).unwrap_or_default().hash(&mut hasher);
    }
    format!("{:016x}", hasher.finish())
}

fn kicad_side(job: &Job, input: &str, source: &Path, folder: &Path) -> Ran {
    let words = argv(job, input);
    let key = fingerprint(source, &words);
    let done = folder.with_file_name("kicad.done");
    if let Ok(text) = fs::read_to_string(&done)
        && let [stored, code, seconds] = text.split_whitespace().collect::<Vec<_>>()[..]
        && stored == key
        && folder.is_dir()
    {
        let ended = code.parse().map_or(Ended::Limit, Ended::Code);
        return Ran { ended, seconds: seconds.parse().unwrap_or(0.0), stderr: tail(&folder.with_file_name("kicad.err")) };
    }
    let _ = fs::remove_dir_all(folder);
    copy_tree(source, folder).expect("copy a case file");
    fs::create_dir_all(folder.join("out")).expect("create the output folder");
    let mut command = crate::kicad_cli::command();
    command.args(&words);
    let ran = execute(command, folder, KICAD_LIMIT, "kicad");
    let code = match ran.ended {
        Ended::Code(code) => code.to_string(),
        _ => "limit".to_string(),
    };
    if ran.ended != Ended::NotStarted {
        fs::write(&done, format!("{key} {code} {:.2}\n", ran.seconds)).expect("record the KiCad run");
    }
    ran
}

fn rewritten(kicad: &Path, kelvin: &Path, source: &Path) -> Vec<String> {
    let mut differences = Vec::new();
    let design = |name: &String| ["kicad_pcb", "kicad_sch", "kicad_sym", "kicad_mod", "kicad_pro"].iter().any(|extension| name.ends_with(&format!(".{extension}")));
    let names: BTreeSet<String> = files_below(kicad).into_iter().chain(files_below(kelvin)).filter(design).collect();
    for name in names {
        let original = String::from_utf8_lossy(&fs::read(source.join(&name)).unwrap_or_default()).into_owned();
        let (Ok(theirs), ours) = (fs::read(kicad.join(&name)), fs::read(kelvin.join(&name))) else {
            differences.push(format!("{name}: Kelvin writes the file, KiCad does not"));
            continue;
        };
        let Ok(ours) = ours else {
            differences.push(format!("{name}: KiCad writes the file, Kelvin does not"));
            continue;
        };
        if ours == theirs {
            continue;
        }
        let known: HashSet<&str> = uuids(&original).collect();
        let want = mask_new_uuids(&String::from_utf8_lossy(&theirs), &known);
        let got = mask_new_uuids(&String::from_utf8_lossy(&ours), &known);
        if want == got || same_but_pointer_order(&want, &got) || same_but_new_item_order(&want, &got) {
            continue;
        }
        let difference = crate::netlist::first_difference(&got, &want).unwrap_or_else(|| "line ends differ".to_string());
        differences.push(format!("{name}: {difference}"));
    }
    differences
}

fn same_but_new_item_order(want: &str, got: &str) -> bool {
    let blocks = |text: &str| -> Vec<String> {
        let mut blocks = vec![String::new()];
        for line in text.split_inclusive('\n') {
            if line.starts_with("\t(") {
                blocks.push(String::new());
            }
            blocks.last_mut().expect("a block was pushed").push_str(line);
        }
        blocks
    };
    let (mut want, mut got) = (blocks(want), blocks(got));
    let new = |block: &String| block.contains("(uuid \"*\"");
    let in_place = want.len() == got.len() && want.iter().zip(&got).all(|(a, b)| a == b || (new(a) && new(b)));
    want.sort();
    got.sort();
    in_place && want == got
}

fn json(path: &Path, run_folder: &str) -> Result<Value, String> {
    let mut text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if let Some(job) = path.ancestors().nth(3).and_then(Path::file_name).map(|name| name.to_string_lossy().into_owned()) {
        for separator in ["\\\\", "/"] {
            text = text.replace(&format!("{job}{separator}{run_folder}"), &format!("{job}{separator}run"));
        }
    }
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

fn folder_name(folder: &Path) -> String {
    folder.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()
}

fn output_files(kicad: &Path, kelvin: &Path, each: impl Fn(&str) -> Option<String>) -> Vec<String> {
    let (theirs, ours) = (files_below(kicad), files_below(kelvin));
    let mut differences: Vec<String> = theirs.difference(&ours).map(|name| format!("{name}: only KiCad writes it")).collect();
    differences.extend(ours.difference(&theirs).map(|name| format!("{name}: only Kelvin writes it")));
    differences.extend(theirs.intersection(&ours).filter_map(|name| each(name)));
    differences
}

fn compare_outputs(job: &Job, input: &str, kicad: &Path, kelvin: &Path, source: &Path) -> Vec<String> {
    let (want, got) = (kicad.join(job.out), kelvin.join(job.out));
    match job.compare {
        Compare::Rewritten => rewritten(kicad, kelvin, source),
        Compare::DrcReport => match (json(&want, &folder_name(kicad)), json(&got, &folder_name(kelvin))) {
            (Ok(theirs), Ok(ours)) => crate::drc::report_differences(&ours, &theirs, &source.join(input)),
            (Err(_), Err(_)) => Vec::new(),
            (theirs, ours) => vec![theirs.err().or(ours.err()).unwrap_or_default()],
        },
        Compare::ErcReport => match (json(&want, &folder_name(kicad)), json(&got, &folder_name(kelvin))) {
            (Ok(theirs), Ok(ours)) => crate::erc::report_differences(&theirs, &ours, source),
            (Err(_), Err(_)) => Vec::new(),
            (theirs, ours) => vec![theirs.err().or(ours.err()).unwrap_or_default()],
        },
        Compare::Netlist => match (fs::read(&want), fs::read(&got)) {
            (Ok(theirs), Ok(ours)) => {
                let theirs = crate::netlist::normalize(&String::from_utf8_lossy(&theirs), kicad);
                let ours = crate::netlist::normalize(&String::from_utf8_lossy(&ours), kelvin);
                crate::netlist::first_difference(&ours, &theirs).into_iter().collect()
            }
            (Err(_), Err(_)) => Vec::new(),
            (theirs, _) => vec![format!("only {} writes the netlist", if theirs.is_ok() { "KiCad" } else { "Kelvin" })],
        },
        Compare::Fabrication => {
            let (kicad_root, kelvin_root) = (kicad.to_path_buf(), kelvin.to_path_buf());
            output_files(&want, &got, |name| {
                let (a, b) = (fs::read(want.join(name)).ok()?, fs::read(got.join(name)).ok()?);
                crate::fab_export::compare_file(name, &a, &b, &[&kicad_root, &kelvin_root])
            })
        }
        Compare::Plot(format) => output_files(&want, &got, |name| match crate::plot::compare_file(&got.join(name), &want.join(name), format) {
            (Class::Equal | Class::Pixels, _) => None,
            (class, detail) => Some(format!("{name}: {class:?}: {detail}")),
        }),
        Compare::Snapshot => Vec::new(),
    }
}

fn kelvin_side(job: &Job, input: &str, source: &Path, folder: &Path, programs: &Programs, threads: Option<usize>) -> Ran {
    let _ = fs::remove_dir_all(folder);
    copy_tree(source, folder).expect("copy a case file");
    let snapshot = job.compare == Compare::Snapshot;
    let mut command = Command::new(if snapshot { &programs.app } else { &programs.kelvin });
    if snapshot {
        command.arg(input).args(["--snap", "snap.png", "--at", "1", "--scale", "1", "--size", "1440x900"]);
    } else {
        fs::create_dir_all(folder.join("out")).expect("create the output folder");
        command.args(argv(job, input));
    }
    if let Some(threads) = threads {
        command.env("RAYON_NUM_THREADS", threads.to_string());
    }
    execute(command, folder, KELVIN_LIMIT, &folder_name(folder))
}

fn snapshot(job: &Job, input: &str, source: &Path, folder: &Path, programs: &Programs) -> Verdict {
    let kelvin = folder.join("kelvin");
    let ran = kelvin_side(job, input, source, &kelvin, programs, None);
    let (class, detail) = if ran.ended == Ended::Limit {
        ("hang", why(&ran))
    } else if ran.crashed() {
        ("crash", why(&ran))
    } else if ran.ended != Ended::Code(0) || !kelvin.join("snap.png").is_file() {
        ("refuses", why(&ran))
    } else {
        ("equal", String::new())
    };
    Verdict { job: job.name.to_string(), class, detail }
}

fn judge_threads(job: &Job, input: &str, source: &Path, folder: &Path, programs: &Programs, counts: &[usize]) -> Vec<Verdict> {
    fs::create_dir_all(folder).expect("create the job folder");
    let base = folder.join("default");
    let first = kelvin_side(job, input, source, &base, programs, None);
    let mut verdicts = Vec::new();
    for &threads in counts {
        let other = folder.join(format!("threads{threads}"));
        let ran = kelvin_side(job, input, source, &other, programs, Some(threads));
        let (class, detail) = if ran.ended == Ended::Limit {
            ("hang", format!("{} (default {:?} in {:.1} s)", why(&ran), first.ended, first.seconds))
        } else if ran.crashed() {
            ("crash", format!("{} (default {:?})", why(&ran), first.ended))
        } else if first.ended == Ended::Limit || first.crashed() {
            ("differs", format!("only the default run fails: {}", why(&first)))
        } else if ran.ended != first.ended {
            ("differs", format!("exit: default {:?}, {threads} threads {:?}", first.ended, ran.ended))
        } else {
            let differences = if job.compare == Compare::Snapshot {
                let same = fs::read(base.join("snap.png")).ok() == fs::read(other.join("snap.png")).ok();
                if same { Vec::new() } else { vec!["snap.png: the bytes differ".to_string()] }
            } else if first.ended != Ended::Code(0) {
                Vec::new()
            } else {
                let mut differences = compare_outputs(job, input, &base, &other, source);
                if job.name == "drc" && base.join(input).is_file() && other.join(input).is_file() {
                    differences.extend(rewritten(&base, &other, source));
                }
                differences
            };
            if differences.is_empty() {
                let _ = fs::remove_dir_all(&other);
                ("equal", String::new())
            } else {
                let _ = fs::write(folder.join(format!("threads{threads}.differences.txt")), differences.join("\n"));
                ("differs", format!("{} difference(s): {}", differences.len(), one_line(&differences[0])))
            }
        };
        verdicts.push(Verdict { job: format!("{}@{threads}", job.name), class, detail });
    }
    if verdicts.iter().all(|verdict| verdict.class == "equal") {
        let _ = fs::remove_dir_all(&base);
    }
    verdicts
}

fn judge(job: &Job, input: &str, source: &Path, folder: &Path, programs: &Programs) -> Verdict {
    fs::create_dir_all(folder).expect("create the job folder");
    if job.compare == Compare::Snapshot {
        return snapshot(job, input, source, folder, programs);
    }
    let (kicad, kelvin) = (folder.join("kicad"), folder.join("kelvin"));
    let theirs = kicad_side(job, input, source, &kicad);
    let ours = kelvin_side(job, input, source, &kelvin, programs, None);
    let verdict = |class, detail| Verdict { job: job.name.to_string(), class, detail };
    if ours.ended == Ended::Limit {
        return verdict("hang", format!("{} (KiCad {:?} in {:.1} s)", why(&ours), theirs.ended, theirs.seconds));
    }
    if ours.crashed() {
        return verdict("crash", format!("{} (KiCad {:?})", why(&ours), theirs.ended));
    }
    match (theirs.ended, ours.ended) {
        (Ended::Code(code), _) if theirs.crashed() => verdict("kicad-crash", format!("KiCad exit {code}; Kelvin {:?}: {}", ours.ended, one_line(&ours.stderr))),
        (Ended::Limit | Ended::NotStarted, _) => verdict("kicad-crash", format!("KiCad {:?}; Kelvin {:?}", theirs.ended, ours.ended)),
        (Ended::Code(0), Ended::Code(0)) => {
            let differences = compare_outputs(job, input, &kicad, &kelvin, source);
            if differences.is_empty() {
                verdict("equal", String::new())
            } else {
                let _ = fs::write(folder.join("differences.txt"), differences.join("\n"));
                verdict("differs", format!("{} difference(s): {}", differences.len(), one_line(&differences[0])))
            }
        }
        (Ended::Code(0), _) => verdict("refuses", why(&ours)),
        (Ended::Code(a), Ended::Code(b)) if a == b => verdict("equal", format!("both refuse with exit code {a}")),
        (Ended::Code(a), Ended::Code(0)) => verdict("kicad-refuses", format!("KiCad exit {a}: {}; Kelvin accepts", one_line(&theirs.stderr))),
        (Ended::Code(a), _) => verdict("differs", format!("exit code: KiCad {a} ({}), Kelvin {:?} ({})", one_line(&theirs.stderr), ours.ended, one_line(&ours.stderr))),
    }
}

fn run_case(case: &Case, work: &Path, programs: &Programs, wanted: &[String], threads: &[usize]) -> Vec<Verdict> {
    let folder = work.join(&case.work);
    fs::create_dir_all(&folder).expect("create the case folder");
    fs::write(folder.join("case.txt"), format!("{}\n", case.id)).expect("write the case name");
    let (mut source, input) = prepare(case, &folder);
    let mut verdicts: Vec<Verdict> = Vec::new();
    for job in jobs_of(case.kind) {
        if !wanted.is_empty() && !wanted.iter().any(|name| name == job.name) {
            continue;
        }
        let job_folder = folder.join(job.name);
        if !threads.is_empty() {
            verdicts.extend(judge_threads(job, &input, &source, &job_folder, programs, threads));
            continue;
        }
        let verdict = judge(job, &input, &source, &job_folder, programs);
        let mut keep = verdict.class != "equal" || job.name == "snap";
        if case.kind == Kind::Board && job.name == "drc" {
            let (saved, ours) = (job_folder.join("kicad"), job_folder.join("kelvin"));
            if matches!(verdict.class, "equal" | "differs") && saved.join(&input).is_file() && ours.join(&input).is_file() {
                let differences = rewritten(&saved, &ours, &source);
                let class = if differences.is_empty() { "equal" } else { "differs" };
                keep |= !differences.is_empty();
                verdicts.push(Verdict { job: "fill".to_string(), class, detail: differences.first().map(|d| one_line(d)).unwrap_or_default() });
                let filled = folder.join("filled");
                let _ = fs::remove_dir_all(&filled);
                copy_tree(&source, &filled).expect("copy a case file");
                fs::copy(saved.join(&input), filled.join(&input)).expect("copy the board that KiCad filled");
                source = filled;
            }
        }
        if !keep {
            let _ = fs::remove_dir_all(job_folder.join("kelvin"));
        }
        verdicts.push(verdict);
    }
    verdicts
}

fn record(work: &Path, case: &Case, verdicts: &[Verdict]) {
    let path = work.join(&case.work).join("result.tsv");
    let mut lines: BTreeMap<String, String> = fs::read_to_string(&path)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| line.split_once('\t').map(|(job, rest)| (job.to_string(), rest.to_string())))
        .collect();
    for verdict in verdicts {
        lines.insert(verdict.job.clone(), format!("{}\t{}", verdict.class, verdict.detail));
    }
    let text: String = lines.iter().map(|(job, rest)| format!("{job}\t{rest}\n")).collect();
    fs::write(path, text).expect("write the case result");
}

const CLASSES: [&str; 7] = ["equal", "differs", "crash", "hang", "refuses", "kicad-refuses", "kicad-crash"];

fn report(corpus: &Path, work: &Path) -> bool {
    let mut table = BTreeMap::<String, [usize; CLASSES.len()]>::new();
    let mut listing = String::new();
    let mut bad = false;
    for case in cases(corpus) {
        let category = if case.group.starts_with("net/") { "net".to_string() } else { case.group.clone() };
        for line in fs::read_to_string(work.join(&case.work).join("result.tsv")).unwrap_or_default().lines() {
            let mut parts = line.splitn(3, '\t');
            let (Some(job), Some(class), detail) = (parts.next(), parts.next(), parts.next().unwrap_or_default()) else { continue };
            let Some(index) = CLASSES.iter().position(|name| *name == class) else { continue };
            table.entry(category.clone()).or_default()[index] += 1;
            if index != 0 {
                bad |= index != 6;
                listing.push_str(&format!("{class}\t{}\t{job}\t{detail}\t{}\n", case.id, case.work));
            }
        }
    }
    let mut total = [0; CLASSES.len()];
    println!("{:<12} {}", "category", CLASSES.map(|class| format!("{class:>14}")).concat());
    for (category, counts) in &table {
        println!("{category:<12} {}", counts.map(|count| format!("{count:>14}")).concat());
        for (sum, count) in total.iter_mut().zip(counts) {
            *sum += count;
        }
    }
    println!("{:<12} {}", "total", total.map(|count| format!("{count:>14}")).concat());
    fs::write(work.join("findings.tsv"), listing).expect("write the findings");
    println!("findings: {}", work.join("findings.tsv").display());
    !bad
}

pub fn run(args: &[&str]) -> ExitCode {
    let [corpus, work, rest @ ..] = args else {
        eprintln!("usage: cargo xtask weird <corpus> <work> [filter,filter] [--jobs a,b] [--threads 2,1] [--resume] [--per-group n] [--report]");
        return ExitCode::FAILURE;
    };
    let (corpus, work) = (PathBuf::from(corpus), PathBuf::from(work));
    fs::create_dir_all(&work).expect("create the work folder");
    let mut filters: Vec<String> = Vec::new();
    let mut wanted: Vec<String> = Vec::new();
    let mut report_only = false;
    let mut resume = false;
    let mut threads: Vec<usize> = Vec::new();
    let mut per_group = usize::MAX;
    let mut words = rest.iter();
    while let Some(&word) = words.next() {
        match word {
            "--jobs" => wanted = words.next().map(|list| list.split(',').map(str::to_string).collect()).unwrap_or_default(),
            "--report" => report_only = true,
            "--resume" => resume = true,
            "--threads" => threads = words.next().map(|list| list.split(',').filter_map(|n| n.parse().ok()).collect()).unwrap_or_default(),
            "--per-group" => per_group = words.next().and_then(|n| n.parse().ok()).unwrap_or(usize::MAX),
            list => filters = list.split(',').map(str::to_string).collect(),
        }
    }
    if !report_only {
        let beside = env::current_exe().expect("xtask has a path");
        let sibling = |name: &str| beside.with_file_name(format!("{name}{}", env::consts::EXE_SUFFIX));
        let programs = Programs { kelvin: sibling("kelvin"), app: sibling("kelvin-app") };
        let mut taken = BTreeMap::<(String, &str), usize>::new();
        let selected: Vec<Case> = cases(&corpus)
            .into_iter()
            .filter(|case| filters.is_empty() || filters.iter().any(|f| case.id.contains(f.as_str())))
            .filter(|case| {
                let seen = taken.entry((case.group.clone(), jobs_of(case.kind)[0].args[0])).or_default();
                *seen += 1;
                *seen <= per_group
            })
            .filter(|case| !resume || !work.join(&case.work).join("result.tsv").is_file())
            .collect();
        let workers = env::var("WEIRD_WORKERS").ok().and_then(|n| n.parse().ok()).unwrap_or(6usize).max(1);
        println!("{} cases, {workers} at a time", selected.len());
        let next = AtomicUsize::new(0);
        let printing = Mutex::new(());
        thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(|| {
                    while let Some(case) = selected.get(next.fetch_add(1, Ordering::Relaxed)) {
                        let verdicts = run_case(case, &work, &programs, &wanted, &threads);
                        record(&work, case, &verdicts);
                        let bad: Vec<String> = verdicts.iter().filter(|v| v.class != "equal").map(|v| format!("  {} {}: {}", v.job, v.class, v.detail)).collect();
                        let _turn = printing.lock().expect("no worker panics while it prints");
                        println!("{} ({} jobs, {} not equal)", case.id, verdicts.len(), bad.len());
                        for line in bad {
                            println!("{line}");
                        }
                    }
                });
            }
        });
    }
    if report(&corpus, &work) { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
