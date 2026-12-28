use std::path::{Path, PathBuf};

use kelvin_engine::xray::{Power, Schematic, Setup, ThermalOptions, analyze, from_file, guess_setup_with, to_file};

use crate::cli::Outcome;

pub const USAGE: &str = "usage: kelvin pcb xray BOARD.kicad_pcb [options]

Shows voltage lost in the copper, crowded copper, how warm the board gets and places
where a signal's return path is broken (an EMC hint, from geometry alone).

  --setup FILE.json    supplies, loads, series parts and copper values; without it they are guessed from the board
  --power PART[=VOLTS] power comes into the board at this part or pad (J1, J1.2, J1=12); may repeat
  --save-setup FILE    write the values used to FILE, to edit and pass back with --setup
  --airflow M/S        air moving along both faces of the board, for the heat estimate (0 is still air)
  --no-heat            leave out how warm the copper gets (faster)
  --json               the full result as JSON
  --mesh               with --json, include the triangles, voltages and current per layer

In the setup file, all optional:
  loads[].peak_amps    the current in a burst; the drop is also worked out with every peak at once
  parts[]              {\"part\": \"U1\", \"watts\": 0.8, \"heatsink_k_per_w\": 20}: watts is the heat the part
                       gives off; the K/W is from the board under it, through part and sink, to the air
  cooling              {\"airflow_m_per_s\": 1.5}";

#[derive(Debug, Default)]
struct Request {
    board: Option<PathBuf>,
    setup: Option<PathBuf>,
    save: Option<PathBuf>,
    power: Vec<Power>,
    airflow: Option<f64>,
    no_heat: bool,
    json: bool,
    mesh: bool,
}

fn parse(args: &[String]) -> Result<Option<Request>, String> {
    let mut request = Request::default();
    let mut words = args.iter();
    while let Some(word) = words.next() {
        let mut value = || words.next().map(PathBuf::from).ok_or_else(|| format!("{word} needs a file\n{USAGE}"));
        match word.as_str() {
            "-h" | "--help" => return Ok(None),
            "--setup" => request.setup = Some(value()?),
            "--power" => request.power.push(value()?.to_string_lossy().parse()?),
            "--save-setup" => request.save = Some(value()?),
            "--airflow" => {
                let text = value()?.to_string_lossy().into_owned();
                request.airflow = Some(text.parse().map_err(|_| format!("--airflow needs a speed in m/s, not `{text}`\n{USAGE}"))?);
            }
            "--no-heat" => request.no_heat = true,
            "--json" => request.json = true,
            "--mesh" => request.mesh = true,
            flag if flag.starts_with('-') => return Err(format!("unknown option {flag}\n{USAGE}")),
            board if request.board.is_none() => request.board = Some(PathBuf::from(board)),
            extra => return Err(format!("one board at a time, not also {extra}\n{USAGE}")),
        }
    }
    if request.setup.is_some() && !request.power.is_empty() {
        return Err("--power guesses the rest of the setup; with --setup, edit the supplies in the file".to_owned());
    }
    if request.board.is_none() {
        return Err(USAGE.to_owned());
    }
    Ok(Some(request))
}

fn execute(request: &Request) -> Result<Outcome, String> {
    let path = request.board.as_ref().expect("parse checked the board");
    let read = |path: &Path| std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()));
    let board = kelvin_engine::pcb::parse_board(&read(path)?).map_err(|error| format!("{}: {error}", path.display()))?;
    let (schematic, unread) = Schematic::beside(path);
    let mut setup: Setup = match &request.setup {
        Some(file) => from_file(&read(file)?, &board, &schematic).map_err(|error| format!("{}: {error}", file.display()))?,
        None => guess_setup_with(&board, &schematic, &request.power)?,
    };
    if let Some(airflow) = request.airflow {
        setup.cooling.airflow_m_per_s = airflow;
    }
    if let Some(file) = &request.save {
        let text = to_file(&setup).map_err(|error| error.to_string())?;
        std::fs::write(file, text).map_err(|error| format!("{}: {error}", file.display()))?;
    }
    let heat = (!request.no_heat).then(ThermalOptions::default);
    let mut report = analyze(&board, &setup, heat.as_ref()).map_err(|error| error.to_string())?;
    report.notes.extend(unread);
    let stdout = if request.json {
        let mut value = serde_json::to_value(&report).map_err(|error| error.to_string())?;
        value["setup"] = serde_json::to_value(&setup).map_err(|error| error.to_string())?;
        if request.mesh {
            value["layers"] = serde_json::to_value(&report.dc.layers).map_err(|error| error.to_string())?;
        }
        format!("{value:#}\n")
    } else {
        report.text()
    };
    Ok(Outcome::said(stdout))
}

pub(crate) fn answer(board: PathBuf, setup: Option<PathBuf>, power: Option<&str>, heat: bool, json: bool) -> Result<String, String> {
    let power = power.into_iter().flat_map(|list| list.split(',')).map(str::parse).collect::<Result<Vec<Power>, _>>()?;
    execute(&Request { board: Some(board), setup, power, no_heat: !heat, json, ..Request::default() }).map(|outcome| outcome.stdout)
}

pub fn run(args: &[String]) -> Outcome {
    let failed = |message: String| Outcome::failed(2, message);
    match parse(args) {
        Ok(None) => Outcome::said(format!("{USAGE}\n")),
        Ok(Some(request)) => execute(&request).unwrap_or_else(failed),
        Err(message) => failed(message),
    }
}
