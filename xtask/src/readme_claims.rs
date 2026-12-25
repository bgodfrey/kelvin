use std::process::ExitCode;

use regex::Regex;
use serde_json::Value;

use crate::bench_agent::stats::median;

fn compare(text: &str, pattern: &str, values: &[f64], errors: &mut Vec<String>) {
    let re = Regex::new(pattern).expect("claim pattern");
    for found in re.captures_iter(text) {
        for (value, claim) in values.iter().zip(found.iter().skip(1).flatten()) {
            let stated = claim.as_str();
            let precision = stated.split_once('.').map_or(0, |(_, digits)| digits.len());
            if format!("{value:.precision$}") != stated {
                errors.push(format!("{:?} states {stated}, data gives {value}", &found[0]));
            }
        }
    }
}

fn speed(text: &str, rows: &[Value], errors: &mut Vec<String>) -> Result<(), String> {
    let measured: Vec<_> = rows.iter().filter_map(|row| row["ratio"].as_f64()).collect();
    let whole = |key: &str| rows.iter().filter(|row| row["kind"] == "process").filter_map(|row| row[key].as_f64()).collect::<Vec<_>>();
    let times = whole("ratio");
    let memory = whole("memory_ratio");
    if times.is_empty() || memory.is_empty() {
        return Err("scoreboard has no whole-process measurements".into());
    }
    let count = measured.len() as f64;
    let wins = measured.iter().filter(|v| **v < 1.0).count() as f64;
    let time = median(&times);
    compare(text, r"(\d+) of (\d+) measured jobs won", &[wins, count], errors);
    compare(text, r"each of (\d+) measured jobs faster", &[wins], errors);
    compare(text, r"all (\d+) rows", &[count], errors);
    compare(text, r"(\d+(?:\.\d+)?)(?:x[ _]faster| times faster than KiCad's time| times faster\.)", &[time.recip()], errors);
    compare(text, r"median of ([\d.]+) of KiCad's time", &[time], errors);
    compare(text, r"([\d.]+) of its peak memory", &[median(&memory)], errors);
    compare(text, r"slowest job still took ([\d.]+)", &[measured.iter().copied().fold(0.0, f64::max)], errors);
    for (label, job) in [
        ("Design rule check", "pcb drc"), ("Load the board", "phase board-load"),
        ("Gerber export", "pcb export gerbers"), ("Design rule check with zone refill", "pcb drc --refill-zones"),
        ("Electrical rule check", "sch erc"), ("Zone fill", "phase zone-fill"),
    ] {
        let row = rows.iter().find(|row| row["job"] == job && row["board"].as_str().is_some_and(|b| b.to_lowercase().contains("jetson")))
            .ok_or_else(|| format!("no Jetson measurement for {job}"))?;
        let seconds = |side: &str| row[side]["median_s"].as_f64().ok_or_else(|| format!("missing {side} time for {job}"));
        let (kicad, kelvin) = (seconds("kicad")?, seconds("kelvin")?);
        let pattern = format!(r"{label}: (\d+) times(?: faster than KiCad)?, ([\d.]+) s to ([\d.]+) s");
        compare(text, &pattern, &[kicad / kelvin, kicad, kelvin], errors);
        if job == "pcb drc" {
            compare(text, r"Jetson AGX Thor baseboard takes ([\d.]+) s; KiCad takes ([\d.]+) s", &[kelvin, kicad], errors);
        }
    }
    Ok(())
}

const PACKAGES: [&str; 3] = ["Kelvin-windows-x64.exe", "Kelvin-macos-arm64.dmg", "Kelvin-linux-x86_64.tar.xz"];

fn one_line<'a>(text: &'a str, key: &str) -> Result<&'a str, String> {
    let mut lines = text.lines().filter(|line| line.contains(key));
    let line = lines.next().ok_or_else(|| format!("missing package evidence for {key}"))?;
    if lines.next().is_some() {
        return Err(format!("duplicate package evidence for {key}"));
    }
    Ok(line)
}

