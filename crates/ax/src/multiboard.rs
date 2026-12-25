// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) kicad/cli/command_multiboard.cpp.

use std::fmt::Write;
use std::path::{Path, PathBuf};

use kelvin_engine::multiboard::assembly::{Assembly, mated_pin_alignment, resolve_connector_mates};
use kelvin_engine::multiboard::eco::{actions_json, apply_import, import_eco, push_eco};
use kelvin_engine::multiboard::erc::{cross_board_erc, system_bom, system_netlist};
use kelvin_engine::multiboard::schematic::Schematic;
use kelvin_engine::multiboard::solids::{assembly_step, solid_collisions};
use serde_json::Value;

use crate::cli::Outcome;

pub const USAGE: &str = "usage: kelvin multiboard COMMAND FILE [options]

  erc FILE.kicad_mbsch [--format json|text] [--exit-code-violations]   check the pins between the boards
  export-netlist FILE.kicad_mbsch                                      the nets of the whole system as JSON
  export-bom FILE.kicad_mbsch [--format csv|json]                      the parts of all boards
  eco FILE.kicad_mbsch [--direction import|push] [--apply]             differences between the system and its boards
  export-step FILE.kicad_mbasm [--check-collisions]                    all boards at their connectors in one STEP file

  -o, --output FILE   write there; without it the report is printed. export-step needs it, or --check-collisions";

const ERR_ARGS: i32 = 1;
const ERR_UNKNOWN: i32 = 2;
const ERR_VIOLATIONS: i32 = 5;

#[derive(Default)]
struct Request {
    input: PathBuf,
    output: Option<PathBuf>,
    format: String,
    direction: String,
    flags: Vec<String>,
}

impl Request {
    fn has(&self, flag: &str) -> bool {
        self.flags.iter().any(|known| known == flag)
    }

    fn deliver(&self, text: &str) -> Result<String, String> {
        let Some(path) = &self.output else { return Ok(text.to_owned()) };
        save(path, text.as_bytes()).map(|()| String::new())
    }
}

fn save(path: &Path, bytes: &[u8]) -> Result<(), String> {
    kelvin_engine::atomic_file::write(path, bytes).map_err(|error| format!("{}: {error}", path.display()))
}

fn parse(command: &str, args: &[String]) -> Result<Request, String> {
    let known: &[&str] = match command {
        "erc" => &["--format", "--exit-code-violations"],
        "export-netlist" => &[],
        "export-bom" => &["--format"],
        "eco" => &["--direction", "--apply"],
        "export-step" => &["--check-collisions"],
        _ => return Err(format!("unknown command {command}\n{USAGE}")),
    };
    let mut request = Request::default();
    let mut words = args.iter();
    while let Some(word) = words.next() {
        let mut value = || words.next().cloned().ok_or_else(|| format!("{word} needs a value\n{USAGE}"));
        match word.as_str() {
            "-o" | "--output" => request.output = Some(value()?.into()),
            "--format" if known.contains(&"--format") => request.format = value()?,
            "--direction" if known.contains(&"--direction") => request.direction = value()?,
            flag if known.contains(&flag) => request.flags.push(flag.to_owned()),
            flag if flag.starts_with('-') => return Err(format!("unknown option {flag}\n{USAGE}")),
            file if request.input.as_os_str().is_empty() => request.input = file.into(),
            extra => return Err(format!("one file at a time, not also {extra}\n{USAGE}")),
        }
    }
    let choices: &[&str] = if command == "eco" { &["", "import", "push"] } else if command == "erc" { &["", "json", "text"] } else { &["", "csv", "json"] };
    let chosen = if command == "eco" { &request.direction } else { &request.format };
    if !choices.contains(&chosen.as_str()) {
        return Err(format!("not a choice: {chosen}\n{USAGE}"));
    }
    if !request.input.is_file() {
        return Err(format!("Input file not found: {}", request.input.display()));
    }
    Ok(request)
}

fn text<'a>(row: &'a Value, name: &str) -> &'a str {
    row[name].as_str().unwrap_or_default()
}

fn erc_text(report: &Value) -> String {
    let mut out = format!("Multi-Board Cross-Board ERC Report: {}\n", text(report, "title"));
    let _ = writeln!(out, "Modules: {} | Connections: {} | Errors: {} | Warnings: {}", report["modules"], report["connections"], report["error_count"], report["warning_count"]);
    let _ = writeln!(out, "{}", "-".repeat(72));
    let rows = report["violations"].as_array().map(Vec::as_slice).unwrap_or_default();
    for row in rows {
        let _ = writeln!(out, "[{}] {}: {}", text(row, "severity"), text(row, "code"), text(row, "message"));
    }
    if rows.is_empty() {
        out.push_str("PASS: 0 cross-board ERC violations.\n");
    }
    out
}

