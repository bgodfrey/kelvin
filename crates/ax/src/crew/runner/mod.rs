mod desk;
pub(super) mod launch;
mod turn;

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;

use super::{Crew, Event, Fault, Journal, Member, Party, Phase};
use crate::access::Level;
use crate::bots::Library;
use crate::programs::agents::{self, Agent};
use crate::programs::accounts;
use crate::talk::Talk;

pub use desk::{Listed, agree, answer, choose, full, leave, list, mention, remove, revise, say, start, stop, answer_with_images, mention_with_images, say_with_images, start_with_images};

const TICK: Duration = Duration::from_millis(100);
const IDLE: Duration = Duration::from_secs(1);
pub const MOST_PROCESSES: usize = 6;
pub const QUIET: Duration = Duration::from_secs(600);

#[derive(Clone)]
pub struct Setup {
    pub agents: Vec<Agent>,
    pub library: PathBuf,
    pub kelvin: PathBuf,
    pub level: Level,
    pub talk: Talk,
    pub env: Vec<(String, String)>,
    pub most: usize,
    pub quiet: Duration,
    pub on_change: Arc<dyn Fn() + Send + Sync>,
}

impl Setup {
    pub fn of_this_computer(config: &Path, kelvin: PathBuf, on_change: Arc<dyn Fn() + Send + Sync>) -> Result<Setup, String> {
        let dirs = agents::search_dirs(std::env::var_os("PATH").as_deref(), std::env::home_dir().as_deref());
        Setup::in_dirs(config, &dirs, kelvin, on_change)
    }

    pub fn in_dirs(config: &Path, dirs: &[PathBuf], kelvin: PathBuf, on_change: Arc<dyn Fn() + Send + Sync>) -> Result<Setup, String> {
        let env: Vec<(String, String)> = std::env::vars_os().filter_map(|(key, value)| Some((key.into_string().ok()?, value.into_string().ok()?))).collect();
        let found = accounts::list(config, dirs).map_err(|error| format!("Could not read the account list. {error}"))?;
        let own = agents::configured(config, dirs, |name| std::env::var(name).ok()).map_err(|error| error.to_string())?;
        let level = agents::level(config).map_err(|error| error.to_string())?;
        let mut agents = agents::listed(found, own);
        for agent in &mut agents { agent.use_search_path(dirs); }
        Ok(Setup { agents, library: config.with_file_name("bots"), kelvin, level, talk: Talk::default(), env, most: MOST_PROCESSES, quiet: QUIET, on_change })
    }

    fn library(&self) -> Library {
        Library::new(self.library.clone())
    }
}

#[derive(Debug)]
pub struct Held(pub PathBuf);

impl std::fmt::Display for Held {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Another Kelvin runs the bots of {}. Use it, or close it first.", self.0.display())
    }
}

enum Command {
    Resume(String),
    Talk(Talk),
    Wake,
    Quit,
}

pub struct Runner {
    send: Sender<Command>,
    thread: Option<JoinHandle<()>>,
}

type Key = (String, String);

pub(super) struct Engine {
    work: PathBuf,
    setup: Setup,
    wake: Sender<Command>,
    journals: BTreeMap<String, Journal>,
    live: BTreeMap<Key, turn::Live>,
    held: BTreeMap<String, usize>,
    died: BTreeSet<Key>,
    waiting_for_lock: BTreeMap<Key, std::time::Instant>,
}

fn lock_file(work: &Path) -> std::io::Result<File> {
    std::fs::create_dir_all(work)?;
    OpenOptions::new().create(true).truncate(false).write(true).open(work.join("runner.lock"))
}

pub fn running(work: &Path) -> bool {
    lock_file(work).is_ok_and(|file| file.try_lock().is_err())
}

pub fn agent_folder() -> PathBuf {
    kelvin_plugins::config_dir().join("agent")
}

pub fn crews(work: &Path) -> PathBuf {
    work.join("crews")
}

pub(super) fn record(journal: &mut Journal, decide: impl FnOnce(&Crew) -> Result<Vec<Event>, Fault>) -> bool {
    journal.write(decide).inspect_err(|error| eprintln!("kelvin crew: {error}")).is_ok()
}

pub(super) fn busy(member: &Member) -> bool {
    matches!(member.phase, Phase::Working | Phase::Waiting)
}

pub fn at_rest(crew: &Crew) -> bool {
    !crew.members().any(|member| busy(member) || launch::wakeable(crew, member))
}

impl Runner {
    pub fn start(work: PathBuf, setup: Setup) -> Result<Runner, Held> {
        let lock = lock_file(&work).and_then(|file| file.try_lock().map(|()| file).map_err(std::io::Error::from)).map_err(|_| Held(work.clone()))?;
        let (send, receive) = channel();
        let mut engine = Engine { work: work.clone(), setup, wake: send.clone(), journals: BTreeMap::new(), live: BTreeMap::new(), held: BTreeMap::new(), died: BTreeSet::new(), waiting_for_lock: BTreeMap::new() };
        engine.scan();
        engine.hold_what_was_busy();
        let thread = std::thread::Builder::new().name("kelvin-crew".into()).spawn(move || {
            let _lock = lock;
            engine.run(&receive);
        });
        Ok(Runner { send, thread: Some(thread.map_err(|_| Held(work))?) })
    }