fn bytes(value: &str, name: &str) -> Result<u64, String> {
    value.parse::<u64>().ok().filter(|n| *n > 0 && n.to_string() == value)
        .ok_or_else(|| format!("{name}: expected a positive byte count, got {value:?}"))
}

fn release_table(sizes: &str) -> Result<(&str, &str), String> {
    let (_, current) = sizes.split_once("## Release measurements\n").ok_or("missing release measurements")?;
    current.split_once("\n## Earlier release hashes\n").ok_or_else(|| "missing earlier release hashes".into())
}

pub(crate) fn archive_records<'a>(sizes: &'a str, notes: &str) -> Result<Vec<(&'static str, u64, &'a str)>, String> {
    let (table, earlier) = release_table(sizes)?;
    let earlier = earlier.split("```").nth(1).ok_or("missing earlier release checksums")?;
    let (_, hashes) = notes.split_once("## SHA-256\n").ok_or("missing SHA-256 section in release notes")?;
    let hashes = hashes.split("\n## ").next().unwrap_or_default();
    let mut records = Vec::new();
    for name in PACKAGES {
        let row = one_line(table, name)?;
        let fields: Vec<_> = row.split('|').map(str::trim).collect();
        let ["", file, count, hash, ""] = fields.as_slice() else { return Err(format!("invalid measurement row: {row}")) };
        if *file != format!("`{name}`") || hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!("missing or malformed release measurement for {name}: {row}"));
        }
        let old = one_line(earlier, name)?;
        let digest = old.strip_suffix(&format!("  {name}")).unwrap_or_default();
        if digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!("invalid earlier release checksum for {name}"));
        }
        if earlier.to_ascii_lowercase().contains(&hash.to_ascii_lowercase()) {
            return Err(format!("{name}: an earlier release hash cannot verify this release"));
        }
        if one_line(hashes, name)? != format!("{hash}  {name}") {
            return Err(format!("{name}: SHA-256 in release notes differs from release measurements"));
        }
        records.push((name, bytes(count, name)?, *hash));
    }
    Ok(records)
}

fn size_claim(claim: &str, bytes: u64, subject: &str) -> Result<(), String> {
    let bad = || format!("{subject}: expected a size in MB or MiB, got {claim:?}");
    let (number, unit) = claim.split_once(' ').ok_or_else(bad)?;
    let divisor = match unit {
        "MB" => 1_000_000.0,
        "MiB" => 1_048_576.0,
        _ => return Err(bad()),
    };
    let value = bytes as f64 / divisor;
    let precision = number.split_once('.').map_or(0, |(_, digits)| digits.len());
    if format!("{value:.precision$}") != number || !number.parse::<f64>().is_ok_and(|n| n > 0.0) {
        return Err(format!("{subject} states {claim}, data gives {bytes} bytes ({value} {unit})"));
    }
    Ok(())
}

const README_FOLDER: &str = "`Kelvin` folder of";

fn folder_claim(text: &str, unpacked: u64, notes: bool) -> Result<(), String> {
    let (key, pattern) = if notes {
        ("folder there", r"folder there \((?:about )?([\d.]+ Mi?B)(?: including the demos)?\)")
    } else {
        (README_FOLDER, r"`Kelvin` folder of (?:about )?([\d.]+ Mi?B)\b")
    };
    let line = one_line(text, key)?;
    let found = Regex::new(pattern).unwrap().captures(line).ok_or_else(|| format!("invalid Windows folder claim: {line}"))?;
    size_claim(&found[1], unpacked, "Windows folder")
}

