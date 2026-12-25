// Port of KiCad 10.0.8 eeschema/sim/simulator_frame_ui.cpp (LoadWorkbook, loadJsonWorkbook, SaveWorkbook,
// SaveCursorToWorkbook, CustomCursorsInit, CreateNewCursor, vectorNameFromSignalName) and
// eeschema/sim/legacy_workbook.cpp.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use serde_json::{Map, Value, json};

use crate::io_error::IoError;
use crate::font::strings::unescape_string;
use crate::project::json as nlohmann;
use crate::sch::netlist::Netlist;
use crate::sch::netlist::spice::{
    OPTION_ADJUST_INCLUDE_PATHS, OPTION_ADJUST_PASSIVE_VALS, OPTION_DEFAULT_FLAGS, OPTION_SAVE_ALL_CURRENTS,
    OPTION_SAVE_ALL_DISSIPATIONS, OPTION_SAVE_ALL_EVENTS, OPTION_SAVE_ALL_VOLTAGES, SpiceExporter,
};
use crate::settings::color4d::{Color4d, WxColour, wx_colour_set};
use crate::sim::spice_value::{PFX_NONE, SpiceValue, SpiceValueFormat};

use super::circuit_model::sch_text_sim_command;
use super::frame::{Simulation, vector_name_from_signal_name};
use super::measure::{RunExtras, measurement_text, parse_measurement};
use super::multi_run::{MultiRunTuner, simulate_multi_run};
use super::ngspice::Ngspice;
use super::plot_tab::{PlotTab, PlotTrace, SimTab, axes, trace_id};
use super::{SimType, trace, type_to_name};

const WORKBOOK_VERSION: i64 = 7;

const INVALID_COLOUR: WxColour = WxColour { red: 0, green: 0, blue: 0, alpha: 255 };

#[derive(Debug, Clone, PartialEq)]
pub struct Workbook {
    pub tabs: Vec<SimTab>,
    pub user_defined_signals: BTreeMap<i32, String>,
    pub custom_cursors_cnt: i32,
    pub cursor_formats: Vec<[SpiceValueFormat; 2]>,
}

fn default_cursor_formats() -> [SpiceValueFormat; 2] {
    [SpiceValueFormat { precision: 3, range: "~s".to_string() }, SpiceValueFormat { precision: 3, range: "~V".to_string() }]
}

impl Default for Workbook {
    fn default() -> Workbook {
        Workbook { tabs: Vec::new(), user_defined_signals: BTreeMap::new(), custom_cursors_cnt: 3, cursor_formats: vec![default_cursor_formats(); 3] }
    }
}

pub fn vector_name_from_signal_id(id: i32) -> String {
    format!("user{id}")
}

fn type_error(what: &str) -> IoError {
    IoError::new(format!("Json type error reading the workbook: {what}"))
}

fn member<'v>(object: &'v Value, key: &str) -> Result<&'v Value, IoError> {
    object.get(key).ok_or_else(|| type_error(&format!("no key '{key}'")))
}

fn text(value: &Value) -> Result<String, IoError> {
    value.as_str().map(str::to_string).ok_or_else(|| type_error(&format!("{value} is not a string")))
}

fn flag(value: &Value) -> Result<bool, IoError> {
    value.as_bool().ok_or_else(|| type_error(&format!("{value} is not a boolean")))
}

fn number(value: &Value) -> Result<f64, IoError> {
    value.as_f64().ok_or_else(|| type_error(&format!("{value} is not a number")))
}

fn integer(value: &Value) -> Result<i64, IoError> {
    match value.as_i64() {
        Some(n) => Ok(n),
        None => number(value).map(|n| n as i64),
    }
}

fn colour(text: &str) -> WxColour {
    wx_colour_set(text).unwrap_or(INVALID_COLOUR)
}

struct TextFile<'a> {
    lines: Vec<&'a str>,
    current: usize,
}

