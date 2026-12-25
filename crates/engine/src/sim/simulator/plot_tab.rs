// Port of KiCad 10.0.8 eeschema/sim/sim_plot_tab.cpp and sim_plot_tab.h (TRACE, getTraceId, GetOrAddTrace,
// updateAxes, prepareDCAxes, EnsureThirdYAxisExists, UpdateTraceStyle, the data part of SetTraceData), sim_tab.cpp,
// sim_plot_colors.cpp (GenerateColor) and eeschema/tools/simulator_control.cpp (ExportPlotAsCSV), without the window.

use std::collections::BTreeMap;

use crate::sch::netlist::spice::OPTION_DEFAULT_FLAGS;
use crate::settings::color4d::WxColour;
use crate::sim::value::format_g;

use super::circuit_model::command_to_sim_type;
use super::frame::Trace;
use super::{SimType, is_plottable, magnitude_to_db, trace};

const TRACE_COLORS: [(u8, u8, u8); 16] = [
    (0xE4, 0x1A, 0x1C),
    (0x37, 0x7E, 0xB8),
    (0x4D, 0xAF, 0x4A),
    (0x98, 0x4E, 0xA3),
    (0xFF, 0x7F, 0x00),
    (0xFF, 0xFF, 0x33),
    (0xA6, 0x56, 0x28),
    (0xF7, 0x81, 0xBF),
    (0x66, 0xC2, 0xA5),
    (0xFC, 0x8D, 0x62),
    (0x8D, 0xA0, 0xCB),
    (0xE7, 0x8A, 0xC3),
    (0xA6, 0xD8, 0x54),
    (0xFF, 0xD9, 0x2F),
    (0xE5, 0xC4, 0x94),
    (0xB3, 0xB3, 0xB3),
];

fn trace_color(index: usize) -> WxColour {
    let (red, green, blue) = TRACE_COLORS[index];
    WxColour { red, green, blue, alpha: 255 }
}

