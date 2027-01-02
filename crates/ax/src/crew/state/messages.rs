use super::*;

impl Message {
    pub(super) fn withdrawn(&self) -> bool {
        self.text.is_empty() && self.images.is_empty() && self.from == Party::Person
    }
}

impl Crew {
    pub fn queued(&self, number: u64) -> bool {
        let Some(message) = self.message(number) else { return false };
        let Party::Bot(name) = &message.to else { return false };
        message.from == Party::Person
            && (message.answers.is_none() || self.plan().is_some_and(|plan| plan.approval_message == Some(number)))
            && self.member(name).is_some_and(|m| m.launch.is_some() && !m.phase.ended() && number > m.seen)
    }

    pub(super) fn revise(&mut self, number: u64, text: Option<String>) -> Result<(), Fault> {
        if !self.queued(number) { return Err(Fault::NoLongerQueued); }
        if text.as_ref().is_some_and(|words| words.trim().is_empty()) { return Err(Fault::Empty); }
        if text.as_ref().is_some_and(|words| words.chars().count() > MAX_BRIEF) { return Err(Fault::TooLong(MAX_BRIEF)); }
        if let Some(plan) = self.plan.as_mut().filter(|plan| plan.approval_message == Some(number)) {
            plan.agreed = false;
            plan.approval_message = None;
        }
        let message = &mut self.messages[number as usize - 1];
        message.answers = None;
        if let Some(words) = text {
            message.text = words;
        } else {
            message.text.clear();
            message.images.clear();
            if let Party::Bot(name) = &message.to && let Some(member) = self.members.get_mut(name) {
                member.entries.retain(|(_, entry)| *entry != Entry::Message(number));
            }
        }
        Ok(())
    }

    pub(super) fn said(&mut self, at: u64, mut message: Message) -> Result<(), Fault> {
        let most = if message.from == Party::Person { MAX_BRIEF } else { MAX_TEXT };
        if message.text.chars().count() > most || message.why.chars().count() + message.choices.iter().map(|choice| choice.label.chars().count() + choice.effect.chars().count()).sum::<usize>() > MAX_TEXT || message.about.len() > 64 {
            return Err(Fault::TooLong(most));
        }
        if message.text.is_empty() && (message.from != Party::Person || message.images.is_empty()) {
            return Err(Fault::Empty);
        }
        if let Party::Bot(name) = &message.from {
            self.known(name)?;
            if self.under_stopped(name) {
                return Err(Fault::Stopped(name.clone()));
            }
        }
        if message.ask && message.to == Party::Person && self.full() {
            return Err(Fault::NotAsked);
        }
        if self.repeated(&message).is_some() {
            return Ok(());
        }
        if message.number != self.messages.len() as u64 + 1 {
            return Err(Fault::NoQuestion(message.number));
        }
        message.to = self.addressed(&message);
        let mut original = None;
        if let Some(number) = message.answers {
            let asked = self.message(number).filter(|asked| asked.ask && !self.answered(number)).ok_or(Fault::NoQuestion(number))?;
            let allowed = match (&message.from, &asked.to) {
                (Party::Person | Party::Kelvin, _) => true,
                (from, to) if from == to => true,
                (Party::Bot(from), Party::Bot(to)) => self.above(from, to),
                _ => false,
            };
            if !allowed {
                return Err(Fault::NotYours(format!("m{number}")));
            }
            message.on_behalf = match &asked.to {
                Party::Bot(name) if asked.to != message.from => Some(name.clone()),
                _ => None,
            };
            message.ask = false;
            original = asked.passed;
        } else if let Some(number) = message.passed {
            let asked = self.message(number).filter(|asked| asked.ask && !self.answered(number) && asked.to == message.from).ok_or(Fault::NoQuestion(number))?;
            message.on_behalf = match &asked.from {
                Party::Bot(name) => Some(name.clone()),
                _ => None,
            };
        }
        if message.from == message.to {
            return Err(Fault::NotYours("A message to yourself".to_owned()));
        }
        if let Party::Bot(name) = &message.to {
            let member = self.known(name)?;
            let read = member.read;
            let below_stopped = member.parent.as_deref().is_some_and(|parent| self.under_stopped(parent));
            let continues = member.phase == Phase::Stopped && match &message.from {
                Party::Person => true,
                Party::Bot(from) => self.above(from, name),
                Party::Kelvin => false,
            };
            if below_stopped || member.phase == Phase::Stopped && !continues {
                return Err(Fault::Stopped(name.clone()));
            }
            if matches!(message.from, Party::Bot(_)) && self.unread(name, read).filter(|old| old.from == message.from).count() >= MAX_UNREAD {
                return Err(Fault::Flood(name.clone()));
            }
            if continues {
                self.reopen(at, &name.clone());
            }
        }
        let copy = message.clone();
        self.push(at, message);
        let mut answers = original;
        while let Some(number) = answers {
            let Some(question) = self.message(number).filter(|_| !self.answered(number)) else { break };
            let (to, next) = (question.from.clone(), question.passed);
            if !matches!(&to, Party::Bot(name) if self.under_stopped(name)) {
                self.push(at, Message { to, answers: Some(number), ..copy.clone() });
            }
            answers = next;
        }
        Ok(())
    }
}
