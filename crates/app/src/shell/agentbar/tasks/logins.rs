use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver};

use rune::{El, TextEdit, Tx, col, edit_access, row, spacer, text, text_input};

use kelvin_ax::programs::accounts::{self, Status};
use kelvin_ax::programs::agents::{Agent, Like};
use super::super::view::mark_icon;
use super::{Pane, State, editing, show, shown, work};
use crate::shell::chrome::{Cut, Weight, button, button_if, scrolled};
use crate::theme::{radius, step, text as ty};

#[derive(Default)]
pub(super) struct Accounts {
    receive: Option<Receiver<(String, Status)>>,
    status: HashMap<String, Status>,
    adding: Option<Like>,
    name: TextEdit,
    copied: Option<String>,
    problem: Option<String>,
}

pub(in crate::shell::agentbar) fn open(s: &mut State) {
    if !shown(s) {
        return crate::shell::bots::open_accounts(s);
    }
    show(s, Pane::Accounts);
    refresh(s);
}

fn refresh(s: &mut State) {
    if !kelvin_engine::offline::network_is_forbidden() { s.agent_bar.scan(); }
    let agents = s.agent_bar.agents.clone();
    let panel = Accounts { problem: s.agent_bar.problem.clone(), ..Accounts::default() };
    editing(s).accounts = panel;
    if kelvin_engine::offline::network_is_forbidden() { return; }
    let (send, receive) = mpsc::channel();
    editing(s).accounts.receive = Some(receive);
    for agent in agents {
        let out = send.clone();
        let wake = s.waker.clone();
        kelvin_engine::threads::run_on_thread_or_here("kelvin-account-status", move || {
            let status = accounts::status(&agent);
            if out.send((agent.key(), status)).is_ok() && let Some(wake) = wake { wake(); }
        });
    }
}

pub(in crate::shell::agentbar) fn poll(s: &mut State) -> bool {
    let Some(workspace) = s.agent_bar.workspace.as_mut() else { return false };
    let panel = &mut workspace.accounts;
    let Some(receiver) = panel.receive.as_ref() else { return false };
    let mut changed = false;
    loop {
        match receiver.try_recv() {
            Ok((key, status)) => {
                panel.status.insert(key, status);
                changed = true;
            }
            Err(mpsc::TryRecvError::Empty) => break,
            Err(mpsc::TryRecvError::Disconnected) => {
                panel.receive = None;
                break;
            }
        }
    }
    changed
}

fn add(s: &mut State) {
    let panel = &work(s).accounts;
    let (Some(home), Some(like)) = (&s.agent_bar.home, panel.adding) else { return };
    match accounts::add(&home.config, &home.dirs, like, panel.name.text.trim()) {
        Ok(_) => refresh(s),
        Err(error) => {
            let problem = match error.kind() {
                std::io::ErrorKind::AlreadyExists => "Choose a different name for this account.".to_owned(),
                std::io::ErrorKind::InvalidInput => "Use letters, numbers, spaces, hyphens or underscores.".to_owned(),
                _ => format!("Could not add the account. {error}"),
            };
            editing(s).accounts.problem = Some(problem);
        }
    }
}

fn sign_in(s: &mut State, tx: &mut Tx, index: usize) {
    let Some(agent) = s.agent_bar.agents.get(index) else { return };
    if let Some(command) = accounts::sign_in(agent) {
        tx.copy(command);
        let name = agent.name.clone();
        editing(s).accounts.copied = Some(name);
    }
}

