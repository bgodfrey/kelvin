use std::collections::BTreeSet;
use std::io;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::{Bot, JSON_LIMIT, Library, Mate, TEXT_LIMIT, check_path, read, require, write};

const KEPT: usize = 30;
const TYPING: u64 = 600;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Standing {
    #[default]
    Used,
    Unused,
    Undone,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Version {
    pub text: String,
    pub at: u64,
    pub by: Option<String>,
    pub because: String,
    pub standing: Standing,
    pub key: String,
    pub before: String,
}

pub struct Taught<'a> {
    pub key: &'a str,
    pub by: &'a str,
    pub instructions: &'a str,
    pub because: &'a str,
    pub began: u64,
    pub at: u64,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    versions: Vec<Version>,
    done: BTreeSet<String>,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

impl Kept {
    fn push(&mut self, version: Version) {
        self.versions.push(version);
        let extra = self.versions.len().saturating_sub(KEPT);
        self.versions.drain(..extra);
    }

    fn keep_first(&mut self, text: &str) {
        if self.versions.is_empty() {
            self.push(Version { text: text.to_owned(), ..Version::default() });
        }
    }
}

impl Library {
    fn kept(&self, id: &str) -> io::Result<Kept> {
        let path = self.path(id, "instructions.json")?;
        if !check_path(&path)? {
            return Ok(Kept::default());
        }
        Ok(serde_json::from_str(&read(&path, TEXT_LIMIT)?)?)
    }

    fn keep(&self, id: &str, kept: &Kept) -> io::Result<()> {
        self.write_private(&self.path(id, "instructions.json")?, &serde_json::to_vec(kept)?, TEXT_LIMIT)
    }

    pub fn versions(&self, id: &str) -> io::Result<Vec<Version>> {
        Ok(self.kept(id)?.versions)
    }

    fn saved(&self, id: &str) -> io::Result<Option<Bot>> {
        Ok(self.find(id)?.or_else(|| Bot::stock().find(|bot| bot.id == id)))
    }

    pub(super) fn note_edit(&self, bot: &Bot) -> io::Result<()> {
        let Some(before) = self.saved(&bot.id)?.filter(|before| before.instructions != bot.instructions) else { return Ok(()) };
        let mut kept = self.kept(&bot.id)?;
        kept.keep_first(&before.instructions);
        let at = now();
        if kept.versions.len() > 1 && kept.versions.last().is_some_and(|last| last.by.is_none() && last.key.is_empty() && at.saturating_sub(last.at) < TYPING) {
            kept.versions.pop();
        }
        kept.push(Version { text: bot.instructions.clone(), at, before: before.instructions, ..Version::default() });
        self.keep(&bot.id, &kept)
    }

    pub fn teach(&self, id: &str, lesson: &Taught) -> io::Result<bool> {
        let mut kept = self.kept(id)?;
        if kept.done.contains(lesson.key) {
            return Ok(false);
        }
        let Some(mut bot) = self.saved(id)? else { return Ok(false) };
        kept.keep_first(&bot.instructions);
        let edited = kept.versions.iter().any(|version| version.by.is_none() && version.at >= lesson.began.max(1));
        let written = kept.versions.iter().any(|version| version.key == lesson.key);
        if !written {
            let standing = if edited { Standing::Unused } else { Standing::Used };
            kept.push(Version { text: lesson.instructions.to_owned(), at: lesson.at, by: Some(lesson.by.to_owned()), because: lesson.because.to_owned(), standing, key: lesson.key.to_owned(), before: bot.instructions.clone() });
            self.keep(id, &kept)?;
        }
        if kept.versions.iter().any(|version| version.key == lesson.key && version.standing == Standing::Used) {
            bot.instructions = lesson.instructions.to_owned();
            bot.validate()?;
            self.write_private(&self.path(id, "bot.json")?, &serde_json::to_vec_pretty(&bot)?, JSON_LIMIT)?;
        }
        kept.done.insert(lesson.key.to_owned());
        self.keep(id, &kept)?;
        Ok(true)
    }

    pub fn mark(&self, id: &str, key: &str, standing: Standing) -> io::Result<()> {
        let mut kept = self.kept(id)?;
        for version in kept.versions.iter_mut().filter(|version| version.key == key) {
            version.standing = standing;
        }
        self.keep(id, &kept)
    }

    fn admitted(&self) -> io::Result<BTreeSet<String>> {
        let path = self.0.join("admitted.json");
        if !check_path(&path)? {
            return Ok(BTreeSet::new());
        }
        Ok(serde_json::from_str(&read(&path, TEXT_LIMIT)?)?)
    }

    pub fn admit(&self, bot: &Bot, team_of: &str) -> io::Result<bool> {
        bot.validate()?;
        let mut admitted = self.admitted()?;
        if admitted.contains(&bot.id) {
            return Ok(false);
        }
        if self.find(&bot.id)?.is_none() {
            self.save(bot)?;
        }
        if let Some(mut maker) = self.saved(team_of)?
            && !maker.team.iter().any(|mate| mate.bot == bot.id)
        {
            require(maker.team.len() < 32, "the maker's team is full")?;
            maker.team.push(Mate { bot: bot.id.clone(), model: None, most: 1 });
            self.save(&maker)?;
        }
        admitted.insert(bot.id.clone());
        let path = self.0.join("admitted.json");
        write(&path, &serde_json::to_vec(&admitted)?, TEXT_LIMIT)?;
        Ok(true)
    }
}
