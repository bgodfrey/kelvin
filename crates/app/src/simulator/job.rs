// Port of KiCad 10.0.8 eeschema/sim/simulator_frame.cpp (StartSimulation, StopSimulation: the run does not hold the interface).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use kelvin_engine::sim::simulator::ngspice::{CANCELLED, CancelFlag, Live, REFRESH_INTERVAL};
use kelvin_engine::sim::simulator::queries::{RunRequest, run_request, simulation_input};
use rune::Tx;
use serde_json::{Value, json};

use super::{DEFAULT_TRACES, Run, sim};
use crate::shell::State;

const TIMEOUT: u64 = 600;
const REPAINT: Duration = REFRESH_INTERVAL;

type Outcome = Result<(Value, Vec<String>), String>;

enum Message {
    Live(Value),
    Done(Outcome),
}

pub struct Running {
    result: Receiver<Message>,
    cancel: Arc<AtomicBool>,
}

pub fn project_compatibility(engine: Option<&kelvin_engine::core::Engine>) -> i64 {
    let project = engine.and_then(|engine| simulation_input(engine).ok()).and_then(|loaded| loaded.project);
    project.and_then(|project| project.get("schematic.ngspice.model_mode").and_then(Value::as_i64)).unwrap_or(4)
}

fn default_signals(reply: &Value) -> Vec<String> {
    let offered = reply["signals"].as_array().into_iter().flatten().filter_map(Value::as_str);
    offered.filter(|signal| signal.starts_with("V(")).take(DEFAULT_TRACES).map(str::to_owned).collect()
}

fn run_all(loaded: &kelvin_engine::sch::eeschema_helpers::LoadedSchematic, request: RunRequest) -> Outcome {
    let first = run_request(loaded, &request).map_err(|error| error.to_string())?;
    if request.signals.is_empty() {
        let defaults = default_signals(&first);
        if !defaults.is_empty() {
            let second = RunRequest { signals: defaults.clone(), ..request };
            return run_request(loaded, &second).map_err(|error| error.to_string()).map(|reply| (reply, defaults));
        }
    }
    Ok((first, request.signals))
}

impl State {
    pub fn simulator_run(&mut self) {
        self.simulator_start();
        if rune::is_headless() || cfg!(test) {
            self.simulator_wait();
        }
    }

    pub fn simulator_run_now(&mut self) {
        self.simulator_start();
        self.simulator_wait();
    }

    pub(crate) fn simulator_start(&mut self) {
        if sim(self).running.is_some() {
            sim(self).rerun = true;
            return;
        }
        self.simulator_check_ngspice();
        sim(self).guide = None;
        let Some(simulator) = self.simulator.as_ref().filter(|simulator| simulator.missing.is_none()) else { return };
        let Some(engine) = self.engine.as_ref() else { return };
        let loaded = match simulation_input(engine) {
            Ok(mut loaded) => {
                if let Some(project) = loaded.project.as_mut() {
                    project.set("schematic.ngspice.model_mode", json!(simulator.compat));
                }
                loaded
            }
            Err(error) => {
                let message = error.to_string();
                let simulator = sim(self);
                (simulator.run, simulator.error) = (None, Some(message));
                return;
            }
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let request = RunRequest {
            command: simulator.command.text.clone(),
            options: simulator.options,
            timeout: TIMEOUT,
            signals: simulator.chosen.clone(),
            tuners: simulator.tuners.iter().filter(|tuner| !tuner.multi).map(|tuner| (tuner.reference.clone(), tuner.value)).collect(),
            multi_run: simulator.tuners.iter().filter(|tuner| tuner.multi).map(|tuner| (tuner.reference.clone(), tuner.min, tuner.max, tuner.step_count())).collect(),
            measurements: simulator.measurements.iter().map(|measurement| measurement.expr.clone()).collect(),
            measurement_formats: simulator.measurements.iter().map(|measurement| measurement.format.clone()).collect(),
            fourier: simulator.fourier.clone(),
            user_signals: simulator.user_signals.clone(),
            ngspice: Some(simulator.path.clone()),
            cancel: CancelFlag(Some(cancel.clone())),
            live: Live::default(),
        };
        let (send, result) = channel();
        let waker = self.waker.clone();
        let request = RunRequest {
            live: Live(Some(Arc::new({
                let (send, waker) = (send.clone(), waker.clone());
                move |reply| {
                    let _ = send.send(Message::Live(reply));
                    if let Some(waker) = &waker {
                        waker();
                    }
                }
            }))),
            ..request
        };
        std::thread::Builder::new()
            .name("kelvin-simulator".into())
            .spawn(move || {
                let _ = send.send(Message::Done(run_all(&loaded, request)));
                if let Some(waker) = waker {
                    waker();
                }
            })
            .expect("the simulator thread starts");
        let simulator = sim(self);
        simulator.running = Some(Running { result, cancel });
        simulator.stopped = false;
    }

    pub fn simulator_wait(&mut self) {
        loop {
            let Some(running) = self.simulator.as_ref().and_then(|simulator| simulator.running.as_ref()) else { return };
            match running.result.recv() {
                Ok(Message::Live(reply)) => self.show_live_simulation(&reply),
                Ok(Message::Done(received)) => return self.finish_simulation(received),
                Err(_) => return self.finish_simulation(Err("The simulation stopped before it finished.".into())),
            }
        }
    }

    pub fn take_simulation(&mut self, tx: &mut Tx) -> bool {
        let mut latest = None;
        let received = loop {
            let Some(running) = self.simulator.as_ref().and_then(|simulator| simulator.running.as_ref()) else { return false };
            match running.result.try_recv() {
                Ok(Message::Live(reply)) => latest = Some(reply),
                Ok(Message::Done(received)) => break Some(received),
                Err(TryRecvError::Empty) => break None,
                Err(TryRecvError::Disconnected) => break Some(Err("The simulation stopped before it finished.".into())),
            }
        };
        match received {
            Some(received) => self.finish_simulation(received),
            None => {
                if let Some(reply) = latest {
                    self.show_live_simulation(&reply);
                }
                tx.wake_after(REPAINT);
            }
        }
        true
    }

    fn show_live_simulation(&mut self, reply: &Value) {
        let simulator = sim(self);
        simulator.run = Some(Run::from_json(reply));
        simulator.look.view_x = None;
        simulator.look.view_y = [None; 3];
        simulator.error = None;
    }

    pub fn simulator_stop(&mut self) {
        if let Some(running) = self.simulator.as_ref().and_then(|simulator| simulator.running.as_ref()) {
            running.cancel.store(true, Ordering::Relaxed);
        }
    }

    fn finish_simulation(&mut self, received: Outcome) {
        if let Ok((reply, _)) = &received {
            self.simulator_show_operating_points(Run::from_json(reply).values);
        }
        let simulator = sim(self);
        simulator.running = None;
        match received {
            Ok((reply, chosen)) => {
                let run = Run::from_json(&reply);
                for measurement in &mut simulator.measurements {
                    if let Some((_, _, format)) = run.measured.iter().find(|(expr, _, _)| *expr == measurement.expr) {
                        measurement.format = format.clone();
                    }
                }
                simulator.chosen = chosen;
                simulator.run = Some(run);
                simulator.look.view_x = None;
                simulator.look.view_y = [None; 3];
                simulator.error = None;
            }
            Err(message) if message == CANCELLED => {
                simulator.stopped = true;
                simulator.rerun = false;
            }
            Err(message) => {
                simulator.run = None;
                simulator.error = Some(message);
            }
        }
        if std::mem::take(&mut simulator.rerun) {
            self.simulator_run();
        }
    }
}