impl<'a> TextFile<'a> {
    fn new(contents: &'a str) -> TextFile<'a> {
        let mut lines: Vec<&str> = contents.split("\r\n").flat_map(|part| part.split(['\n', '\r'])).collect();
        if lines.last() == Some(&"") {
            lines.pop();
        }
        TextFile { lines, current: 0 }
    }

    fn first_line(&mut self) -> &'a str {
        self.current = 0;
        self.lines.first().copied().unwrap_or_default()
    }

    fn next_line(&mut self) -> &'a str {
        self.current += 1;
        self.lines.get(self.current).copied().unwrap_or_default()
    }

    fn expecting(&self, what: &str) -> IoError {
        IoError::new(format!("Error loading workbook: line {}: {what}.", self.current + 1))
    }
}

fn to_long(text: &str) -> Option<i64> {
    let trimmed = text.trim_start();
    let digits = trimmed.strip_prefix(['+', '-']).unwrap_or(trimmed);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    trimmed.parse().ok()
}

impl Workbook {
    pub fn create_new_cursor(&mut self) {
        self.cursor_formats.push(default_cursor_formats());
        self.custom_cursors_cnt += 1;
    }

    pub fn new_sim_tab(&mut self, sim_command: &str) -> &mut SimTab {
        self.tabs.push(SimTab::new(sim_command));
        self.tabs.last_mut().expect("a tab was pushed")
    }

    fn vector_name_from_signal_name(&self, signal_name: &str) -> String {
        vector_name_from_signal_name(signal_name, SimType::Unknown, "", &self.user_defined_signals).0
    }

    pub fn load(&mut self, contents: &str) -> Result<(), IoError> {
        let first_line = TextFile::new(contents).first_line();
        let legacy = first_line.starts_with("version ") || to_long(first_line).is_some();
        self.tabs.clear();
        self.user_defined_signals.clear();
        if legacy { self.load_legacy_workbook(contents) } else { self.load_json_workbook(contents) }
    }

