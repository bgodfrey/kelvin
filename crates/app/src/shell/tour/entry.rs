use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use rune::{El, row, text};

use super::super::chrome::{self, Weight};
use super::super::feedback::Kind;
use super::super::frame::{BAR_H, Frame};
use super::super::open::{self, Opened};
use super::super::State;
use super::lamp;
use crate::ledger::{self, Event, Hint, HintCounts};
use crate::theme::text as ty;

const SHOW_AFTER: f64 = 0.1;
const SHOWN_LIMIT: u64 = 1;
pub(super) const HINT: &str = "tour";
pub(super) const SKIPPED: &str = "tour-skipped";
pub(super) const COMPLETED: &str = "tour-completed";

type Made = Result<(lamp::Scratch, Opened), String>;

#[derive(Clone, PartialEq)]
pub struct Origin {
    project: Option<PathBuf>,
    tab: usize,
    revision: u64,
    nonce: u64,
}

pub struct Prep {
    result: Receiver<Made>,
    started: f64,
    shown: bool,
    held: bool,
    origin: Origin,
}

pub enum Invite {
    Waiting(Origin),
    Shown(Origin),
}

pub enum Entry {
    At(f64),
    Preparing(Prep),
    Invite(Invite),
    Failed(String, Origin),
    Withdrawn,
}

pub(super) fn stalled(s: &State) -> Entry {
    let (send, result) = channel::<Made>();
    std::mem::forget(send);
    Entry::Preparing(Prep { result, started: s.ui.now, shown: false, held: true, origin: s.tour_origin() })
}

fn failed(error: impl std::fmt::Display) -> String {
    format!("Couldn't open the practice board. {error}")
}

pub(super) fn open_scratch(look: open::Look) -> Made {
    let scratch = lamp::extract().map_err(failed)?;
    let mut opened = open::open(&scratch.project(), look, None).map_err(failed)?;
    opened.engine.skip_first_save_backup();
    Ok((scratch, opened))
}

pub(super) fn invitation_wanted(hints: &BTreeMap<String, HintCounts>) -> bool {
    let acted = |id: &str| hints.get(id).is_some_and(|counts| counts.acted > 0);
    !(acted(HINT) || acted(SKIPPED) || acted(COMPLETED)) && hints.get(HINT).map_or(0, |counts| counts.shown) < SHOWN_LIMIT
}

fn record(id: &str, what: Hint) {
    ledger::record(Event::Hint { id: id.to_owned(), shown_or_acted: what });
}