fn package_claims(sizes: &str, notes: &str, readme: &str) -> Result<(), String> {
    for (name, count, _) in archive_records(sizes, notes)? {
        let link = Regex::new(&format!(r"\[{}\]\([^)]*\)\*{{0,2}} \(([\d.]+ Mi?B)\)", regex::escape(name))).unwrap();
        let claims: Vec<_> = link.captures_iter(notes).collect();
        let [claim] = claims.as_slice() else { return Err(format!("{name}: expected one download link with a size in the release notes, found {}", claims.len())) };
        size_claim(&claim[1], count, name)?;
        for row in readme.lines().filter(|line| line.starts_with('|') && line.contains(name)) {
            let claim = row.trim_end_matches('|').rsplit('|').next().unwrap_or_default().trim();
            size_claim(claim, count, name)?;
        }
    }
    let (notes_folder, readme_folder) = (notes.contains("folder there"), readme.contains(README_FOLDER));
    if notes_folder || readme_folder {
        let line = one_line(release_table(sizes)?.0, "Windows unpacked bytes")?;
        let unpacked = bytes(line.strip_prefix("Windows unpacked bytes = ").unwrap_or_default(), "Windows folder")?;
        if notes_folder {
            folder_claim(notes, unpacked, true)?;
        }
        if readme_folder {
            folder_claim(readme, unpacked, false)?;
        }
    }
    Ok(())
}

fn release_version(root: &std::path::Path) -> Result<String, String> {
    let path = root.join("Cargo.toml");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let manifest: toml::Table = text.parse().map_err(|e| format!("{}: {e}", path.display()))?;
    manifest.get("workspace").and_then(|w| w.get("package")).and_then(|p| p.get("version")).and_then(|v| v.as_str()).map(str::to_owned)
        .ok_or_else(|| format!("{}: no [workspace.package] version", path.display()))
}

pub(crate) fn release_documents(root: &std::path::Path) -> Result<(String, String), String> {
    let version = release_version(root)?;
    let read = |name: String| {
        let path = root.join("docs/release").join(name);
        std::fs::read_to_string(&path).map(|text| text.replace("\r\n", "\n")).map_err(|e| format!("{}: {e}", path.display()))
    };
    Ok((read(format!("{version}.md"))?, read(format!("{version}-notes.md"))?))
}

fn check() -> Result<(), String> {
    let root = crate::bench_agent::repo_top()?;
    let read = |path: &str| std::fs::read_to_string(root.join(path)).map_err(|e| format!("{path}: {e}"));
    let readme = read("README.md")?;
    let (sizes, notes) = release_documents(&root)?;
    let board: Value = serde_json::from_str(&read("docs/speed/scoreboard.json")?).map_err(|e| e.to_string())?;
    let limits = notes.split_once("## Known limits\n").map_or("", |(_, tail)| tail.split("\n## ").next().unwrap_or_default());
    let mut errors = Vec::new();
    let mut measured = String::new();
    for line in readme.lines() {
        if line.contains("<!-- claim: unmeasured -->") {
            if !limits.contains(line.replace("<!-- claim: unmeasured -->", "").trim()) {
                errors.push(format!("unmeasured claim absent from Known limits: {line}"));
            }
        } else {
            measured.push_str(line);
            measured.push('\n');
        }
    }
    println!("readme-claims: scoreboard {} at {}, no benchmark rerun", board["date"], board["head"]);
    speed(&measured, board["rows"].as_array().ok_or("missing scoreboard rows")?, &mut errors)?;
    let (default, full) = crate::agent_text::tool_counts(&root)?;
    println!("readme-claims: {default} default tools, {full} with --full-tools");
    for line in measured.lines().chain(notes.lines()) {
        for (at, _) in line.match_indices(" tools") {
            let before = &line[..at];
            let Some(number) = before.split_whitespace().next_back().and_then(|s| s.parse::<usize>().ok()) else { continue };
            let expected = if before.contains("--full-tools") { full } else { default };
            if number != expected {
                errors.push(format!("{number} tools in {line:?}, server lists {expected}"));
            }
        }
    }
    println!("readme-claims: comparing recorded sizes and hashes only. G6 checks the archive files.");
    if let Err(error) = package_claims(&sizes, &notes, &measured) {
        errors.push(error);
    }
    if errors.is_empty() { Ok(()) } else { Err(errors.join("\n")) }
}

