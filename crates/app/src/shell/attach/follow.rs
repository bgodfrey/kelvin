use super::bound::Binding;
use super::{Agents, State};

pub(crate) struct Departing {
    entry: (u64, String, f64),
    bound: Option<Binding>,
}

const IDLE_AFTER: f64 = 60.0;

impl Agents {
    pub(crate) fn arrive(&mut self, departing: Departing, now: f64) {
        let session = departing.entry.0;
        self.sessions.push(departing.entry);
        self.bound.extend(departing.bound.map(|binding| (session, Binding { busy: now, followed: true, ..binding })));
    }

    pub(crate) fn note_frame(&mut self, now: f64) {
        self.now = self.now.max(now);
        let working: Vec<u64> = self.sessions.iter().map(|known| known.0).filter(|session| self.works_for(*session)).collect();
        for session in working {
            if let Some(binding) = self.bound.get_mut(&session) {
                binding.busy = self.now;
            }
        }
    }

    fn works_for(&self, session: u64) -> bool {
        self.pending.as_ref().is_some_and(|pending| pending.session == session)
            || self.proposing.as_ref().is_some_and(|proposing| proposing.session == session)
            || self.running.as_ref().is_some_and(|running| running.session == session)
            || self.run_card.as_ref().is_some_and(|card| card.session == session)
            || self.queued.iter().any(|asked| asked.session == session)
    }
}

impl State {
    pub(crate) fn release_session(&mut self, session: u64, now: f64) -> Option<Departing> {
        let between_steps = self.agents.bound.get(&session).is_some_and(|binding| now - binding.busy < IDLE_AFTER);
        if crate::shell::agentbar::serves_run(self, session) || self.agents.works_for(session) || self.runs_plugin_for(session) || between_steps {
            return None;
        }
        let at = self.agents.sessions.iter().position(|known| known.0 == session)?;
        Some(Departing { entry: self.agents.sessions.remove(at), bound: self.agents.bound.remove(&session) })
    }

    pub(crate) fn hand_sessions_to(&mut self, other: &mut State) {
        crate::shell::agentbar::stop(self);
        self.agents_forget_project();
        other.agents.sessions.extend(std::mem::take(&mut self.agents.sessions));
        other.agents.named.extend(std::mem::take(&mut self.agents.named));
        other.agents.bound.extend(std::mem::take(&mut self.agents.bound).into_iter().map(|(session, binding)| (session, Binding { followed: true, ..binding })));
    }
}
