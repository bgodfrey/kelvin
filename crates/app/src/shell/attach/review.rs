use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use kelvin_engine::ax::{Compared, changes};
use kelvin_engine::core::{Author, Diff, Engine};
use kelvin_render::diff::StripOptions;
use rune::Pixels;

use super::{State, facade};
use crate::shell::feedback::Kind;
use crate::theme::Appearance;

pub(in crate::shell) struct RunCard {
    pub session: u64,
    pub run: u64,
    pub author: String,
    pub steps: usize,
    pub person_changed: bool,
    pub latest: String,
    pub review: Option<Result<Review, String>>,
    requested: Option<(u64, bool, bool)>,
    worker: Option<JoinHandle<Result<Review, String>>>,
    stepped_at: Instant,
    wake_at: Option<Instant>,
}

const QUIET: Duration = Duration::from_millis(1500);

#[derive(Default)]
pub(in crate::shell) struct Review {
    pub summaries: Vec<String>,
    pub pictures: Vec<Pixels>,
    pub items: Vec<String>,
}

fn compare(engine: Engine, dark: bool) -> Result<Review, String> {
    let mut review = Review::default();
    for target in changes::compared(&engine, None, None).map_err(|error| error.cause)? {
        let pair = match target {
            Compared::Both(pair) => pair,
            Compared::OneSided { file, .. } => {
                review.summaries.push(format!("{file} has no saved version."));
                continue;
            }
        };
        let (diff, picture) = kelvin_ax::diff::compare(&pair, |diff| {
            (!diff.is_empty()).then_some(StripOptions { dark, crops: 1, longest: Some(1440) })
        }).map_err(|error| error.to_string())?;
        if diff.is_empty() {
            continue;
        }
        review.summaries.push(format!("{} · {}", pair.name(), diff.headline()));
        let count = diff.entries.len();
        for group in diff.entries[..count.min(30)].chunk_by(|a, b| a.headline == b.headline && a.status == b.status) {
            let names = group.iter().map(|entry| entry.name.as_str()).collect::<Vec<_>>().join(", ");
            review.items.push(format!("{names} · {}", group[0].headline));
        }
        if count > 30 {
            review.items.push(format!("{} more changes", count - 30));
        }
        if let Some(picture) = picture {
            match picture.and_then(|png| kelvin_plugins::Image::decode(&png)) {
                Ok(image) => {
                    let pixels = Pixels::new();
                    pixels.set(image.size.0, image.size.1, image.rgba);
                    review.pictures.push(pixels);
                }
                Err(error) => review.summaries.push(format!("Preview unavailable. {error}")),
            }
        }
    }
    if engine.project_modified() || engine.drc_rules_modified() {
        review.summaries.push("Project settings or design rules changed.".into());
    }
    if review.summaries.is_empty() {
        review.summaries.push("No differences from the saved design.".into());
    }
    Ok(review)
}

impl State {
    pub(in crate::shell) fn auto_review(&self, session: u64) -> bool {
        self.doc.agent.mode.applies_at_once() && self.agents.run_card.as_ref().is_none_or(|card| card.session == session)
    }

    pub(in crate::shell) fn start_run_step(&mut self, session: u64) {
        let run = match self.agents.run_card.as_ref().filter(|card| card.session == session) {
            Some(card) => card.run,
            None => {
                self.agents.next_run += 1;
                self.agents.next_run * 2 + 1
            }
        };
        self.engine.as_mut().expect("an applied change has an engine").set_agent_run(Some(run));
    }

    pub(in crate::shell) fn record_run_step(&mut self, session: u64, author: &str, label: &str, diff: &Diff) {
        if diff.is_empty() {
            return;
        }
        let engine = self.engine.as_ref().expect("an applied change has an engine");
        let run = engine.agent_run().expect("an applied step has a run");
        let now = Instant::now();
        let card = self.agents.run_card.get_or_insert_with(|| Box::new(RunCard {
            run, session, author: author.to_owned(), steps: 0, person_changed: false, latest: String::new(), review: None, requested: None, worker: None, stepped_at: now, wake_at: None,
        }));
        card.stepped_at = now;
        card.steps += 1;
        card.latest = label.chars().take(80).collect();
        self.sync_run_history();
    }

