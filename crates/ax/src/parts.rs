use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde_json::json;

use kelvin_engine::parts::import::ImportOptions;
use kelvin_engine::parts::check::Verification;
use kelvin_engine::parts::archive::Pick;
use kelvin_engine::parts::{CreateReport, Fetcher, ImportReport, PartError, PartLibrary, PartNumber, Supply, create_part, import_part, parse_spec, search, spec_help};

use crate::cli::Outcome;
use crate::cli::common::{ERR_ARGS, ERR_INVALID_INPUT_FILE, ERR_UNKNOWN};

mod archive;
mod check;
mod library;

pub const USAGE: &str = "usage: kelvin parts import <C-number>... [--project DIR] [--replace] [--refresh] [--json]
       kelvin parts import <file.zip> [--part NAME] [--footprint NAME] [--name NEW] [--project DIR] [--replace] [--json]
       kelvin parts search <part number or keywords> [--limit N] [--refresh] [--json]
       kelvin parts create-part --spec part.json [--project DIR] [--replace] [--json]
       kelvin parts check [LIBRARY.kicad_sym] [FOOTPRINT.kicad_mod] [--symbol NAME] [--json]
       kelvin parts library new DIR --name NAME [--category ID:TITLE[:FIELD,FIELD]]...
       kelvin parts library add DIR | remove NAME|DIR | list | check LIB | search LIB [WORDS] | show LIB ID
       kelvin parts library draft LIB --spec FILE.json | approve LIB ID... | retire LIB ID... | changes LIB [--from REV]
       kelvin parts library export-kicad LIB OUT | compare PROJECT | bom PROJECT [--csv FILE]
Check local files, create a part from dimensions, import a part ZIP (SnapMagic, Ultra Librarian, Component Search Engine, EasyEDA) or search and import LCSC parts. Manage reusable component libraries with library. With --json, an LCSC import prints {imported, failed}.";

pub const CHECK_HELP: &str = "Read one or both local files. For a library with multiple symbols give --symbol NAME. Checks the symbol and footprint with the editor checks, and compares pin and pad numbers when both files are given. Does not check a datasheet or load project library tables.
Exit 0 for clean checks, 5 for findings, 3 for unreadable or invalid input, 1 for usage.";

struct Args {
    words: Vec<String>,
    pick: Pick,
    project: PathBuf,
    spec: Option<PathBuf>,
    limit: usize,
    replace: bool,
    refresh: bool,
    json: bool,
}

fn exit_code(error: &PartError) -> i32 {
    match error {
        PartError::BadNumber(_) | PartError::EmptyQuery => ERR_ARGS,
        PartError::NoProject(_) | PartError::Library { .. } | PartError::Spec(_) | PartError::Archive(_) | PartError::Taken(_) => ERR_INVALID_INPUT_FILE,
        PartError::Choose(_) => ERR_ARGS,
        _ => ERR_UNKNOWN,
    }
}

fn parse(args: &[String]) -> Result<Args, String> {
    let mut parsed = Args { words: Vec::new(), pick: Pick::default(), project: PathBuf::from("."), spec: None, limit: 10, replace: false, refresh: false, json: false };
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        let mut value = || rest.next().cloned().ok_or_else(|| format!("{arg} needs a value"));
        match arg.as_str() {
            "--project" => parsed.project = PathBuf::from(value()?),
            "--spec" => parsed.spec = Some(PathBuf::from(value()?)),
            "--limit" => parsed.limit = value()?.parse().map_err(|_| "--limit needs a number".to_owned())?,
            "--replace" => parsed.replace = true,
            "--part" => parsed.pick.part = Some(value()?),
            "--footprint" => parsed.pick.footprint = Some(value()?),
            "--name" => parsed.pick.name = Some(value()?),
            "--refresh" => parsed.refresh = true,
            "--json" => parsed.json = true,
            flag if flag.starts_with("--") => return Err(format!("unknown flag {flag}")),
            word => parsed.words.push(word.to_owned()),
        }
    }
    Ok(parsed)
}

