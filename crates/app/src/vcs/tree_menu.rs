// Port of KiCad 10.0.8 kicad/project_tree_pane.cpp: the Version Control menu of a project tree entry and its handlers.

use std::path::Path;

use serde_json::json;

use super::{Info, Mark, Section};
use crate::shell::State;

#[derive(Clone, Debug, PartialEq)]
pub struct MenuRow {
    pub label: String,
    pub help: &'static str,
    pub enabled: bool,
    pub action: MenuAction,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MenuAction {
    Initialize,
    Remote,
    CommitProject,
    Amend,
    Push,
    Pull,
    CommitFile(String),
    SwitchTo(String),
    SwitchOther,
    ToggleIntegration,
}

pub fn tree_entry(s: &State, path: &Path) -> (Option<Mark>, Vec<MenuRow>) {
    let none = Info::default();
    let info = s.vcs.info.as_ref().unwrap_or(&none);
    if info.git_off {
        return (None, Vec::new());
    }
    let key = path.to_string_lossy().replace('\\', "/");
    let has_repo = info.repository;
    let can_commit = !info.changes.is_empty();
    let can_fetch = has_repo && info.has_remote;
    let (push, pull) = if info.upstream.is_empty() || info.branch.is_empty() {
        ("Push".to_owned(), "Pull".to_owned())
    } else {
        (format!("Push {} to {}", info.branch, info.upstream), format!("Pull from {}", info.upstream))
    };
    let row = |label: &str, help: &'static str, enabled: bool, action: MenuAction| MenuRow { label: label.to_owned(), help, enabled, action };
    let mut rows = vec![
        row("Add Project to Version Control...", "Initialize a new repository", !has_repo, MenuAction::Initialize),
        row("Configure Default Remote...", "Set or change the default remote URL and credentials", has_repo, MenuAction::Remote),
        row("Commit Project...", "Commit changes to the local repository", can_commit, MenuAction::CommitProject),
        row("Amend Last Commit...", "Rewrite the most recent commit on the current branch", has_repo && info.has_head, MenuAction::Amend),
        row(&push, "Push committed local changes to remote repository", can_fetch && info.has_local_commits, MenuAction::Push),
        row(&pull, "Pull changes from remote repository into local", can_fetch, MenuAction::Pull),
        row("Commit File...", "Commit changes to the local repository", can_commit, MenuAction::CommitFile(key.clone())),
    ];
    rows.extend(info.branches.iter().skip(1).take(5).map(|branch| row(branch, "Switch to a different branch", has_repo, MenuAction::SwitchTo(branch.clone()))));
    rows.push(row("Other...", "Switch to a different branch", has_repo, MenuAction::SwitchOther));
    let (toggle, help) = if info.integration_disabled {
        ("Enable Git Integration", "Re-enable Git integration for this project")
    } else {
        ("Disable Git Integration", "Disable Git integration for this project")
    };
    rows.push(row(toggle, help, has_repo || info.integration_disabled, MenuAction::ToggleIntegration));
    (info.marks.get(&key).copied(), rows)
}

pub fn run_menu(s: &mut State, action: MenuAction) {
    match action {
        MenuAction::Initialize => s.vcs_run("vcs.init", json!({}), "Adding the project to version control"),
        MenuAction::Remote => open_on(s, Section::Remote),
        MenuAction::CommitProject => open_on(s, Section::Changes),
        MenuAction::Amend => {
            open_on(s, Section::Changes);
            s.vcs_set_amend(true);
        }
        MenuAction::Push => s.vcs_run("vcs.push", json!({}), "Pushing"),
        MenuAction::Pull => s.vcs_run("vcs.pull", json!({}), "Pulling"),
        MenuAction::CommitFile(path) => {
            open_on(s, Section::Changes);
            let paths = s.vcs.info.iter().flat_map(|info| &info.changes).map(|change| change.path.clone());
            s.vcs.toggled = paths.map(|p| (p.clone(), p == path)).collect();
        }
        MenuAction::SwitchTo(branch) => s.vcs_switch(branch),
        MenuAction::SwitchOther => open_on(s, Section::Branches),
        MenuAction::ToggleIntegration => s.vcs_toggle_integration(),
    }
}

fn open_on(s: &mut State, section: Section) {
    s.vcs_open_section(section);
    s.vcs_refresh();
}
