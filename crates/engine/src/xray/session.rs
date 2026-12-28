use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use crate::kicad11::incomplete_copper;
use crate::pcb::board::Board;
use crate::progress_reporter::ProgressReporter;

use super::XrayError;
use super::emc::return_paths;
use super::network::{DcResult, Factored, LayerField, Network, Shapes};
use super::report::{Chip, Path, Report, chips, one_amp_into, path_of, ranked, report_on};
use super::setup::{Load, Setup};
use super::thermal::{ThermalOptions, ThermalResult, heat_on};

const CARRYING: f64 = 1e-6;

type Probed = HashMap<(String, String, u64), Option<Path>>;

#[derive(Debug, Clone, Default)]
pub struct Stop {
    asked: Arc<AtomicBool>,
    watched: Option<Arc<ProgressReporter>>,
}

impl Stop {
    pub(crate) fn watching(reporter: ProgressReporter) -> Stop {
        Stop { watched: Some(Arc::new(reporter)), ..Stop::default() }
    }

    pub fn stop(&self) {
        self.asked.store(true, Ordering::Relaxed);
    }

    pub(super) fn check(&self) -> Result<(), XrayError> {
        let stopped = self.asked.load(Ordering::Relaxed) || self.watched.as_ref().is_some_and(|reporter| reporter.is_cancelled());
        if stopped { Err(XrayError::Stopped) } else { Ok(()) }
    }
}

pub struct Xray {
    board: Board,
    pub(super) network: Network,
    pub(super) factored: Factored,
    pub(super) factor_seconds: f64,
    stop: Stop,
    probed: Mutex<Probed>,
}

impl Xray {
    pub fn build(board: &Board, setup: &Setup, stop: &Stop) -> Result<Xray, XrayError> {
        Xray::make(board, setup, stop, None, &mut Shapes::default())
    }

    pub fn rebuild(&self, board: &Board, setup: &Setup, stop: &Stop) -> Result<Xray, XrayError> {
        Xray::make(board, setup, stop, Some(self), &mut Shapes::default())
    }

    fn make(board: &Board, setup: &Setup, stop: &Stop, earlier: Option<&Xray>, shapes: &mut Shapes) -> Result<Xray, XrayError> {
        let network = Network::build(board, setup, stop, earlier.map(|xray| &xray.network))?;
        let started = Instant::now();
        let celsius = setup.copper.temperature_c;
        let factored = network.factor(&|_, _| celsius, stop, earlier.map(|xray| &xray.factored), shapes)?;
        let probed = earlier.filter(|xray| xray.network.setup == *setup).map(|xray| xray.probed().clone()).unwrap_or_default();
        Ok(Xray { board: board.clone(), network, factored, factor_seconds: started.elapsed().as_secs_f64(), stop: stop.clone(), probed: Mutex::new(probed) })
    }

    pub fn incomplete(&self) -> Option<String> {
        incomplete_copper(&self.board.unread())
    }

    pub(super) fn board(&self) -> &Board {
        &self.board
    }

    pub fn setup(&self) -> &Setup {
        &self.network.setup
    }

    fn probed(&self) -> MutexGuard<'_, Probed> {
        self.probed.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn keyed(&self) -> Vec<((String, String, u64), Chip)> {
        let marks = self.network.marks(&self.factored);
        chips(&self.network, &self.network.setup)
            .into_iter()
            .map(|chip| {
                let mark = marks.get(&self.network.component_of(&self.factored, chip.terminals[0])).copied().unwrap_or_default();
                ((chip.part.clone(), chip.net.clone(), mark), chip)
            })
            .collect()
    }

    #[cfg(test)]
    pub(super) fn unchanged_paths(&self) -> usize {
        let probed = self.probed();
        self.keyed().iter().filter(|(key, _)| probed.contains_key(key)).count()
    }

    pub fn solve(&self) -> Result<DcResult, XrayError> {
        let celsius = self.network.setup.copper.temperature_c;
        self.network.result(&self.factored, &|_, _| celsius)
    }

