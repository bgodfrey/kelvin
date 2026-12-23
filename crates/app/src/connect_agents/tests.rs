use kelvin_ax::ax::{Client, Link, Machine};

use super::agents::Progress;
use super::{Agents, ConnectAgents};
use crate::shell::State;

const KELVIN: &str = "/opt/kelvin/kelvin";

fn open() -> State {
    let mut s = State::blank();
    s.connect_agents = Some(Box::new(ConnectAgents::default()));
    s
}

fn agents(s: &State) -> &Agents {
    &s.connect_agents.as_ref().expect("open").agents
}

#[test]
fn a_different_entry_waits_for_replace_and_a_failure_keeps_the_original_file() {
    let mut s = open();
    let machine = Machine::at(&crate::test_ref::scratch("replace-home"));
    let theirs = "{\"mcpServers\":{\"kelvin\":{\"command\":\"/theirs\",\"args\":[\"mcp\"]}}}";
    let broken = "not json";
    for (client, text) in [(Client::Cursor, theirs), (Client::Windsurf, broken)] {
        let config = client.config(&machine);
        std::fs::create_dir_all(config.parent().unwrap()).unwrap();
        std::fs::write(config, text).unwrap();
    }
    s.connect_agents.as_mut().unwrap().agents = Agents::of(machine.clone(), Some(KELVIN.to_owned()));
    s.connect_agent(Client::Cursor, true);
    s.connect_agent(Client::Windsurf, false);
    assert!(agents(&s).rows.iter().any(|row| row.seen.client == Client::Windsurf && matches!(row.progress, Progress::Failed(_))));
    assert_eq!(std::fs::read_to_string(Client::Cursor.config(&machine)).unwrap(), theirs);
    assert_eq!(std::fs::read_to_string(Client::Windsurf.config(&machine)).unwrap(), broken);
    s.replace_outside(Some(Client::Cursor));
    s.connect_agent(Client::Cursor, true);
    assert_eq!(Client::Cursor.entry_link(&machine, KELVIN), Link::Connected);
    assert!(agents(&s).rows.iter().any(|row| row.seen.client == Client::Cursor && row.progress == Progress::Connected));
}
