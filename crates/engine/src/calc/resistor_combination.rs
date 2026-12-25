// Port of KiCad 10.0.8 pcb_calculator/resistor_substitution_utils.cpp.

use super::eseries::{eseries_values, ESeries};
use serde::{Deserialize, Serialize};

const EPSILON: f64 = 1e-12;
const FIRST_VALUE_OHM: f64 = 10.0;
const LAST_VALUE_OHM: f64 = 1e6;
pub const MIN_TARGET_OHM: f64 = FIRST_VALUE_OHM / 4.0;
pub const MAX_TARGET_OHM: f64 = LAST_VALUE_OHM * 4.0;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Resistance {
    pub value_ohm: f64,
    pub name: String,
    pub parts_ohm: Vec<f64>,
}

impl Resistance {
    fn single(value: f64, name: String) -> Self {
        Self {
            value_ohm: value,
            name,
            parts_ohm: vec![value],
        }
    }

    fn combine(&self, other: &Self, value: f64, name: String) -> Self {
        let mut parts_ohm = self.parts_ohm.clone();
        parts_ohm.extend_from_slice(&other.parts_ohm);
        Self {
            value_ohm: value,
            name,
            parts_ohm,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResistorCombinationInput {
    pub target_ohm: f64,
    pub series: ESeries,
    pub excluded_ohm: Vec<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CombinationResult {
    pub resistance: Resistance,
    pub error_percent: f64,
    pub error_text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ResistorCombinationOutput {
    pub two_resistors: CombinationResult,
    pub three_resistors: Option<CombinationResult>,
    pub four_resistors: Option<CombinationResult>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ResistorCombinationError {
    TargetOutOfRange(f64),
    SeriesTooLarge(ESeries),
}

impl std::fmt::Display for ResistorCombinationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TargetOutOfRange(v) => write!(
                f,
                "target {v} ohm is outside {MIN_TARGET_OHM} to {MAX_TARGET_OHM} ohm"
            ),
            Self::SeriesTooLarge(s) => write!(f, "series {s:?} is larger than E24"),
        }
    }
}

impl std::error::Error for ResistorCombinationError {}

fn str_value(mut value: f64) -> String {
    if value < 1000.0 {
        return format!("{}R", value as i32);
    }

    let (div, unit) = if value >= 1e6 { (1e6, 'M') } else { (1e3, 'K') };
    value /= div;
    let value_as_int = value as i32;
    let mut result = format!("{value_as_int}{unit}");

    let mantissa = value - f64::from(value_as_int);
    if mantissa > 0.0 {
        result.push_str(&format!("{}", (mantissa * 10.0).round() as i64));
    }
    result
}

fn maybe_embrace(text: &str, required_symbol: char) -> String {
    let mut paren_level = 0;
    let mut should_embrace = false;
    for c in text.chars() {
        if c == '(' {
            paren_level += 1;
        } else if c == ')' {
            paren_level -= 1;
        } else if c == required_symbol && paren_level == 0 {
            should_embrace = true;
        }
    }
    if should_embrace {
        format!("({text})")
    } else {
        text.to_string()
    }
}

fn serial_value(r1: f64, r2: f64) -> f64 {
    r1 + r2
}

fn parallel_value(r1: f64, r2: f64) -> f64 {
    r1 * r2 / (r1 + r2)
}

fn serial(r1: &Resistance, r2: &Resistance) -> Resistance {
    let name = format!("{} + {}", maybe_embrace(&r1.name, '|'), maybe_embrace(&r2.name, '|'));
    r1.combine(r2, serial_value(r1.value_ohm, r2.value_ohm), name)
}

fn parallel(r1: &Resistance, r2: &Resistance) -> Resistance {
    let name = format!("{} | {}", maybe_embrace(&r1.name, '+'), maybe_embrace(&r2.name, '+'));
    r1.combine(r2, parallel_value(r1.value_ohm, r2.value_ohm), name)
}

fn serial_simple(r1: &Resistance, r2: &Resistance) -> Resistance {
    let name = format!("{} + {}", r1.name, r2.name);
    r1.combine(r2, serial_value(r1.value_ohm, r2.value_ohm), name)
}

fn parallel_simple(r1: &Resistance, r2: &Resistance) -> Resistance {
    let name = format!("{} | {}", r1.name, r2.name);
    r1.combine(r2, parallel_value(r1.value_ohm, r2.value_ohm), name)
}

fn unique_count(res: &Resistance) -> usize {
    let mut parts = res.parts_ohm.clone();
    parts.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let mut count = 0;
    let mut last = 0.0;
    let mut first = true;
    for v in parts {
        if first || (v - last).abs() > EPSILON {
            count += 1;
            last = v;
            first = false;
        }
    }
    count
}

fn better_candidate(candidate: &Resistance, best: &Resistance) -> bool {
    let candidate_unique = unique_count(candidate);
    let best_unique = unique_count(best);
    if candidate_unique != best_unique {
        return candidate_unique < best_unique;
    }
    if candidate.parts_ohm.len() != best.parts_ohm.len() {
        return candidate.parts_ohm.len() < best.parts_ohm.len();
    }
    candidate.name < best.name
}

struct SolutionCollector {
    target: f64,
    best_deviation: f64,
    best_solution: Option<Resistance>,
}

impl SolutionCollector {
    fn new(target: f64) -> Self {
        Self {
            target,
            best_deviation: f64::INFINITY,
            best_solution: None,
        }
    }

    fn consider(&mut self, value: f64, build: impl FnOnce() -> Resistance) {
        let deviation = (value - self.target).abs();

        if deviation + EPSILON < self.best_deviation {
            self.best_deviation = deviation;
            self.best_solution = Some(build());
        } else if (deviation - self.best_deviation).abs() < EPSILON {
            let candidate = build();
            if self
                .best_solution
                .as_ref()
                .is_none_or(|best| better_candidate(&candidate, best))
            {
                self.best_solution = Some(candidate);
            }
        }
    }

    fn add_2r_lookup(
        &mut self,
        found: (&Resistance, &Resistance),
        value_func: impl Fn(f64) -> f64,
        result_func: impl Fn(&Resistance) -> Resistance,
    ) {
        self.consider(value_func(found.0.value_ohm), || result_func(found.0));
        self.consider(value_func(found.1.value_ohm), || result_func(found.1));
    }

    fn best(self) -> Resistance {
        self.best_solution.expect("Empty solution collector")
    }
}

struct Calculator {
    buffer_1r: Vec<Resistance>,
    buffer_2r: Vec<Resistance>,
    target: f64,
}

impl Calculator {
    fn find_in_2r_buffer(&self, target: f64) -> (&Resistance, &Resistance) {
        let buffer = &self.buffer_2r;
        let (front, back) = (&buffer[0], &buffer[buffer.len() - 1]);
        if target.is_nan() {
            return (front, front);
        }
        if target <= front.value_ohm || target >= back.value_ohm {
            return (front, back);
        }
        let it = buffer.partition_point(|r| r.value_ohm < target);
        if it == 0 {
            (&buffer[0], &buffer[0])
        } else if it == buffer.len() {
            (&buffer[it - 1], &buffer[it - 1])
        } else {
            (&buffer[it - 1], &buffer[it])
        }
    }

    fn calculate_2r_solution(&self) -> Resistance {
        let mut solution = SolutionCollector::new(self.target);
        solution.add_2r_lookup(self.find_in_2r_buffer(self.target), |v| v, |r| r.clone());
        solution.best()
    }

    fn calculate_3r_solution(&self) -> Resistance {
        let mut solution = SolutionCollector::new(self.target);
        let target = self.target;
        for r in &self.buffer_1r {
            solution.add_2r_lookup(
                self.find_in_2r_buffer(target - r.value_ohm),
                |v| serial_value(v, r.value_ohm),
                |found| serial(found, r),
            );
            solution.add_2r_lookup(
                self.find_in_2r_buffer(target * r.value_ohm / (r.value_ohm - target)),
                |v| parallel_value(v, r.value_ohm),
                |found| parallel(found, r),
            );
        }
        solution.best()
    }

    fn calculate_4r_solution(&self) -> Resistance {
        let mut solution = SolutionCollector::new(self.target);
        let target = self.target;
        for rr in &self.buffer_2r {
            solution.add_2r_lookup(
                self.find_in_2r_buffer(target - rr.value_ohm),
                |v| serial_value(v, rr.value_ohm),
                |found| serial(found, rr),
            );
            solution.add_2r_lookup(
                self.find_in_2r_buffer(target * rr.value_ohm / (rr.value_ohm - target)),
                |v| parallel_value(v, rr.value_ohm),
                |found| parallel(found, rr),
            );
        }

        for r1 in &self.buffer_1r {
            for r2 in &self.buffer_1r {
                solution.add_2r_lookup(
                    self.find_in_2r_buffer(
                        (target - r1.value_ohm) * r2.value_ohm
                            / (r1.value_ohm + r2.value_ohm - target),
                    ),
                    |v| serial_value(r1.value_ohm, parallel_value(r2.value_ohm, v)),
                    |found| serial(r1, &parallel(r2, found)),
                );
                solution.add_2r_lookup(
                    self.find_in_2r_buffer(target * r1.value_ohm / (r1.value_ohm - target) - r2.value_ohm),
                    |v| parallel_value(r1.value_ohm, serial_value(r2.value_ohm, v)),
                    |found| parallel(r1, &serial(r2, found)),
                );
            }
        }
        solution.best()
    }
}

fn build_series_data(series: ESeries) -> Vec<Resistance> {
    let list = eseries_values(series);
    let mut result = Vec::new();
    let mut curr_decade = FIRST_VALUE_OHM;
    loop {
        let multiplier = curr_decade / f64::from(list[0]);
        for &list_value in &list {
            let value = multiplier * f64::from(list_value);
            result.push(Resistance::single(value, str_value(value)));
            if value >= LAST_VALUE_OHM {
                return result;
            }
        }
        curr_decade *= 10.0;
    }
}

fn error_text(error_percent: f64) -> String {
    if error_percent.abs() < EPSILON {
        "Exact".to_string()
    } else if error_percent.abs() < 0.01 {
        "<0.01".to_string()
    } else {
        format!("{error_percent:+.2}")
    }
}

fn result_of(resistance: Resistance, target: f64) -> CombinationResult {
    let error_percent = (resistance.value_ohm / target - 1.0) * 100.0;
    CombinationResult {
        error_text: error_text(error_percent),
        error_percent,
        resistance,
    }
}

pub fn find_combinations(
    input: &ResistorCombinationInput,
) -> Result<ResistorCombinationOutput, ResistorCombinationError> {
    let target = input.target_ohm;
    if target.is_nan() || !(MIN_TARGET_OHM..=MAX_TARGET_OHM).contains(&target) {
        return Err(ResistorCombinationError::TargetOutOfRange(target));
    }
    if !matches!(
        input.series,
        ESeries::E1 | ESeries::E3 | ESeries::E6 | ESeries::E12 | ESeries::E24
    ) {
        return Err(ResistorCombinationError::SeriesTooLarge(input.series));
    }

    let series = build_series_data(input.series);
    let mut exclude_mask = vec![false; series.len()];
    for aside in std::iter::once(target).chain(input.excluded_ohm.iter().copied()) {
        if aside.is_nan() {
            continue;
        }
        let it = series.partition_point(|r| r.value_ohm < aside - EPSILON);
        if it != series.len() && (series[it].value_ohm - aside).abs() < EPSILON {
            exclude_mask[it] = true;
        }
    }

    let buffer_1r: Vec<Resistance> = series
        .iter()
        .zip(&exclude_mask)
        .filter(|&(_, &excluded)| !excluded)
        .map(|(r, _)| r.clone())
        .collect();

    let mut buffer_2r = Vec::with_capacity(buffer_1r.len() * (buffer_1r.len() + 1));
    for i1 in 0..buffer_1r.len() {
        for i2 in i1..buffer_1r.len() {
            buffer_2r.push(serial_simple(&buffer_1r[i1], &buffer_1r[i2]));
            buffer_2r.push(parallel_simple(&buffer_1r[i1], &buffer_1r[i2]));
        }
    }
    buffer_2r.sort_by(|a, b| a.value_ohm.partial_cmp(&b.value_ohm).unwrap());

    let calculator = Calculator {
        buffer_1r,
        buffer_2r,
        target,
    };

    let solution_2r = calculator.calculate_2r_solution();
    let mut three_resistors = None;
    let mut four_resistors = None;
    if (solution_2r.value_ohm - target).abs() > EPSILON {
        let solution_3r = calculator.calculate_3r_solution();
        if (solution_3r.value_ohm - target).abs() > EPSILON {
            four_resistors = Some(result_of(calculator.calculate_4r_solution(), target));
        }
        three_resistors = Some(result_of(solution_3r, target));
    }

    Ok(ResistorCombinationOutput {
        two_resistors: result_of(solution_2r, target),
        three_resistors,
        four_resistors,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(target_ohm: f64, series: ESeries) -> ResistorCombinationInput {
        ResistorCombinationInput {
            target_ohm,
            series,
            excluded_ohm: vec![],
        }
    }

    #[test]
    fn resistor_combination_find_cases() {
        let cases: [(&str, fn()); 3] = [("e6_replacement_for_1k_by_hand_enumeration_is_330_plus_680", || {
                    let out = find_combinations(&input(1000.0, ESeries::E6)).unwrap();
                    assert_eq!(out.two_resistors.resistance.value_ohm, 1010.0);
                    assert_eq!(out.two_resistors.resistance.name, "330R + 680R");
                    assert_eq!(out.two_resistors.error_text, "+1.00");
                    let three = out.three_resistors.unwrap();
                    assert!(three.error_percent.abs() < out.two_resistors.error_percent.abs());
                                        }),
            ("exact_two_resistor_match_stops_the_search", || {
                    let out = find_combinations(&input(1000.0, ESeries::E24)).unwrap();
                    assert_eq!(out.two_resistors.error_text, "Exact");
                    assert!(out.three_resistors.is_none());
                    assert!(out.four_resistors.is_none());
                                        }),
            ("target_outside_the_calculator_range_is_rejected", || {
                    assert_eq!(
                        find_combinations(&input(1.0, ESeries::E6)),
                        Err(ResistorCombinationError::TargetOutOfRange(1.0))
                    );
                                        }),
        ];
        crate::test_ref::run_cases(&cases);
    }

    #[test]
    fn value_names_use_the_k_and_m_notation_of_the_panel() {
        assert_eq!(str_value(470.0), "470R");
        assert_eq!(str_value(2200.0), "2K2");
        assert_eq!(str_value(1e6), "1M");
    }

    #[test]
    fn nested_combinations_get_parentheses_in_their_names() {
        let a = Resistance::single(10.0, "10R".into());
        let b = Resistance::single(10.0, "10R".into());
        let p = parallel(&a, &b);
        let s = serial(&p, &a);
        assert_eq!(s.name, "(10R | 10R) + 10R");
        assert_eq!(parallel(&s, &a).name, "((10R | 10R) + 10R) | 10R");
    }
}
