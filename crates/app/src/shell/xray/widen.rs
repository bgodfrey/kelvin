use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use kelvin_engine::core::job::Job;
use kelvin_engine::core::{Call, Stamp, Widened};
use kelvin_engine::xray::{Path as Route, PieceKind, Setup};
use serde_json::json;

use super::super::State;
use super::picture::rounded;
use super::supply::CHOSEN;

const WORTH_SHARE: f64 = 0.05;

pub(super) struct Widening {
    pub part: String,
    pub net: String,
    pub ohms: f64,
    pub done: bool,
    pub job: Arc<Job>,
    pub search: Option<Receiver<Result<Widened, String>>>,
    pub of: Stamp,
}

pub(super) fn offered(paths: &[Route], index: usize) -> bool {
    let Some(route) = paths.get(index) else { return false };
    paths.iter().position(|other| other.part == route.part) == Some(index)
        && route.pieces.iter().any(|piece| piece.kind == PieceKind::Track && piece.share >= WORTH_SHARE && !piece.tracks.is_empty())
}

fn chosen_power(setup: &Setup) -> Vec<String> {
    setup
        .supplies
        .iter()
        .filter(|supply| supply.source == CHOSEN)
        .filter_map(|supply| Some(format!("{}={}", supply.pins.first()?, supply.volts)))
        .collect()
}

pub(super) fn said(widening: &Widening, now: &[Route]) -> Option<String> {
    let ohms = now.iter().find(|route| route.part == widening.part && route.net == widening.net)?.ohms;
    Some(format!("The tracks to {} are wider: {} m\u{3a9} on the way, from {}. Undo puts them back.", widening.part, rounded(ohms * 1e3, 0), rounded(widening.ohms * 1e3, 0)))
}

impl State {
    pub(super) fn stop_widening(&mut self) {
        if let Some(widening) = &self.xray.widening {
            widening.job.cancel();
        }
    }

    fn widening_refused(&mut self, why: String) {
        self.xray.widening = None;
        self.xray.widened = Some(why);
    }

    pub(super) fn widen_tracks(&mut self, index: usize) {
        let Some(base) = self.xray.base.as_ref() else { return };
        let Some(route) = base.report.paths.get(index) else { return };
        let (part, net, ohms) = (route.part.clone(), route.net.clone(), route.ohms);
        let powers = chosen_power(&base.setup);
        self.xray_to_board();
        let Some(engine) = self.engine.as_ref() else { return };
        let (input, of) = match engine.xray_widen_input(&part, &powers) {
            Ok(input) => input,
            Err(error) => return self.widening_refused(error.to_string()),
        };
        let job = Arc::new(Job::default());
        let (send, search) = channel();
        let (stop, waker) = (job.clone(), self.waker.clone());
        self.xray.widening = Some(Widening { part, net, ohms, done: false, job, search: Some(search), of });
        self.xray.widened = None;
        kelvin_engine::threads::run_on_thread_or_here("kelvin-xray-widen", move || {
            let _ = send.send(input.search(&stop).map_err(|error| error.to_string()));
            if let Some(waker) = waker {
                waker();
            }
        });
        if self.waker.is_none() {
            self.take_widening();
        }
    }

    pub(super) fn take_widening(&mut self) -> bool {
        if self.away.is_some() {
            return false;
        }
        let Some(widening) = self.xray.widening.as_mut() else { return false };
        let Some(search) = widening.search.as_ref() else { return false };
        let found = match search.try_recv() {
            Ok(found) => found,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => Err("The search for wider tracks stopped before it finished.".to_string()),
        };
        widening.search = None;
        let (stopped, of) = (widening.job.cancelled(), widening.of.clone());
        let found = match found {
            Ok(found) if !stopped && self.engine.as_ref().is_some_and(|engine| engine.stamp() == of) => found,
            Ok(_) => {
                let why = if stopped { "Stopped. The board was not changed." } else { "The board changed while Kelvin was looking, so nothing was widened." };
                self.widening_refused(why.to_string());
                return true;
            }
            Err(error) => {
                self.widening_refused(error);
                return true;
            }
        };
        let mut calls: Vec<Call> = found.tracks.iter().map(|(id, width)| Call { command: "item.set".into(), args: json!({ "id": id.to_string(), "property": "Width", "value": width }) }).collect();
        if found.refill {
            calls.push(Call { command: "zone.fill".into(), args: json!({}) });
        }
        self.engine_send_checked(
            calls,
            |s| {
                if let Some(widening) = s.xray.widening.as_mut() {
                    widening.done = true;
                }
            },
            |s, error| s.widening_refused(error),
        );
        true
    }
}
