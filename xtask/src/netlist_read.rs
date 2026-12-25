use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::fs;

use kelvin_engine::pcb::netlist_reader::netlist_reader::read_netlist_file;

use crate::fs_util::{kicad_ref, oracle_root};

struct Counts {
    components: usize,
    pins: usize,
    references: Vec<String>,
}

fn walk(dir: &Path, wanted: &dyn Fn(&Path) -> bool, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = entries.flatten().map(|entry| entry.path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            if path.file_name().is_some_and(|name| name != "work") {
                walk(&path, wanted, out);
            }
        } else if wanted(&path) {
            out.push(path);
        }
    }
}

fn token_count(text: &str, token: &str) -> usize {
    let mut count = 0;
    let mut quoted = false;
    let mut escaped = false;
    let bytes = text.as_bytes();
    for (at, &byte) in bytes.iter().enumerate() {
        if escaped {
            escaped = false;
        } else if quoted && byte == b'\\' {
            escaped = true;
        } else if byte == b'"' {
            quoted = !quoted;
        } else if !quoted && text[at..].starts_with(token) && bytes.get(at + token.len()).is_none_or(|next| next.is_ascii_whitespace()) {
            count += 1;
        }
    }
    count
}

fn counted_sexpr(text: &str) -> Counts {
    let mut references = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("(comp") {
        let after = &rest[at + 5..];
        if after.starts_with(|next: char| next.is_ascii_whitespace())
            && let Some(start) = after.find("(ref ")
        {
            let value = after[start + 5..].trim_start();
            let reference = match value.strip_prefix('"') {
                Some(quoted) => quoted.split('"').next(),
                None => value.split(')').next(),
            };
            references.extend(reference.map(str::to_owned));
        }
        rest = after;
    }
    Counts { components: token_count(text, "(comp"), pins: token_count(text, "(node"), references }
}

fn counted_legacy(text: &str) -> Counts {
    let mut counts = Counts { components: 0, pins: 0, references: Vec::new() };
    for line in text.lines().map(str::trim) {
        if !line.starts_with("( ") || line.starts_with("( {") {
            continue;
        }
        if line.ends_with(')') && !line.contains('{') && line.split_whitespace().count() == 4 {
            counts.pins += 1;
        } else {
            counts.components += 1;
            counts.references.extend(line.split_whitespace().nth(3).map(str::to_owned));
        }
    }
    counts
}

struct Tally {
    name: &'static str,
    files: usize,
    equal: usize,
    failed: Vec<String>,
}

impl Tally {
    fn new(name: &'static str) -> Tally {
        Tally { name, files: 0, equal: 0, failed: Vec::new() }
    }

    fn check(&mut self, path: &Path, root: &Path, counted: fn(&str) -> Counts) {
        self.files += 1;
        let shown = path.strip_prefix(root).unwrap_or(path).to_string_lossy().replace('\\', "/");
        let text = match fs::read(path) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(error) => return self.failed.push(format!("{shown}: {error}")),
        };
        let expected = counted(&text);
        match read_netlist_file(path) {
            Err(error) => self.failed.push(format!("{shown}: refused: {error}")),
            Ok(netlist) => {
                let pins: usize = netlist.components.iter().map(|component| component.nets.len()).sum();
                let references: Vec<&str> = netlist.components.iter().map(|component| component.reference.as_str()).collect();
                let same_references = references.iter().copied().eq(expected.references.iter().map(String::as_str));
                if netlist.components.len() == expected.components && pins == expected.pins && same_references {
                    self.equal += 1;
                } else {
                    self.failed.push(format!("{shown}: read {} components and {} pins, the text has {} and {}", netlist.components.len(), pins, expected.components, expected.pins));
                }
            }
        }
    }

    fn report(&self) -> bool {
        println!("{}: equal {}, different {} of {}", self.name, self.equal, self.failed.len(), self.files);
        for line in &self.failed {
            println!("  DIFF {line}");
        }
        self.failed.is_empty()
    }
}

pub(crate) fn compare() -> ExitCode {
    let reference = kicad_ref();
    let oracle = oracle_root().join("netlist").join("kicadsexpr");
    let mut written = Vec::new();
    walk(&oracle, &|path| path.extension().is_some_and(|extension| extension == "kicadsexpr"), &mut written);
    let mut qa = Vec::new();
    walk(&reference.join("qa/data/eeschema/netlists"), &|path| path.extension().is_some_and(|extension| extension == "net"), &mut qa);
    let mut legacy = Vec::new();
    walk(&reference.join("qa/data/pcbnew/plugins/legacy_demos"), &|path| path.extension().is_some_and(|extension| extension == "net"), &mut legacy);
    let mut kicad_out = Tally::new("kicad netlists written by kicad-cli 10.0.8 (oracle)");
    let mut kicad_qa = Tally::new("kicad netlists of qa/data/eeschema/netlists");
    let mut legacy_demos = Tally::new("legacy and Cvpcb netlists of qa/data/pcbnew/plugins/legacy_demos");
    for path in &written {
        kicad_out.check(path, &oracle, counted_sexpr);
    }
    for path in &qa {
        kicad_qa.check(path, &reference, counted_sexpr);
    }
    for path in &legacy {
        let pads = fs::read(path).is_ok_and(|bytes| bytes.starts_with(b"*PADS-PCB*"));
        if !pads {
            legacy_demos.check(path, &reference, counted_legacy);
        }
    }
    let results = [kicad_out.report(), kicad_qa.report(), legacy_demos.report()];
    if results.iter().all(|&equal| equal) { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