    fn load_json_workbook(&mut self, contents: &str) -> Result<(), IoError> {
        let js = nlohmann::parse(contents).map_err(|error| IoError::new(format!("Json parse error reading the workbook: {error}")))?;
        let mut trace_info: Vec<(usize, Value)> = Vec::new();
        let no_tabs = Vec::new();
        let tabs = match js.get("tabs") {
            None | Some(Value::Null) => &no_tabs,
            Some(Value::Array(tabs)) => tabs,
            Some(other) => return Err(type_error(&format!("tabs is {other}"))),
        };
        for tab_js in tabs {
            let mut sim_command = String::new();
            let mut sim_options = OPTION_ADJUST_PASSIVE_VALS | OPTION_SAVE_ALL_EVENTS;
            for cmd in member(tab_js, "commands")?.as_array().ok_or_else(|| type_error("commands is not an array"))? {
                match cmd.as_str() {
                    Some(".kicad adjustpaths") => sim_options |= OPTION_ADJUST_INCLUDE_PATHS,
                    Some(".save all") => sim_options |= OPTION_SAVE_ALL_VOLTAGES,
                    Some(".probe alli") => sim_options |= OPTION_SAVE_ALL_CURRENTS,
                    Some(".probe allp") => sim_options |= OPTION_SAVE_ALL_DISSIPATIONS,
                    Some(".kicad esavenone") => sim_options &= !OPTION_SAVE_ALL_EVENTS,
                    _ => sim_command.push_str(text(cmd)?.trim_end()),
                }
            }
            let tab_index = self.tabs.len();
            let tab = self.new_sim_tab(&sim_command);
            tab.sim_options = sim_options;
            let Some(plot) = tab.plot.as_mut() else { continue };
            if let Some(traces) = tab_js.get("traces") {
                trace_info.push((tab_index, traces.clone()));
            }
            if let Some(measurements) = tab_js.get("measurements") {
                for m_js in measurements.as_array().ok_or_else(|| type_error("measurements is not an array"))? {
                    plot.measurements.push((text(member(m_js, "expr")?)?, text(member(m_js, "format")?)?));
                }
            }
            plot.dotted_secondary = flag(member(tab_js, "dottedSecondary")?)?;
            plot.grid_shown = flag(member(tab_js, "showGrid")?)?;
            for (axis, key) in ["fixedY1scale", "fixedY2scale", "fixedY3scale"].into_iter().enumerate() {
                if let Some(scale_js) = tab_js.get(key) {
                    if axis == 2 {
                        plot.ensure_third_y_axis_exists();
                    }
                    plot.set_y_scale(axis, (number(member(scale_js, "min")?)?, number(member(scale_js, "max")?)?));
                }
            }
            if let Some(legend_js) = tab_js.get("legend") {
                plot.legend_position = (integer(member(legend_js, "x")?)? as i32, integer(member(legend_js, "y")?)? as i32);
                plot.legend_shown = true;
            }
            if let Some(margins_js) = tab_js.get("margins") {
                plot.margins.top = integer(member(margins_js, "top")?)?;
                plot.margins.right = integer(member(margins_js, "right")?)?;
                plot.margins.bottom = integer(member(margins_js, "bottom")?)?;
                plot.margins.left = integer(member(margins_js, "left")?)?;
            }
        }

        if let Some(signals) = js.get("user_defined_signals") {
            for (ii, signal_js) in signals.as_array().ok_or_else(|| type_error("user_defined_signals is not an array"))?.iter().enumerate() {
                self.user_defined_signals.insert(ii as i32, text(signal_js)?);
            }
        }
        if !self.tabs.is_empty() {
            let last_command = js.get("last_sch_text_sim_command").unwrap_or(&Value::Null);
            self.tabs[0].last_sch_text_sim_command = text(last_command)?;
        }

        let mut temp_custom_cursors_cnt = match js.get("custom_cursors") {
            Some(count) => integer(count)? as i32,
            None => 2,
        };
        if temp_custom_cursors_cnt > self.custom_cursors_cnt && self.custom_cursors_cnt > 2 {
            temp_custom_cursors_cnt = 2 * temp_custom_cursors_cnt - self.custom_cursors_cnt;
        }
        let mut created = 0;
        while created <= temp_custom_cursors_cnt - self.custom_cursors_cnt {
            self.create_new_cursor();
            created += 1;
        }

        for (tab_index, traces_js) in trace_info {
            for trace_js in traces_js.as_array().ok_or_else(|| type_error("traces is not an array"))? {
                let signal_name = text(member(trace_js, "signal")?)?;
                let vector_name = self.vector_name_from_signal_name(&signal_name);
                let trace_type = integer(member(trace_js, "trace_type")?)? as u32;
                let tab = &mut self.tabs[tab_index];
                let (sim_type, sim_command) = (tab.sim_type(), tab.sim_command.clone());
                let plot = tab.plot.as_mut().expect("trace info comes from plot tabs");
                plot.get_or_add_trace(sim_type, &sim_command, &vector_name, trace_type);
                let id = trace_id(&vector_name, trace_type);
                if let Some(cursor_js) = trace_js.get("cursorD") {
                    self.read_cursor(tab_index, &id, -1, cursor_js)?;
                }
                for i in 1..=temp_custom_cursors_cnt {
                    if let Some(cursor_js) = trace_js.get(format!("cursor{i}")) {
                        self.read_cursor(tab_index, &id, i, cursor_js)?;
                    }
                }
                if let Some(color) = trace_js.get("color") {
                    let color = colour(&text(color)?);
                    self.plot_mut(tab_index).set_trace_color(&id, color);
                }
            }
        }
        Ok(())
    }

    fn plot_mut(&mut self, tab_index: usize) -> &mut PlotTab {
        self.tabs[tab_index].plot.as_mut().expect("a plot tab")
    }