pub fn generate_color(trace_colors: &BTreeMap<String, WxColour>) -> WxColour {
    (0..TRACE_COLORS.len())
        .map(trace_color)
        .find(|candidate| !trace_colors.values().any(|used| used == candidate))
        .unwrap_or_else(|| trace_color(trace_colors.len() % TRACE_COLORS.len()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Margins {
    pub top: i64,
    pub right: i64,
    pub bottom: i64,
    pub left: i64,
}

const DEFAULT_MARGINS: Margins = Margins { top: 30, right: 70, bottom: 45, left: 70 };
const THIRD_AXIS_MARGINS: Margins = Margins { top: 30, right: 160, bottom: 45, left: 70 };

#[derive(Debug, Clone, PartialEq)]
pub struct TabTrace {
    pub name: String,
    pub trace_type: u32,
    pub color: WxColour,
    pub cursors: BTreeMap<i64, f64>,
}

impl TabTrace {
    pub fn display_name(&self) -> String {
        if self.trace_type & trace::AC_GAIN != 0 {
            format!("{} (gain)", self.name)
        } else if self.trace_type & trace::AC_PHASE != 0 {
            format!("{} (phase)", self.name)
        } else {
            self.name.clone()
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlotTab {
    pub traces: BTreeMap<String, TabTrace>,
    pub session_trace_colors: BTreeMap<String, WxColour>,
    pub measurements: Vec<(String, String)>,
    pub dotted_secondary: bool,
    pub grid_shown: bool,
    pub x_axis: bool,
    pub y_axes: [bool; 3],
    pub y_scales: [Option<(f64, f64)>; 3],
    pub legend_shown: bool,
    pub legend_position: (i32, i32),
    pub margins: Margins,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SimTab {
    pub sim_command: String,
    pub sim_options: u32,
    pub last_sch_text_sim_command: String,
    pub plot: Option<PlotTab>,
}

impl SimTab {
    pub fn new(sim_command: &str) -> SimTab {
        let mut tab = SimTab { sim_command: sim_command.to_string(), sim_options: OPTION_DEFAULT_FLAGS, last_sch_text_sim_command: String::new(), plot: None };
        if is_plottable(tab.sim_type()) {
            let mut plot = PlotTab {
                traces: BTreeMap::new(),
                session_trace_colors: BTreeMap::new(),
                measurements: Vec::new(),
                dotted_secondary: false,
                grid_shown: true,
                x_axis: false,
                y_axes: [false; 3],
                y_scales: [None; 3],
                legend_shown: false,
                legend_position: (0, 0),
                margins: DEFAULT_MARGINS,
            };
            plot.update_axes(tab.sim_type(), sim_command, trace::UNKNOWN);
            tab.plot = Some(plot);
        }
        tab
    }

    pub fn sim_type(&self) -> SimType {
        command_to_sim_type(&self.sim_command)
    }
}

impl PlotTab {
    pub fn update_axes(&mut self, sim_type: SimType, sim_command: &str, new_trace_type: u32) {
        match sim_type {
            SimType::Ac | SimType::Sp => {
                if !self.x_axis {
                    self.x_axis = true;
                    self.y_axes[0] = true;
                    self.y_axes[1] = true;
                }
            }
            SimType::Dc => {
                if sim_command.to_lowercase().starts_with(".dc") {
                    self.x_axis = true;
                    self.y_axes[0] = true;
                    self.y_axes[1] = true;
                    if new_trace_type & trace::POWER != 0 {
                        self.ensure_third_y_axis_exists();
                    }
                }
            }
            SimType::Noise => {
                if !self.x_axis {
                    self.x_axis = true;
                    let axis = usize::from(new_trace_type & trace::CURRENT != 0);
                    self.y_axes[axis] = true;
                }
            }
            SimType::Fft => {
                if !self.x_axis {
                    self.x_axis = true;
                    self.y_axes[0] = true;
                }
            }
            SimType::Tran => {
                if !self.x_axis {
                    self.x_axis = true;
                    self.y_axes[0] = true;
                    self.y_axes[1] = true;
                }
                if new_trace_type & trace::POWER != 0 {
                    self.ensure_third_y_axis_exists();
                }
            }
            _ => {}
        }
        if matches!(sim_type, SimType::Tran | SimType::Dc) {
            self.margins = if self.y_axes[2] { THIRD_AXIS_MARGINS } else { DEFAULT_MARGINS };
        }
    }

    pub fn ensure_third_y_axis_exists(&mut self) {
        if !self.y_axes[2] {
            self.margins = THIRD_AXIS_MARGINS;
            self.y_axes[2] = true;
        }
    }

    pub fn set_y_scale(&mut self, axis: usize, scale: (f64, f64)) {
        if self.y_axes[axis] {
            self.y_scales[axis] = Some(scale);
        }
    }

    pub fn get_or_add_trace(&mut self, sim_type: SimType, sim_command: &str, vector_name: &str, trace_type: u32) -> &mut TabTrace {
        let id = trace_id(vector_name, trace_type);
        if !self.traces.contains_key(&id) {
            self.update_axes(sim_type, sim_command, trace_type);
            let color = match self.session_trace_colors.get(vector_name) {
                Some(color) => *color,
                None => generate_color(&self.session_trace_colors),
            };
            self.session_trace_colors.insert(vector_name.to_string(), color);
            self.traces.insert(id.clone(), TabTrace { name: vector_name.to_string(), trace_type, color, cursors: BTreeMap::new() });
        }
        self.traces.get_mut(&id).expect("the trace was inserted")
    }

    pub fn set_trace_color(&mut self, id: &str, color: WxColour) {
        let trace = self.traces.get_mut(id).expect("a trace of this tab");
        trace.color = color;
        self.session_trace_colors.insert(trace.name.clone(), color);
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlotTrace {
    pub name: String,
    pub trace_type: u32,
    pub x: Vec<f64>,
    pub y: Vec<f64>,
    pub sweep_count: usize,
    pub sweep_size: usize,
    pub multi_run_labels: Vec<String>,
}

impl PlotTrace {
    pub fn display_name(&self) -> String {
        if self.trace_type & trace::AC_GAIN != 0 {
            format!("{} (gain)", self.name)
        } else if self.trace_type & trace::AC_PHASE != 0 {
            format!("{} (phase)", self.name)
        } else {
            self.name.clone()
        }
    }
}

fn upper_bound(values: &[f64], value: f64) -> usize {
    let (mut first, mut count) = (0, values.len());
    while count > 0 {
        let step = count / 2;
        if values[first + step].partial_cmp(&value) != Some(std::cmp::Ordering::Greater) {
            first += step + 1;
            count -= step + 1;
        } else {
            count = step;
        }
    }
    first
}

impl PlotTrace {
    pub fn is_multi_run(&self) -> bool {
        !self.multi_run_labels.is_empty()
    }

    pub fn cursor_y(&self, x: f64) -> f64 {
        if self.x.len() <= 1 {
            return 0.0;
        }
        let mut end_idx = self.x.len();
        if self.is_multi_run()
            && self.sweep_count > 1
            && self.sweep_size != usize::MAX
            && self.sweep_size > 0
            && self.sweep_count * self.sweep_size <= self.x.len()
        {
            end_idx = self.sweep_size;
        }
        let max_idx = upper_bound(&self.x[..end_idx], x);
        if max_idx == 0 || max_idx >= end_idx {
            return f64::NAN;
        }
        let (left_x, right_x) = (self.x[max_idx - 1], self.x[max_idx]);
        let (left_y, right_y) = (self.y[max_idx - 1], self.y[max_idx]);
        left_y + (right_y - left_y) / (right_x - left_x) * (x - left_x)
    }
}

pub fn axes(sim_type: SimType, sim_command: &str, plot: &PlotTab) -> [(&'static str, &'static str); 4] {
    let mut axes = match sim_type {
        SimType::Ac => [("Frequency", "Hz"), ("Gain", "dB"), ("Phase", "°"), ("", "W")],
        SimType::Sp => [("Frequency", "Hz"), ("Amplitude", ""), ("Phase", "°"), ("", "W")],
        SimType::Dc => {
            let swept = sim_command.to_lowercase().strip_prefix(".dc").map(|rem| rem.trim_start().chars().next()).unwrap_or_default();
            let x = match swept {
                Some('i') => ("Current (swept)", "A"),
                Some('r') => ("Resistance (swept)", "Ω"),
                Some('t') => ("Temperature (swept)", "°C"),
                _ => ("Voltage (swept)", "V"),
            };
            [x, ("Voltage (measured)", "V"), ("Current", "A"), ("Power", "W")]
        }
        SimType::Noise => [("Frequency", "Hz"), ("Noise (V/√Hz)", ""), ("Noise (A/√Hz)", ""), ("", "W")],
        SimType::Fft => [("Frequency", "Hz"), ("Intensity", "dB"), ("", ""), ("", "W")],
        SimType::Tran => [("Time", "s"), ("Voltage", "V"), ("Current", "A"), ("Power", "W")],
        _ => [("", ""); 4],
    };
    if !plot.x_axis {
        axes[0] = ("", "");
    }
    for (axis, exists) in plot.y_axes.iter().enumerate() {
        if !exists {
            axes[axis + 1] = ("", "");
        }
    }
    axes
}

pub fn trace_id(vector: &str, trace_type: u32) -> String {
    format!("{vector}{}", trace_type & trace::Y_AXIS_MASK)
}

pub fn log_x_axis(sim_type: SimType) -> bool {
    matches!(sim_type, SimType::Ac | SimType::Sp | SimType::Noise | SimType::Fft)
}

pub fn set_trace_data(sim_type: SimType, data: Trace) -> PlotTrace {
    let Trace { vector, trace_type, mut x, mut y, sweep_count, sweep_size } = data;
    if log_x_axis(sim_type) && x.first() == Some(&0.0) {
        x.remove(0);
        y.remove(0);
    }
    if matches!(sim_type, SimType::Ac | SimType::Fft) {
        if trace_type & trace::AC_PHASE != 0 {
            y.iter_mut().for_each(|pt| *pt = *pt * 180.0 / std::f64::consts::PI);
        } else {
            y.iter_mut().for_each(|pt| *pt = magnitude_to_db(*pt));
        }
    }
    PlotTrace { name: vector, trace_type, x, y, sweep_count, sweep_size, multi_run_labels: Vec::new() }
}

pub fn export_csv(x_axis_name: &str, traces: &BTreeMap<String, PlotTrace>) -> Option<String> {
    const SEPARATOR: char = ';';
    let first = traces.values().next()?;
    let mut out = format!("{x_axis_name}{SEPARATOR}");
    for trace in traces.values() {
        out.push_str(&format!("{}{SEPARATOR}", trace.display_name()));
    }
    out.push_str("\r\n");
    for row in 0..first.x.len() {
        out.push_str(&format!("{}{SEPARATOR}", format_g(first.x[row])));
        for trace in traces.values() {
            let value = trace.y.get(row).copied().unwrap_or(f64::NAN);
            out.push_str(&format!("{}{SEPARATOR}", format_g(value)));
        }
        out.push_str("\r\n");
    }
    Some(out)
}
