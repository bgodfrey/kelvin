use std::path::Path;
use std::time::Duration;

use crate::io_error::IoError;

use super::circuit_model::{command_to_sim_type, vector_to_signal};
use super::frame::Simulation;
use super::measure::{RunExtras, fourier_command, measure_commands, measurement_result_name, parse_measurement};
use super::ngspice::{CompatibilityMode, Live, Ngspice, Session};
use super::{SimType, is_plottable};

const ANALYSES: [&str; 9] = [".op", ".dc", ".ac", ".tran", ".noise", ".tf", ".sens", ".pz", ".disto"];

fn analysis_line(line: &str) -> bool {
    line.split_whitespace().next().is_some_and(|word| ANALYSES.iter().any(|one| word.eq_ignore_ascii_case(one)))
}

pub fn analysis_of(netlist: &str, command: &str) -> Result<String, IoError> {
    Ok(deck(netlist, command)?.1)
}

fn deck(netlist: &str, command: &str) -> Result<(String, String), IoError> {
    let mut lines = netlist.trim_start().lines();
    let title = lines.next().ok_or_else(|| IoError::new("The netlist is empty. Its first line is the title."))?;
    let (mut body, mut own) = (vec![title], Vec::new());
    for line in lines {
        if line.trim().eq_ignore_ascii_case(".end") {
            continue;
        }
        if analysis_line(line.trim()) {
            own.push(line.trim());
        } else {
            body.push(line);
        }
    }
    let command = match (command.trim(), own.as_slice()) {
        ("", [only]) => only.to_string(),
        ("", []) => return Err(IoError::new("The netlist has no analysis line. Pass command, such as '.ac dec 20 10 1meg'.")),
        ("", _) => return Err(IoError::new("The netlist has several analysis lines. Pass command to choose one.")),
        (given, _) => given.to_string(),
    };
    body.extend([command.as_str(), ".end"]);
    Ok((body.join("\n"), command))
}

pub fn simulate(ngspice: &Ngspice, netlist: &str, command: &str, extras: &RunExtras, folder: &Path, timeout: Option<Duration>) -> Result<Simulation, IoError> {
    let (text, command) = deck(netlist, command)?;
    let sim_type = command_to_sim_type(&command);
    if sim_type == SimType::Fft {
        return Err(IoError::new("A netlist takes no FFT command; use .tran with fourier."));
    }
    let mut after_run = Vec::new();
    let measured = is_plottable(sim_type) && extras.measurements.iter().any(|text| !text.is_empty());
    if measured {
        if sim_type == SimType::Noise {
            after_run.push("setplot previous".to_string());
        }
        for (row, text) in extras.measurements.iter().enumerate().filter(|(_, text)| !text.is_empty()) {
            after_run.extend(measure_commands(sim_type, row, &parse_measurement(sim_type, text).0));
        }
        if sim_type == SimType::Noise {
            after_run.push("setplot next".to_string());
        }
    }
    after_run.extend(extras.fourier.iter().map(|(signal, fundamental)| fourier_command(signal, fundamental)));
    let session = Session {
        before: CompatibilityMode::LtPspice.setting_commands(),
        netlist: text.clone(),
        after_load: Vec::new(),
        after_run,
        input_dir: Some(folder.to_path_buf()),
        timeout,
        live: Live::default(),
    };
    let mut results = ngspice.run_with(&session, extras.cancel.0.as_deref())?;
    // Forced by ngspice: a circuit it cannot parse leaves only its plot of constants.
    if results.current_plot == "const" {
        results.current_plot.clear();
    }
    let mut integrated_noise = Vec::new();
    if sim_type == SimType::Noise {
        for vector in results.all_vectors() {
            let value = results.get_real_vector(&vector, Some(1)).first().copied().unwrap_or(f64::NAN);
            integrated_noise.push((vector, value));
        }
        if let Some(number) = results.current_plot.strip_prefix("noise").and_then(|n| n.parse::<i64>().ok()) {
            results.current_plot = format!("noise{}", number - 1);
        }
    }
    let measurements = (extras.measurements.iter().enumerate())
        .map(|(row, text)| results.get_gain_vector(&measurement_result_name(row), None).first().copied().filter(|_| measured && !text.is_empty()))
        .collect();
    let axis = results.get_x_axis(sim_type);
    let signals = results.all_vectors().into_iter().filter(|vector| *vector != axis && !vector.starts_with("meas_result_")).map(|vector| vector_to_signal(&vector).1).filter(|signal| !signal.is_empty()).collect();
    Ok(Simulation { command, sim_type, options: 0, netlist: text, signals, results, integrated_noise, measurements, tuner_messages: Vec::new(), supplied: Vec::new(), warnings: Vec::new(), failure: None })
}
