// Port of KiCad 10.0.8 eeschema/widgets/tuner_slider.cpp: the value, the range, the E series and the run mode of one tuner slider.

use kelvin_engine::sim::spice_value::{PFX_NONE, SpiceValue, strip_zeros};
use rune::TextEdit;

use super::{TITLE, Tuner, sim};
use crate::shell::State;
use crate::shell::feedback::Kind;

const E24: [f64; 24] = [1.0, 1.1, 1.2, 1.3, 1.5, 1.6, 1.8, 2.0, 2.2, 2.4, 2.7, 3.0, 3.3, 3.6, 3.9, 4.3, 4.7, 5.1, 5.6, 6.2, 6.8, 7.5, 8.2, 9.1];

const E192: [f64; 192] = [
    1.00, 1.01, 1.02, 1.04, 1.05, 1.06, 1.07, 1.09, 1.10, 1.11, 1.13, 1.14, 1.15, 1.17, 1.18, 1.20, 1.21, 1.23, 1.24, 1.26, 1.27, 1.29, 1.30, 1.32, 1.33, 1.35, 1.37, 1.38, 1.40, 1.42, 1.43, 1.45, 1.47,
    1.49, 1.50, 1.52, 1.54, 1.56, 1.58, 1.60, 1.62, 1.64, 1.65, 1.67, 1.69, 1.72, 1.74, 1.76, 1.78, 1.80, 1.82, 1.84, 1.87, 1.89, 1.91, 1.93, 1.96, 1.98, 2.00, 2.03, 2.05, 2.08, 2.10, 2.13, 2.15, 2.18,
    2.21, 2.23, 2.26, 2.29, 2.32, 2.34, 2.37, 2.40, 2.43, 2.46, 2.49, 2.52, 2.55, 2.58, 2.61, 2.64, 2.67, 2.71, 2.74, 2.77, 2.80, 2.84, 2.87, 2.91, 2.94, 2.98, 3.01, 3.05, 3.09, 3.12, 3.16, 3.20, 3.24,
    3.28, 3.32, 3.36, 3.40, 3.44, 3.48, 3.52, 3.57, 3.61, 3.65, 3.70, 3.74, 3.79, 3.83, 3.88, 3.92, 3.97, 4.02, 4.07, 4.12, 4.17, 4.22, 4.27, 4.32, 4.37, 4.42, 4.48, 4.53, 4.59, 4.64, 4.70, 4.75, 4.81,
    4.87, 4.93, 4.99, 5.05, 5.11, 5.17, 5.23, 5.30, 5.36, 5.42, 5.49, 5.56, 5.62, 5.69, 5.76, 5.83, 5.90, 5.97, 6.04, 6.12, 6.19, 6.26, 6.34, 6.42, 6.49, 6.57, 6.65, 6.73, 6.81, 6.90, 6.98, 7.06, 7.15,
    7.23, 7.32, 7.41, 7.50, 7.59, 7.68, 7.77, 7.87, 7.96, 8.06, 8.16, 8.25, 8.35, 8.45, 8.56, 8.66, 8.76, 8.87, 8.98, 9.09, 9.20, 9.31, 9.42, 9.53, 9.65, 9.76, 9.88,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ESeries {
    E24,
    E48,
    E96,
    E192,
}

impl ESeries {
    pub const ALL: [ESeries; 4] = [ESeries::E24, ESeries::E48, ESeries::E96, ESeries::E192];

    pub fn label(self) -> &'static str {
        match self {
            ESeries::E24 => "E24",
            ESeries::E48 => "E48",
            ESeries::E96 => "E96",
            ESeries::E192 => "E192",
        }
    }
}