fn bom_csv(bom: &Value) -> String {
    let escaped = |field: &str| if field.contains([',', '"', '\n']) { format!("\"{}\"", field.replace('"', "\"\"")) } else { field.to_owned() };
    let mut out = "Module,Reference,Value,Footprint,Category,Quantity\n".to_owned();
    for row in bom["items"].as_array().into_iter().flatten() {
        let fields = ["module", "reference", "value", "footprint", "category"].map(|name| escaped(text(row, name)));
        let _ = writeln!(out, "{},{}", fields.join(","), row["quantity"]);
    }
    out
}

fn json(text: &str) -> Result<Value, String> {
    serde_json::from_str(text).map_err(|error| error.to_string())
}

fn check_fit(assembly: &Assembly) -> Result<(String, bool), String> {
    let hits = solid_collisions(assembly)?;
    let mut out = format!("3D Interference Check ({}): {} component collision(s)\n", assembly.name, hits.len());
    for hit in &hits {
        let note = if hit.from_box { "; a part without a 3D model was taken as a box" } else { "" };
        let _ = writeln!(out, "  COLLISION: {}:{} <-> {}:{} (clearance={:.3} mm{note})", hit.first.0, hit.first.1, hit.second.0, hit.second.1, hit.clearance_mm);
    }
    let schematic = assembly.resolve_path(&assembly.schematic_path);
    let linked = if schematic.is_file() { Schematic::load(&schematic)? } else { Schematic::parse("(kicad_mbsch)")? };
    let pins = mated_pin_alignment(&linked, assembly);
    let aligned = pins.iter().filter(|pin| pin.aligned).count();
    if !pins.is_empty() {
        let worst = pins.iter().map(|pin| pin.lateral_error_mm).fold(0.0, f64::max);
        let _ = writeln!(out, "3D Mated Pin Alignment: {aligned}/{} pins aligned (max lateral error={worst:.3} mm)", pins.len());
    }
    Ok((out, hits.is_empty() && aligned == pins.len()))
}

fn step(request: &Request) -> Result<Outcome, String> {
    let mut assembly = Assembly::load(&request.input)?;
    resolve_connector_mates(&mut assembly).map_err(|error| format!("Mate error: {error}"))?;
    let (mut stdout, fits) = if request.has("--check-collisions") { check_fit(&assembly)? } else { (String::new(), true) };
    let mut stderr = String::new();
    if let Some(path) = &request.output {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let (bytes, missing) = assembly_step(&assembly, &name)?;
        save(path, &bytes)?;
        stderr = missing.iter().fold(stderr, |all, message| all + message + "\n");
        let _ = writeln!(stdout, "STEP file '{}' created.", path.display());
    }
    Ok(Outcome { code: if fits { 0 } else { ERR_VIOLATIONS }, stdout, stderr, ..Outcome::default() })
}

fn schematic(command: &str, request: &Request) -> Result<Outcome, String> {
    let mut system = Schematic::load(&request.input)?;
    let mut code = 0;
    let report = match command {
        "erc" => {
            let found = cross_board_erc(&mut system);
            let report = json(&found)?;
            if request.has("--exit-code-violations") && report["violations"].as_array().is_some_and(|rows| !rows.is_empty()) {
                code = ERR_VIOLATIONS;
            }
            if request.format == "text" { erc_text(&report) } else { found }
        }
        "export-netlist" => system_netlist(&system),
        "export-bom" if request.format == "json" => system_bom(&system),
        "export-bom" => bom_csv(&json(&system_bom(&system))?),
        _ => {
            let push = request.direction == "push";
            let actions = if push { push_eco(&system) } else { import_eco(&system) };
            if request.has("--apply") && push {
                return Err("Net names are passed to an open board only: use ApplyMultiBoardEco with push_to_board".to_owned());
            }
            if request.has("--apply") {
                apply_import(&mut system, &actions)?;
                save(&request.input, system.to_sexpr().as_bytes())?;
            }
            actions_json(&actions)
        }
    };
    Ok(Outcome { code, stdout: request.deliver(&report)?, ..Outcome::default() })
}

pub fn run(args: &[String]) -> Outcome {
    let Some((command, rest)) = args.split_first() else { return Outcome::failed(ERR_ARGS, USAGE) };
    let request = match parse(command, rest) {
        Ok(request) => request,
        Err(error) => return Outcome::failed(ERR_ARGS, error),
    };
    if command == "export-step" && request.output.is_none() && !request.has("--check-collisions") {
        return Outcome::failed(ERR_ARGS, "Specify -o <output.step> or --check-collisions");
    }
    let done = if command == "export-step" { step(&request) } else { schematic(command, &request) };
    done.unwrap_or_else(|error| Outcome::failed(ERR_UNKNOWN, error))
}
