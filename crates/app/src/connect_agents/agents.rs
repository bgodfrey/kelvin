use std::sync::mpsc::{Receiver, TryRecvError, channel};

use kelvin_ax::ax::{Client, Link, Machine, Seen, connect, survey};

use crate::shell::State;
use crate::shell::agentbar;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Progress {
    Waiting,
    Connecting,
    Connected,
    Failed(String),
}

pub struct Row {
    pub seen: Seen,
    pub ticked: bool,
    pub progress: Progress,
    pub config: String,
    pub skill: Option<String>,
}

#[derive(Default)]
pub struct Agents {
    pub machine: Option<Machine>,
    pub exe: Option<String>,
    pub rows: Vec<Row>,
    running: Option<Receiver<(Client, Result<(), String>)>>,
}

impl Agents {
    pub fn of(machine: Machine, exe: Option<String>) -> Agents {
        let skill = kelvin_ax::ax::shell::skill();
        let rows: Vec<Row> = survey(&machine, exe.as_deref().unwrap_or("kelvin"), &skill)
            .into_iter()
            .map(|seen| Row {
                ticked: seen.found && seen.link == Link::Absent && exe.is_some(),
                progress: if seen.link == Link::Connected { Progress::Connected } else { Progress::Waiting },
                config: seen.writes.first().map(|path| machine.shown(path)).unwrap_or_default(),
                skill: seen.writes.get(1).map(|path| machine.shown(path)),
                seen,
            })
            .collect();
        Agents { machine: Some(machine), exe, rows, running: None }
    }

    pub fn of_this_computer() -> Agents {
        let exe = agentbar::Home::of_this_computer().kelvin.map(|path| kelvin_engine::update::stable_cli(&path).to_string_lossy().into_owned());
        Machine::here().map_or_else(Agents::default, |machine| Agents::of(machine, exe))
    }

    pub fn to_connect(&self) -> Option<(Machine, String, Vec<(Client, String)>)> {
        let clients: Vec<(Client, String)> = self.rows.iter().filter(|row| row.ticked && row.progress == Progress::Waiting).map(|row| (row.seen.client, row.config.clone())).collect();
        (!clients.is_empty()).then(|| Some((self.machine.clone()?, self.exe.clone()?, clients))).flatten()
    }

    pub fn keep_only(&mut self, clients: &[Client]) {
        for row in &mut self.rows {
            row.ticked = clients.contains(&row.seen.client);
        }
    }

    pub fn found(&self) -> impl Iterator<Item = &Row> {
        self.rows.iter().filter(|row| row.seen.found)
    }

    pub fn busy(&self) -> bool {
        self.running.is_some()
    }

    fn row(&mut self, client: Client) -> Option<&mut Row> {
        self.rows.iter_mut().find(|row| row.seen.client == client)
    }

    fn settle(&mut self, client: Client, result: Result<(), String>) {
        if let Some(row) = self.row(client) {
            row.ticked = false;
            row.progress = match result {
                Ok(()) => Progress::Connected,
                Err(cause) => Progress::Failed(cause),
            };
        }
    }

}

fn run(machine: &Machine, client: Client, exe: &str, replace: bool) -> Result<(), String> {
    connect(machine, client, exe, &kelvin_ax::ax::shell::skill(), replace).map(|_| ()).map_err(|error| error.cause)
}

impl State {
    pub fn connect_agent(&mut self, client: Client, replace: bool) {
        if !self.ui.ai {
            return;
        }
        let Some(open) = self.connect_agents.as_mut() else { return };
        let agents = &mut open.agents;
        let (Some(machine), Some(exe)) = (agents.machine.clone(), agents.exe.clone()) else { return };
        if agents.busy() || (replace && open.replacing != Some(client)) {
            return;
        }
        let Some(row) = agents.row(client) else { return };
        if !row.seen.found || row.progress == Progress::Connected {
            return;
        }
        if replace && client.see(&machine, &exe, &kelvin_ax::ax::shell::skill()).link != row.seen.link {
            row.progress = Progress::Failed("The entry changed. Choose Look again to refresh the list.".into());
            return;
        }
        open.replacing = None;
        open.preview = None;
        row.progress = Progress::Connecting;
        if let Some(waker) = self.waker.clone() {
            let (send, receive) = channel();
            let work = move || {
                let _ = send.send((client, run(&machine, client, &exe, replace)));
                drop(send);
                waker();
            };
            if rune::task::spawn("kelvin-connect-agents", work).is_ok() {
                agents.running = Some(receive);
            } else {
                agents.settle(client, Err("No thread was free. Try again.".into()));
            }
        } else {
            agents.settle(client, run(&machine, client, &exe, replace));
        }
    }
}

pub fn poll(s: &mut State) -> bool {
    let Some(open) = s.connect_agents.as_mut() else { return false };
    let agents = &mut open.agents;
    let Some(running) = &agents.running else { return false };
    match running.try_recv() {
        Ok((client, result)) => agents.settle(client, result),
        Err(TryRecvError::Empty) => return false,
        Err(TryRecvError::Disconnected) => {
            if let Some(row) = agents.rows.iter_mut().find(|row| row.progress == Progress::Connecting) {
                row.progress = Progress::Failed("Connection stopped. Look again to check the file.".into());
            }
        }
    }
    agents.running = None;
    true
}