    fn read_cursor(&mut self, tab_index: usize, id: &str, cursor_id: i32, cursor_js: &Value) -> Result<(), IoError> {
        if cursor_id >= 1 {
            let position = number(member(cursor_js, "position")?)?;
            self.plot_mut(tab_index).traces.get_mut(id).expect("the trace was added").cursors.insert(i64::from(cursor_id), position);
        }
        let slot = match cursor_id {
            -1 => 2,
            1 | 2 => cursor_id as usize - 1,
            _ => cursor_id as usize,
        };
        let formats = [text(member(cursor_js, "x_format")?)?, text(member(cursor_js, "y_format")?)?];
        if let Some(slot) = self.cursor_formats.get_mut(slot) {
            *slot = formats.map(|format| SpiceValueFormat::from_string(&format));
        }
        Ok(())
    }

    fn load_legacy_workbook(&mut self, contents: &str) -> Result<(), IoError> {
        let mut file = TextFile::new(contents);
        let mut version = 1;
        let first_line = file.first_line();
        let page_count_line = match first_line.strip_prefix("version ") {
            Some(number) => {
                version = to_long(number).ok_or_else(|| file.expecting("expecting version"))?;
                file.next_line()
            }
            None => first_line,
        };
        let tab_count = to_long(page_count_line).ok_or_else(|| file.expecting("expecting simulation tab count"))?;
        let mut trace_info: Vec<(usize, Vec<(i64, String, String)>)> = Vec::new();
        for _ in 0..tab_count {
            to_long(file.next_line()).ok_or_else(|| file.expecting("expecting simulation tab type"))?;
            let command = unescape_string(file.next_line());
            let mut sim_command = String::new();
            let mut sim_options = OPTION_DEFAULT_FLAGS;
            if version >= 2 {
                sim_options &= !(OPTION_ADJUST_INCLUDE_PATHS | OPTION_SAVE_ALL_VOLTAGES | OPTION_SAVE_ALL_CURRENTS);
            }
            if version >= 3 {
                sim_options &= !OPTION_SAVE_ALL_DISSIPATIONS;
            }
            for line in command.split(['\r', '\n']).filter(|token| !token.is_empty()) {
                if line.starts_with(".kicad adjustpaths") {
                    sim_options |= OPTION_ADJUST_INCLUDE_PATHS;
                } else if line.starts_with(".save all") {
                    sim_options |= OPTION_SAVE_ALL_VOLTAGES;
                } else if line.starts_with(".probe alli") {
                    sim_options |= OPTION_SAVE_ALL_CURRENTS;
                } else if line.starts_with(".probe allp") {
                    sim_options |= OPTION_SAVE_ALL_DISSIPATIONS;
                } else {
                    sim_command.push_str(line);
                    sim_command.push('\n');
                }
            }
            let tab_index = self.tabs.len();
            let tab = self.new_sim_tab(&sim_command);
            tab.sim_options = sim_options;
            let has_plot = tab.plot.is_some();
            let traces_count = to_long(file.next_line()).ok_or_else(|| file.expecting("expecting trace count"))?;
            let mut traces = Vec::new();
            for _ in 0..traces_count {
                let trace_type = to_long(file.next_line()).ok_or_else(|| file.expecting("expecting trace type"))?;
                let name = file.next_line();
                if name.is_empty() {
                    return Err(file.expecting("expecting trace name"));
                }
                let param = file.next_line();
                if param.is_empty() {
                    return Err(file.expecting("expecting trace color"));
                }
                traces.push((trace_type, name.to_string(), param.to_string()));
            }
            if version > 4 {
                let measurement_count = to_long(file.next_line()).ok_or_else(|| file.expecting("expecting measurement count"))?;
                for _ in 0..measurement_count.max(0) as i32 {
                    let measurement = file.next_line();
                    if measurement.is_empty() {
                        return Err(file.expecting("expecting measurement definition"));
                    }
                    let format = file.next_line();
                    if format.is_empty() {
                        return Err(file.expecting("expecting measurement format definition"));
                    }
                    if let Some(plot) = self.tabs[tab_index].plot.as_mut() {
                        plot.measurements.push((measurement.to_string(), format.to_string()));
                    }
                }
            }
            if has_plot {
                trace_info.push((tab_index, traces));
            }
        }
        if let Some(count) = to_long(file.next_line()) {
            for ii in 0..count.max(0) as i32 {
                self.user_defined_signals.insert(ii, file.next_line().to_string());
            }
        }
        for (tab_index, traces) in trace_info {
            for (trace_type, signal_name, param) in traces {
                let plot = self.plot_mut(tab_index);
                if trace_type == i64::from(trace::UNKNOWN) && signal_name == "$LEGEND" {
                    let coords: Vec<&str> = param.split(' ').collect();
                    if coords.len() >= 2 {
                        plot.legend_position = (to_long(coords[0]).unwrap_or(0) as i32, to_long(coords[1]).unwrap_or(0) as i32);
                    }
                    plot.legend_shown = true;
                    continue;
                }
                let vector_name = self.vector_name_from_signal_name(&signal_name);
                let tab = &mut self.tabs[tab_index];
                let (sim_type, sim_command) = (tab.sim_type(), tab.sim_command.clone());
                let plot = tab.plot.as_mut().expect("trace info comes from plot tabs");
                plot.get_or_add_trace(sim_type, &sim_command, &vector_name, trace_type as u32);
                if version >= 4 {
                    parse_trace_params(plot, &trace_id(&vector_name, trace_type as u32), &param);
                }
            }
        }
        if version >= 5 && !self.tabs.is_empty() {
            self.tabs[0].last_sch_text_sim_command = file.next_line().to_string();
        }
        Ok(())
    }

