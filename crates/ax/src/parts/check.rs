use std::path::Path;

use kelvin_engine::parts::check::{read_library_footprint, verify};
use kelvin_engine::pcb::footprint::Footprint;
use kelvin_engine::sch::field::FieldId;
use kelvin_engine::sch::{lib_symbol::LibSymbol, parse_symbol_lib};
use serde_json::json;

use super::{
    CHECK_HELP, ERR_ARGS, ERR_INVALID_INPUT_FILE, Outcome, USAGE, describe_checks,
};
use crate::cli::common::ERR_RC_VIOLATIONS;

#[derive(Default)]
struct Files<'a> {
    symbols: Option<&'a Path>,
    footprint: Option<&'a Path>,
    name: Option<&'a str>,
    json: bool,
}

fn parse(args: &[String]) -> Result<Files<'_>, String> {
    let mut files = Files::default();
    let mut words = args.iter().map(String::as_str);
    while let Some(word) = words.next() {
        let path = Path::new(word);
        match word {
            "--symbol" if files.name.is_none() => {
                files.name = Some(
                    words
                        .next()
                        .filter(|name| !name.is_empty() && !name.starts_with("--"))
                        .ok_or("--symbol needs a name")?,
                );
            }
            "--json" if !files.json => files.json = true,
            flag if flag.starts_with('-') => {
                return Err(format!("unknown or repeated flag {flag}"));
            }
            _ if word.ends_with(".kicad_sym") && files.symbols.is_none() => {
                files.symbols = Some(path)
            }
            _ if word.ends_with(".kicad_mod") && files.footprint.is_none() => {
                files.footprint = Some(path)
            }
            _ => {
                return Err(format!(
                    "expected one .kicad_sym or .kicad_mod file of each kind, got {word:?}"
                ));
            }
        }
    }
    if files.name.is_some() && files.symbols.is_none() {
        return Err("--symbol needs a .kicad_sym file".into());
    }
    if files.symbols.is_none() && files.footprint.is_none() {
        return Err("give at least one library file to check".into());
    }
    Ok(files)
}

fn contents(path: &Path) -> Result<String, String> {
    if !path.is_file() {
        return Err(format!("{} is not a readable file", path.display()));
    }
    std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))
}

fn symbol(path: &Path, name: Option<&str>) -> Result<LibSymbol, String> {
    let library = parse_symbol_lib(&contents(path)?)
        .map_err(|error| format!("{}: {error}", path.display()))?;
    let mut matches = library
        .symbols
        .iter()
        .filter(|s| name.is_none_or(|value| s.name == value));
    let Some(symbol) = matches.next() else {
        return Err(format!(
            "{}: no symbol{}",
            path.display(),
            name.map_or(String::new(), |n| format!(" named {n:?}"))
        ));
    };
    if matches.next().is_some() {
        if name.is_some() {
            return Err(format!(
                "{}: duplicate symbol {:?}",
                path.display(),
                symbol.name
            ));
        }
        let names = library
            .symbols
            .iter()
            .take(8)
            .map(|s| s.name.as_str())
            .collect::<Vec<_>>();
        return Err(format!(
            "{} contains {} symbols. Pass --symbol NAME. Choices include {}",
            path.display(),
            library.symbols.len(),
            names.join(", ")
        ));
    }
    if library.root(symbol).is_derived {
        return Err(format!(
            "{}: {:?} has a missing parent or an inheritance cycle",
            path.display(),
            symbol.name
        ));
    }
    Ok(library.flatten(symbol))
}

fn footprint(path: &Path) -> Result<Footprint, String> {
    read_library_footprint(&contents(path)?).map_err(|error| format!("{}: {error}", path.display()))
}

fn inspect(files: &Files<'_>) -> Result<Outcome, String> {
    let symbol = files
        .symbols
        .map(|path| symbol(path, files.name))
        .transpose()?;
    let footprint = files.footprint.map(footprint).transpose()?;
    let mut checked = verify(symbol.as_ref(), footprint.as_ref());
    let link = symbol
        .as_ref()
        .and_then(|symbol| symbol.field(FieldId::Footprint))
        .map(|field| field.text.text.as_str())
        .filter(|s| !s.is_empty());
    if let (Some(link), Some(file)) = (link, files.footprint)
        && let Some(stem) = file.file_stem().and_then(|s| s.to_str())
        && link.rsplit(':').next() != Some(stem)
    {
        checked.symbol_messages.push(format!(
            "the symbol specifies {link:?}, the supplied footprint is {stem:?}"
        ));
    }
    let code = if checked.clean() {
        0
    } else {
        ERR_RC_VIOLATIONS
    };
    let pairing = symbol.is_some() && footprint.is_some();
    let stdout = if files.json {
        let result = json!({
            "ok": checked.clean(), "symbol": symbol.as_ref().map(|s| &s.name),
            "footprint": footprint.as_ref().map(|fp| &fp.fpid.item), "link": link,
            "compared_numbers": pairing, "checks": checked,
        });
        format!("{result}\n")
    } else {
        let mut text = String::from(if checked.clean() { "PASS" } else { "FAIL" });
        if let Some(s) = &symbol {
            text.push_str(&format!("  symbol {}", s.name));
        }
        if let Some(fp) = &footprint {
            text.push_str(&format!("  footprint {}", fp.fpid.item));
        }
        if !pairing {
            text.push_str("  (no pin/pad comparison)");
        }
        if pairing && link.is_none() {
            text.push_str("  (no footprint specified by symbol)");
        }
        text.push('\n');
        if pairing {
            describe_checks(
                &mut text,
                &checked,
                symbol.as_ref().map_or(0, |s| s.unit_count),
                &[],
                &[],
                Path::new("."),
            );
        } else {
            let (count, kind, messages) = if symbol.is_some() {
                (checked.pins, "pins", &checked.symbol_messages)
            } else {
                (checked.pads, "numbered pads", &checked.footprint_messages)
            };
            text.push_str(&format!("  {count} {kind}, {} messages\n", messages.len()));
            for message in messages.iter().take(12) {
                text.push_str(&format!("    {message}\n"));
            }
        }
        text
    };
    Ok(Outcome {
        code,
        stdout,
        ..Outcome::default()
    })
}

pub(super) fn run(args: &[String]) -> Outcome {
    if args.iter().any(|word| word == "--help" || word == "-h") {
        return Outcome {
            stdout: format!("{USAGE}\n{CHECK_HELP}\n"),
            ..Outcome::default()
        };
    }
    let files = match parse(args) {
        Ok(files) => files,
        Err(message) => return Outcome::failed(ERR_ARGS, format!("{message}\n{USAGE}")),
    };
    match inspect(&files) {
        Ok(out) => out,
        Err(message) if files.json => Outcome {
            code: ERR_INVALID_INPUT_FILE,
            stdout: format!("{}\n", json!({"ok":false, "error":message})),
            ..Outcome::default()
        },
        Err(message) => Outcome::failed(ERR_INVALID_INPUT_FILE, message),
    }
}
