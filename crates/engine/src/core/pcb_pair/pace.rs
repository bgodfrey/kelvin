use std::time::Instant;

use super::super::job::Job;

pub(super) const POLLED: usize = 4_096;

pub(super) struct Pace<'a> {
    job: &'a Job,
    until: Option<Instant>,
}

impl<'a> Pace<'a> {
    pub(super) fn new(job: &'a Job, share: u32) -> Pace<'a> {
        Pace { job, until: job.search_time_left().map(|left| Instant::now() + left / share) }
    }

    pub(super) fn is_over(&self) -> bool {
        self.job.cancelled() || self.until.is_some_and(|until| Instant::now() >= until)
    }
}
