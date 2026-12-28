use std::path::Path;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};

use kelvin_ax::bots::Model;
use kelvin_ax::programs::accounts::{self, Status};
use kelvin_ax::programs::agents::{self, Agent, Like};
use kelvin_ax::programs::{models, run};
use kelvin_engine::atomic_file;
use serde_json::{Value, json};

use super::{Account, Desk, Offered, Standing, State};

#[derive(Default)]
pub struct Own {
    pub(super) agents: Vec<Agent>,
    heard: Option<Receiver<Heard>>,
    pub(super) checking: bool,
}

enum Heard {
    Standing(String, Status),
    Models(String, Vec<Offered>),
}

fn program_default() -> Vec<Offered> {
    vec![Offered { id: String::new(), name: "Default".into(), efforts: Vec::new() }]
}

fn offered(catalog: &models::Catalog, like: Like) -> Vec<Offered> {
    catalog.names(like).into_iter().map(|(id, name)| Offered { id: id.into(), name: name.into(), efforts: catalog.efforts(like, id).into_iter().map(|(id, _)| id.into()).collect() }).collect()
}

fn known_models(agent: &Agent) -> Vec<Offered> {
    let found = offered(&models::Catalog::read(agent), agent.like);
    if found.is_empty() { program_default() } else { found }
}

fn list(config: &Path, dirs: &[std::path::PathBuf]) -> (Vec<Agent>, Option<String>) {
    let mut problem = None;
    let found = accounts::list(config, dirs).unwrap_or_else(|error| {
        problem = Some(format!("Could not read the account list. {error}"));
        agents::detect(dirs)
    });
    let own = agents::configured(config, dirs, |name| std::env::var(name).ok()).unwrap_or_else(|error| {
        problem = Some(error.to_string());
        Vec::new()
    });
    let (listed, withheld) = agents::offered(agents::listed(found, own));
    (listed, problem.or_else(|| withheld.map(str::to_owned)))
}

pub(super) fn allow(desk: &mut Desk, key: &str) {
    desk.store.layout.allowed.insert(key.to_owned());
    if let Some(feed) = &desk.feed {
        feed.allowed(&desk.store.layout.allowed);
    }
    if let Some(account) = desk.accounts.iter_mut().find(|account| account.key == key) {
        account.allowed = true;
    }
}

pub(super) fn scan(s: &mut State) {
    let Some(home) = s.bots.store.home.clone() else { return };
    let (found, problem) = list(&home.config, &home.dirs);
    if problem.is_some() {
        s.bots.problem = problem;
    }
    let online = !kelvin_engine::offline::network_is_forbidden();
    let (send, receive) = mpsc::channel();
    let before = std::mem::take(&mut s.bots.accounts);
    for agent in &found {
        let key = agent.key();
        let known = before.iter().find(|account| account.key == key);
        let models = known.filter(|_| agent.like == Like::OpenCode).map_or_else(|| known_models(agent), |account| account.models.clone());
        let standing = known.map_or(Standing::Unchecked, |account| account.standing);
        let allowed = agent.like != Like::Acp || s.bots.store.layout.allowed.contains(&key);
        s.bots.accounts.push(Account { key: key.clone(), name: agent.name.clone(), like: Some(agent.like), models, standing, allowed });
        if !online { continue; }
        if !agent.configured && matches!(agent.like, Like::Claude | Like::Codex) {
            ask(s, &send, agent.clone(), move |agent| Heard::Standing(agent.key(), accounts::status(agent)));
        }
        if agent.like == Like::OpenCode && let Some(kelvin) = home.kelvin.clone() {
            let launch = agent.models_launch(&kelvin, std::env::vars().collect());
            let work = home.work.join("models");
            ask(s, &send, agent.clone(), move |agent| {
                let found = run::output(&launch, &work).map(|text| offered(&models::Catalog::listed(&text), Like::OpenCode)).unwrap_or_default();
                Heard::Models(agent.key(), if found.is_empty() { program_default() } else { found })
            });
        }
    }
    s.bots.found.agents = found;
    s.bots.found.checking = online;
    s.bots.found.heard = online.then_some(receive);
}

fn ask(s: &State, send: &Sender<Heard>, agent: Agent, work: impl FnOnce(&Agent) -> Heard + Send + 'static) {
    let send = send.clone();
    let wake = s.waker.clone();
    kelvin_engine::threads::run_on_thread_or_here("kelvin-desk-accounts", move || {
        if send.send(work(&agent)).is_ok() && let Some(wake) = wake {
            wake();
        }
    });
}

pub(super) fn poll(desk: &mut Desk) -> bool {
    let Some(receive) = &desk.found.heard else { return false };
    let mut changed = false;
    loop {
        match receive.try_recv() {
            Ok(Heard::Standing(key, status)) => {
                if let Some(account) = desk.accounts.iter_mut().find(|account| account.key == key) {
                    account.standing = match status {
                        Status::SignedIn => Standing::Ready,
                        Status::SignedOut => Standing::SignedOut,
                        Status::Unknown | Status::Unsupported => Standing::Unchecked,
                    };
                    changed = true;
                }
            }
            Ok(Heard::Models(key, models)) => {
                if let Some(account) = desk.accounts.iter_mut().find(|account| account.key == key) {
                    account.models = models;
                    changed = true;
                }
            }
            Err(TryRecvError::Empty) => break,
            Err(TryRecvError::Disconnected) => {
                desk.found.heard = None;
                desk.found.checking = false;
                changed = true;
                break;
            }
        }
    }
    changed
}

pub(super) fn default_model(desk: &Desk) -> Model {
    let usable = desk.accounts.iter().find(|account| account.allowed && matches!(account.standing, Standing::Ready | Standing::Unchecked));
    let Some(account) = usable else { return Model::default() };
    let model = account.models.first();
    let effort = model.and_then(|model| model.efforts.iter().find(|effort| *effort == "medium").or_else(|| model.efforts.first())).cloned().unwrap_or_default();
    Model { account: account.key.clone(), model: model.map(|model| model.id.clone()).unwrap_or_default(), effort }
}

pub(super) fn add_other(desk: &Desk, name: &str, command: &str) -> Result<(), String> {
    let home = desk.store.home.as_ref().ok_or("Kelvin has no folder for accounts here.")?;
    let mut words = command.split_whitespace();
    let program = words.next().ok_or("Write the command that starts the program.")?;
    if agents::find_program(program, &home.dirs).is_none() {
        return Err(format!("{program} is not on this computer."));
    }
    let args: Vec<&str> = words.collect();
    let file = &home.config;
    let mut config: Value = match std::fs::read(file) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|error| format!("Could not read {}. {error}", file.display()))?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => json!({}),
        Err(error) => return Err(format!("Could not read {}. {error}", file.display())),
    };
    let listed = config.as_object_mut().ok_or("The agents file is not a list of agents.")?
        .entry("agents").or_insert_with(|| json!([])).as_array_mut().ok_or("The agents file is not a list of agents.")?;
    if listed.iter().any(|agent| agent["name"] == name) || desk.accounts.iter().any(|account| account.name == name) {
        return Err("Choose a different name for this account.".into());
    }
    listed.push(json!({ "name": name, "like": "acp", "program": program, "args": args }));
    let written = file.parent().map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| atomic_file::replace_entry(file, serde_json::to_string_pretty(&config)?.as_bytes()));
    written.map_err(|error| format!("Could not add the account. {error}"))
}