    pub(super) fn sync_run_history(&mut self) {
        let (Some(card), Some(engine)) = (&mut self.agents.run_card, &self.engine) else { return };
        let mut steps = 0;
        card.person_changed = false;
        for (_, author, run) in engine.history_entries().take(engine.undo_depth()) {
            if run == Some(card.run) {
                steps += 1;
            } else if steps != 0 && matches!(author, Author::Human) {
                card.person_changed = true;
            }
        }
        if steps == 0 {
            self.agents.run_card = None;
        } else {
            card.steps = steps;
        }
    }

    pub(super) fn review_tick(&mut self) -> bool {
        let (Some(card), Some(engine)) = (&mut self.agents.run_card, &self.engine) else { return false };
        if engine.drafting() {
            return false;
        }
        let dark = self.theme.c.appearance == Appearance::Cold;
        let key = (engine.revision(), engine.modified().is_empty(), dark);
        if card.worker.as_ref().is_some_and(|job| !job.is_finished()) {
            if card.requested != Some(key) {
                self.sync_run_history();
            }
            return false;
        }
        if card.requested == Some(key) {
            let Some(worker) = card.worker.take() else { return false };
            card.review = Some(worker.join().unwrap_or_else(|_| Err("Kelvin could not compare the saved design.".into())));
            return true;
        }
        card.review = None;
        let working = self.agents.running.is_some() || !self.agents.queued.is_empty() || self.agents.proposing.is_some() || self.native.running();
        if working || card.stepped_at.elapsed() < QUIET {
            if !card.wake_at.is_some_and(|at| at > Instant::now()) {
                card.wake_at = Some(Instant::now() + QUIET);
                if let Some(wake) = self.waker.clone().or_else(|| self.agents.wake_window.clone()) {
                    std::thread::spawn(move || {
                        std::thread::sleep(QUIET + Duration::from_millis(100));
                        wake();
                    });
                }
            }
            return false;
        }
        card.requested = Some(key);
        let snapshot = engine.aside_for_changes();
        let wake = self.waker.clone().or_else(|| self.agents.wake_window.clone());
        card.worker = Some(std::thread::Builder::new().name("kelvin-run-review".into()).stack_size(8 << 20).spawn(move || {
            let result = compare(snapshot, dark);
            if let Some(wake) = wake {
                wake();
            }
            result
        }).expect("the review thread starts"));
        self.sync_run_history();
        true
    }

    pub(in crate::shell) fn keep_agent_run(&mut self) {
        self.agents.run_card = None;
    }

    pub(in crate::shell) fn undo_agent_run(&mut self) {
        let (Some(card), Some(engine)) = (&self.agents.run_card, &mut self.engine) else { return };
        let author = card.author.clone();
        engine.set_agent_run(Some(card.run));
        match facade::undo_run(engine, None) {
            Ok((edited, applied)) => {
                let board = self.board_change(&applied.diff);
                self.sync_run_history();
                if self.agents.run_card.is_some() {
                    self.say(Kind::Refusal { near: None }, "Undo run stopped", edited.stopped_at.unwrap_or_else(|| "Earlier changes are still in the design.".into()));
                } else {
                    let steps = edited.steps.unwrap_or(0);
                    self.say(Kind::Undo, format!("Undid the run from {author}"), format!("{steps} {} taken back.", if steps == 1 { "step" } else { "steps" }));
                }
                self.refresh(board);
            }
            Err(error) => self.say(Kind::Refusal { near: None }, "Undo run stopped", error.cause),
        }
    }
}