fn account(s: &State, index: usize, agent: &Agent) -> El {
    let c = &s.theme.c;
    let kit = &s.theme.kit;
    let panel = &work(s).accounts;
    let state = panel.status.get(&agent.key());
    let status = match state {
        _ if agent.configured => "Configured in agents.json",
        Some(Status::SignedIn) => "Signed in",
        Some(Status::SignedOut) => "Sign in to continue",
        Some(Status::Unsupported) => "Sign-in is managed by the provider",
        Some(Status::Unknown) => "Sign-in status unavailable",
        None if panel.receive.is_some() => "Checking…",
        None => "Status not checked",
    };
    let selected = s.agent_bar.chosen == index;
    let pick = button_if(kit, format!("profile-pick-{index}"), if selected { "Selected" } else { "Use in chat" }, Weight::Secondary, !selected && !s.agent_bar.busy() && state != Some(&Status::SignedOut))
        .on_press(move |s: &mut State| {
            super::super::choose(s, index);
            show(s, Pane::Conversation);
        });
    let command = (!agent.configured).then(|| button(kit, format!("profile-login-{index}"), "Copy sign-in command", Weight::Secondary)
        .on_press_tx(move |s, tx| sign_in(s, tx, index)));
    row().key(format!("account-{index}")).items_center().flex_wrap().gap(step::S3).py(step::S3)
        .border_sides([0.0, 0.0, 0.5, 0.0], c.rule)
        .child(mark_icon(c, Some(agent.like), 20.0))
        .child(col().min_w(140.0).grow(1.0).gap(step::S1)
            .child(Cut::Tail.text(&agent.name).font(ty::BODY_MEDIUM).color(c.ink).max_lines(1))
            .child(text(status).font(ty::LABEL).color(c.ink).wrap()))
        .children(command).child(pick)
}

fn connect(s: &State) -> El {
    let c = &s.theme.c;
    let kit = &s.theme.kit;
    let panel = &work(s).accounts;
    let choices = [Like::Claude, Like::Codex, Like::OpenCode].into_iter().filter(|like| s.agent_bar.agents.iter().any(|agent| agent.like == *like));
    let forms = row().gap(step::S2).flex_wrap().children(choices.map(|like| {
        button(kit, format!("profile-new-{}", like.program()), &format!("Add {}", like.shown()), Weight::of(panel.adding == Some(like)))
            .on_press_tx(move |s: &mut State, tx| {
                editing(s).accounts.adding = Some(like);
                tx.focus("profile-name", false);
            })
    }));
    let field = text_input(&panel.name, ty::BODY).key("profile-name").label("Account name").color(c.ink)
        .caret(c.ink, c.accent_wash).placeholder("Work or Personal", c.ink_muted).min_w(0.0).grow(1.0)
        .on_edit(edit_access(|s: &mut State| &mut editing(s).accounts.name));
    col().gap(step::S3).child(forms)
        .children(panel.adding.map(|_| row().gap(step::S2).items_center()
            .child(row().min_w(0.0).grow(1.0).padding(step::S2H).border(1.0, c.edge).radius(radius::CONTROL).child(field))
            .child(button_if(kit, "profile-create", "Add account", Weight::Primary, !panel.name.text.trim().is_empty()).on_press(add))))
}

pub(super) fn view(s: &State) -> El {
    let c = &s.theme.c;
    let kit = &s.theme.kit;
    let panel = &work(s).accounts;
    let none = s.agent_bar.agents.is_empty();
    let start = if none {
        "Choose an agent to install. Kelvin keeps your draft here."
    } else {
        "Sign in through the provider’s app. Each account has its own sign-in and model list."
    };
    let headline = row().items_center().gap(step::S2).flex_wrap()
        .child(text(if none { "Connect an agent" } else { "Your accounts" }).font(ty::HEADING).color(c.ink))
        .child(spacer())
        .child(button(kit, "accounts-refresh", "Check again", Weight::Secondary).on_press(refresh));
    let list = col().w_full().max_w(690.0).padding(step::S6).gap(step::S4).min_w(0.0)
        .child(headline)
        .child(text(start).font(ty::BODY).color(c.ink_muted).wrap())
        .children(panel.copied.as_ref().map(|name| text(format!("Command copied for {name}. Paste it in a terminal, finish signing in, then check again.")).font(ty::BODY).color(c.ink).wrap_anywhere()))
        .children(panel.problem.as_ref().map(|problem| text(problem).font(ty::BODY).color(c.warning).wrap_anywhere()))
        .child(col().min_w(0.0).children(s.agent_bar.agents.iter().enumerate().map(|(i, agent)| account(s, i, agent))))
        .child(connect(s))
        .child(crate::shell::bots::install_choices(s));
    scrolled(col().key("bot-account-list").min_h(0.0).grow(1.0).items_center()).child(list)
}