    pub fn set_talk(&self, talk: Talk) {
        let _ = self.send.send(Command::Talk(talk));
    }

    pub fn wake(&self) {
        let _ = self.send.send(Command::Wake);
    }

    pub fn resume(&self, crew: &str) {
        let _ = self.send.send(Command::Resume(crew.to_owned()));
    }
}

impl Drop for Runner {
    fn drop(&mut self) {
        let _ = self.send.send(Command::Quit);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn from_person(journal: &Journal) -> usize {
    journal.crew().messages().iter().filter(|message| message.from == Party::Person).count()
}

impl Engine {
    fn run(&mut self, receive: &Receiver<Command>) {
        loop {
            self.tick();
            let mut command = match receive.recv_timeout(if self.live.is_empty() { IDLE } else { TICK }) {
                Err(RecvTimeoutError::Disconnected) => return,
                received => received.ok(),
            };
            while let Some(next) = command {
                match next {
                    Command::Resume(crew) => {
                        self.held.remove(&crew);
                    }
                    Command::Talk(talk) => self.setup.talk = talk,
                    Command::Quit => return,
                    Command::Wake => {}
                }
                command = receive.try_recv().ok();
            }
        }
    }

    fn scan(&mut self) -> bool {
        let mut changed = false;
        let found: BTreeSet<String> = std::fs::read_dir(crews(&self.work)).into_iter().flatten().flatten().filter_map(|entry| entry.file_name().into_string().ok()).collect();
        self.journals.retain(|id, _| found.contains(id));
        self.held.retain(|id, _| found.contains(id));
        for id in found {
            match self.journals.get_mut(&id) {
                Some(journal) => changed |= journal.refresh().unwrap_or(false),
                None => {
                    if let Ok(journal) = Journal::open(&crews(&self.work).join(&id)) {
                        self.journals.insert(id, journal);
                        changed = true;
                    }
                }
            }
        }
        changed
    }

    fn hold_what_was_busy(&mut self) {
        for (id, journal) in &self.journals {
            let crew = journal.crew();
            for member in crew.members().filter(|member| busy(member)) {
                if let Some(launch) = &member.launch {
                    turn::end_orphan(launch.pid, launch.born);
                }
            }
            if crew.members().any(|member| busy(member) || launch::wakeable(crew, member)) {
                self.held.insert(id.clone(), from_person(journal));
            }
        }
    }

    fn tick(&mut self) {
        let mut changed = self.scan();
        let journals = &self.journals;
        self.held.retain(|id, before| journals.get(id).is_some_and(|journal| from_person(journal) <= *before));
        changed |= self.drive();
        changed |= self.launch_ready();
        if changed {
            (self.setup.on_change)();
        }
    }
}

#[test]
fn a_locked_project_delays_only_its_own_agent_until_the_previous_server_exits() {
    use crate::access::{Job, Level};
    use crate::crew::Seat;
    use crate::crew::copy;
    use kelvin_engine::kiid::Kiid;
    let work = std::env::temp_dir().join(Kiid::random().to_string());
    let seat = Seat::lead(
        &crate::bots::Bot::stock().next().unwrap(),
        &Default::default(),
        Job::Design,
        Default::default(),
        None,
        vec![],
    );
    let run = Kiid::random().to_string();
    let project = copy::create(&work.join("tasks").join(&run), "probe").unwrap();
    let file = File::create(kelvin_engine::project::lockfile::lock_path(&project)).unwrap();
    file.lock().unwrap();
    let other = start(&work, seat.clone(), "other").unwrap();
    let blocked = start(&work, Seat { run, ..seat }, "resume").unwrap();
    let setup = Setup {
        agents: vec![],
        library: work.join("bots"),
        kelvin: PathBuf::new(),
        level: Level::Design,
        talk: Talk::default(),
        env: vec![],
        most: 2,
        quiet: QUIET,
        on_change: Arc::new(|| {}),
    };
    let mut engine = Engine {
        work: work.clone(),
        setup,
        wake: channel().0,
        journals: BTreeMap::new(),
        live: BTreeMap::new(),
        held: BTreeMap::new(),
        died: BTreeSet::new(),
        waiting_for_lock: BTreeMap::new(),
    };
    engine.tick();
    let phase = |id: &str| {
        Journal::open(&crews(&work).join(id))
            .unwrap()
            .crew()
            .lead()
            .unwrap()
            .phase
            .clone()
    };
    assert_eq!(phase(&other), Phase::Failed(super::Cause::Account));
    assert_eq!(phase(&blocked), Phase::Ready);
    file.unlock().unwrap();
    drop(file);
    engine.tick();
    assert_eq!(phase(&blocked), Phase::Failed(super::Cause::Account));
    drop(engine);
    std::fs::remove_dir_all(work).unwrap();
}
