use std::path::{Path, PathBuf};

use kelvin_engine::pcb::board::Board;
use kelvin_engine::xray::{PartThermal, Path as Route, Schematic, Setup, to_file};

use super::supply::without_added_loads;

pub(super) type Answer = Box<dyn FnOnce(&Board, &Schematic, Option<&str>) -> (Setup, bool) + Send>;

pub(super) fn file_in(project: &Path) -> PathBuf {
    project.join(".kelvin").join("xray.json")
}

pub(super) fn number(text: &str) -> Option<f64> {
    let value: f64 = text.trim().replace(',', ".").parse().ok()?;
    (value.is_finite() && value > 0.0).then_some(value)
}

pub(super) fn zero_or_more(text: &str) -> Option<f64> {
    let value: f64 = text.trim().replace(',', ".").parse().ok()?;
    (value.is_finite() && value >= 0.0).then_some(value)
}

pub(super) fn set_peak(setup: &mut Setup, route: &Route, amps: f64, source: &str) {
    let each = amps / route.pins.len().max(1) as f64;
    let source = source.trim();
    for load in setup.loads.iter_mut().filter(|load| route.pins.contains(&load.pin)) {
        load.peak_amps = Some(each.max(load.amps));
        if !source.is_empty() {
            load.source = source.to_string();
        }
    }
}

pub(super) fn set_part(setup: &mut Setup, part: &str, source: &str, change: impl FnOnce(&mut PartThermal)) {
    if setup.parts.iter().all(|thermal| thermal.part != part) {
        setup.parts.push(PartThermal { part: part.to_string(), ..PartThermal::default() });
    }
    if let Some(thermal) = setup.parts.iter_mut().find(|thermal| thermal.part == part) {
        change(thermal);
        if !source.is_empty() && !thermal.source.contains(source) {
            thermal.source = if thermal.source.is_empty() { source.to_string() } else { format!("{}; {source}", thermal.source) };
        }
    }
}

pub(super) fn current_given(setup: &Setup, route: &Route) -> bool {
    setup.loads.iter().filter(|load| route.pins.contains(&load.pin)).all(|load| load.guessed.is_none())
}

pub(super) fn amps_of(setup: &Setup, route: &Route) -> f64 {
    setup.loads.iter().filter(|load| route.pins.contains(&load.pin)).map(|load| load.amps).sum()
}

pub(super) fn set_current(setup: &mut Setup, route: &Route, amps: f64, source: &str) {
    let each = amps / route.pins.len().max(1) as f64;
    for load in setup.loads.iter_mut().filter(|load| route.pins.contains(&load.pin)) {
        load.amps = each;
        load.peak_amps = load.peak_amps.filter(|&peak| peak >= each);
        load.guessed = None;
        load.source = source.trim().to_string();
    }
}

pub(super) fn set_resistance(setup: &mut Setup, part: &str, ohms: f64, source: &str) {
    for link in setup.links.iter_mut().filter(|link| link.part == part) {
        link.ohms = ohms;
        link.guessed = None;
        link.source = source.trim().to_string();
    }
}

pub(super) fn save(project: &Path, setup: &Setup, keep_old: bool) -> Result<String, String> {
    let text = to_file(setup).map_err(|error| error.to_string())?;
    let file = file_in(project);
    let written = (|| {
        std::fs::create_dir_all(project.join(".kelvin"))?;
        if keep_old && file.exists() {
            std::fs::copy(&file, file.with_extension("json.old"))?;
        }
        std::fs::write(&file, &text)
    })();
    written.map(|()| text).map_err(|error| format!("{}: {error}", file.display()))
}

pub(super) fn stored(project: Option<&Path>, board: &Board, schematic: &Schematic, answer: Option<Answer>) -> Result<Option<String>, String> {
    let Some(project) = project else { return Ok(None) };
    let text = std::fs::read_to_string(file_in(project)).ok();
    let Some(answer) = answer else { return Ok(text) };
    let (setup, keep_old) = answer(board, schematic, text.as_deref());
    save(project, &without_added_loads(board, schematic, &setup), keep_old).map(Some).map_err(|reason| format!("Your answer is not saved. {reason}"))
}