pub fn run(args: &[String]) -> Outcome {
    let Some((command, rest)) = args.split_first() else { return Outcome::failed(ERR_ARGS, USAGE) };
    if command == "library" {
        return library::run(rest);
    }
    if command == "check" {
        return check::run(rest);
    }
    if command == "create-part" && rest.iter().any(|word| word == "--help" || word == "-h") {
        return Outcome::said(format!("{USAGE}\n\n{}", spec_help()));
    }
    let parsed = match parse(rest) {
        Ok(parsed) => parsed,
        Err(message) => return Outcome::failed(ERR_ARGS, format!("{message}\n{USAGE}")),
    };
    let mut fetcher = Fetcher::for_user();
    fetcher.refresh = parsed.refresh;
    match command.as_str() {
        "import" if parsed.words.iter().any(|word| archive::is_zip(word)) => archive::run(&parsed),
        "import" => run_import(&fetcher, &parsed),
        "search" => run_search(&fetcher, &parsed),
        "create-part" => run_create(&parsed),
        "--help" | "-h" => Outcome::said(format!("{USAGE}\n")),
        other => Outcome::failed(ERR_ARGS, format!("unknown parts command {other}\n{USAGE}")),
    }
}

fn run_import(fetcher: &Fetcher, args: &Args) -> Outcome {
    if args.words.is_empty() {
        return Outcome::failed(ERR_ARGS, format!("name at least one part number\n{USAGE}"));
    }
    let numbers: Vec<(&String, Result<PartNumber, PartError>)> = args.words.iter().map(|word| (word, PartNumber::parse(word))).collect();
    if !args.json && let Some(error) = numbers.iter().find_map(|(_, number)| number.as_ref().err()) {
        return Outcome::failed(exit_code(error), error);
    }
    let library = match PartLibrary::open(&args.project) {
        Ok(library) => library,
        Err(error) => return Outcome::failed(exit_code(&error), error),
    };
    let mut outcome = Outcome::default();
    let (mut reports, mut failed) = (Vec::new(), Vec::new());
    for (word, number) in numbers {
        match number.and_then(|number| import_part(fetcher, &library, &number, ImportOptions { replace: args.replace })) {
            Ok(report) => {
                if !args.json {
                    outcome.stdout.push_str(&describe(&report, &library.project_dir));
                }
                reports.push(report);
            }
            Err(error) => {
                outcome.code = exit_code(&error);
                outcome.stderr.push_str(&format!("{word}: {error}\n"));
                failed.push(json!({ "number": word, "error": error.to_string(), "code": outcome.code }));
            }
        }
    }
    if args.json {
        outcome.stdout = serde_json::to_string(&json!({ "imported": reports, "failed": failed })).expect("a report is plain data") + "\n";
    }
    outcome
}

fn stock_line(supply: &Supply, old: bool) -> String {
    let price = supply.price.map(|price| format!(", ${price}")).unwrap_or_default();
    let class = if supply.basic { "basic part" } else { "extended part" };
    let age = if old { ", from an old cache entry" } else { "" };
    format!("{} in stock{price}, {class}, read on {}{age}", supply.stock, supply.read_on)
}

fn describe(report: &ImportReport, project: &Path) -> String {
    let mut text = String::new();
    let _ = writeln!(text, "{} {} ({}), {}", report.number, report.mpn, report.manufacturer, report.package);
    let kept = if report.already_present { " (already in the library)" } else { "" };
    let _ = writeln!(text, "  symbol     {}{kept}", report.symbol_id);
    let _ = writeln!(text, "  footprint  {}", report.footprint_id);
    let _ = writeln!(text, "  3D model   {}", report.model.as_deref().unwrap_or("none"));
    if let Some(supply) = &report.supply {
        let _ = writeln!(text, "  stock      {}", stock_line(supply, report.data_is_old));
    }
    if !report.datasheet.is_empty() {
        let _ = writeln!(text, "  datasheet  {}", report.datasheet);
    }
    describe_checks(&mut text, &report.verification, report.units, &report.notes, &report.written, project);
    text
}

