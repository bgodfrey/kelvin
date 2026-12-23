use std::cmp::Ordering;

use kelvin_engine::sim::simulator::SimType;
use kelvin_engine::sim::simulator::circuit_model::command_to_sim_type;
use kelvin_engine::sim::spice_value::SpiceValue;
use kelvin_engine::sim::value::format_g;

pub fn single_analysis(command: &str) -> Result<Option<&str>, (&str, String)> {
    let mut lines = command.lines().map(str::trim).filter(|line| !matches!(command_to_sim_type(line), SimType::Unknown | SimType::Fft));
    let Some(first) = lines.next() else { return Ok(None) };
    let Some(second) = lines.next() else { return Ok(Some(first)) };
    let mut several = vec![first, second];
    several.extend(lines.by_ref().take(2));
    let more = lines.count();
    let listed = several.iter().map(|line| {
        let shown: String = line.chars().take(120).map(|c| if c.is_control() { ' ' } else { c }).collect();
        format!("'{shown}'")
    }).collect::<Vec<_>>().join(", ");
    let rest = if more > 0 { format!(" and {more} more") } else { String::new() };
    Err((first, format!("{} simulation directives ({listed}{rest})", several.len() + more)))
}

pub struct Crossing {
    pub index: usize,
    pub at: f64,
    pub rising: bool,
}

pub fn base_name(signal: &str) -> &str {
    [" (gain)", " (phase)", " (amplitude)"].iter().find_map(|suffix| signal.strip_suffix(suffix)).unwrap_or(signal)
}

pub fn number_with_unit(word: &str, expected: Option<&str>) -> Option<f64> {
    let lower = word.to_ascii_lowercase();
    let end = lower.find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '+' | '-' | 'e'))).unwrap_or(lower.len());
    let (mantissa, end) = (1..=end).rev().find_map(|end| lower[..end].parse::<f64>().ok().map(|value| (value, end)))?;
    let suffix = &lower[end..];
    let (factor, unit) = match suffix.strip_prefix("meg") {
        Some(unit) => (1e6, unit),
        None => {
            let factor = suffix.chars().next().and_then(|first| {
                [('f', 1e-15), ('p', 1e-12), ('n', 1e-9), ('u', 1e-6), ('m', 1e-3), ('k', 1e3), ('g', 1e9), ('t', 1e12)].into_iter().find(|(letter, _)| *letter == first)
            });
            factor.map_or((1.0, suffix), |(_, factor)| (factor, &suffix[1..]))
        }
    };
    let value = mantissa * factor;
    let known = match expected {
        Some(axis) => unit.is_empty() || unit.eq_ignore_ascii_case(axis),
        None => matches!(unit, "" | "ohm" | "ohms" | "f" | "h" | "v" | "a" | "hz" | "s"),
    };
    (known && (value == 0.0 || (1e-18..=1e15).contains(&value.abs()))).then_some(value)
}

pub fn tuned_value(text: &str) -> Option<f64> {
    let compact: String = text.chars().filter(|c| !c.is_whitespace() && !matches!(c, '\u{3a9}' | '\u{2126}')).collect();
    let strict = number_with_unit(&compact, None)?;
    let applied = SpiceValue::parse(text.trim()).to_double();
    ((applied - strict).abs() <= strict.abs() * 1e-9).then_some(applied)
}

pub fn crossings(axis: &[f64], magnitude: &[f64], level: f64) -> Vec<Crossing> {
    axis.windows(2)
        .zip(magnitude.windows(2))
        .enumerate()
        .filter(|(_, (_, m))| (m[0] >= level) != (m[1] >= level))
        .map(|(index, (f, m))| {
            let at = if m[0] > 0.0 && m[1] > 0.0 { (level / m[0]).ln() / (m[1] / m[0]).ln() } else { (level - m[0]) / (m[1] - m[0]) };
            Crossing { index, at: f[0] * (f[1] / f[0]).powf(at), rising: m[1] >= level }
        })
        .collect()
}

pub fn pick(values: &[f64], wanted: Ordering) -> usize {
    (1..values.len()).fold(0, |best, i| if values[i].total_cmp(&values[best]) == wanted { i } else { best })
}

pub fn band_edges(found: &[Crossing], peak: usize) -> (Option<f64>, Option<f64>) {
    let lower = found.iter().rfind(|crossing| crossing.index < peak);
    let upper = found.iter().find(|crossing| crossing.index >= peak);
    (lower.map(|crossing| crossing.at), upper.map(|crossing| crossing.at))
}

pub fn axis_unit(sim_type: SimType, command: &str) -> &'static str {
    match sim_type {
        SimType::Ac | SimType::Sp | SimType::Fft | SimType::Noise => "Hz",
        SimType::Tran => "s",
        SimType::Dc => match command.split_whitespace().nth(1).map(str::to_ascii_lowercase) {
            Some(source) if source.starts_with('v') => "V",
            Some(source) if source.starts_with('i') => "A",
            Some(source) if source.starts_with('r') => "ohm",
            Some(source) if source == "temp" => "C",
            _ => "sweep",
        },
        _ => "",
    }
}

pub fn short_of_tstop(command: &str, end: f64) -> Option<f64> {
    let mut words = command.split_whitespace();
    if !words.next()?.eq_ignore_ascii_case(".tran") {
        return None;
    }
    let stop = number_with_unit(words.nth(1)?, Some("s"))?;
    (end < stop * (1.0 - 1e-6)).then_some(stop)
}

pub fn log_failure(log: &str) -> Option<String> {
    let bad: Vec<&str> = log
        .lines()
        .filter(|line| {
            let lower = line.trim().to_ascii_lowercase();
            lower.starts_with("error") || ["aborted", "singular matrix", "timestep too small", "circuit not parsed"].iter().any(|mark| lower.contains(mark))
        })
        .take(4)
        .collect();
    (!bad.is_empty()).then(|| bad.join(" | "))
}

