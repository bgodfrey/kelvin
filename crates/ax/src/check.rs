use std::path::Path;

use kelvin_engine::core::Engine;
use kelvin_engine::datasheet_check::{self as check, Circuit, Listed, sheets};

use crate::ax;
use crate::cli::Outcome;

pub const USAGE: &str = "usage: kelvin check parts|findings|allow|dismiss|clear PROJECT

The datasheet check: an AI agent compares each chip with its datasheet (kelvin.check.* in kelvin mcp and kelvin do).
  parts PROJECT                every part and net, as the agent reads them
  findings PROJECT             what the agent reported: not proven, out of date and dismissed ones are marked
  allow PROJECT                let Kelvin download datasheets for this project and let the check search the
                               web, which sends part numbers to a search engine; lists the sites asked
  dismiss PROJECT ID REASON    dismiss a finding; it stays dismissed until the circuit around it changes
  clear PROJECT                delete the datasheets Kelvin stored in the project; findings stay";

fn open(project: &str) -> Result<Engine, String> {
    let asked = Path::new(project);
    let file = ax::design_file(asked).unwrap_or_else(|| asked.to_path_buf());
    Engine::open(&file).map_err(|error| format!("{project}: {error}"))
}

fn line(listed: &Listed) -> String {
    let finding = &listed.finding;
    let mut marks = Vec::new();
    if listed.dismissed {
        marks.push(format!("dismissed: {}", finding.reason.as_deref().unwrap_or_default()));
    }
    if listed.out_of_date {
        marks.push("out of date".to_owned());
    }
    if !listed.unfitted.is_empty() {
        marks.push(format!("not fitted: {}", listed.unfitted.join(" ")));
    }
    match &finding.unproven {
        Some(why) => marks.push(format!("not proven: {why}")),
        None => marks.push(format!("quote found: {} page {}", finding.datasheet, finding.page.unwrap_or_default())),
    }
    let place = if finding.pins.is_empty() { finding.parts.join(" ") } else { finding.pins.join(" ") };
    format!("{}. {place}: {}\n   why: {}\n   fix: {}\n   [{}]\n", listed.id, finding.claim, finding.why, finding.fix, marks.join("; "))
}

fn done(command: &str, rest: &[String]) -> Result<String, String> {
    let (project, rest) = rest.split_first().ok_or_else(|| USAGE.to_owned())?;
    let engine = open(project)?;
    let text = match (command, rest) {
        ("parts", []) => Circuit::of(&engine).map_err(|error| error.to_string())?.text(),
        ("findings", []) => {
            let held = check::findings(&engine).map_err(|error| error.to_string())?;
            let mut text = if held.is_empty() { "No findings are stored.\n".to_owned() } else { held.iter().map(line).collect() };
            for item in check::unchecked(&engine).map_err(|error| error.to_string())?.unwrap_or_default() {
                text.push_str(&format!("not checked: {}: {}\n", item.parts.join(" "), item.why));
            }
            if let Some(message) = check::incomplete(&engine) {
                text.push_str(&format!("{message}\n"));
            }
            text
        }
        ("allow", []) => {
            let folder = engine.design().dir.clone();
            sheets::allow_downloads(&folder).map_err(|error| error.to_string())?;
            let asked = sheets::sites(&folder);
            let asked = if asked.is_empty() { "none yet".to_owned() } else { asked.join(", ") };
            format!("Kelvin may now download datasheets for this project, and the check may search the web, which sends part numbers to a search engine. Sites asked so far: {asked}\n")
        }
        ("dismiss", [id, reason @ ..]) if !reason.is_empty() => {
            let id = id.parse().map_err(|_| format!("{id} is not a finding number"))?;
            check::dismiss(&engine, id, &reason.join(" ")).map_err(|error| error.to_string())?;
            format!("Finding {id} is dismissed.\n")
        }
        ("clear", []) => {
            let folder = engine.design().dir.clone();
            let bytes = sheets::size(&folder);
            sheets::clear(&folder).map_err(|error| error.to_string())?;
            format!("Deleted {} MB of datasheets. Findings are kept.\n", bytes.div_ceil(1_000_000))
        }
        _ => return Err(USAGE.to_owned()),
    };
    Ok(text)
}

pub fn run(args: &[String]) -> Outcome {
    let result = match args.split_first() {
        Some((command, rest)) => done(command, rest),
        None => Err(USAGE.to_owned()),
    };
    match result {
        Ok(stdout) => Outcome { stdout, ..Outcome::default() },
        Err(message) => Outcome { code: 1, stderr: format!("{message}\n"), ..Outcome::default() },
    }
}