pub fn value_text(value: f64, e_series: Option<ESeries>) -> String {
    let (normalized, prefix) = SpiceValue::new(value, PFX_NONE).to_normalized_double();
    if let Some(series) = e_series {
        let e_extended = series != ESeries::E24;
        let mut table: Vec<f64> = Vec::with_capacity(192 + 24 + 1);
        if e_extended {
            let step = match series {
                ESeries::E48 => 4,
                ESeries::E96 => 2,
                _ => 1,
            };
            table.extend(E192.iter().step_by(step));
        } else {
            table.extend(E24);
        }
        table.push(10.0);
        table.sort_by(f64::total_cmp);
        table.dedup();
        for decade in [1.0, 10.0, 100.0] {
            for pair in table.windows(2) {
                if normalized < (pair[0] + pair[1]) * decade / 2.0 {
                    let precision = usize::from(decade == 1.0) + usize::from(e_extended && decade != 100.0);
                    return format!("{:.*}{prefix}", precision, pair[0] * decade);
                }
            }
        }
    }
    let mut text = format!("{normalized:.3}");
    strip_zeros(&mut text);
    text + prefix
}

fn spice_number(text: &str) -> f64 {
    SpiceValue::parse(text.trim()).to_double()
}

impl Tuner {
    pub fn new(reference: &str, symbol: Option<kelvin_engine::kiid::Kiid>, value: f64, min: f64, max: f64) -> Tuner {
        Tuner {
            reference: reference.to_owned(),
            symbol,
            value,
            min,
            max,
            e_series: None,
            multi: false,
            steps: 5,
            value_edit: TextEdit::new(&value_text(value, None)),
            min_edit: TextEdit::new(&SpiceValue::new(min, PFX_NONE).to_spice_string()),
            max_edit: TextEdit::new(&SpiceValue::new(max, PFX_NONE).to_spice_string()),
            steps_edit: TextEdit::new("5"),
            was_focused: [false; 4],
        }
    }

    pub fn step_count(&self) -> i32 {
        self.steps.max(2)
    }

    pub fn slider_percent(&self) -> i32 {
        if self.max <= self.min {
            return 0;
        }
        (((self.value - self.min) / (self.max - self.min)) * 100.0).round() as i32
    }

    pub fn set_value(&mut self, value: f64) {
        self.value = value.clamp(self.min, self.max);
        self.update_value_text();
    }

    pub fn set_min(&mut self, spice: SpiceValue) -> bool {
        let value = spice.to_double();
        if value >= self.max {
            return false;
        }
        self.min = value;
        if self.value < value {
            self.set_value(value);
        }
        self.min_edit = TextEdit::new(&spice.to_orig_string());
        true
    }

    pub fn set_max(&mut self, spice: SpiceValue) -> bool {
        let value = spice.to_double();
        if value <= self.min {
            return false;
        }
        self.max = value;
        if self.value > value {
            self.set_value(value);
        }
        self.max_edit = TextEdit::new(&spice.to_orig_string());
        true
    }

    pub fn set_slider(&mut self, percent: i32) {
        self.value = self.min + (self.max - self.min) * (f64::from(percent.clamp(0, 100)) / 100.0);
        self.update_value_text();
    }

    pub fn choose_e_series(&mut self, series: ESeries) {
        self.e_series = if self.e_series == Some(series) { None } else { Some(series) };
        self.update_value_text();
    }

    fn update_value_text(&mut self) {
        self.value_edit = TextEdit::new(&value_text(self.value, self.e_series));
    }

    pub fn update_value(&mut self) {
        self.set_value(spice_number(&self.value_edit.text));
    }

    pub fn update_min(&mut self) {
        if !self.set_min(SpiceValue::parse(self.min_edit.text.trim())) {
            self.min_edit = TextEdit::new(&SpiceValue::new(self.min, PFX_NONE).to_spice_string());
        }
    }

    pub fn update_max(&mut self) {
        if !self.set_max(SpiceValue::parse(self.max_edit.text.trim())) {
            self.max_edit = TextEdit::new(&SpiceValue::new(self.max, PFX_NONE).to_spice_string());
        }
    }

    pub fn update_steps(&mut self) {
        self.steps = self.steps_edit.text.trim().parse::<i64>().map_or(self.steps, |steps| steps.clamp(2, 100) as i32).max(2);
        self.steps_edit = TextEdit::new(&self.steps.to_string());
    }
}

