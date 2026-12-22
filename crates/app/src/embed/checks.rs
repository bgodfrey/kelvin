// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) handleRunChecks of pcbnew/api/api_handler_pcb_tasks.cpp and
// eeschema/api/api_handler_sch_tasks.cpp, and common/backplane_embed_progress.cpp.

use std::collections::HashMap;
use std::sync::Arc;

use kelvin_api::kiapi::backplane::embed::{self as pb, EventType, FrameKind};
use kelvin_api::kiapi::common::ApiStatusCode;
use kelvin_api::server::{bad_request, status, unhandled};
use kelvin_engine::jobs::{RPT_SEVERITY_ERROR, RPT_SEVERITY_EXCLUSION, RPT_SEVERITY_WARNING};
use kelvin_engine::kiid::Kiid;
use kelvin_engine::progress_reporter::ProgressReporter;

use super::Session;
use super::commands::{Answer, modified};
use crate::shell::checks::{Checker, Found};
use crate::shell::{State, modal_open};

const EVERY: f64 = 0.1;
const AT_LEAST_EVERY: f64 = 1.0;

struct Run {
    id: u64,
    checker: Checker,
    reporter: Arc<ProgressReporter>,
    sent: f64,
    last: pb::Progress,
}

#[derive(Default)]
pub struct Checking {
    run: Option<Run>,
    ids_given: u64,
    marker_ids: HashMap<u32, Kiid>,
}

pub(super) fn checker_of(session: &Session, kind: i32) -> Answer<Checker> {
    let checker = match FrameKind::try_from(kind) {
        Ok(FrameKind::FkPcb) => Checker::Design,
        Ok(FrameKind::FkSch) => Checker::Electrical,
        _ => return Err(unhandled()),
    };
    session.link.frame(kind_of(checker)).map(|_| checker).ok_or_else(unhandled)
}

pub(super) fn kind_of(checker: Checker) -> FrameKind {
    match checker {
        Checker::Design => FrameKind::FkPcb,
        Checker::Electrical => FrameKind::FkSch,
    }
}

impl Run {
    fn progress(&self) -> pb::Progress {
        pb::Progress {
            id: self.id,
            title: format!("Running {}", self.checker.short()),
            detail: self.reporter.message(),
            fraction: self.reporter.fraction().unwrap_or(-1.0),
            cancellable: true,
            ..pb::Progress::default()
        }
    }
}

impl Checking {
    pub(super) fn marker_id(&mut self, id: u32) -> Kiid {
        *self.marker_ids.entry(id).or_insert_with(Kiid::random)
    }

    pub(super) fn run(&mut self, s: &mut State, session: &Session, request: &pb::RunChecks, now: f64) -> Answer<pb::RunChecksResponse> {
        let checker = checker_of(session, request.kind)?;
        let busy = |why: &str| Err(status(ApiStatusCode::AsBusy, why));
        if modal_open(s) || s.confirm.is_open() {
            return busy("a dialog is open");
        }
        if s.tools.active.is_some() {
            return busy("a tool is active");
        }
        if let Some(running) = &s.checks.running {
            return busy(&format!("{} is already running", running.checker.short()));
        }
        let what = if checker == Checker::Design { "no board is open" } else { "no schematic is open" };
        let reporter = s.check_for_the_host(checker, request.refill_zones, request.parity).ok_or_else(|| bad_request(what))?;
        self.ids_given += 1;
        let mut run = Run { id: self.ids_given, checker, reporter, sent: now, last: pb::Progress::default() };
        run.last = run.progress();
        session.link.post_progress(session.link.frame(kind_of(checker)), run.last.clone());
        self.run = Some(run);
        Ok(pb::RunChecksResponse { progress_id: self.ids_given })
    }

    pub(super) fn cancel(&self, request: &pb::CancelProgress) -> pb::CancelProgressResponse {
        let run = self.run.as_ref().filter(|run| run.id == request.id);
        if let Some(run) = run {
            run.reporter.cancel();
        }
        pb::CancelProgressResponse { cancelling: run.is_some() }
    }

    pub(super) fn report(&mut self, s: &mut State, session: &Session, now: f64) {
        let Some(run) = &mut self.run else { return };
        let frame = session.link.frame(kind_of(run.checker));
        let Some(ended) = s.checked_for_the_host(run.checker, &run.reporter) else {
            let progress = run.progress();
            if now - run.sent >= if progress == run.last { AT_LEAST_EVERY } else { EVERY } {
                run.sent = now;
                run.last = progress.clone();
                session.link.post_progress(frame, progress);
            }
            return;
        };
        let cancelled = run.reporter.is_cancelled();
        session.link.post_progress(frame.clone(), pb::Progress { done: true, cancelled, ..run.progress() });
        let mut checks = pb::Checks {
            kind: kind_of(run.checker) as i32,
            cancelled,
            progress_id: run.id,
            document_modified: modified(s, kind_of(run.checker)),
            error: ended.err().unwrap_or_default(),
            ..pb::Checks::default()
        };
        for (_, found) in s.found_markers(run.checker) {
            let node = match found {
                Found::Design(marker) => &marker.node,
                Found::Electrical(marker) => &marker.node,
            };
            match node.severity {
                RPT_SEVERITY_EXCLUSION => checks.exclusions += 1,
                RPT_SEVERITY_ERROR => checks.errors += 1,
                RPT_SEVERITY_WARNING => checks.warnings += 1,
                _ => {}
            }
        }
        if run.checker == Checker::Design {
            let connectivity = s.engine.as_ref().and_then(|engine| engine.design().connectivity());
            checks.unconnected = connectivity.map_or(0, |connectivity| i32::try_from(connectivity.unconnected_count(true)).unwrap_or(i32::MAX));
        }
        session.link.push(pb::Event { r#type: EventType::EtChecksDone as i32, frame, checks: Some(checks), ..pb::Event::default() });
        self.run = None;
    }
}
