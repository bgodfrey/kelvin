use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use kelvin_engine::core::Stamp;
use kelvin_engine::sim::simulator::ngspice::CancelFlag;
use kelvin_engine::sim::simulator::queries::{RunRequest, simulation_input, wire_voltages};
use rune::Tx;
use serde_json::{Value, json};

use super::{Run, sim};
use crate::shell::State;

struct Reading {
    result: Receiver<Result<Value, String>>,
    cancel: Arc<AtomicBool>,
}

impl Drop for Reading {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
pub(super) struct Voltages {
    pub enabled: bool,
    pub(super) stamp: Option<Stamp>,
    due: Option<Instant>,
    reading: Option<Reading>,
    error: Option<String>,
    note: Option<String>,
}

impl Voltages {
    pub fn label(&self) -> &'static str {
        if !self.enabled {
            "Live volts"
        } else if self.error.is_some() {
            "Volts unavailable"
        } else if self.due.is_some() || self.reading.is_some() {
            "Reading volts…"
        } else if self.note.is_some() {
            "Est. volts"
        } else {
            "Live volts on"
        }
    }

    pub fn help(&self) -> &str {
        self.error.as_deref().or(self.note.as_deref()).unwrap_or("Run a DC operating point after each edit and show wire voltages on the schematic")
    }

    pub fn interrupt(&mut self) {
        self.reading = None;
        self.error = None;
        self.note = None;
        self.due = self.enabled.then(Instant::now);
    }
}

impl State {
    pub(super) fn toggle_voltages(&mut self) {
        let enabled = !sim(self).voltages.enabled;
        if enabled {
            self.simulator_check_ngspice();
        }
        let stamp = self.engine.as_ref().map(|engine| engine.stamp());
        let live = &mut sim(self).voltages;
        live.enabled = enabled;
        live.stamp = stamp;
        live.interrupt();
        self.simulator_show_operating_points(Vec::new());
    }

    pub(super) fn refresh_voltages(&mut self, tx: &mut Tx) -> bool {
        let (Some(simulator), Some(engine)) = (self.simulator.as_mut(), self.engine.as_ref()) else { return false };
        let stamp = engine.stamp();
        let live = &mut simulator.voltages;
        if live.stamp.as_ref() != Some(&stamp) {
            live.stamp = Some(stamp);
            live.interrupt();
            for run in simulator.run.iter_mut().chain(simulator.tabs.iter_mut().filter_map(|tab| tab.run.as_mut())) {
                run.stale = true;
            }
            if simulator.diagnosis.take().is_some() {
                simulator.error = None;
                simulator.run = None;
            }
            let delay = if rune::is_headless() { Duration::ZERO } else { Duration::from_millis(300) };
            if live.enabled {
                live.due = Some(Instant::now() + delay);
                tx.wake_after(delay);
            }
            self.simulator_show_operating_points(Vec::new());
            return true;
        }
        if !live.enabled || simulator.running.is_some() {
            return false;
        }
        if let Some(due) = live.due {
            if let Some(delay) = due.checked_duration_since(Instant::now()) {
                tx.wake_after(delay);
                return false;
            }
            live.due = None;
            let mut loaded = match simulation_input(engine) {
                Ok(loaded) => loaded,
                Err(error) => {
                    live.error = Some(error.to_string());
                    return true;
                }
            };
            if let Some(project) = loaded.project.as_mut() {
                project.set("schematic.ngspice.model_mode", json!(simulator.compat));
            }
            let cancel = Arc::new(AtomicBool::new(false));
            let request = RunRequest { timeout: 15, ngspice: Some(simulator.path.clone()), cancel: CancelFlag(Some(cancel.clone())), ..RunRequest::default() };
            let waker = self.waker.clone();
            let (send, result) = channel();
            let read = move || {
                let _ = send.send(wire_voltages(&loaded, &request).map_err(|error| error.to_string()));
                if let Some(waker) = waker {
                    waker();
                }
            };
            if rune::is_headless() || cfg!(test) {
                read();
            } else if let Err(error) = std::thread::Builder::new().name("kelvin-wire-voltages".into()).spawn(read) {
                live.error = Some(error.to_string());
                return true;
            }
            live.reading = Some(Reading { result, cancel });
        }
        let Some(job) = live.reading.as_ref() else { return false };
        let result = match job.result.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => Err("The DC operating point stopped early.".to_owned()),
        };
        live.reading = None;
        let values = match result {
            Ok(reply) if !reply["failure"].is_null() => {
                live.error = Some(reply["failure"]["title"].as_str().unwrap_or("The DC operating point failed. Run the simulation for details.").to_owned());
                Vec::new()
            }
            Ok(reply) => {
                let run = Run::from_json(&reply);
                if run.notes > 0 {
                    live.note = Some(run.log[..run.notes].join("\n"));
                }
                let values = run.values;
                if values.is_empty() {
                    live.error = Some("No wire has a DC operating point. Run the simulation for details.".to_owned());
                }
                values
            }
            Err(error) => {
                live.error = Some(error);
                Vec::new()
            }
        };
        self.simulator_show_operating_points(values);
        true
    }
}