    pub fn save(&self) -> String {
        let mut tabs_js = Vec::new();
        for tab in &self.tabs {
            let mut commands_js = vec![json!(tab.sim_command)];
            let options = tab.sim_options;
            let flags = [
                (OPTION_ADJUST_INCLUDE_PATHS, ".kicad adjustpaths"),
                (OPTION_SAVE_ALL_VOLTAGES, ".save all"),
                (OPTION_SAVE_ALL_CURRENTS, ".probe alli"),
                (OPTION_SAVE_ALL_DISSIPATIONS, ".probe allp"),
            ];
            for (bit, command) in flags {
                if options & bit != 0 {
                    commands_js.push(json!(command));
                }
            }
            if options & OPTION_SAVE_ALL_EVENTS == 0 {
                commands_js.push(json!(".kicad esavenone"));
            }
            let mut tab_js = Map::new();
            tab_js.insert("analysis".to_string(), json!(type_to_name(tab.sim_type(), true)));
            tab_js.insert("commands".to_string(), Value::Array(commands_js));
            if let Some(plot) = &tab.plot {
                self.save_plot(plot, &mut tab_js);
            }
            tabs_js.push(Value::Object(tab_js));
        }
        let mut js = Map::new();
        js.insert("version".to_string(), json!(WORKBOOK_VERSION));
        js.insert("tabs".to_string(), Value::Array(tabs_js));
        js.insert("user_defined_signals".to_string(), json!(self.user_defined_signals.values().collect::<Vec<_>>()));
        js.insert("custom_cursors".to_string(), json!(self.custom_cursors_cnt - 1));
        if let Some(first) = self.tabs.first() {
            js.insert("last_sch_text_sim_command".to_string(), json!(first.last_sch_text_sim_command));
        }
        nlohmann::dump(&Value::Object(js))
    }

    fn find_signal_name(&self, display_name: &str) -> String {
        let suffix = [" (phase)", " (gain)"].into_iter().find(|suffix| display_name.ends_with(suffix)).unwrap_or("");
        let vector_name = &display_name[..display_name.len() - suffix.len()];
        match self.user_defined_signals.iter().find(|(id, _)| vector_name == vector_name_from_signal_id(**id)) {
            Some((_, signal)) => format!("{signal}{suffix}"),
            None => display_name.to_string(),
        }
    }

