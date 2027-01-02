// Port of KiCad 10.0.8 eeschema/sim/simulator_frame.cpp: the simulator window with its command, Run Simulation, the signals that the run offers, the plot of the chosen signals, the console and the netlist.

use crate::shell::feedback::Kind;

mod analysis;
mod complete;
mod analysis_view;
mod export;
mod guide;
pub(crate) mod failure;
mod failure_fix;
pub mod format;
mod host;
mod image;
pub(crate) mod job;
pub(crate) mod keys;
pub(crate) mod plot;
pub mod menu;
mod readout;
pub mod scenes;
mod tabs;
pub mod tuner;
pub(crate) mod view;
mod voltages;
mod wheel;

use std::path::PathBuf;

use kelvin_engine::core::Call;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::project::user_settings_dir;
use rune::TextEdit;
use rune_kit::Kit;
use serde_json::{Value, json};

pub use job::Running;
pub use plot::{Look, ZoomView};
pub use tabs::Tab;
pub use view::{DOCK_W, dock, view};

use crate::dialogs::session_only;
use crate::shell::{State, View};
use crate::theme::kit;

pub const TITLE: &str = "Simulator";
pub const NOT_FOUND: &str = kelvin_engine::sim::simulator::ngspice::NOT_FOUND;

fn path_file() -> Option<PathBuf> {
    user_settings_dir().filter(|_| !session_only()).map(|dir| dir.join("ngspice_path.txt"))
}

pub const DEFAULT_OPTIONS: u32 = 2544;

pub fn default_cursor_format() -> [String; 2] {
    ["3~s".to_owned(), "3~V".to_owned()]
}

pub fn default_cursor_formats() -> Vec<[String; 2]> {
    vec![default_cursor_format(); 3]
}

pub fn format_slot(number: usize) -> usize {
    if number <= 2 { number - 1 } else { number }
}

fn saved_path() -> String {
    path_file().and_then(|file| std::fs::read_to_string(file).ok()).map(|text| text.trim().to_owned()).unwrap_or_default()
}
pub const DEFAULT_TRACES: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    Side,
    Console,
    Legend,
    Dotted,
    Dark,
    Split,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bottom {
    Console,
    Netlist,
    Cursors,
    Measurements,
    UserSignals,
}

