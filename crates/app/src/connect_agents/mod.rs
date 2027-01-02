mod agents;
mod kit;
pub(crate) mod marks;
mod view_agents;
#[cfg(test)]
mod tests;

use kelvin_ax::ax::{Client, Machine, Preview, preview};

use crate::shell::State;
use crate::shell::model::AgentMode;

pub use agents::{Agents, poll};
pub use view_agents::view;

pub const TITLE: &str = "AI and agents";

#[derive(Default)]
pub struct ConnectAgents {
    pub agents: Agents,
    replacing: Option<Client>,
    preview: Option<(Client, Result<Preview, String>)>,
}

impl State {
    pub fn open_connect_agents(&mut self) {
        if self.preferences.is_none() {
            self.open_preferences();
        }
        self.preferences_page(crate::preferences::pages::page_index(TITLE));
    }

    pub fn scan_outside_agents(&mut self) {
        if kelvin_engine::flatpak::running() {
            return;
        }
        if !self.ui.ai || crate::dialogs::session_only() {
            return;
        }
        if self.connect_agents.as_ref().is_some_and(|open| open.agents.busy()) {
            return;
        }
        let mut agents = Agents::of_this_computer();
        agents.keep_only(&[]);
        self.connect_agents = Some(Box::new(ConnectAgents { agents, ..Default::default() }));
    }

    pub(crate) fn set_outside_review(&mut self, mode: AgentMode) {
        if let Some(preferences) = self.preferences.as_mut() {
            preferences.outside_review = mode;
        }
    }

    fn show_change(&mut self, client: Client) {
        let Some(open) = &mut self.connect_agents else { return };
        if open.preview.take().is_some_and(|(shown, _)| client == shown) {
            return;
        }
        let (Some(machine), Some(exe)) = (&open.agents.machine, &open.agents.exe) else { return };
        let change = preview(machine, client, exe, &kelvin_ax::ax::shell::skill()).map_err(|error| error.cause);
        open.preview = Some((client, change));
    }

    fn replace_outside(&mut self, client: Option<Client>) {
        if let Some(open) = &mut self.connect_agents {
            open.replacing = client;
        }
    }
}

pub fn scene(s: &mut State) {
    use crate::shell::keymap::Action;

    s.run(Action::ConnectAgentOutside);
    let home = std::env::temp_dir().join(format!("kelvin-outside-{}", std::process::id()));
    let mut machine = Machine::at(&home);
    machine.os = kelvin_ax::ax::Os::Mac;
    machine.app_data = home.join("Library/Application Support");
    std::fs::create_dir_all(home.join(".claude")).expect("Claude fixture");
    std::fs::create_dir_all(home.join(".cursor")).expect("Cursor fixture");
    std::fs::write(Client::Cursor.config(&machine), r#"{"mcpServers":{"kelvin":{"command":"/usr/local/bin/kelvin-old","args":["mcp"]}}}"#).expect("Cursor entry");
    let mut agents = Agents::of(machine, Some("/Applications/Kelvin.app/Contents/MacOS/kelvin".to_owned()));
    agents.keep_only(&[]);
    s.connect_agents = Some(Box::new(ConnectAgents { agents, replacing: Some(Client::Cursor), preview: None }));
}