    pub fn paths(&self) -> Vec<Path> {
        let celsius = self.network.setup.copper.temperature_c;
        let found = self.keyed();
        let mut probed = self.probed();
        let missing: Vec<&((String, String, u64), Chip)> = found.iter().filter(|(key, _)| !probed.contains_key(key)).collect();
        let injections: Vec<Vec<(usize, f64)>> = missing.iter().map(|(_, chip)| one_amp_into(chip)).collect();
        for ((key, chip), probe) in missing.iter().zip(self.network.probe(&self.factored, &|_, _| celsius, &injections)) {
            probed.insert(key.clone(), path_of(chip, &probe, &self.network.setup));
        }
        *probed = found.iter().filter_map(|(key, _)| probed.remove_entry(key)).collect();
        ranked(found.iter().filter_map(|(key, _)| probed.get(key).cloned().flatten()).collect())
    }

    pub fn field(&self, path: &Path, amps: f64) -> Result<Vec<LayerField>, XrayError> {
        let each = amps / path.pins.len().max(1) as f64;
        let mut one = self.network.setup.clone();
        one.loads = path.pins.iter().map(|pin| Load { pin: pin.clone(), amps: each, peak_amps: None, guessed: None, source: String::new() }).collect();
        let celsius = one.copper.temperature_c;
        let injections = one
            .loads
            .iter()
            .map(|load| self.network.terminal_of(&load.pin).map(|terminal| (terminal, load.amps)).ok_or_else(|| XrayError::NewPin(load.pin.clone())))
            .collect::<Result<Vec<_>, _>>()?;
        let layers = self.network.field(&self.factored, &|_, _| celsius, &injections);
        let most = layers.iter().flat_map(|field| field.amps_per_mm2.iter().copied()).fold(0.0, f64::max);
        Ok(layers.into_iter().filter(|field| field.amps_per_mm2.iter().any(|&density| density > most * CARRYING)).collect())
    }

    pub fn heat(&self, options: &ThermalOptions) -> Result<ThermalResult, XrayError> {
        let cold = self.solved_at(options.ambient_c).then(|| self.solve()).transpose()?;
        self.heat_from(options, cold, &mut Shapes::default())
    }

    pub(super) fn solved_at(&self, celsius: f64) -> bool {
        celsius.to_bits() == self.network.setup.copper.temperature_c.to_bits()
    }

    pub(super) fn heat_from(&self, options: &ThermalOptions, cold: Option<DcResult>, shapes: &mut Shapes) -> Result<ThermalResult, XrayError> {
        heat_on(&self.network, &self.board, options, &self.stop, cold, shapes)
    }

    pub fn report(&self, heat: Option<&ThermalOptions>) -> Result<Report, XrayError> {
        report_on(self, heat, &mut Shapes::default())
    }
}

pub fn analyze(board: &Board, setup: &Setup, heat: Option<&ThermalOptions>) -> Result<Report, XrayError> {
    let mut shapes = Shapes::default();
    let mut report = match Xray::make(board, setup, &Stop::default(), None, &mut shapes) {
        Ok(xray) => report_on(&xray, heat, &mut shapes)?,
        Err(XrayError::NoSupply) => Report { missing: setup.questions.iter().map(|question| question.text.clone()).collect(), ..Report::default() },
        Err(error) => return Err(error),
    };
    if report.paths.is_empty() {
        report.nothing = Some(why_nothing(board, setup));
    }
    report.questions = setup.questions.clone();
    report.emc = return_paths(board);
    report.incomplete = incomplete_copper(&board.unread());
    Ok(report)
}

fn why_nothing(board: &Board, setup: &Setup) -> String {
    let routed = !board.tracks.is_empty() || board.zones.iter().any(|zone| zone.is_filled);
    let why = if !routed {
        "Nothing is routed on this board yet, so there is no copper to measure."
    } else if !setup.supplies.iter().any(|supply| supply.volts > 0.0) {
        if setup.questions.is_empty() {
            "This board has no chip on a supply net, so there is nothing to measure."
        } else {
            "Nothing can be measured until it is known where power comes in."
        }
    } else if !setup.loads.iter().any(|load| load.amps > 0.0) {
        "No chip was found on the supplies of this board, so there is nothing to measure."
    } else {
        "No chip's supply pin is joined to its supply by copper. Check that the board is routed and the zones are filled."
    };
    why.to_string()
}
