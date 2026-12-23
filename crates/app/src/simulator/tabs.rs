// Port of KiCad 10.0.8 eeschema/sim/simulator_frame_ui.cpp (NewPlotPanel, OnSimTabClose, LoadWorkbook, SaveWorkbook): the analysis tabs and the workbook file.

use std::path::PathBuf;

use kelvin_engine::core::DocId;
use rune::{FileDialogOptions, TextEdit, Tx};
use serde_json::{Value, json};

use super::plot::{Look, Margins};
use super::{Measurement, Run, TITLE, Tuner, default_cursor_format, default_cursor_formats, sim};
use crate::shell::State;
use crate::shell::feedback::Kind;

pub struct Tab {
    pub command: String,
    pub chosen: Vec<String>,
    pub tuners: Vec<Tuner>,
    pub measurements: Vec<Measurement>,
    pub fourier: Vec<(String, String)>,
    pub run: Option<Run>,
    pub cursors: Vec<Option<f64>>,
    pub cursor_signals: Vec<Option<String>>,
    pub options: u32,
    pub look: Look,
}

impl Tab {
    pub fn new(command: &str) -> Tab {
        Tab { command: command.to_owned(), chosen: Vec::new(), tuners: Vec::new(), measurements: Vec::new(), fourier: Vec::new(), run: None, cursors: vec![None; 2], cursor_signals: vec![None; 2], options: super::DEFAULT_OPTIONS, look: Look { legend: true, ..Look::default() } }
    }
}

pub fn label(command: &str, run: Option<&Run>, number: usize) -> String {
    let command = run.map_or(command, |run| run.command.as_str());
    let name = match command.split_whitespace().next().unwrap_or_default().to_lowercase().as_str() {
        ".tran" => "Transient",
        ".ac" => "AC",
        ".dc" => "DC sweep",
        ".op" => "Operating point",
        ".noise" => "Noise",
        ".sp" => "S-parameters",
        "" => "Schematic",
        _ => "Analysis",
    };
    format!("{number} {name}")
}

impl State {
    fn simulator_park(&mut self) {
        let simulator = sim(self);
        let current = Tab { command: simulator.command.text.clone(), chosen: std::mem::take(&mut simulator.chosen), tuners: std::mem::take(&mut simulator.tuners), measurements: std::mem::take(&mut simulator.measurements), fourier: std::mem::take(&mut simulator.fourier), run: simulator.run.take(), cursors: std::mem::take(&mut simulator.cursors), cursor_signals: std::mem::take(&mut simulator.cursor_signals), options: simulator.options, look: simulator.look };
        let at = simulator.active;
        simulator.tabs[at] = current;
    }

    fn simulator_unpark(&mut self, at: usize) {
        let simulator = sim(self);
        simulator.active = at;
        let tab = std::mem::replace(&mut simulator.tabs[at], Tab::new(""));
        simulator.cursors = tab.cursors;
        simulator.cursor_signals = tab.cursor_signals;
        simulator.options = tab.options;
        simulator.look = Look { dark: simulator.look.dark, ..tab.look };
        simulator.cursors.resize(simulator.cursor_formats.len() - 1, None);
        simulator.cursor_signals.resize(simulator.cursor_formats.len() - 1, None);
        simulator.cursor = simulator.cursor.min(simulator.cursors.len() - 1);
        simulator.command = TextEdit::new(&tab.command);
        (simulator.chosen, simulator.tuners, simulator.measurements, simulator.fourier, simulator.run) = (tab.chosen, tab.tuners, tab.measurements, tab.fourier, tab.run);
        simulator.format_form = None;
        simulator.error = None;
        simulator.stopped = false;
    }

    fn simulator_settle(&mut self) {
        self.simulator_stop();
        self.simulator_wait();
        let simulator = sim(self);
        simulator.stopped = false;
        simulator.rerun = false;
    }

    pub fn simulator_select_tab(&mut self, at: usize) {
        if at == sim(self).active || at >= sim(self).tabs.len() {
            return;
        }
        self.simulator_settle();
        self.simulator_park();
        self.simulator_unpark(at);
    }

    pub fn simulator_new_tab(&mut self) {
        self.simulator_settle();
        self.simulator_park();
        let simulator = sim(self);
        simulator.tabs.push(Tab::new(""));
        let at = simulator.tabs.len() - 1;
        self.simulator_unpark(at);
    }

