use std::path::Path;

use kelvin_ax::assembly;
use kelvin_engine::assembly::{Finding, Loaded, Severity, bom};
use kelvin_render::model3d::assembly::{Shot, caches, picture};
use serde_json::{Value, json};

pub const USAGE: &str = "usage: kelvin assembly check FILE [--json]
       kelvin assembly trace FILE NET_OR_PIN [--json]
       kelvin assembly bom FILE [--units N] [--json]
       kelvin assembly guide FILE [-o DIR] [--units N] [--letter] [--save-steps]
       kelvin assembly package FILE [-o FILE.zip] [--units N] [--letter]
       kelvin assembly picture FILE -o IMAGE.png [--hide ID] [--mark ID] [--json]
check exits with 0 when all is clear, 1 on an error, 3 when something could not be checked";

fn exit_code(findings: &[Finding]) -> i32 {
    if findings.iter().any(|f| f.severity == Severity::Error) { return 1; }
    if findings.iter().any(|f| f.severity == Severity::Unchecked) { 3 } else { 0 }
}

fn execute(args: &[&str]) -> Result<(Value, i32), String> {
    let mut words = args.iter().copied().filter(|word| *word != "--json");
    let command = words.next().ok_or(USAGE)?;
    let file = Path::new(words.next().ok_or(USAGE)?);
    let mut shot = Shot { size: (1600, 1000), tilt_degrees: 35., turn_degrees: 25., hidden: vec![], marked: vec![], apart: 0. };
    let mut units = 1;
    let mut output = None;
    let mut query = None;
    while let Some(arg) = words.next() {
        match (command, arg) {
            ("bom", "--units") => units = words.next().and_then(|n| n.parse::<u32>().ok()).filter(|n| *n > 0).ok_or("Give a positive number of units.")?,
            ("picture", "--hide") => shot.hidden.push(words.next().ok_or(USAGE)?.to_owned()),
            ("picture", "--mark") => shot.marked.push(words.next().ok_or(USAGE)?.to_owned()),
            ("picture", "--output" | "-o") => output = Some(Path::new(words.next().ok_or(USAGE)?)),
            ("trace", name) if query.is_none() => query = Some(name),
            _ => return Err(USAGE.into()),
        }
    }
    let product = Loaded::open(file).map_err(|error| format!("Check {}. {error}", file.display()))?;
    if command != "check" && !product.missing.is_empty() {
        return Ok((json!(product.missing), 1));
    }
    match command {
        "check" => {
            let report = assembly::check(&product);
            let code = exit_code(&report.findings);
            Ok((json!(report), code))
        }
        "trace" => {
            let name = query.ok_or(USAGE)?;
            let rows = assembly::trace(&product, name);
            if rows.is_empty() { return Err(format!("No trace for {name}. Check the net or use board:reference.pin.")); }
            Ok((json!(rows), 0))
        }
        "bom" => Ok((json!(bom::rows(&product, units)), 0)),
        "picture" => {
            let path = output.filter(|path| path.extension().is_some_and(|ext| ext == "png")).ok_or(USAGE)?;
            let bytes = picture(&product, &mut caches(&product), &shot)?;
            kelvin_engine::atomic_file::write_output(path, &bytes).map_err(|error| error.to_string())?;
            Ok((json!({"file":path}), 0))
        }
        _ => Err(USAGE.into()),
    }
}

fn print_rows(value: &Value) {
    if let Some(path) = value["file"].as_str() {
        println!("{path}");
        return;
    }
    let Some(rows) = value["findings"].as_array().or_else(|| value.as_array()) else { return };
    if rows.is_empty() { println!("No findings."); }
    for row in rows {
        if let Some(message) = row["message"].as_str() {
            println!("{}  {message}", row["severity"].as_str().unwrap_or("unchecked"));
        } else if let Some(name) = row["name"].as_str() {
            println!("{} × {name}  {}  {}", row["total"], row["maker"].as_str().unwrap_or_default(), row["number"].as_str().unwrap_or_default());
        } else if let Some(pins) = row["pins"].as_array() {
            let names = pins.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("  ");
            let nets = row["nets"].as_array().into_iter().flatten().filter_map(|pair| Some(format!("{}:{}", pair[0].as_str()?, pair[1].as_str()?))).collect::<Vec<_>>().join("  ");
            println!("{nets}  {names}");
        }
    }
}

pub fn run(args: &[&str]) -> i32 {
    let json = args.contains(&"--json");
    match execute(args) {
        Ok((value, code)) => {
            if json { println!("{value}"); } else { print_rows(&value); }
            code
        }
        Err(error) => {
            if json { println!("{}", json!({"error":error})); } else { eprintln!("{error}"); }
            2
        }
    }
}