pub struct Spectrum {
    pub distortion: Option<f64>,
    pub harmonics: Vec<[f64; 3]>,
}

pub fn fundamental_hz(text: &str) -> Option<f64> {
    tuned_value(text).filter(|hz| *hz > 0.0)
}

pub fn fourier_vector(signal: &str) -> String {
    let signal = base_name(signal.trim());
    let wrapped = |letters: [char; 2]| {
        let inner = signal.strip_prefix(letters)?.strip_prefix('(')?.strip_suffix(')')?;
        (!inner.contains(['(', ')', ','])).then_some(inner)
    };
    if let Some(element) = wrapped(['I', 'i']) {
        format!("{element}#branch")
    } else if let Some(element) = wrapped(['P', 'p']) {
        format!("{element}:power")
    } else {
        signal.to_string()
    }
}

pub fn fourier_unfit(command: &str, hz: f64) -> Option<String> {
    if command_to_sim_type(command) != SimType::Tran {
        return Some(format!("a Fourier analysis needs a .tran run, not '{command}'"));
    }
    let words: Vec<&str> = command.split_whitespace().collect();
    let time = |at: usize| words.get(at).and_then(|word| number_with_unit(word, Some("s")));
    let kept = time(2)? - time(3).unwrap_or(0.0);
    (1.0 / hz > kept * (1.0 + 1e-9)).then(|| format!("one period is {} s, longer than the {} s the run keeps; raise tstop or the fundamental", format_g(1.0 / hz), format_g(kept)))
}

pub fn spectrum(log: &str, signal: &str, hz: f64) -> Option<Spectrum> {
    let plain = |text: &str| text.chars().filter(|c| !c.is_whitespace() && *c != '"').collect::<String>().to_ascii_lowercase();
    let wanted = plain(&fourier_vector(signal));
    log.split("Fourier analysis for ").skip(1).find_map(|block| {
        let mut lines = block.lines();
        if plain(lines.next()?.trim().strip_suffix(':')?) != wanted {
            return None;
        }
        let mut thd = f64::NAN;
        let mut harmonics: Vec<[f64; 3]> = Vec::new();
        for line in lines {
            if let Some((_, rest)) = line.split_once("THD:") {
                thd = rest.split_whitespace().next().and_then(|word| word.parse().ok()).unwrap_or(f64::NAN);
                continue;
            }
            let mut words = line.split_whitespace();
            if words.next().and_then(|word| word.parse::<usize>().ok()) != Some(harmonics.len()) {
                continue;
            }
            let mut number = || words.next().and_then(|word| word.parse::<f64>().ok());
            if let (Some(frequency), Some(magnitude), Some(phase)) = (number(), number(), number()) {
                harmonics.push([frequency, magnitude, phase]);
            }
        }
        if (harmonics.get(1)?[0] - hz).abs() > hz * 1e-4 {
            return None;
        }
        let top = harmonics.iter().map(|row| row[1].abs()).fold(0.0, f64::max);
        let distortion = (harmonics[1][1].abs() > top * 1e-9 && thd.is_finite()).then_some(thd);
        Some(Spectrum { distortion, harmonics })
    })
}

pub fn solver_reason(log: &str, fourier: bool) -> Option<String> {
    let complaint = |line: &str| {
        let lower = line.trim().to_ascii_lowercase();
        ["error: bad fundamental freq", "error: fourier needs", "error: no such function as", "error: lengths don't match"].iter().any(|start| lower.starts_with(start)) || lower.contains("wavelength) longer than time span")
    };
    let kept: Vec<&str> = log.lines().filter(|line| !(fourier && complaint(line))).collect();
    log_failure(&kept.join("\n"))
}

pub(crate) fn noise_unit(signal: &str, current_source: bool) -> &'static str {
    if current_source && signal.to_ascii_lowercase().starts_with("inoise") { "A/\u{221a}Hz" } else { "V/\u{221a}Hz" }
}

#[cfg(test)]
mod tests {
    use super::{fourier_unfit, solver_reason, tuned_value};

    #[test]
    fn contract_a_fourier_analysis_ngspice_cannot_answer_is_said_and_is_no_solver_failure() {
        assert!(fourier_unfit(".tran 1u 10m", 1000.0).is_none() && fourier_unfit(".tran 1u 1m", 1000.0).is_none());
        for command in [".dc V1 0 1 0.1", ".ac dec 10 1 1k", ".tran 1u 100u", ".tran 1u 10m 9.5m"] {
            assert!(fourier_unfit(command, 1000.0).is_some(), "{command}");
        }
        let log = "Error: (1 * wavelength) longer than time span\nError: no such function as i,\n";
        assert_eq!(solver_reason(log, true), None);
        assert!(solver_reason(log, false).is_some());
        assert!(solver_reason("Error: circuit not parsed.\n", true).is_some());
    }

    #[test]
    fn a_tuned_value_that_would_be_misread_is_refused() {
        for (text, expected) in [("4.7k", 4700.0), ("1Meg", 1e6), ("10uF", 1e-5), ("100\u{3a9}", 100.0), ("2e3", 2000.0), ("0", 0.0), ("5 m", 0.005)] {
            let value = tuned_value(text).unwrap_or_else(|| panic!("{text}"));
            assert!((value - expected).abs() <= expected * 1e-9, "{text}: {value}");
        }
        for text in ["abc", "", "4k7", "10Megohm", "1.2.3", "{R}"] {
            assert_eq!(tuned_value(text), None, "{text}");
        }
    }

}