    pub fn simulator_close_tab(&mut self, at: usize) {
        if sim(self).tabs.len() < 2 || at >= sim(self).tabs.len() {
            return;
        }
        self.simulator_settle();
        self.simulator_park();
        let simulator = sim(self);
        simulator.tabs.remove(at);
        let next = match simulator.active {
            active if active > at => active - 1,
            active if active == at => at.min(simulator.tabs.len() - 1),
            active => active,
        };
        self.simulator_unpark(next);
    }

    pub(super) fn workbook_file(&self) -> Option<PathBuf> {
        if let Some(file) = self.simulator.as_ref().and_then(|simulator| simulator.workbook.clone()) {
            return Some(file);
        }
        let engine = self.engine.as_ref()?;
        engine.design().schematic.as_ref()?;
        Some(engine.design().file(DocId::Screen(0)).with_extension("wbk"))
    }

    pub(super) fn workbook_content(&self, formats: &[[String; 2]]) -> Option<Value> {
        let simulator = self.simulator.as_ref()?;
        let cursor_formats: Vec<Value> = formats.iter().map(|[x, y]| json!({ "x": x, "y": y })).collect();
        let tabs: Vec<Value> = (0..simulator.tabs.len())
            .map(|at| {
                let (command, chosen, run, cursors, signals, measurements, look) = if at == simulator.active {
                    (&simulator.command.text, &simulator.chosen, simulator.run.as_ref(), &simulator.cursors, &simulator.cursor_signals, &simulator.measurements, simulator.look)
                } else {
                    let tab = &simulator.tabs[at];
                    (&tab.command, &tab.chosen, tab.run.as_ref(), &tab.cursors, &tab.cursor_signals, &tab.measurements, tab.look)
                };
                let Margins { top, right, bottom, left } = look.margins;
                let plot_setup = json!({ "dotted": look.dotted, "grid": !look.hide_grid, "legend": look.legend, "margins": { "top": top.round() as i64, "right": right.round() as i64, "bottom": bottom.round() as i64, "left": left.round() as i64 }, "fixed": look.fixed });
                let cursors: Vec<Value> = cursors.iter().zip(signals).map(|(x, signal)| match (x, signal) { (Some(x), Some(signal)) => json!({ "x": x, "signal": signal }), (Some(x), None) => json!(x), _ => Value::Null }).collect();
                let colors: Vec<Value> = chosen
                    .iter()
                    .map(|signal| run.and_then(|run| run.traces.iter().position(|trace| trace.name() == *signal)).map_or(Value::Null, |index| json!(super::plot::trace_hex(index))))
                    .collect();
                json!({ "command": run.map_or(command.as_str(), |run| run.command.as_str()), "signals": chosen, "colors": colors, "cursors": cursors, "measurements": measurements.iter().map(|measurement| json!({ "expr": measurement.expr, "format": measurement.format })).collect::<Vec<_>>(), "plot_setup": plot_setup })
            })
            .filter(|tab| !tab["command"].as_str().unwrap_or_default().is_empty())
            .collect();
        Some(json!({ "tabs": tabs, "user_signals": simulator.user_signals, "cursor_formats": cursor_formats }))
    }

    pub fn simulator_save_workbook(&mut self) {
        let Some(file) = self.workbook_file() else { return };
        let simulator = sim(self);
        let formats = match (simulator.run.as_ref(), simulator.cursors.is_empty()) {
            (Some(run), false) => super::view::updated_formats(run, &simulator.cursors, &simulator.cursor_signals, &simulator.cursor_formats),
            _ => simulator.cursor_formats.clone(),
        };
        let Some(content) = self.workbook_content(&formats) else { return };
        let saved = self.engine.as_ref().ok_or("No project is open.".to_owned()).and_then(|engine| engine.query("sim.workbook_text", &content).map_err(|error| error.to_string())).and_then(|reply| {
            kelvin_engine::atomic_file::write(file.as_ref(), reply["workbook"].as_str().unwrap_or_default().as_bytes()).map_err(|error| format!("{}: {error}", file.display()))
        });
        match saved {
            Ok(()) => {
                self.simulator_settled_workbook();
                self.say(Kind::Info, TITLE, format!("Saved the workbook {}", file.display()));
            }
            Err(error) => self.say(Kind::Refusal { near: None }, TITLE, error),
        }
    }

    pub fn simulator_workbook_to(&mut self, file: PathBuf) {
        let file = if file.extension().is_none() { file.with_extension("wbk") } else { file };
        sim(self).workbook = Some(file);
        self.simulator_save_workbook();
    }