pub fn run() -> ExitCode {
    match check() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("readme-claims: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
#[test]
fn a_figure_the_scoreboard_does_not_hold_fails() {
    let board: Value = serde_json::from_str(include_str!("../../docs/speed/scoreboard.json")).unwrap();
    let mut errors = Vec::new();
    speed("99999 of 99999 measured jobs won", board["rows"].as_array().unwrap(), &mut errors).unwrap();
    assert_eq!(errors.len(), 2);
    assert!(errors.iter().all(|e| e.starts_with("\"99999 of 99999 measured jobs won\" states 99999, data gives ")));
}

#[cfg(test)]
#[test]
fn package_claims_reject_an_earlier_release_hash_and_a_wrong_size() {
    let mut sizes = String::from("## Release measurements\nWindows unpacked bytes = 735000000\n");
    let mut notes = String::new();
    let mut hashes = String::new();
    let mut old = String::new();
    for (i, name) in PACKAGES.iter().enumerate() {
        let hash = (i + 1).to_string().repeat(64);
        sizes.push_str(&format!("| `{name}` | 90169749 | {hash} |\n"));
        notes.push_str(&format!("1. download **[{name}](https://example.org/{name})** (90.2 MB)\n"));
        hashes.push_str(&format!("{hash}  {name}\n"));
        old.push_str(&format!("{}  {name}\n", "a".repeat(64)));
    }
    sizes.push_str(&format!("\n## Earlier release hashes\n```\n{old}```\n"));
    notes.push_str(&format!("It unpacks a `Kelvin` folder there (about 701 MiB including the demos).\n## SHA-256\n```\n{hashes}```\n"));
    let check = |data: &str, draft: &str| package_claims(data, draft, "It unpacks a `Kelvin` folder of 735 MB.\nSet the path to the folder of that installation.");
    check(&sizes, &notes).unwrap();
    assert!(package_claims(&sizes, &notes, "It unpacks a `Kelvin` folder of 354 MB.").unwrap_err().starts_with("Windows folder states 354 MB"));
    check(&sizes, &notes.replacen("90.2 MB", "86.0 MiB", 1)).unwrap();
    let wrong = check(&sizes, &notes.replace("701 MiB", "705 MiB")).unwrap_err();
    assert!(wrong.starts_with("Windows folder states 705 MiB, data gives 735000000 bytes"), "{wrong}");
    assert!(check(&sizes, &notes.replacen("90.2 MB", "86 MB", 1)).is_err());
    assert!(check(&sizes, &notes.replace("701 MiB", "pending")).is_err());
    assert!(check(&sizes.replacen("90169749", "unknown", 1), &notes).is_err());
    assert!(check(&sizes.replace("Windows unpacked bytes = 735000000", ""), &notes).is_err());
    assert!(check(&sizes, &format!("{notes}[Kelvin-windows-x64.exe](https://example.org/again) (90.2 MB)\n")).is_err());
    assert!(check(&sizes.replace("Kelvin-macos-arm64.dmg", "missing"), &notes).is_err());
    assert!(check(&sizes, &notes.replace("Kelvin-linux-x86_64.tar.xz", "missing")).is_err());
    let stale = |text: &str| text.replace(&"1".repeat(64), &"a".repeat(64));
    assert!(check(&stale(&sizes), &stale(&notes)).unwrap_err().contains("earlier release hash"));
    let without_folder = notes.replace("It unpacks a `Kelvin` folder there (about 701 MiB including the demos).\n", "");
    package_claims(&sizes.replace("Windows unpacked bytes = 735000000\n", ""), &without_folder, "no folder claim").unwrap();
}