fn describe_checks(text: &mut String, checks: &Verification, units: i32, notes: &[String], written: &[PathBuf], project: &Path) {
    let units = if units > 1 { format!(", {units} units") } else { String::new() };
    let _ = writeln!(text, "  {} pins{units}, {} numbered pads", checks.pins, checks.pads);
    for (label, list) in [("pins without a pad", &checks.pins_without_pad), ("pads without a pin", &checks.pads_without_pin)] {
        if !list.is_empty() {
            let _ = writeln!(text, "  {label}: {}", list.join(", "));
        }
    }
    let _ = writeln!(text, "  symbol checker: {} messages; footprint checker: {} messages", checks.symbol_messages.len(), checks.footprint_messages.len());
    for message in checks.symbol_messages.iter().chain(&checks.footprint_messages).take(12) {
        let _ = writeln!(text, "    {message}");
    }
    for note in notes {
        let _ = writeln!(text, "  note: {note}");
    }
    for path in written {
        let shown = path.strip_prefix(project).unwrap_or(path);
        let _ = writeln!(text, "  wrote {}", shown.display());
    }
}

fn describe_created(report: &CreateReport, project: &Path) -> String {
    let mut text = String::new();
    let _ = writeln!(text, "{}", report.name);
    let _ = writeln!(text, "  symbol     {}", report.symbol_id);
    let _ = writeln!(text, "  footprint  {}", report.footprint_id);
    describe_checks(&mut text, &report.verification, report.units, &report.notes, &report.written, project);
    text
}

fn run_create(args: &Args) -> Outcome {
    let Some(path) = &args.spec else { return Outcome::failed(ERR_ARGS, format!("name the part spec with --spec\n{USAGE}")) };
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) => return Outcome::failed(ERR_INVALID_INPUT_FILE, format!("{} could not be read: {error}", path.display())),
    };
    let created = PartLibrary::open(&args.project).and_then(|library| {
        let report = create_part(&library, &parse_spec(&text)?, args.replace)?;
        Ok((library, report))
    });
    match created {
        Ok((library, report)) => {
            let stdout = if args.json { serde_json::to_string(&report).expect("a report is plain data") + "\n" } else { describe_created(&report, &library.project_dir) };
            Outcome::said(stdout)
        }
        Err(error) => Outcome::failed(exit_code(&error), error),
    }
}

fn run_search(fetcher: &Fetcher, args: &Args) -> Outcome {
    let query = args.words.join(" ");
    if query.is_empty() {
        return Outcome::failed(ERR_ARGS, format!("name what to search for\n{USAGE}"));
    }
    let result = match search(fetcher, &query, args.limit) {
        Ok(result) => result,
        Err(error) => return Outcome::failed(exit_code(&error), error),
    };
    if args.json {
        return Outcome::said(serde_json::to_string(&result).expect("a result is plain data") + "\n");
    }
    let mut text = String::new();
    if result.parts.is_empty() {
        let _ = writeln!(text, "0 parts match {query:?}");
    } else {
        let old = if result.stale { " (from an old cache entry)" } else { "" };
        let _ = writeln!(text, "showing {} of {} parts for {query:?}{old}", result.parts.len(), result.total);
        for part in &result.parts {
            let price = part.price.map_or_else(|| "no price".to_owned(), |price| format!("${price}"));
            let class = if part.basic { "basic" } else { "extended" };
            let _ = writeln!(text, "{:<10} {:<28} {:<16} {:>9} in stock  {price:<9} {class:<8} {}", part.number, part.mpn, part.package, part.stock, part.manufacturer);
        }
        if result.exact {
            let _ = writeln!(text, "next: kelvin parts import {}", result.parts[0].number);
        } else {
            let _ = writeln!(text, "no part number here is exactly {query:?}; check the one you pick, then: kelvin parts import <C-number>");
        }
    }
    Outcome::said(text)
}
