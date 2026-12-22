use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::agents::session_id_ok;
use super::super::model::AgentMode;

const KEPT_TURNS: usize = 50;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Running,
    Answered,
    Stopped,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Turn {
    pub agent: String,
    pub prompt: String,
    pub steps: Vec<String>,
    pub reply: String,
    pub outcome: Outcome,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scripts: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Conversation {
    pub project: String,
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub sessions: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub choices: BTreeMap<String, super::models::Choice>,
    #[serde(default)]
    pub turns: Vec<Turn>,
    #[serde(default)]
    pub mode: AgentMode,
}

fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3))
}

pub fn key_of(project: &Path) -> String {
    let canonical = std::fs::canonicalize(project).unwrap_or_else(|_| project.to_path_buf());
    let stem = project.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
    format!("{stem}-{:016x}", fnv(&canonical.to_string_lossy()))
}

pub fn file_for(store: &Path, project: &Path) -> PathBuf {
    store.join(format!("{}.json", key_of(project)))
}

pub fn carry(store: &Path, from: &Path, to: &Path) -> std::io::Result<()> {
    let old = file_for(store, from);
    if !old.is_file() {
        return Ok(());
    }
    let (mut conversation, problem) = Conversation::load(&old, from);
    if let Some(problem) = problem {
        return Err(std::io::Error::other(problem));
    }
    conversation.project = to.to_string_lossy().into_owned();
    conversation.save(&file_for(store, to))
}

impl Conversation {
    pub fn load(file: &Path, project: &Path) -> (Conversation, Option<String>) {
        let fresh = || Conversation { project: project.to_string_lossy().into_owned(), ..Conversation::default() };
        let Ok(text) = std::fs::read_to_string(file) else { return (fresh(), None) };
        match serde_json::from_str::<Conversation>(&text) {
            Ok(mut conversation) => {
                conversation.sessions.retain(|_, id| session_id_ok(id));
                (conversation, None)
            }
            Err(error) => {
                let kept = file.with_extension("json.unreadable");
                let problem = match std::fs::rename(file, &kept) {
                    Ok(()) => format!("The saved conversation could not be read ({error}); Kelvin kept it as {} and starts a new one.", kept.display()),
                    Err(moved) => format!("The saved conversation {} could not be read ({error}) or kept aside ({moved}); Kelvin starts a new one.", file.display()),
                };
                (fresh(), Some(problem))
            }
        }
    }

    pub fn save(&mut self, file: &Path) -> std::io::Result<()> {
        if self.turns.len() > KEPT_TURNS {
            self.turns.drain(..self.turns.len() - KEPT_TURNS);
        }
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let temporary = file.with_extension(format!("json.{}.tmp", std::process::id()));
        std::fs::write(&temporary, serde_json::to_string_pretty(self).expect("conversations serialize") + "\n")?;
        std::fs::rename(&temporary, file)
    }
}
