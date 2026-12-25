use std::sync::mpsc::TryRecvError;
use std::time::Duration;

use crate::shell::State;
use crate::shell::agentbar::Home;
use crate::shell::agentbar::agents::Like;
use crate::shell::agentbar::run::{Ended, Process, Said};

pub const WAIT_SECONDS: f64 = 180.0;

pub struct Run {
    process: Process,
    pub name: String,
    pub started: f64,
    reply: String,
    final_seen: bool,
    reader_done: bool,
}

pub enum Done {
    Answer(String),
    Failed(String),
}

pub fn offered(s: &mut State, scan: bool) -> Option<String> {
    if !crate::ai_switch::on(s) {
        return None;
    }
    if scan && s.agent_bar.running.is_none() {
        s.agent_bar.scan();
    }
    let free = s.agent_bar.running.is_none();
    s.agent_bar.agent().filter(|agent| free && !agent.configured && agent.like != Like::Droid).map(|agent| agent.name.clone())
}

pub fn start(s: &mut State, prompt: &str) -> Result<Run, String> {
    let agent = s.agent_bar.agent().cloned().ok_or("No agent is set up in the agent bar.")?;
    let home = s.agent_bar.home.get_or_insert_with(Home::of_this_computer);
    let (work, kelvin) = (home.work.join("report"), home.kelvin.clone());
    let launch = agent.launch_text(prompt, &work, kelvin.as_deref(), std::env::vars().collect()).ok_or_else(|| format!("{} cannot draft a report without tools.", agent.name))?;
    let process = Process::start(&launch, &work, s.waker.clone()).map_err(|error| format!("{} did not start: {error}", agent.name))?;
    if let Some(wake) = s.waker.clone() {
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs_f64(WAIT_SECONDS + 1.0));
            wake();
        });
    }
    Ok(Run { process, name: agent.name, started: s.ui.now, reply: String::new(), final_seen: false, reader_done: false })
}

impl Run {
    pub fn poll(&mut self, now: f64) -> Option<Done> {
        loop {
            match self.process.said.try_recv() {
                Ok(Said::Reply(text)) => {
                    self.reply = text;
                    self.final_seen = true;
                }
                Ok(Said::Note(text) | Said::Failed(text)) if !self.final_seen => self.reply = text,
                Ok(_) => {}
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.reader_done = true;
                    break;
                }
            }
        }
        if now - self.started > WAIT_SECONDS {
            self.process.stop();
            return Some(Done::Failed(format!("{} did not answer in {} seconds", self.name, WAIT_SECONDS as u32)));
        }
        match self.process.ended() {
            Ended::Finished { last_error, .. } if self.reader_done => Some(if self.reply.trim().is_empty() {
                Done::Failed(last_error.unwrap_or_else(|| format!("{} stopped without an answer", self.name)))
            } else {
                Done::Answer(std::mem::take(&mut self.reply))
            }),
            _ => None,
        }
    }

    pub fn stop(&mut self) {
        self.process.stop();
    }
}