impl State {
    pub fn simulator_tuner_slide(&mut self, reference: &str, percent: i32, finished: bool) {
        if let Some(tuner) = sim(self).tuners.iter_mut().find(|tuner| tuner.reference == reference) {
            tuner.set_slider(percent);
        }
        if finished {
            self.simulator_run();
        }
    }

    pub fn simulator_tuner_edit(&mut self, reference: &str, field: TunerField) {
        let Some(tuner) = sim(self).tuners.iter_mut().find(|tuner| tuner.reference == reference) else { return };
        match field {
            TunerField::Value => tuner.update_value(),
            TunerField::Min => tuner.update_min(),
            TunerField::Max => tuner.update_max(),
            TunerField::Steps => tuner.update_steps(),
        }
        self.simulator_run();
    }

    pub fn simulator_tuner_steps(&mut self, reference: &str, delta: i32) {
        let Some(tuner) = sim(self).tuners.iter_mut().find(|tuner| tuner.reference == reference) else { return };
        tuner.steps_edit = TextEdit::new(&(tuner.step_count() + delta).to_string());
        tuner.update_steps();
        self.simulator_run();
    }

    pub fn simulator_commit_blurred(&mut self) -> bool {
        let mut blurred = Vec::new();
        if let Some(simulator) = self.simulator.as_mut() {
            for tuner in &mut simulator.tuners {
                let now = [tuner.value_edit.focused, tuner.min_edit.focused, tuner.max_edit.focused, tuner.steps_edit.focused];
                let was = std::mem::replace(&mut tuner.was_focused, now);
                for (field, (was, now)) in [TunerField::Value, TunerField::Min, TunerField::Max, TunerField::Steps].into_iter().zip(was.into_iter().zip(now)) {
                    if was && !now {
                        blurred.push((tuner.reference.clone(), field));
                    }
                }
            }
        }
        for (reference, field) in &blurred {
            self.simulator_tuner_edit(reference, *field);
        }
        !blurred.is_empty()
    }

    pub fn simulator_tuner_series(&mut self, reference: &str, series: ESeries) {
        if let Some(tuner) = sim(self).tuners.iter_mut().find(|tuner| tuner.reference == reference) {
            tuner.choose_e_series(series);
        }
    }

    pub fn simulator_tuner_mode(&mut self, reference: &str, multi: bool) {
        let Some(tuner) = sim(self).tuners.iter_mut().find(|tuner| tuner.reference == reference) else { return };
        if tuner.multi == multi {
            return;
        }
        tuner.multi = multi;
        let combinations: i64 = sim(self).tuners.iter().filter(|tuner| tuner.multi).map(|tuner| i64::from(tuner.step_count())).product();
        if combinations > 12 {
            self.say(Kind::Refusal { near: None }, TITLE, "Multi Run is limited to 12 combinations of the tuner steps.");
        }
        self.simulator_run();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TunerField {
    Value,
    Min,
    Max,
    Steps,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_range_limits_the_value_and_a_bad_range_is_refused() {
        let mut tuner = Tuner::new("R1", None, 5_000.0, 1_000.0, 10_000.0);
        let number = |value: &str| SpiceValue::parse(value);
        assert!(!tuner.set_min(number("10k")) && !tuner.set_max(number("1k")));
        assert!(tuner.set_max(number("4k")));
        assert_eq!((tuner.value, tuner.max_edit.text.as_str()), (4_000.0, "4k"));
        assert!(!tuner.set_min(number("4.5k")));
        tuner.min_edit = TextEdit::new("2k");
        tuner.update_min();
        assert_eq!(tuner.min, 2_000.0);
        tuner.min_edit = TextEdit::new("9k");
        tuner.update_min();
        assert_eq!((tuner.min, tuner.min_edit.text.as_str()), (2_000.0, "2k"));
        tuner.value_edit = TextEdit::new("100k");
        tuner.update_value();
        assert_eq!(tuner.value, 4_000.0);
        assert_eq!(tuner.slider_percent(), 100);
    }


}