    fn formats_json(&self, slot: usize) -> [(String, Value); 2] {
        let formats = &self.cursor_formats[slot];
        [("x_format".to_string(), json!(formats[0].to_format_string())), ("y_format".to_string(), json!(formats[1].to_format_string()))]
    }

    fn save_plot(&self, plot: &PlotTab, tab_js: &mut Map<String, Value>) {
        let mut traces_js = Vec::new();
        for trace in plot.traces.values() {
            let mut trace_js = Map::new();
            trace_js.insert("trace_type".to_string(), json!(trace.trace_type as i32));
            trace_js.insert("signal".to_string(), json!(self.find_signal_name(&trace.display_name())));
            trace_js.insert("color".to_string(), json!(Color4d::from_colour(trace.color).to_css_string()));
            let has_main_cursor = trace.cursors.contains_key(&1) || trace.cursors.contains_key(&2);
            for ii in 1..=self.custom_cursors_cnt {
                let cursor_id_after_d = if ii > 3 { ii - 1 } else { ii } as usize;
                if let Some(position) = trace.cursors.get(&i64::from(ii)) {
                    let mut cursor_js = Map::from_iter(self.formats_json(cursor_id_after_d));
                    cursor_js.insert("position".to_string(), json!(position));
                    trace_js.insert(format!("cursor{ii}"), Value::Object(cursor_js));
                }
                if cursor_id_after_d < 3 && has_main_cursor {
                    trace_js.insert("cursorD".to_string(), Value::Object(Map::from_iter(self.formats_json(2))));
                }
            }
            if has_main_cursor {
                trace_js.insert("cursorD".to_string(), Value::Object(Map::from_iter(self.formats_json(2))));
            }
            traces_js.push(Value::Object(trace_js));
        }
        let measurements_js: Vec<Value> = plot.measurements.iter().map(|(expr, format)| json!({ "expr": expr, "format": format })).collect();
        tab_js.insert("traces".to_string(), Value::Array(traces_js));
        tab_js.insert("measurements".to_string(), Value::Array(measurements_js));
        tab_js.insert("dottedSecondary".to_string(), json!(plot.dotted_secondary));
        tab_js.insert("showGrid".to_string(), json!(plot.x_axis && plot.y_axes[0] && plot.grid_shown));
        for (axis, key) in ["fixedY1scale", "fixedY2scale", "fixedY3scale"].into_iter().enumerate() {
            if let Some((min, max)) = plot.y_scales[axis].filter(|_| plot.y_axes[axis]) {
                tab_js.insert(key.to_string(), json!({ "min": min, "max": max }));
            }
        }
        if plot.legend_shown {
            tab_js.insert("legend".to_string(), json!({ "x": plot.legend_position.0, "y": plot.legend_position.1 }));
        }
        let margins = plot.margins;
        tab_js.insert("margins".to_string(), json!({ "left": margins.left, "right": margins.right, "top": margins.top, "bottom": margins.bottom }));
    }
}

pub fn init_workbook(netlist: &Netlist) -> (Workbook, Option<String>) {
    let mut workbook = Workbook::default();
    let file_name = netlist
        .loaded
        .project
        .as_ref()
        .and_then(|project| project.get("schematic.ngspice.workbook_filename"))
        .and_then(|value| value.as_str().map(str::to_string))
        .unwrap_or_default();
    let mut message = None;
    if !file_name.is_empty() {
        let name = Path::new(&file_name).file_name().map(|name| name.to_os_string()).unwrap_or_default();
        let path = netlist.loaded.project_dir.join(name);
        match std::fs::read_to_string(&path) {
            Ok(contents) => match workbook.load(&contents) {
                Ok(()) => return (workbook, None),
                Err(error) => return (workbook, Some(error.into())),
            },
            Err(_) => message = Some(format!("Workbook file '{}' not found. Loading simulation settings from schematic.", path.display())),
        }
    }
    let sch_command = sch_text_sim_command(&mut SpiceExporter::new(netlist, false));
    if !sch_command.is_empty() {
        workbook.new_sim_tab(&sch_command).sim_options = OPTION_DEFAULT_FLAGS;
    }
    (workbook, message)
}

