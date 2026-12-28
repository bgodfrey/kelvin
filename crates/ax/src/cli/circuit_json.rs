use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use kelvin_engine::circuit_json::{self, Report};
use serde_json::json;

use super::Outcome;
use super::common::{ERR_ARGS, ERR_INVALID_INPUT_FILE, ERR_INVALID_OUTPUT_CONFLICT};

const USAGE: &str = "usage: kelvin circuit-json import SOURCE [--to BOARD.kicad_pcb] [--json]
       kelvin circuit-json export BOARD.kicad_pcb [--to DEST.json] [--json]

Exchanges a board with tools that use Circuit JSON (tscircuit). The KiCad board stays the design file: the source is never changed and an existing destination is never overwritten.
Everything that is not converted, not carried or approximated is listed. Schematics are not converted.
--json prints the destination and the full list, with the id of each element.";

struct Request {
    export: bool,
    source: PathBuf,
    to: Option<PathBuf>,
    json: bool,
}

fn arguments(argv: &[String]) -> Result<Option<Request>, String> {
    let mut words = argv.iter();
    let export = match words.next().map(String::as_str) {
        Some("import") => false,
        Some("export") => true,
        Some("-h" | "--help") | None => return Ok(None),
        Some(other) => return Err(format!("unknown command {other}")),
    };
    let (mut to, mut json, mut sources) = (None, false, Vec::new());
    while let Some(word) = words.next() {
        match word.as_str() {
            "-h" | "--help" => return Ok(None),
            "--json" => json = true,
            "--to" => to = Some(PathBuf::from(words.next().ok_or("--to needs a value")?)),
            other if other.starts_with('-') => return Err(format!("unknown argument {other}")),
            other => sources.push(PathBuf::from(other)),
        }
    }
    let [source] = sources.as_slice() else { return Err("kelvin circuit-json takes one SOURCE".to_owned()) };
    Ok(Some(Request { export, source: source.clone(), to, json }))
}

fn destination(request: &Request) -> PathBuf {
    request.to.clone().unwrap_or_else(|| {
        let name = request.source.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let stem = [".circuit.json", ".json", ".kicad_pcb"].iter().find_map(|suffix| name.strip_suffix(suffix)).unwrap_or(&name);
        request.source.with_file_name(format!("{stem}{}", if request.export { ".circuit.json" } else { ".kicad_pcb" }))
    })
}

fn create(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    let written = file.write_all(contents).and_then(|()| file.sync_all());
    if written.is_err() {
        fs::remove_file(path)?;
    }
    written
}

fn convert(request: &Request) -> Result<(String, Report), String> {
    let source = fs::read_to_string(&request.source).map_err(|error| format!("{}: {error}", request.source.display()))?;
    if request.export {
        let (value, mut report) = circuit_json::export(&source).map_err(|error| error.to_string())?;
        if request.source.with_extension("kicad_pro").exists() {
            report.add(circuit_json::Category::Field, "project settings in the .kicad_pro: net classes and design rules", "");
        }
        Ok((format!("{value:#}\n"), report))
    } else {
        let (board, report) = circuit_json::import(&source).map_err(|error| error.to_string())?;
        Ok((kelvin_engine::pcb::write_board(&board), report))
    }
}

pub fn run(argv: &[String]) -> Outcome {
    let mut out = Outcome::default();
    let request = match arguments(argv) {
        Ok(Some(request)) => request,
        Ok(None) => {
            out.out(USAGE);
            return out;
        }
        Err(error) => {
            out.err(&error);
            out.err(USAGE);
            out.code = ERR_ARGS;
            return out;
        }
    };
    let (contents, report) = match convert(&request) {
        Ok(done) => done,
        Err(error) => {
            out.err(&error);
            out.code = ERR_INVALID_INPUT_FILE;
            return out;
        }
    };
    let to = destination(&request);
    if let Err(error) = create(&to, contents.as_bytes()) {
        out.err(&format!("{}: {error}", to.display()));
        out.code = ERR_INVALID_OUTPUT_CONFLICT;
        return out;
    }
    if request.json {
        out.out(&json!({ "written": to, "report": report.to_json() }).to_string());
    } else {
        let mut lines = vec![format!("written: {}", to.display())];
        lines.extend(report.lines());
        out.out(&lines.join("\n"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_conversion_never_writes_over_a_file_and_names_what_it_left_out() {
        let folder = std::env::temp_dir().join(format!("kelvin-circuit-json-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let (source, board) = (folder.join("a.circuit.json"), folder.join("a.kicad_pcb"));
        fs::write(&source, r#"[{"type":"pcb_board","pcb_board_id":"b","center":{"x":0,"y":0},"width":20,"height":10},{"type":"schematic_box","schematic_box_id":"box_7"}]"#).unwrap();
        let import = ["import".to_owned(), source.display().to_string(), "--json".to_owned()];
        fs::write(&board, "mine").unwrap();
        assert_eq!(run(&import).code, ERR_INVALID_OUTPUT_CONFLICT);
        assert_eq!(fs::read_to_string(&board).unwrap(), "mine");
        fs::remove_file(&board).unwrap();
        let done = run(&import);
        assert_eq!(done.code, 0);
        assert!(done.stdout.contains("box_7"), "{}", done.stdout);
        assert!(fs::read_to_string(&board).unwrap().starts_with("(kicad_pcb"));
        fs::remove_dir_all(&folder).unwrap();
    }
}
