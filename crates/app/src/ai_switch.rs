use kelvin_ax::ax::{Client, Link, Machine, disconnect};
use kelvin_ax::talk::Talk;

#[cfg(test)]
use crate::ledger;
use crate::shell::State;
use crate::shell::agentbar;
use crate::shell::End;
use crate::shell::confirm::{self, Dialog, Reply};
use crate::shell::feedback::Kind;
use crate::shell::keymap::Action;

pub fn on(s: &State) -> bool {
    s.ui.ai && s.tour.is_none()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    Agents,
    Editor,
    Off,
}

impl Use {
    pub const ALL: [Use; 3] = [Use::Agents, Use::Editor, Use::Off];

    pub fn of(ai: bool, agent_mode: bool) -> Use {
        match (ai, agent_mode) {
            (false, _) => Use::Off,
            (true, true) => Use::Agents,
            (true, false) => Use::Editor,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Use::Agents => "Agent mode",
            Use::Editor => "Only in the editor",
            Use::Off => "No AI",
        }
    }

    pub fn words(self) -> &'static str {
        match self {
            Use::Agents => "Bots plan, draw, lay out and check boards with you. Kelvin opens with them.",
            Use::Editor => "A chat beside your board. You ask, it proposes edits.",
            Use::Off => "No agent bar, no agent commands, no MCP. You can turn it on later in Preferences.",
        }
    }
}

pub fn agent_mode(s: &State) -> bool {
    on(s) && s.ui.agent_mode
}

fn save(enabled: Option<bool>, mode: Option<(bool, Talk)>) -> Result<(), String> {
    if crate::dialogs::session_only() {
        return Ok(());
    }
    let dir = kelvin_engine::project::user_settings_dir().ok_or("The settings folder is missing.")?;
    let flag = |on| serde_json::json!(if on { "on" } else { "off" });
    crate::ledger::update(&dir, |settings| {
        if let Some(on) = enabled {
            settings["ai"] = flag(on);
        }
        if let Some((agent_mode, talk)) = mode {
            settings["agent_mode"] = flag(agent_mode);
            settings["talk"] = serde_json::json!(talk);
        }
    })
}

pub(crate) fn save_mode(enabled: Option<bool>, agent_mode: bool, talk: Talk) -> Result<(), String> {
    save(enabled, Some((agent_mode, talk)))
}

pub fn keep(s: &mut State, agent_mode: bool, talk: Talk) {
    if let Err(error) = save_mode(None, agent_mode, talk) {
        s.say(Kind::SaveFailed, "AI setting was not saved", error);
        return;
    }
    s.ui.agent_mode = agent_mode;
    s.ui.talk = talk;
}

pub fn choose(s: &mut State, wanted: Use) {
    if wanted != Use::Off {
        keep(s, wanted == Use::Agents, s.ui.talk);
    }
    set(s, wanted != Use::Off);
}

pub fn visible(s: &State, action: Action) -> bool {
    match action {
        Action::AgentBar if s.tour_agent_intro() => true,
        Action::AcceptProposal | Action::RejectProposal if s.reviewing_sample() => true,
        Action::TurnAiOn => !on(s) && s.tour.is_none(),
        Action::AgentWorkspace => agent_mode(s),
        Action::TurnAiOff | Action::AgentBar | Action::AgentMode | Action::StopAgent | Action::FollowAgent | Action::ConnectAgentOutside | Action::AcceptProposal | Action::RejectProposal => on(s),
        _ => true,
    }
}

fn stop(s: &mut State) {
    s.ui.ai = false;
    s.agents_forget_project();
    s.agents = Box::default();
    s.doc.agent = Default::default();
    s.agent_bar = Default::default();
    s.receipt.offer = None;
    s.connect_agents = None;
    s.ui.toasts.retain(|toast| !toast.action.is_some_and(|(_, action)| action == Action::AgentBar));
}

pub fn apply(s: &mut State, enabled: bool) -> bool {
    if let Err(error) = save(Some(enabled), None) {
        s.say(Kind::SaveFailed, "AI setting was not saved", error);
        return false;
    }
    apply_saved(s, enabled);
    true
}

pub(crate) fn apply_saved(s: &mut State, enabled: bool) {
    if enabled {
        s.ui.ai = true;
        s.start_agent_listener();
    } else {
        s.retire_agents(|_| true, End::AiOff);
        if let Some(token) = &s.agents.token {
            s.retiring_listener = Some(token.lifetime());
        }
        stop(s);
        for tab in s.workspace.parked_mut() {
            stop(tab);
        }
    }
}

pub fn set(s: &mut State, enabled: bool) {
    if enabled == on(s) || !apply(s, enabled) {
        return;
    }
    if enabled {
        s.open_connect_agents();
    } else if !crate::dialogs::session_only() && let (Some(machine), Some(exe)) = (Machine::here(), agentbar::Home::of_this_computer().kelvin) {
        confirm_removal(s, machine, kelvin_engine::update::stable_cli(&exe).to_string_lossy().into_owned());
    }
}