pub(super) fn record_outcomes(outcomes: &[&'static str], completed: bool) {
    outcomes.iter().for_each(|id| record(id, Hint::Acted));
    if !completed {
        record(SKIPPED, Hint::Acted);
    }
}

impl State {
    pub(super) fn tour_origin(&self) -> Origin {
        let document = self.engine.as_ref().and_then(|engine| engine.design().board.as_ref().map(|(path, _)| path.clone()));
        Origin { project: document.or_else(|| self.manager.project().map(std::path::Path::to_path_buf)), tab: self.workspace.active(), revision: self.engine.as_ref().map_or(0, |engine| engine.revision()), nonce: self.engine_nonce }
    }

    pub(in crate::shell) fn tour_holds(&self) -> bool {
        self.tour.is_some() || matches!(self.tour_entry, Some(Entry::Preparing(_)))
    }

    pub(in crate::shell) fn tour_cancel_prep(&mut self) -> bool {
        if matches!(self.tour_entry, Some(Entry::Preparing(_))) {
            self.tour_entry = Some(Entry::Withdrawn);
            return true;
        }
        false
    }

    pub(in crate::shell) fn tour_give_up(&mut self) {
        self.tour_cancel_prep();
        self.leave_tour();
    }

    pub(in crate::shell) fn start_tour(&mut self) {
        self.tour_start(false);
    }

    fn tour_start(&mut self, from_strip: bool) {
        if self.tour_holds() {
            return;
        }
        if let Some(reason) = self.tour_entry_refusal() {
            self.say(Kind::Info, "Tour", reason);
            return;
        }
        let Some(waker) = self.waker.clone() else {
            self.tour_entry = Some(Entry::Withdrawn);
            match self.begin_tour() {
                Ok(()) => self.start_agent_intro(),
                Err(reason) => self.say(Kind::Info, "Tour", reason),
            }
            return;
        };
        let look = self.look();
        let origin = self.tour_origin();
        let (send, result) = channel();
        let done = waker.clone();
        let spawned = std::thread::Builder::new().name("kelvin-tour-open".into()).spawn(move || {
            let _ = send.send(open_scratch(look));
            done();
        });
        if spawned.is_err() {
            self.tour_entry = Some(Entry::Failed(failed("The loader did not start."), origin));
            return;
        }
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            waker();
        });
        self.tour_entry = Some(Entry::Preparing(Prep { result, started: self.ui.now, shown: from_strip, held: false, origin }));
    }

    fn tour_skip_invitation(&mut self) {
        record(SKIPPED, Hint::Acted);
        self.tour_entry = Some(Entry::Withdrawn);
    }

    fn tour_outcome(&mut self, id: &'static str) {
        if let Some(tour) = self.tour.as_mut() {
            tour.outcomes.push(id);
        }
    }

    pub(super) fn tour_entered(&mut self) {
        self.tour_outcome(HINT);
    }

    pub(super) fn tour_completed(&mut self) {
        self.tour_outcome(COMPLETED);
    }

    pub(super) fn tour_entry_poll(&mut self, now: f64) -> bool {
        match self.tour_entry.take() {
            Some(Entry::At(at)) if now < at => {
                self.tour_entry = Some(Entry::At(at));
                false
            }
            Some(Entry::At(_)) => {
                self.tour_entry = Some(Entry::Withdrawn);
                if let Err(reason) = self.begin_tour() {
                    self.say(Kind::Info, "Tour", reason);
                }
                true
            }
            Some(Entry::Preparing(prep)) => self.tour_prepared(prep, now),
            Some(Entry::Invite(invite)) => self.tour_invite_poll(invite),
            Some(Entry::Failed(message, origin)) => {
                let moved = origin != self.tour_origin();
                self.tour_entry = Some(if moved { Entry::Withdrawn } else { Entry::Failed(message, origin) });
                moved
            }
            other => {
                self.tour_entry = other;
                false
            }
        }
    }

    fn tour_prepared(&mut self, mut prep: Prep, now: f64) -> bool {
        if prep.origin != self.tour_origin() {
            self.tour_entry = Some(Entry::Withdrawn);
            return prep.shown;
        }
        let received = if self.loads_wait && !prep.held { prep.result.recv().map_err(|_| TryRecvError::Disconnected) } else { prep.result.try_recv() };
        match received {
            Err(TryRecvError::Empty) => {
                let reveal = !prep.shown && now - prep.started >= SHOW_AFTER;
                prep.shown |= reveal;
                self.tour_entry = Some(Entry::Preparing(prep));
                reveal
            }
            Err(TryRecvError::Disconnected) => self.tour_prep_failed(failed("The loader stopped before it finished."), prep.origin),
            Ok(Err(message)) => self.tour_prep_failed(message, prep.origin),
            Ok(Ok((scratch, opened))) => {
                self.tour_entry = Some(Entry::Withdrawn);
                if let Some(reason) = self.tour_entry_refusal() {
                    self.say(Kind::Info, "Tour", format!("{reason} Take the tour again afterwards."));
                } else {
                    match self.enter_tour(scratch, opened) {
                        Ok(()) => self.start_agent_intro(),
                        Err(reason) => self.say(Kind::Info, "Tour", reason),
                    }
                }
                true
            }
        }
    }

    fn tour_prep_failed(&mut self, message: String, origin: Origin) -> bool {
        self.tour_entry = Some(Entry::Failed(message, origin));
        true
    }
}

pub(super) const ROW: f32 = 36.0;

impl State {
    pub(in crate::shell) fn tour_entry_row(&self) -> f32 {
        let showing = match self.tour_entry.as_ref() {
            Some(Entry::Invite(Invite::Shown(_)) | Entry::Failed(..)) => true,
            Some(Entry::Preparing(prep)) => prep.shown,
            _ => false,
        };
        if showing && !self.manager.shown { ROW } else { 0.0 }
    }
}