#[derive(Debug, Clone, PartialEq)]
pub struct TabRun {
    pub simulation: Simulation,
    pub traces: BTreeMap<String, PlotTrace>,
    pub measurements: Vec<String>,
    pub cursors: Vec<CursorRow>,
}

impl Workbook {
    #[allow(clippy::too_many_arguments)]
    pub fn run_tab(
        &mut self,
        netlist: &Netlist,
        ngspice: &Ngspice,
        tab_index: usize,
        tuners: &[(String, f64)],
        multi_run: &[MultiRunTuner],
        fourier: &[(String, String)],
        timeout: Option<Duration>,
    ) -> Result<TabRun, IoError> {
        let sch_command = sch_text_sim_command(&mut SpiceExporter::new(netlist, false));
        let tab = &mut self.tabs[tab_index];
        if tab_index == 0 && tab.last_sch_text_sim_command.is_empty() && sch_command != tab.last_sch_text_sim_command {
            tab.sim_command = sch_command.clone();
            tab.last_sch_text_sim_command = sch_command;
        }
        let measurements = tab.plot.iter().flat_map(|plot| plot.measurements.iter().map(|(text, _)| text.clone())).collect();
        let extras = RunExtras { user_defined_signals: self.user_defined_signals.clone(), measurements, tuners: tuners.to_vec(), fourier: fourier.to_vec(), cancel: Default::default(), live: Default::default() };
        let multi = simulate_multi_run(netlist, ngspice, &tab.sim_command, tab.sim_options, &extras, multi_run, timeout)?;
        let simulation = multi.last();
        let sim_type = tab.sim_type();
        let mut traces = BTreeMap::new();
        let mut measurement_texts = Vec::new();
        if let Some(plot) = tab.plot.as_mut() {
            let mut wanted: BTreeMap<String, (String, u32)> = BTreeMap::new();
            for signal in &simulation.signals {
                let (vector, trace_type) = vector_name_from_signal_name(signal, sim_type, &tab.sim_command, &self.user_defined_signals);
                let id = trace_id(&vector, trace_type);
                if plot.traces.contains_key(&id) {
                    wanted.insert(id, (vector, trace_type));
                }
            }
            for signal in self.user_defined_signals.values() {
                let (vector, trace_type) = vector_name_from_signal_name(signal, sim_type, &tab.sim_command, &self.user_defined_signals);
                let subtypes = match sim_type {
                    SimType::Ac => {
                        let base = trace_type & !(trace::AC_GAIN | trace::AC_PHASE);
                        vec![base | trace::AC_GAIN, base | trace::AC_PHASE]
                    }
                    SimType::Sp => {
                        let base = trace_type & !(trace::SP_AMP | trace::AC_PHASE);
                        vec![base | trace::SP_AMP, base | trace::AC_PHASE]
                    }
                    _ => vec![trace_type],
                };
                for subtype in subtypes {
                    let id = trace_id(&vector, subtype);
                    if plot.traces.contains_key(&id) {
                        wanted.insert(id, (vector.clone(), subtype));
                    }
                }
            }
            plot.traces.retain(|id, _| wanted.contains_key(id));
            for (id, (vector, trace_type)) in wanted {
                if let Ok(data) = multi.trace(&vector, trace_type) {
                    traces.insert(id, data);
                }
            }
            for (row, (text, format)) in plot.measurements.iter_mut().enumerate() {
                if text.is_empty() {
                    measurement_texts.push(String::new());
                    continue;
                }
                let mut value_format = SpiceValueFormat::from_string(format);
                if let (_, Some(units)) = parse_measurement(sim_type, text) {
                    value_format.update_units(&units);
                    *format = value_format.to_format_string();
                }
                measurement_texts.push(measurement_text(simulation.measurements[row], &value_format));
            }
        }
        let cursors = self.update_plot_cursors(tab_index, &traces);
        let simulation = multi.runs.into_iter().next_back().expect("a multi-run holds a run");
        Ok(TabRun { simulation, traces, measurements: measurement_texts, cursors })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CursorRow {
    pub name: String,
    pub signal: String,
    pub x: String,
    pub y: String,
}

impl Workbook {
    pub fn update_plot_cursors(&mut self, tab_index: usize, traces: &BTreeMap<String, PlotTrace>) -> Vec<CursorRow> {
        let tab = &self.tabs[tab_index];
        let Some(plot) = &tab.plot else { return Vec::new() };
        let sim_type = tab.sim_type();
        let axes = axes(sim_type, &tab.sim_command, plot);
        let y_axis = |trace_type: u32| match sim_type {
            SimType::Ac if trace_type & trace::AC_PHASE != 0 => 2,
            SimType::Ac => 1,
            _ if trace_type & trace::POWER != 0 => 3,
            _ if trace_type & trace::CURRENT != 0 => 2,
            _ => 1,
        };
        let mut cursors = BTreeMap::new();
        for id in 1..self.custom_cursors_cnt.max(3) {
            let found = plot.traces.iter().find_map(|(key, trace)| trace.cursors.get(&i64::from(id)).map(|x| (key, trace, *x)));
            if let Some((key, trace, x)) = found {
                let y = traces.get(key).map_or(0.0, |data| data.cursor_y(x));
                cursors.insert(id, (self.find_signal_name(&trace.display_name()), axes[y_axis(trace.trace_type)].1, x, y));
            }
        }
        let mut rows = Vec::new();
        let mut add_row = |formats: &mut [SpiceValueFormat; 2], name: String, signal: String, units: &str, (x, y): (f64, f64)| {
            formats[0].update_units(axes[0].1);
            formats[1].update_units(units);
            let text = |value: f64, format: &SpiceValueFormat| {
                if value.is_nan() { "--".to_string() } else { SpiceValue::new(value, PFX_NONE).to_formatted_string(format) }
            };
            rows.push(CursorRow { name, signal, x: text(x, &formats[0]), y: text(y, &formats[1]) });
        };
        for (id, slot) in [(1, 0), (2, 1)] {
            if let Some((signal, units, x, y)) = cursors.get(&id) {
                add_row(&mut self.cursor_formats[slot], id.to_string(), signal.clone(), units, (*x, *y));
            }
        }
        if let (Some(first), Some(second)) = (cursors.get(&1), cursors.get(&2)) && first.1 == second.1 {
            let signal = if first.0 == second.0 { format!("{}[2 - 1]", second.0) } else { format!("{} - {}", second.0, first.0) };
            add_row(&mut self.cursor_formats[2], "Diff".to_string(), signal, first.1, (second.2 - first.2, second.3 - first.3));
        }
        for (id, (signal, units, x, y)) in cursors.iter().filter(|(id, _)| **id >= 3) {
            add_row(&mut self.cursor_formats[*id as usize], id.to_string(), signal.clone(), units, (*x, *y));
        }
        rows
    }
}

fn parse_trace_params(plot: &mut PlotTab, id: &str, params: &str) {
    for item in params.split('|') {
        if item.starts_with("rgb") {
            plot.set_trace_color(id, colour(item));
        } else if item.starts_with("cursor1") || item.starts_with("cursor2") {
            let parts: Vec<&str> = item.split(':').collect();
            if parts.len() == 3 {
                let value = parts[0].split_once('=').map_or("", |(_, value)| value);
                let cursor_id = if item.starts_with("cursor1") { 1 } else { 2 };
                let position = value.trim().parse::<f64>().unwrap_or(0.0);
                plot.traces.get_mut(id).expect("the trace was added").cursors.insert(cursor_id, position);
            }
        } else if item == "dottedSecondary" {
            plot.dotted_secondary = true;
        } else if item == "hideGrid" {
            plot.grid_shown = false;
        }
    }
}