fn confirm_removal(s: &mut State, machine: Machine, exe: String) {
    let clients: Vec<Client> = Client::ALL.into_iter().filter(|client| client.entry_link(&machine, &exe) == Link::Connected).collect();
    if clients.is_empty() {
        return;
    }
    let files = clients.iter().map(|client| machine.shown(&client.config(&machine))).collect::<Vec<_>>().join("\n");
    let dialog = Dialog::new("Remove Kelvin from your agents too?", &files, move |s, answer| {
        if answer.reply != Reply::Yes {
            return;
        }
        for client in clients {
            if let Err(error) = disconnect(&machine, client, &exe) {
                s.say(Kind::SaveFailed, format!("{} still has its entry", client.name()), error.cause);
            }
        }
    }).buttons(&[(Reply::No, "Keep them"), (Reply::Yes, "Remove")], Some(Reply::No)).destructive(Reply::Yes);
    confirm::show(s, dialog);
}

pub fn off_scene(s: &mut State) {
    stop(s);
    s.ui.palette_open = true;
    s.ui.query = rune::TextEdit::new("agent");
}

pub fn preferences_scene(s: &mut State) {
    stop(s);
    s.open_connect_agents();
}

fn fixture(home: &std::path::Path) -> Machine {
    let machine = Machine::at(home);
    let path = Client::Cursor.config(&machine);
    std::fs::create_dir_all(path.parent().unwrap()).expect("agent fixture");
    std::fs::write(path, r#"{"mcpServers":{"kelvin":{"command":"kelvin","args":["mcp"]},"other":{"command":"another"}}}"#).expect("Cursor entry");
    machine
}

pub fn confirm_scene(s: &mut State) {
    stop(s);
    let home = std::env::temp_dir().join(format!("kelvin-confirm-{}", std::process::id()));
    confirm_removal(s, fixture(&home), "kelvin".into());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::palette::{self, Target};

    #[test]
    fn with_ai_off_no_agent_command_is_listed_and_no_listener_starts() {
        let folder = crate::test_ref::scratch("ai-off");
        std::fs::write(folder.join("kelvin.json"), r#"{"onboarding":{"ai":"off"}}"#).unwrap();
        let mut s = State::blank();
        s.ui.ai = ledger::read_in(&folder).ai.unwrap_or(true);
        s.listen_for_agents(0, Some(&folder), std::sync::Arc::new(|| {}));
        let commands = palette::listed(&s);
        for agent in [Action::AgentBar, Action::StopAgent, Action::ConnectAgentOutside, Action::AcceptProposal, Action::RejectProposal, Action::TurnAiOff] {
            assert!(!commands.contains(&Target::Command(agent)), "{agent:?} was listed");
        }
        assert!(commands.contains(&Target::Command(Action::TurnAiOn)));
        for word in ["agent", "ai"] {
            s.ui.query = rune::TextEdit::new(word);
            assert_eq!(palette::hits(&s).into_iter().map(|hit| hit.target).collect::<Vec<_>>(), [Target::Command(Action::TurnAiOn)]);
        }
        s.run(Action::AgentBar);
        assert!(!s.agent_bar.open);
        assert!(s.agents.port.is_none() && s.agents.token.is_none());
        s.ui.ai = true;
        s.listen_for_agents(0, Some(&folder), std::sync::Arc::new(|| {}));
        let port = s.agents.port.expect("the same setup listens with AI on");
        let token = kelvin_ax::attach::token_file(&folder, port);
        assert!(token.exists());
        apply(&mut s, false);
        assert!(!token.exists());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while let Err(error) = std::net::TcpListener::bind(("127.0.0.1", port)) {
            assert!(std::time::Instant::now() < deadline, "listener did not release its port: {error}");
            std::thread::yield_now();
        }
    }

    #[test]
    fn turning_ai_off_and_keeping_entries_changes_no_file_of_another_program() {
        let mut s = State::blank();
        let machine = fixture(&crate::test_ref::scratch("ai-keep"));
        let config = Client::Cursor.config(&machine);
        let before = std::fs::read(&config).unwrap();
        apply(&mut s, false);
        confirm_removal(&mut s, machine.clone(), "kelvin".into());
        confirm::answer(&mut s, Reply::No);
        assert_eq!(std::fs::read(&config).unwrap(), before);
        assert!(!config.with_extension("json.bak").exists());
        confirm_removal(&mut s, machine.clone(), "kelvin".into());
        confirm::answer(&mut s, Reply::Yes);
        assert_eq!(Client::Cursor.entry_link(&machine, "kelvin"), Link::Absent);
        assert_eq!(std::fs::read(config.with_extension("json.bak")).unwrap(), before);
    }
}