impl Bottom {
    pub fn label(self) -> &'static str {
        match self {
            Bottom::Console => "Console",
            Bottom::Netlist => "Netlist",
            Bottom::Cursors => "Cursors",
            Bottom::Measurements => "Measurements",
            Bottom::UserSignals => "User signals",
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct Tuner {
    pub reference: String,
    pub symbol: Option<Kiid>,
    pub value: f64,
    pub min: f64,
    pub max: f64,
    pub e_series: Option<tuner::ESeries>,
    pub multi: bool,
    pub steps: i32,
    pub value_edit: TextEdit,
    pub min_edit: TextEdit,
    pub max_edit: TextEdit,
    pub steps_edit: TextEdit,
    pub was_focused: [bool; 4],
}

#[derive(Clone, Debug, PartialEq)]
pub struct Measurement {
    pub expr: String,
    pub format: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Trace {
    pub signal: String,
    pub run: String,
    pub axis: usize,
    pub x: Vec<f64>,
    pub y: Vec<f64>,
}

impl Trace {
    pub fn name(&self) -> String {
        if self.run.is_empty() { self.signal.clone() } else { format!("{} ({})", self.signal, self.run) }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Titles {
    pub x: String,
    pub y: [String; 3],
}

#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub kind: String,
    pub command: String,
    pub analysis: String,
    pub x_axis: String,
    pub titles: Titles,
    pub signals: Vec<String>,
    pub traces: Vec<Trace>,
    pub log: Vec<String>,
    pub notes: usize,
    pub stale: bool,
    pub netlist: Vec<String>,
    pub points: Vec<(String, String)>,
    pub values: Vec<(String, f64)>,
    pub csv: Option<String>,
    pub problems: Vec<String>,
    pub measured: Vec<(String, String, String)>,
}

fn magnitude_to_db(magnitude: f64) -> f64 {
    if magnitude > 0.0 { 20.0 * magnitude.log10() } else { f64::NAN }
}

fn traces_from_json(t: &Value, kind: &str) -> Vec<Trace> {
    let signal = t["signal"].as_str().unwrap_or_default().to_owned();
    let numbers = |list: &Value| -> Vec<f64> { list.as_array().map(|items| items.iter().map(|v| v.as_f64().unwrap_or(f64::NAN)).collect()).unwrap_or_default() };
    let (x, y) = (numbers(&t["x"]), numbers(&t["y"]));
    let phase = signal.ends_with("(phase)");
    let current = signal.starts_with("I(");
    let power = signal.starts_with("P(");
    let axis = if power { 2 } else { usize::from(phase || (kind != "AC" && current)) };
    let labels: Vec<String> = t["run_labels"].as_array().map(|items| items.iter().map(|label| label.as_str().unwrap_or_default().to_owned()).collect()).unwrap_or_default();
    let sweep_size = t["sweep_size"].as_u64().map_or(x.len(), |size| size as usize);
    let sweeps: Vec<(String, Vec<f64>, Vec<f64>)> = if labels.len() > 1 && sweep_size > 0 && sweep_size * labels.len() <= x.len() {
        labels.into_iter().enumerate().map(|(at, label)| (label, x[at * sweep_size..(at + 1) * sweep_size].to_vec(), y[at * sweep_size..(at + 1) * sweep_size].to_vec())).collect()
    } else {
        vec![(String::new(), x, y)]
    };
    sweeps
        .into_iter()
        .map(|(run, mut x, mut y)| {
            if matches!(kind, "AC" | "FFT") {
                for value in &mut y {
                    *value = if phase { value.to_degrees() } else { magnitude_to_db(*value) };
                }
            }
            if matches!(kind, "AC" | "SP" | "NOISE" | "FFT") && x.first() == Some(&0.0) {
                x.remove(0);
                y.remove(0);
            }
            Trace { signal: signal.clone(), run, axis, x, y }
        })
        .collect()
}

fn titles(kind: &str, traces: &[Trace]) -> Titles {
    let x = match kind {
        "AC" | "SP" | "NOISE" | "FFT" => "Frequency (Hz)",
        "TRAN" => "Time (s)",
        "DC" => "Sweep",
        _ => "",
    };
    let first = |axis: usize| traces.iter().find(|t| t.axis == axis).map(|t| t.signal.as_str());
    let left = match (kind, first(0)) {
        ("AC", _) => "Gain (dB)",
        ("FFT", _) => "Intensity (dB)",
        (_, Some(signal)) if signal.starts_with("I(") => "Current (A)",
        (_, Some(_)) => "Voltage (V)",
        _ => "",
    };
    let right = match (kind, first(1)) {
        ("AC" | "SP", Some(_)) => "Phase (\u{b0})",
        (_, Some(signal)) if signal.ends_with("(phase)") => "Phase (\u{b0})",
        (_, Some(_)) => "Current (A)",
        _ => "",
    };
    let third = if first(2).is_some() { "Power (W)" } else { "" };
    Titles { x: x.to_owned(), y: [left.to_owned(), right.to_owned(), third.to_owned()] }
}

impl Run {
    fn model_notes(reply: &Value) -> Vec<String> {
        let warnings = reply["warnings"].as_array().into_iter().flatten().filter_map(|warning| warning["title"].as_str().map(str::to_owned));
        let models = reply["supplied_models"].as_array().into_iter().flatten().filter_map(|model| {
            let origin = match model["kind"].as_str()? {
                "open" => "Left open",
                "default" => "KiCad default",
                _ => "Kelvin estimate",
            };
            Some(format!("{} ({origin})  {}", model["reference"].as_str()?, model["about"].as_str()?))
        });
        warnings.chain(models).collect()
    }

    fn from_json(reply: &Value) -> Run {
        let kind = reply["type"].as_str().unwrap_or_default();
        let traces: Vec<Trace> = reply["traces"].as_array().map(|items| items.iter().flat_map(|t| traces_from_json(t, kind)).collect()).unwrap_or_default();
        let text = |key: &str| reply[key].as_str().unwrap_or_default().to_owned();
        let lines = |key: &str| reply[key].as_str().unwrap_or_default().lines().map(str::to_owned).collect::<Vec<_>>();
        let mut log = Self::model_notes(reply);
        let notes = log.len();
        log.extend(lines("log"));
        Run {
            titles: titles(kind, &traces),
            csv: reply["csv"].as_str().map(str::to_owned),
            measured: reply["measurements"].as_array().map(|items| items.iter().map(|m| (m["expr"].as_str().unwrap_or_default().to_owned(), m["text"].as_str().unwrap_or_default().to_owned(), m["format"].as_str().unwrap_or_default().to_owned())).collect()).unwrap_or_default(),
            problems: reply["problems"].as_array().map(|items| items.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect()).unwrap_or_default(),
            kind: kind.to_owned(),
            command: text("command"),
            analysis: text("analysis"),
            x_axis: text("x_axis"),
            signals: reply["signals"].as_array().map(|items| items.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect()).unwrap_or_default(),
            traces,
            log,
            notes,
            stale: false,
            netlist: lines("netlist"),
            values: reply["operating_points"].as_array().map(|items| items.iter().filter_map(|p| Some((p["key"].as_str()?.to_owned(), p["value"].as_f64()?))).collect()).unwrap_or_default(),
            points: reply["operating_points"]
                .as_array()
                .map(|items| items.iter().map(|p| (p["signal"].as_str().unwrap_or_default().to_owned(), p["text"].as_str().unwrap_or_default().to_owned())).collect())
                .unwrap_or_default(),
        }
    }
}

pub struct Simulator {
    pub tabs: Vec<Tab>,
    pub active: usize,
    pub command: TextEdit,
    pub chosen: Vec<String>,
    pub selected_signals: Vec<String>,
    pub signal_anchor: Option<String>,
    pub tuners: Vec<Tuner>,
    pub measurements: Vec<Measurement>,
    pub fourier: Vec<(String, String)>,
    pub format_form: Option<format::Form>,
    pub analysis: Option<Box<analysis::Form>>,
    pub user_signals: Vec<String>,
    pub measure_input: TextEdit,
    pub signal_input: TextEdit,
    pub editing_signal: Option<usize>,
    pub syntax_help: bool,
    pub run: Option<Run>,
    diagnosis: Option<(kelvin_engine::core::Stamp, serde_json::Value)>,
    voltages: voltages::Voltages,
    pub running: Option<Running>,
    pub rerun: bool,
    pub stopped: bool,
    pub error: Option<String>,
    pub path: String,
    pub path_input: TextEdit,
    pub missing: Option<String>,
    pub workbook: Option<PathBuf>,
    pub saved: Option<Value>,
    pub save_as_requested: bool,
    pub bottom: Bottom,
    pub options: u32,
    pub compat: i64,
    pub cursors: Vec<Option<f64>>,
    pub cursor_signals: Vec<Option<String>>,
    pub cursor_formats: Vec<[String; 2]>,
    pub cursor: usize,
    pub look: Look,
    pub zoom_undo: Vec<ZoomView>,
    pub zoom_redo: Vec<ZoomView>,
    pub side: Option<bool>,
    pub expanded: bool,
    pub console: bool,
    pub kit: Kit,
    pub guide: Option<Box<guide::Guide>>,
}

impl Simulator {
    pub fn shown_look(&self) -> Look {
        let mut margins = self.look.margins;
        if self.run.as_ref().is_some_and(|run| plot::split_active(run, self.look)) {
            margins.right = plot::SPLIT_RIGHT;
        } else if self.run.as_ref().is_some_and(|run| run.traces.iter().any(|trace| trace.axis == 2)) {
            margins.right = margins.right.max(plot::THIRD_AXIS_MARGIN);
        }
        Look { legend: if self.expanded { self.look.legend } else { self.look.docked }, margins, ..self.look }
    }
}

pub fn sim(s: &mut State) -> &mut Simulator {
    s.simulator.as_mut().expect("the simulator is open while its view shows")
}

impl State {
    pub fn show_simulator(&mut self) {
        if crate::embed::on() { self.simulator_show_frame() } else { self.open_simulator() }
    }

    pub fn open_simulator(&mut self) {
        if self.engine.as_ref().is_none_or(|engine| engine.design().schematic.is_none()) {
            self.say(Kind::Refusal { near: None }, TITLE, "Open a project with a schematic first.");
            return;
        }
        self.simulator = Some(Box::new(Simulator { tabs: vec![Tab::new("")], active: 0, command: TextEdit::new(""), chosen: Vec::new(), selected_signals: Vec::new(), signal_anchor: None, tuners: Vec::new(), measurements: Vec::new(), fourier: Vec::new(), format_form: None, analysis: None, user_signals: Vec::new(), measure_input: TextEdit::new(""), signal_input: TextEdit::new(""), editing_signal: None, syntax_help: false, run: None, running: None, diagnosis: None, voltages: voltages::Voltages::default(), rerun: false, stopped: false, error: None, path: saved_path(), path_input: TextEdit::new(saved_path()), missing: None, workbook: None, saved: None, save_as_requested: false, bottom: Bottom::Console, options: DEFAULT_OPTIONS, compat: job::project_compatibility(self.engine.as_ref()), cursors: vec![None; 2], cursor_signals: vec![None; 2], cursor_formats: default_cursor_formats(), cursor: 0, look: Look { legend: true, ..Look::default() }, zoom_undo: Vec::new(), zoom_redo: Vec::new(), side: None, expanded: false, console: true, kit: kit(&self.theme.c), guide: None }));
        self.ui.palette_open = false;
        self.set_view(View::Schematic);
        self.simulator_check_ngspice();
        self.simulator_guide_open();
    }

    pub fn simulator_check_ngspice(&mut self) {
        let Some(simulator) = self.simulator.as_ref() else { return };
        let reply = self.engine.as_ref().and_then(|engine| engine.query("sim.ngspice", &json!({ "path": simulator.path })).ok());
        let missing = reply.filter(|reply| reply["found"] != json!(true)).map(|reply| reply["problem"].as_str().unwrap_or(NOT_FOUND).to_owned());
        sim(self).missing = missing;
    }

    pub fn simulator_use_path(&mut self) {
        let path = sim(self).path_input.text.trim().to_owned();
        sim(self).path = path.clone();
        sim(self).voltages.interrupt();
        self.simulator_show_operating_points(Vec::new());
        if let Some(file) = path_file()
            && let Err(error) = std::fs::write(&file, &path)
        {
            self.say(Kind::Refusal { near: None }, TITLE, format!("Could not save the ngspice path to '{}': {error}", file.display()));
        }
        self.simulator_check_ngspice();
    }

    pub fn close_simulator(&mut self) {
        if self.probing() || self.tuning() {
            crate::shell::tools::cancel(self);
        }
        self.simulator_stop();
        self.simulator = None;
        self.simulator_show_operating_points(Vec::new());
    }

    pub fn simulator_signal_press(&mut self, signal: &str, mods: rune::Mods) {
        let simulator = sim(self);
        if mods.cmd || mods.ctrl {
            match simulator.selected_signals.iter().position(|selected| selected == signal) {
                Some(at) => {
                    simulator.selected_signals.remove(at);
                }
                None => simulator.selected_signals.push(signal.to_owned()),
            }
            simulator.signal_anchor = Some(signal.to_owned());
        } else if mods.shift {
            let signals = simulator.run.as_ref().map(|run| run.signals.clone()).unwrap_or_default();
            let at = |wanted: &str| signals.iter().position(|name| name == wanted);
            let from = simulator.signal_anchor.as_deref().and_then(at).or_else(|| at(signal)).unwrap_or(0);
            let to = at(signal).unwrap_or(from);
            simulator.selected_signals = signals[from.min(to)..=from.max(to)].to_vec();
        } else {
            simulator.selected_signals.clear();
            simulator.signal_anchor = Some(signal.to_owned());
            self.simulator_toggle(signal);
        }
    }

    pub fn simulator_toggle(&mut self, signal: &str) {
        let simulator = sim(self);
        match simulator.chosen.iter().position(|chosen| chosen == signal) {
            Some(at) => {
                simulator.chosen.remove(at);
                if let Some(run) = simulator.run.as_mut() {
                    run.traces.retain(|trace| trace.signal != signal);
                }
            }
            None => {
                simulator.chosen.push(signal.to_owned());
                self.simulator_run();
            }
        }
    }

    pub fn simulator_show_operating_points(&mut self, values: Vec<(String, f64)>) {
        let (Some(engine), Some(sheets)) = (self.engine.as_ref(), self.sheets.as_mut()) else { return };
        let Some(schematic) = engine.design().schematic.as_ref() else { return };
        if sheets.op_values.is_empty() && values.is_empty() {
            return;
        }
        sheets.set_operating_points(schematic, values.into_iter().collect());
        self.rebuild_sheet();
    }

    pub fn simulator_expand(&mut self, on: bool) {
        sim(self).expanded = on;
    }

    pub fn simulator_flip(&mut self, panel: Panel) {
        let simulator = sim(self);
        match panel {
            Panel::Side => simulator.side = Some(!simulator.side.unwrap_or(simulator.expanded)),
            Panel::Console => simulator.console = !simulator.console,
            Panel::Legend if simulator.expanded => simulator.look.legend = !simulator.look.legend,
            Panel::Legend => simulator.look.docked = !simulator.look.docked,
            Panel::Dotted => simulator.look.dotted = !simulator.look.dotted,
            Panel::Dark => simulator.look.dark = !simulator.look.dark,
            Panel::Split => simulator.look.split = !simulator.look.split,
        }
    }

    pub fn simulator_probe(&mut self, signal: &str) {
        if sim(self).run.is_none() {
            self.simulator_run_now();
        }
        let simulator = sim(self);
        let Some(run) = simulator.run.as_ref() else { return };
        let offered: Vec<String> = run.signals.iter().filter(|name| name.as_str() == signal || name.strip_prefix(signal).is_some_and(|rest| rest.starts_with(" ("))).cloned().collect();
        if offered.is_empty() {
            self.say(Kind::Refusal { near: None }, TITLE, format!("{signal} is not a signal of this analysis."));
            return;
        }
        let added: Vec<String> = offered.into_iter().filter(|name| !simulator.chosen.contains(name)).collect();
        if added.is_empty() {
            return;
        }
        simulator.chosen.extend(added);
        self.simulator_run();
    }

    pub fn simulator_tune(&mut self, reference: &str, symbol: Option<Kiid>) {
        if sim(self).tuners.iter().any(|tuner| tuner.reference == reference) {
            return;
        }
        let Some(reply) = self.engine.as_ref().map(|engine| engine.query("sim.tuner", &json!({ "reference": reference }))) else { return };
        match reply {
            Ok(reply) => {
                let number = |key: &str| reply[key].as_f64().unwrap_or_default();
                sim(self).tuners.push(Tuner::new(reference, symbol, number("value"), number("min"), number("max")));
                self.simulator_run();
            }
            Err(error) => self.say(Kind::Refusal { near: None }, TITLE, error.to_string()),
        }
    }

    pub fn simulator_tuner_set(&mut self, reference: &str, value: f64) {
        if let Some(tuner) = sim(self).tuners.iter_mut().find(|tuner| tuner.reference == reference) {
            tuner.set_value(value);
        }
    }

    pub fn simulator_tuner_remove(&mut self, reference: &str) {
        sim(self).tuners.retain(|tuner| tuner.reference != reference);
        self.simulator_run();
    }

    pub fn simulator_tuner_save(&mut self, reference: &str) {
        let Some(tuner) = sim(self).tuners.iter().find(|tuner| tuner.reference == reference && !tuner.multi).cloned() else { return };
        if let Some(id) = tuner.symbol {
            self.engine_call(Call { command: "sim.update_tuner_value".into(), args: json!({ "id": id.to_string(), "value": tuner.value_edit.text }) });
        }
    }

    pub fn simulator_add_measurement(&mut self) {
        let simulator = sim(self);
        let expression = simulator.measure_input.text.trim().to_owned();
        let words: Vec<&str> = expression.split_whitespace().collect();
        if let ["FOURIER" | "Fourier" | "fourier", signal, fundamental] = words[..] {
            let entry = (signal.to_owned(), fundamental.to_owned());
            if !simulator.fourier.contains(&entry) {
                simulator.fourier.push(entry);
            }
        } else if expression.is_empty() || simulator.measurements.iter().any(|measurement| measurement.expr == expression) {
            return;
        } else {
            simulator.measurements.push(Measurement { expr: expression, format: String::new() });
        }
        simulator.measure_input = TextEdit::new("");
        self.simulator_run();
    }

    pub fn simulator_add_measurement_of(&mut self, function: &str, signal: &str) {
        if signal.ends_with(" (phase)") {
            return;
        }
        let mut signal = signal.to_owned();
        if signal.ends_with(" (gain)") || signal.ends_with(" (amplitude)") {
            signal.truncate(signal.rfind(" (").unwrap_or(signal.len()));
            if signal.to_uppercase().starts_with("V(") {
                signal = format!("vdb{}", &signal[1..]);
            }
        }
        let simulator = sim(self);
        let expr = format!("{function} {signal}");
        if !simulator.measurements.iter().any(|measurement| measurement.expr == expr) {
            simulator.measurements.push(Measurement { expr, format: String::new() });
        }
        simulator.bottom = Bottom::Measurements;
        self.simulator_run();
    }

    pub fn simulator_remove_measurement(&mut self, row: usize) {
        let simulator = sim(self);
        if row < simulator.measurements.len() {
            simulator.measurements.remove(row);
            self.simulator_run();
        }
    }

    pub fn simulator_remove_fourier(&mut self, at: usize) {
        let simulator = sim(self);
        if at < simulator.fourier.len() {
            simulator.fourier.remove(at);
            self.simulator_run();
        }
    }

    pub fn simulator_complete_signal(&mut self, start: usize, insert: &str) {
        let simulator = sim(self);
        let Some(head) = simulator.signal_input.text.get(..start).map(str::to_owned) else { return };
        simulator.signal_input = TextEdit::new(format!("{head}{insert}"));
    }

    pub fn simulator_suggest_measurement(&mut self, function: &str) {
        let simulator = sim(self);
        let signal = simulator.chosen.iter().find(|signal| signal.starts_with(['V', 'I', 'P'])).map_or("V(out)", |signal| signal.split(" (").next().unwrap_or(signal));
        simulator.measure_input = TextEdit::new(format!("{function} {signal}"));
    }

    pub fn simulator_edit_user_signal(&mut self, at: usize) {
        let simulator = sim(self);
        if let Some(expression) = simulator.user_signals.get(at).cloned() {
            simulator.signal_input = TextEdit::new(&expression);
            simulator.editing_signal = Some(at);
        }
    }

    pub fn simulator_toggle_syntax_help(&mut self) {
        let simulator = sim(self);
        simulator.syntax_help = !simulator.syntax_help;
    }

    pub fn simulator_add_user_signal(&mut self) {
        let simulator = sim(self);
        let expression = simulator.signal_input.text.trim().to_owned();
        if let Some(row) = simulator.editing_signal.take().filter(|row| *row < simulator.user_signals.len()) {
            let old = simulator.user_signals[row].clone();
            simulator.signal_input = TextEdit::new("");
            if expression.is_empty() {
                return self.simulator_remove_user_signal(row);
            }
            if expression != old && !simulator.user_signals.contains(&expression) {
                simulator.user_signals[row] = expression.clone();
                for signal in simulator.chosen.iter_mut().filter(|signal| **signal == old) {
                    *signal = expression.clone();
                }
                if let Some(run) = simulator.run.as_mut() {
                    run.traces.retain(|trace| trace.signal != old);
                }
                self.simulator_run();
            }
            return;
        }
        if expression.is_empty() || simulator.user_signals.contains(&expression) {
            return;
        }
        simulator.user_signals.push(expression.clone());
        simulator.chosen.push(expression);
        simulator.signal_input = TextEdit::new("");
        self.simulator_run();
    }

    pub fn simulator_remove_user_signal(&mut self, at: usize) {
        let simulator = sim(self);
        simulator.editing_signal = None;
        if at < simulator.user_signals.len() {
            let removed = simulator.user_signals.remove(at);
            simulator.chosen.retain(|signal| *signal != removed);
            if let Some(run) = simulator.run.as_mut() {
                run.traces.retain(|trace| trace.signal != removed);
            }
            self.simulator_run();
        }
    }

    pub fn simulator_bottom(&mut self, bottom: Bottom) {
        sim(self).bottom = bottom;
    }

    pub fn simulator_cursor_pick(&mut self, cursor: usize) {
        sim(self).cursor = cursor;
    }

    pub fn simulator_cursor_set(&mut self, x: f64) {
        let simulator = sim(self);
        let at = simulator.cursor;
        simulator.cursors[at] = Some(x);
        let plotted = |signal: &String| simulator.run.as_ref().is_some_and(|run| run.traces.iter().any(|trace| &trace.signal == signal));
        if !simulator.cursor_signals[at].as_ref().is_some_and(plotted) {
            simulator.cursor_signals[at] = simulator.run.as_ref().and_then(|run| run.traces.first()).map(|trace| trace.signal.clone());
        }
        simulator.bottom = Bottom::Cursors;
    }

    pub fn simulator_cursor_on(&mut self, number: usize, signal: &str) {
        let simulator = sim(self);
        if number >= simulator.cursors.len() {
            return;
        }
        if simulator.cursor_signals[number].as_deref() == Some(signal) {
            simulator.cursors[number] = None;
            simulator.cursor_signals[number] = None;
            return;
        }
        simulator.cursor_signals[number] = Some(signal.to_owned());
        if simulator.cursors[number].is_none()
            && let Some(run) = simulator.run.as_ref()
        {
            let fraction = if number == 0 { 0.4 } else { 0.6 };
            simulator.cursors[number] = Some(plot::x_axis_of(run, simulator.shown_look()).at_fraction(fraction));
        }
        simulator.cursor = number;
        simulator.bottom = Bottom::Cursors;
    }

    pub fn simulator_cursor_add(&mut self) {
        let simulator = sim(self);
        simulator.cursors.push(None);
        simulator.cursor_signals.push(None);
        for tab in &mut simulator.tabs {
            tab.cursors.push(None);
            tab.cursor_signals.push(None);
        }
        simulator.cursor_formats.push(default_cursor_format());
        simulator.cursor = simulator.cursors.len() - 1;
    }

    pub fn simulator_cursor_remove_last(&mut self) {
        let simulator = sim(self);
        if simulator.cursors.len() <= 2 {
            return;
        }
        simulator.cursors.pop();
        simulator.cursor_signals.pop();
        for tab in &mut simulator.tabs {
            tab.cursors.pop();
            tab.cursor_signals.pop();
        }
        simulator.cursor_formats.pop();
        simulator.cursor = simulator.cursor.min(simulator.cursors.len() - 1);
    }

    pub fn simulator_cursors_clear(&mut self) {
        let simulator = sim(self);
        simulator.cursors = vec![None; simulator.cursors.len()];
        simulator.cursor_signals = vec![None; simulator.cursors.len()];
        if simulator.bottom == Bottom::Cursors {
            simulator.bottom = Bottom::Console;
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn an_ac_reply_becomes_decibels_and_degrees_on_two_axes_without_the_zero_frequency() {
        let reply = json!({
            "type": "AC", "command": ".ac dec 10 1 1meg", "analysis": "Small-Signal Analysis", "x_axis": "frequency",
            "signals": ["V(/out) (gain)", "V(/out) (phase)"],
            "traces": [
                { "signal": "V(/out) (gain)", "y_unit": "V", "x": [0.0, 10.0, 100.0], "y": [1.0, 0.1, 0.0] },
                { "signal": "V(/out) (phase)", "y_unit": "rad", "x": [0.0, 10.0, 100.0], "y": [0.0, std::f64::consts::PI, 0.5] },
            ],
        });
        let run = Run::from_json(&reply);
        let (gain, phase) = (&run.traces[0], &run.traces[1]);
        assert_eq!((gain.axis, phase.axis), (0, 1));
        assert_eq!(gain.x, vec![10.0, 100.0]);
        assert!((gain.y[0] + 20.0).abs() < 1e-9 && gain.y[1].is_nan());
        assert!((phase.y[0] - 180.0).abs() < 1e-9);
        assert_eq!((run.titles.x.as_str(), run.titles.y[0].as_str()), ("Frequency (Hz)", "Gain (dB)"));
    }


}