    pub fn simulator_save_workbook_as(&mut self, tx: &mut Tx) {
        let Some(current) = self.workbook_file() else { return };
        let options = FileDialogOptions { title: "Save Workbook As".into(), directory: current.parent().map(PathBuf::from), file_name: current.file_name().map(|name| name.to_string_lossy().into_owned()), ..Default::default() }.filter("Workbook files", &["wbk"]);
        tx.save_file(options, |s: &mut State, result, _| {
            if let Ok(Some(path)) = result
                && s.simulator.is_some()
            {
                s.simulator_workbook_to(path);
            }
        });
    }

    pub fn take_workbook_save_as(&mut self, tx: &mut Tx) -> bool {
        if !self.simulator.as_mut().is_some_and(|simulator| std::mem::take(&mut simulator.save_as_requested)) {
            return false;
        }
        self.simulator_save_workbook_as(tx);
        true
    }

    pub fn simulator_open_workbook(&mut self) {
        let Some(file) = self.workbook_file() else { return };
        if !file.is_file() {
            self.say(Kind::Refusal { near: None }, TITLE, format!("There is no workbook {}. Save one first.", file.display()));
            return;
        }
        if let Err(error) = self.simulator_load_workbook(&json!({ "file": file.to_string_lossy() })) {
            return self.say(Kind::Refusal { near: None }, TITLE, error);
        }
        self.simulator_settled_workbook();
        self.simulator_run();
    }

    pub(super) fn simulator_load_workbook(&mut self, from: &Value) -> Result<(), String> {
        let engine = self.engine.as_ref().ok_or("No project is open.")?;
        let reply = engine.query("sim.workbook", from).map_err(|error| error.to_string())?;
        let formats: Vec<[String; 2]> = reply["cursor_formats"].as_array().into_iter().flatten().map(|slot| [slot["x"].as_str(), slot["y"].as_str()].map(|format| format.unwrap_or("3~V").to_owned())).collect();
        let tabs: Vec<Tab> = reply["tabs"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|tab| {
                let mut opened = Tab::new(tab["command"].as_str().unwrap_or_default());
                opened.chosen = tab["traces"].as_array().into_iter().flatten().filter_map(|trace| trace["signal"].as_str().map(str::to_owned)).collect();
                opened.cursors = tab["saved_cursors"].as_array().into_iter().flatten().map(Value::as_f64).collect();
                opened.cursor_signals = tab["saved_cursor_signals"].as_array().into_iter().flatten().map(|signal| signal.as_str().map(str::to_owned)).collect();
                opened.cursor_signals.resize(opened.cursors.len(), None);
                let setup = &tab["plot_setup"];
                let margin = |side: &str, default: f32| setup["margins"][side].as_f64().map_or(default, |margin| margin as f32);
                let defaults = Margins::default();
                let fixed = |slot: usize| Some((setup["fixed"][slot][0].as_f64()?, setup["fixed"][slot][1].as_f64()?));
                let legend = setup["legend"].as_bool().unwrap_or(false);
                opened.look = Look { dotted: setup["dotted"].as_bool().unwrap_or(false), hide_grid: !setup["grid"].as_bool().unwrap_or(true), legend, docked: legend, margins: Margins { top: margin("top", defaults.top), right: margin("right", defaults.right), bottom: margin("bottom", defaults.bottom), left: margin("left", defaults.left) }, fixed: [fixed(0), fixed(1), fixed(2)], ..Look::default() };
                opened.measurements = tab["measurements"].as_array().into_iter().flatten().filter_map(|measurement| Some(Measurement { expr: measurement["expr"].as_str()?.to_owned(), format: measurement["format"].as_str().unwrap_or_default().to_owned() })).collect();
                opened
            })
            .collect();
        self.simulator_settle();
        let simulator = sim(self);
        simulator.user_signals = reply["user_defined_signals"].as_array().into_iter().flatten().filter_map(|signal| signal.as_str().map(str::to_owned)).collect();
        if tabs.is_empty() {
            return Err("The workbook has no analysis tab.".to_owned());
        }
        let count = tabs.iter().map(|tab| tab.cursors.len()).max().unwrap_or(0).max(2);
        let mut formats = if formats.len() >= 3 { formats } else { default_cursor_formats() };
        formats.resize(count + 1, default_cursor_format());
        simulator.cursor_formats = formats;
        simulator.tabs = tabs;
        for tab in &mut simulator.tabs {
            tab.cursors.resize(count, None);
            tab.cursor_signals.resize(count, None);
        }
        self.simulator_unpark(0);
        Ok(())
    }
}