pub(super) fn line(s: &State, frame: &Frame) -> Option<El> {
    if s.tour_entry_row() == 0.0 {
        return None;
    }
    let c = &s.theme.c;
    let go = |key: &str, label: &str| chrome::button(&s.theme.kit, key, label, Weight::Primary).h(28.0);
    let later = |key: &str, label: &str| chrome::button(&s.theme.kit, key, label, Weight::Secondary).h(28.0);
    let (key, lead, buttons): (&str, &str, Vec<El>) = match s.tour_entry.as_ref()? {
        Entry::Preparing(_) => (
            "tour-preparing",
            "Opening the practice board\u{2026}",
            vec![later("tour-cancel-prep", "Cancel").on_press_tx(|s: &mut State, tx| {
                tx.instant();
                s.tour_cancel_prep();
            })],
        ),
        Entry::Invite(_) => (
            "tour-invite",
            "Review a proposed route, optimize its tracks and check the board.",
            vec![
                go("tour-invite-go", "Take the tour").on_press_tx(|s: &mut State, tx| {
                    tx.instant();
                    s.tour_start(true);
                }),
                later("tour-invite-skip", "Not now").on_press_tx(|s: &mut State, tx| {
                    tx.instant();
                    s.tour_skip_invitation();
                }),
            ],
        ),
        Entry::Failed(message, _) => (
            "tour-failed",
            message.as_str(),
            vec![
                go("tour-entry-retry", "Try again").on_press_tx(|s: &mut State, tx| {
                    tx.instant();
                    s.tour_entry = None;
                    s.tour_start(true);
                }),
                later("tour-failed-skip", "Not now").on_press_tx(|s: &mut State, tx| {
                    tx.instant();
                    s.tour_entry = Some(Entry::Withdrawn);
                }),
            ],
        ),
        _ => return None,
    };
    let sentence = text(lead.to_owned()).font(ty::BODY).color(c.ink).min_w(0.0).shrink().truncate().help_when_truncated(lead.to_owned());
    let strip = row().key(key).h(ROW).gap(12.0).items_center().child(sentence).children(buttons);
    Some(strip.pin(Some(frame.sidebar + crate::theme::step::S6), Some(BAR_H), Some(frame.inspector + crate::theme::step::S6), None))
}

pub(crate) fn arm_invitation(s: &mut State) {
    if !matches!(s.whats_new, crate::shell::whats_new::Notice::Idle) || s.tour.is_some() || s.tour_entry.is_some() || crate::dialogs::session_only() || crate::embed::on() || !invitation_wanted(&ledger::read().hints) {
        return;
    }
    let origin = s.tour_origin();
    if s.engine.is_some() {
        s.tour_entry = Some(Entry::Invite(Invite::Waiting(origin)));
    }
}

impl State {
    fn work_began(&self, origin: &Origin) -> bool {
        self.tour_origin() != *origin || self.tools.active.is_some() || self.checks.running.is_some() || (*self.checks.ran_at).is_some()
    }

    fn safe_for_invitation(&self) -> bool {
        self.ui.toasts.is_empty()
            && matches!(self.opening, open::Opening::Ready)
            && !self.manager.shown
            && matches!(self.ui.view, super::super::View::Board | super::super::View::Schematic)
            && self.first_run.is_none()
            && !self.ui.palette_open
            && !super::super::modal_open(self)
            && !self.confirm.is_open()
            && crate::receipt::settled(self)
    }

