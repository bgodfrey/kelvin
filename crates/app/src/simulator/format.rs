// Port of KiCad 10.0.8 eeschema/dialogs/dialog_sim_format_value.cpp (the units of a range, the range choices, TransferDataFromWindow).

use kelvin_engine::sim::spice_value::{PFX_NONE, SpiceValueFormat, parse_si_prefix};
use rune::TextEdit;

use super::{TITLE, sim};
use crate::shell::State;

pub const RANGES: [&str; 12] = ["Auto", "f", "p", "n", "u", "m", "", "K", "M", "G", "T", "P"];

pub struct Form {
    pub row: usize,
    pub cursor: Option<usize>,
    pub digits: TextEdit,
    pub range: Option<usize>,
    pub units: String,
    pub kind: &'static str,
    pub precision: i32,
}

fn right(text: &str, count: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    chars[chars.len().saturating_sub(count)..].iter().collect()
}

pub fn units_of(range: &str) -> (String, &'static str) {
    if range.ends_with('V') {
        (right(range, 1), "Voltage")
    } else if range.ends_with('A') {
        (right(range, 1), "Current")
    } else if range.ends_with('s') {
        (right(range, 1), "Time")
    } else if range.ends_with("Hz") {
        (right(range, 2), "Frequency")
    } else if range.ends_with("dB") {
        (right(range, 3), "Gain")
    } else if range.ends_with('\u{b0}') {
        (right(range, 1), "Phase")
    } else if let Some(rest) = range.strip_prefix('~') {
        (rest.to_owned(), "Value")
    } else if range.chars().next().is_some_and(|first| parse_si_prefix(first) != PFX_NONE) {
        (range.chars().skip(1).collect(), "Value")
    } else {
        (range.to_owned(), "Value")
    }
}

pub fn choice_label(choice: usize, units: &str) -> String {
    if choice == 0 { RANGES[0].to_owned() } else { format!("{}{units}", RANGES[choice]) }
}

impl Form {
    pub fn new(row: usize, format: &str) -> Form {
        let precision = format.chars().next().and_then(|first| first.to_digit(10)).map_or(0, |digit| digit as i32);
        let range: String = format.chars().skip(1).collect();
        let (units, kind) = units_of(&range);
        let selected = if range.starts_with('~') { Some(0) } else { (1..RANGES.len()).find(|choice| choice_label(*choice, &units) == range) };
        Form { row, cursor: None, digits: TextEdit::new(&precision.to_string()), range: selected, units, kind, precision }
    }

    pub fn format(&self) -> String {
        let precision = self.digits.text.trim().parse::<i32>().unwrap_or(self.precision).clamp(1, 9);
        let range = match self.range {
            Some(0) => format!("~{}", self.units),
            Some(choice) => choice_label(choice, &self.units),
            None => String::new(),
        };
        format!("{precision}{range}")
    }
}

impl State {
    pub fn simulator_format_open_cursor(&mut self, axis: usize) {
        let simulator = sim(self);
        let Some(run) = simulator.run.as_ref() else { return };
        let title = if axis == 0 { Some(&run.titles.x) } else { run.traces.first().map(|trace| &run.titles.y[trace.axis.min(2)]) };
        let units = title.and_then(|title| title.split_once('(')).and_then(|(_, rest)| rest.split_once(')')).map_or("", |(unit, _)| unit).to_owned();
        let mut format = SpiceValueFormat::from_string(&simulator.cursor_formats[1][axis]);
        format.update_units(&units);
        let mut form = Form::new(0, &format.to_format_string());
        form.cursor = Some(axis);
        simulator.format_form = Some(form);
        simulator.bottom = super::Bottom::Cursors;
    }

    pub fn simulator_format_open(&mut self, row: usize) {
        let simulator = sim(self);
        let Some(measurement) = simulator.measurements.get(row) else { return };
        simulator.format_form = Some(Form::new(row, &measurement.format));
        simulator.bottom = super::Bottom::Measurements;
    }

    pub fn simulator_format_range(&mut self, choice: usize) {
        if let Some(form) = sim(self).format_form.as_mut() {
            form.range = Some(choice);
        }
    }

    pub fn simulator_format_apply(&mut self) {
        let simulator = sim(self);
        let Some(form) = simulator.format_form.take() else { return };
        if let Some(axis) = form.cursor {
            let format = form.format();
            for slot in &mut simulator.cursor_formats {
                slot[axis] = format.clone();
            }
        } else if let Some(measurement) = simulator.measurements.get_mut(form.row) {
            measurement.format = form.format();
            self.simulator_run();
        }
    }

    pub fn simulator_format_cancel(&mut self) {
        sim(self).format_form = None;
    }

    pub fn simulator_format_title(&self) -> String {
        self.simulator.as_ref().and_then(|simulator| simulator.format_form.as_ref()).map_or_else(|| TITLE.to_owned(), |form| format!("Format {}", form.kind))
    }
}