    fn tour_invite_poll(&mut self, invite: Invite) -> bool {
        match invite {
            Invite::Waiting(origin) if self.work_began(&origin) => {
                self.tour_entry = Some(Entry::Withdrawn);
                false
            }
            Invite::Waiting(origin) if self.safe_for_invitation() => {
                record(HINT, Hint::Shown);
                self.tour_entry = Some(Entry::Invite(Invite::Shown(origin)));
                true
            }
            Invite::Shown(origin) if self.work_began(&origin) => {
                self.tour_entry = Some(Entry::Withdrawn);
                true
            }
            invite => {
                self.tour_entry = Some(Entry::Invite(invite));
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;
    

    use super::*;
    use crate::test_ref::pic_project;

    fn open_board() -> State {
        let mut s = State::blank();
        s.ui.window_size = [1440.0, 900.0];
        s.install(open::open(Path::new(pic_project()), s.look(), None).unwrap());
        s.waker = Some(Arc::new(|| {}));
        s
    }

    fn recorded() -> Vec<String> {
        crate::ledger::RECORDED.with(|log| log.borrow().clone())
    }

    fn counts(shown: u64, acted: u64) -> HintCounts {
        HintCounts { shown, acted }
    }

    #[test]
    fn preparing_holds_the_window_and_a_cancelled_preparation_drops_its_late_result() {
        let mut s = open_board();
        let name = s.doc.project.clone();
        let wakes = super::super::tests::wakes_of(&mut s, State::start_tour);
        assert!(s.tour_holds() && s.tour.is_none() && s.doc.project == name, "the original project stays open and holds the close while the practice board loads");
        assert!(s.tour_cancel_prep());
        assert!(!s.tour_holds());
        super::super::tests::await_wakes(&wakes, 2);
        for _ in 0..3 {
            s.tour_entry_poll(s.ui.now + 1.0);
        }
        assert!(s.tour.is_none() && s.doc.project == name, "the result that arrived after Cancel did not enter the tour");
        assert!(!recorded().iter().any(|event| event == "tour:Acted"), "a cancelled preparation is not an outcome");
    }

    #[test]
    fn a_preparation_is_withdrawn_when_the_person_switches_tabs_replaces_the_project_or_edits_before_it_finishes() {
        let other = crate::test_ref::demo_for("prep-origin", "ecc83/ecc83-pp.kicad_pro");
        for what in ["switch", "replace", "reload", "edit"] {
            let mut s = open_board();
            crate::shell::workspace::park_and_add(&mut s);
            s.install(open::open(Path::new(other), s.look(), None).unwrap());
            crate::shell::workspace::activate(&mut s, 0);
            let wakes = super::super::tests::wakes_of(&mut s, State::start_tour);
            assert!(matches!(s.tour_entry, Some(Entry::Preparing(_))), "{what}");
            match what {
                "switch" => assert!(crate::shell::workspace::activate(&mut s, 1)),
                "replace" => s.switch_project(Some(other.into())),
                "reload" => {
                    let before = s.tour_origin();
                    s.install(open::open(Path::new(pic_project()), s.look(), None).unwrap());
                    let after = s.tour_origin();
                    assert_eq!((&before.project, before.tab, before.revision), (&after.project, after.tab, after.revision), "only the engine tells the two apart");
                    assert!(before != after);
                }
                _ => s.engine_call(kelvin_engine::core::Call { command: "item.delete".into(), args: serde_json::json!({ "ids": [s.engine.as_ref().unwrap().design().pcb().footprints[0].uuid.to_string()] }) }),
            }
            let here = s.doc.project.clone();
            super::super::tests::await_wakes(&wakes, 2);
            for _ in 0..3 {
                s.tour_entry_poll(s.ui.now + 1.0);
            }
            assert!(s.tour.is_none() && matches!(s.tour_entry, Some(Entry::Withdrawn)), "the board that arrived late did not enter the tour after a {what}");
            assert_eq!(s.doc.project, here, "{what}");
        }
    }

    #[test]
    fn the_invitation_never_returns_after_one_sighting_or_a_manual_tour() {
        let hints = |entries: &[(&str, HintCounts)]| entries.iter().map(|(id, counts)| ((*id).to_owned(), HintCounts { shown: counts.shown, acted: counts.acted })).collect::<BTreeMap<_, _>>();
        assert!(invitation_wanted(&hints(&[])));
        assert!(!invitation_wanted(&hints(&[("tour", counts(1, 0))])), "one sighting is enough");
        assert!(!invitation_wanted(&hints(&[("tour", counts(1, 1))])), "the person entered the tour");
        assert!(!invitation_wanted(&hints(&[("tour-skipped", counts(0, 1))])), "the person said not now");
        assert!(!invitation_wanted(&hints(&[("tour-completed", counts(0, 1))])), "the person finished");
    }

}
