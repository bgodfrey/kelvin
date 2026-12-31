use std::fs;
use std::io::{self, ErrorKind, Read};
use std::path::{Component, Path, PathBuf};

use kelvin_engine::{atomic_file, kiid::Kiid};
use serde::{Deserialize, Serialize};

use crate::access::Job;

mod learn;

pub use learn::{Standing, Taught, Version};

const JSON_LIMIT: usize = 512 * 1024;
const TEXT_LIMIT: usize = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Schedule {
    Manual,
    Weekly,
    AfterCommit,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Model {
    pub account: String,
    pub model: String,
    pub effort: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mate {
    pub bot: String,
    #[serde(default)]
    pub model: Option<Model>,
    pub most: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Face {
    pub outline: u8,
    pub mark: u8,
    pub color: u8,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bot {
    pub id: String,
    pub name: String,
    pub instructions: String,
    pub requested: Job,
    pub grant: Option<Job>,
    pub account: Option<String>,
    pub model: String,
    pub effort: String,
    pub schedule: Schedule,
    #[serde(default)]
    pub project: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub team: Vec<Mate>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub helpers: Vec<Model>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub face: Option<Face>,
    pub crew_trigger: String,
    #[serde(default)]
    pub full: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub makes: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub made_by: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Shared {
    version: u32,
    name: String,
    instructions: String,
    requested: Job,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    face: Option<Face>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Runs {
    #[serde(default)]
    project: Option<PathBuf>,
    #[serde(default)]
    account: Option<String>,
    weekly: Option<u64>,
    commit: Option<String>,
}

pub const STOCK: [(&str, &str, &str, Job, &str); 7] = [
    ("projects", "Chief", "Plan, build and look after everything", Job::Whole, "You run the person's projects. Turn an idea into a short plan and agree on what matters before you build. Do small things yourself. Give a part of the work to the bot that fits it, with what it needs and how you will check it. When a project will go on, make it a bot of its own with that project's team, so the person can also talk to it directly. For a new assembly, call crew.product with boards and links. Agree on the pin map first. Give each helper start.board by id. Take their work, then ask Reviewer to accept the final assembly. Tell the person what is ready, what you decided and what you need, in that order."),
    ("schematic", "Schematic", "Draw and connect the circuit", Job::Schematic, "Trace each requested function from its supply through the numbered pins to its return. Compare each symbol with the source pin table before connecting it. Check polarity, power pins, decoupling and intentional no-connects. Run the electrical checks after an edit. Hand over the affected pins and nets, what passed, and every connection still unresolved."),
    ("parts", "Parts", "Find parts, prices and stock", Job::Parts, "Match the exact manufacturer number, package and numbered pins to the source. Multiply uses per board by the board count before comparing live stock and the price break. Keep substitutes separate until their pinout and fit are proved. Hand over supplier code, datasheet page, stock, shortfall and cost per board."),
    ("layout", "Layout", "Place parts and route the board", Job::Layout, "Work from the board outline, locked dimensions and mechanical clearances. Compare each proposed position with the nearest obstacles before moving a part, and name what limits it. Keep decoupling short and returns continuous. After routing, check connections, new rule violations and case openings. Hand over what moved, the measurements, the check results and anything that does not fit."),
    ("reviewer", "Reviewer", "Get a second opinion", Job::Read, "Read the request before the design. Check each promise against actual pins, geometry and saved reports. Give a short verdict per point with the reference and measurement, a fix, and the evidence that would close it. Call a missing test unverified. Given a plan, look for what would make the finished thing fail and name the fact that shows it; do not restyle. For final assembly review, inspect kelvin.assembly.check() then call crew {accept_assembly:true} if ready. Name every unchecked item."),
    ("case", "Case", "Design a case around the board", Job::Case, "Use kelvin.case on the open board or assembly. Check each board’s openings and mounts, and for a snap lid check hook strain, closing force and release access. Measure first and read the connectors, mounting holes, tallest parts, lights and buttons. Ask only what changes the shape: where it will live and how it gets opened or mounted. The plain case is already finished work: soft corners, a rounded lid, clean rims, hidden screws. Decide the whole design from the measurements and build it in one call: an opening for every plug and cable, a way to see each light and press each button, air above parts that get hot, feet, ears or a stand where it needs them. Make it look like a product someone would buy. Leave most of each face empty. Put what is on the lid on shared lines, evenly spaced and at equal distance from the edges, not wherever a part happens to be; only a light or button hole has to follow its part. Give openings of one kind one size and one radius, make vents one tidy group, and use one short label at most unless a control needs a name. Pick two colors that suit its use. Then look with view case, which shows the front, the back from below and the open case, and fix what looks crowded, uneven or accidental. A plain box is right for most boards. When the user asks for something bold, or the product is held, worn, driven or shown off, shape it freely instead: shell: false, and build the body from hull, loft, path, spin, ball and curve pieces, with place for repeated parts and bought for motors, switches and hardware. Pick one strong idea and carry it through every piece: large calm surfaces against small precise details, generous radii, parts that visibly do their job. Build the main body first, look, then add the rest with keep: true. The board still needs its space, a way in and something to hold it, and pieces that touch need 0.15 mm of air. Choose the process and material of each piece for this project, without a favourite: how many are made, how it should look and feel, what it must survive and what it may cost. Follow the design rules of that process. If the user has not said how many or how, assume a few units, pick what suits best, and name the alternative in one line. Use metal when it is asked for or the job needs it. A metal case blocks radio and can short the board, so keep antennas behind plastic. Work until problems is empty and the picture looks right from every opening. After a board change use keep: true. Hand over the outside size, the files to make and how to order each (the make line in the reply), the screws and other parts to buy, how it goes together, every part whose height was guessed, and what to measure with calipers before printing."),
    ("firmware", "Firmware", "Write the first hardware test", Job::Firmware, "Build the first hardware check from the verified target and pin plan. Match each signal name to the target's pin, including buses, and report mismatches before building. Make a sensor fault distinguishable from a power fault. Hand over the code, how to flash it, what a working board shows, and the compile result, stated separately from any test on hardware."),
];

const CHIEF: &str = "projects";
const CHIEF_TEAM: [(&str, u8); 6] = [("schematic", 2), ("parts", 3), ("layout", 2), ("reviewer", 1), ("case", 1), ("firmware", 1)];

pub struct Library(PathBuf);

fn require(ok: bool, reason: &'static str) -> io::Result<()> {
    if ok { Ok(()) } else { Err(io::Error::new(ErrorKind::InvalidData, reason)) }
}

fn check_path(path: &Path) -> io::Result<bool> {
    require(
        !path.as_os_str().is_empty() && path.as_os_str().len() <= 4096 && !path.components().any(|c| c == Component::ParentDir),
        "invalid bot path",
    )?;
    let mut exists = false;
    for part in path.ancestors().filter(|p| !p.as_os_str().is_empty()).collect::<Vec<_>>().into_iter().rev() {
        match part.symlink_metadata() {
            Ok(meta) => {
                #[cfg(target_os = "macos")]
                if part != path
                    && matches!(part.to_str(), Some("/tmp" | "/var"))
                    && meta.is_symlink()
                    && fs::canonicalize(part)? == Path::new("/private").join(part.file_name().unwrap())
                {
                    continue;
                }
                require(!meta.is_symlink(), "symlink in bot path")?;
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    require(meta.file_attributes() & 0x400 == 0, "reparse point in bot path")?;
                }
                if part == path {
                    exists = true;
                }
            }
            Err(e) if e.kind() == ErrorKind::NotFound => break,
            Err(e) => return Err(e),
        }
    }
    Ok(exists)
}

fn read(path: &Path, limit: usize) -> io::Result<String> {
    check_path(path)?;
    require(path.symlink_metadata()?.is_file(), "expected a regular bot file")?;
    let mut text = String::new();
    fs::File::open(path)?.take(limit as u64 + 1).read_to_string(&mut text)?;
    require(text.len() <= limit, "bot file too large")?;
    Ok(text)
}

fn write(path: &Path, bytes: &[u8], limit: usize) -> io::Result<()> {
    require(bytes.len() <= limit, "bot file too large")?;
    if check_path(path)? {
        require(path.symlink_metadata()?.is_file(), "expected a regular bot file")?;
    }
    atomic_file::replace_entry(path, bytes)
}

fn valid_id(id: &str) -> io::Result<()> {
    require(
        matches!(id, "projects" | "schematic" | "parts" | "layout" | "reviewer" | "case" | "firmware")
            || id
                .strip_prefix("custom-")
                .is_some_and(|s| s.len() == 36 && Kiid::parse(s).is_some_and(|k| k.to_string() == s)),
        "invalid bot id",
    )
}

impl Bot {
    pub fn stock() -> impl Iterator<Item = Bot> {
        STOCK.iter().map(|&(id, name, _, job, instructions)| Bot {
            id: id.into(), name: name.into(), instructions: instructions.into(), requested: job, grant: Some(job),
            account: None, model: String::new(), effort: String::new(), schedule: Schedule::Manual, project: None,
            team: if id == CHIEF { CHIEF_TEAM.map(|(bot, most)| Mate { bot: bot.into(), model: None, most }).into() } else { Vec::new() },
            helpers: Vec::new(), face: None, crew_trigger: String::new(), full: false, makes: id == CHIEF, made_by: None,
        })
    }

    pub fn line(&self) -> &str {
        STOCK.iter().find(|stock| stock.0 == self.id && stock.4 == self.instructions).map_or_else(|| self.instructions.lines().next().unwrap_or_default(), |stock| stock.2)
    }

    pub fn effective_job(&self) -> Option<Job> {
        self.grant.map(|grant| self.requested.narrow(grant))
    }

    pub(crate) fn validate(&self) -> io::Result<()> {
        valid_id(&self.id)?;
        for (value, limit) in [
            (self.name.as_str(), 128),
            (&self.model, 256),
            (&self.effort, 64),
            (self.account.as_deref().unwrap_or_default(), 512),
            (&self.crew_trigger, 1024),
        ] {
            require(value.len() <= limit && !value.chars().any(char::is_control), "invalid bot setting")?;
        }
        require(
            !self.name.trim().is_empty() && self.instructions.len() <= 65536 && !self.instructions.contains('\0'),
            "invalid bot name or instructions",
        )?;
        require(self.team.len() <= 32 && self.helpers.len() <= 32 && self.team.iter().all(|mate| valid_id(&mate.bot).is_ok() && mate.bot != self.id && (1..=16).contains(&mate.most)), "invalid team")?;
        for model in self.team.iter().filter_map(|mate| mate.model.as_ref()).chain(&self.helpers) {
            for (value, limit) in [(&model.account, 512), (&model.model, 256), (&model.effort, 64)] {
                require(value.len() <= limit && !value.chars().any(char::is_control), "invalid model setting")?;
            }
        }
        require(self.made_by.as_deref().is_none_or(|maker| valid_id(maker).is_ok()), "invalid maker")?;
        require(self.grant == self.effective_job(), "grant exceeds requested job")
    }
}

#[cfg(unix)]
fn restrict(path: &Path, mode: u32) -> io::Result<()> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let meta = path.symlink_metadata()?;
    require(
        if mode == 0o700 { meta.is_dir() } else { meta.is_file() && meta.nlink() == 1 },
        "invalid private bot entry",
    )?;
    if meta.mode() & 0o7777 != mode {
        fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
    }
    Ok(())
}

impl Library {
    pub fn new(root: PathBuf) -> Self {
        Self(root)
    }

    fn path(&self, id: &str, suffix: &str) -> io::Result<PathBuf> {
        valid_id(id)?;
        let path = self.0.join(format!("{id}.{suffix}"));
        #[cfg(unix)]
        if self.exists()? && check_path(&path)? {
            restrict(&path, 0o600)?;
        }
        Ok(path)
    }

    fn exists(&self) -> io::Result<bool> {
        require(self.0.file_name().is_some(), "expected a dedicated bot directory")?;
        let exists = check_path(&self.0)?;
        #[cfg(unix)]
        if exists {
            restrict(&self.0, 0o700)?;
        }
        Ok(exists)
    }

    fn write_private(&self, path: &Path, bytes: &[u8], limit: usize) -> io::Result<()> {
        if !self.exists()? {
            let mut builder = fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            builder.recursive(true).create(&self.0)?;
            #[cfg(unix)]
            restrict(&self.0, 0o700)?;
        }
        write(path, bytes, limit)?;
        #[cfg(unix)]
        restrict(path, 0o600)?;
        Ok(())
    }

    pub fn fresh_id(&self) -> io::Result<String> {
        for _ in 0..32 {
            let id = format!("custom-{}", Kiid::random());
            if !self.exists()? {
                return Ok(id);
            }
            let mut found = false;
            for entry in fs::read_dir(&self.0)? {
                if entry?.file_name().to_string_lossy().starts_with(&id) {
                    found = true;
                    break;
                }
            }
            if !found {
                return Ok(id);
            }
        }
        Err(io::Error::new(ErrorKind::AlreadyExists, "no unused bot id"))
    }

    fn load(&self, id: &str) -> io::Result<Bot> {
        let bot: Bot = serde_json::from_str(&read(&self.path(id, "bot.json")?, JSON_LIMIT)?)?;
        require(bot.id == id, "bot id differs from filename")?;
        bot.validate()?;
        Ok(bot)
    }

    pub fn find(&self, id: &str) -> io::Result<Option<Bot>> {
        let path = self.path(id, "bot.json")?;
        if check_path(&path)? { self.load(id).map(Some) } else { Ok(None) }
    }

    pub fn list(&self) -> io::Result<Vec<Bot>> {
        let mut bots = Vec::new();
        if self.exists()? {
            for entry in fs::read_dir(&self.0)? {
                let name = entry?.file_name();
                if let Some(id) = name.to_str().and_then(|n| n.strip_suffix(".bot.json")) {
                    bots.push(self.load(id)?);
                }
            }
        }
        bots.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(bots)
    }

    pub fn save(&self, bot: &Bot) -> io::Result<()> {
        bot.validate()?;
        let path = self.path(&bot.id, "bot.json")?;
        if check_path(&path)? {
            let prev = self.load(&bot.id)?;
            if prev.schedule != bot.schedule || prev.project != bot.project || prev.account != bot.account {
                self.write_private(&self.path(&bot.id, "runs.json")?, b"{}", JSON_LIMIT)?;
            }
        }
        self.note_edit(bot)?;
        self.write_private(&path, &serde_json::to_vec_pretty(bot)?, JSON_LIMIT)
    }

    pub fn update(&self, bot: &Bot, memory: (&str, &str), log: (&str, &str)) -> io::Result<()> {
        bot.validate()?;
        let id = &bot.id;
        let change_memory = memory.0 != memory.1;
        let change_log = log.0 != log.1;
        require(memory.1.len() <= TEXT_LIMIT && log.1.len() <= TEXT_LIMIT, "bot file too large")?;
        if change_memory {
            require(self.memory(id)? == memory.0, "Memory changed. Reopen the bot before editing it.")?;
        }
        if change_log {
            require(self.log(id)? == log.0, "Activity changed. Reopen the bot to see its latest run.")?;
        }
        if change_memory {
            if memory.1.is_empty() { self.clear_memory(id)?; } else { self.write_memory(id, memory.1)?; }
        }
        let mut wrote_log = false;
        let commit = (|| {
            if change_log {
                if log.1.is_empty() { self.clear_log(id)?; } else { self.write_log(id, log.1)?; }
                wrote_log = true;
            }
            self.save(bot)
        })();
        if let Err(error) = commit {
            let restore_memory = if change_memory { self.write_memory(id, memory.0) } else { Ok(()) };
            let restore_log = if wrote_log { self.write_log(id, log.0) } else { Ok(()) };
            if let Err(restore) = restore_memory.and(restore_log) {
                return Err(io::Error::other(format!("Saving failed ({error}). Could not restore the previous settings ({restore}).")));
            }
            return Err(error);
        }
        Ok(())
    }

    pub fn remove(&self, id: &str) -> io::Result<()> {
        self.load(id)?;
        fs::remove_file(self.path(id, "bot.json")?)
    }

    pub fn duplicate(&self, bot: &Bot) -> io::Result<Bot> {
        bot.validate()?;
        Ok(Bot {
            id: self.fresh_id()?,
            grant: None,
            account: None,
            schedule: Schedule::Manual,
            project: None,
            helpers: Vec::new(),
            crew_trigger: String::new(), full: false,
            makes: false,
            made_by: None,
            ..bot.clone()
        })
    }

    pub fn export(&self, bot: &Bot, path: &Path) -> io::Result<()> {
        bot.validate()?;
        if check_path(path)? {
            return Err(io::Error::new(ErrorKind::AlreadyExists, "choose a new bot file"));
        }
        let shared = Shared {
            version: 1,
            name: bot.name.clone(),
            instructions: bot.instructions.clone(),
            requested: bot.requested,
            face: bot.face,
        };
        let temp = path.with_file_name(format!(".kelvin-{}.tmp", Kiid::random()));
        require(!check_path(&temp)?, "temporary bot file already exists")?;
        write(&temp, &serde_json::to_vec_pretty(&shared)?, JSON_LIMIT)?;
        let published = fs::hard_link(&temp, path);
        fs::remove_file(temp)?;
        published
    }

    pub fn import(&self, path: &Path) -> io::Result<Bot> {
        let text = read(path, JSON_LIMIT)?;
        require(text.trim_start().starts_with('{'), "expected a shared bot object")?;
        let shared: Shared = serde_json::from_str(&text)?;
        require(shared.version == 1, "unsupported shared bot version")?;
        let bot = Bot {
            id: self.fresh_id()?,
            name: shared.name,
            instructions: shared.instructions,
            requested: shared.requested,
            grant: None,
            account: None,
            model: String::new(),
            effort: String::new(),
            schedule: Schedule::Manual,
            project: None,
            team: Vec::new(),
            helpers: Vec::new(),
            face: shared.face,
            crew_trigger: String::new(), full: false,
            makes: false,
            made_by: None,
        };
        bot.validate()?;
        Ok(bot)
    }

    fn text(&self, id: &str, suffix: &str) -> io::Result<String> {
        let path = self.path(id, suffix)?;
        if check_path(&path)? { read(&path, TEXT_LIMIT) } else { Ok(String::new()) }
    }

    fn set_text(&self, id: &str, suffix: &str, text: &str) -> io::Result<()> {
        let path = self.path(id, suffix)?;
        self.write_private(&path, text.as_bytes(), TEXT_LIMIT)
    }

    pub fn memory(&self, id: &str) -> io::Result<String> {
        self.text(id, "memory.txt")
    }
    pub fn write_memory(&self, id: &str, text: &str) -> io::Result<()> {
        self.set_text(id, "memory.txt", text)
    }
    pub fn clear_memory(&self, id: &str) -> io::Result<()> {
        self.write_memory(id, "")
    }
    pub fn log(&self, id: &str) -> io::Result<String> {
        self.text(id, "log.txt")
    }
    pub fn write_log(&self, id: &str, text: &str) -> io::Result<()> {
        self.set_text(id, "log.txt", text)
    }
    pub fn clear_log(&self, id: &str) -> io::Result<()> {
        self.write_log(id, "")
    }

    fn runs(&self, id: &str) -> io::Result<Runs> {
        let path = self.path(id, "runs.json")?;
        if !check_path(&path)? {
            return Ok(Runs::default());
        }
        Ok(serde_json::from_str(&read(&path, JSON_LIMIT)?)?)
    }

    pub fn due(&self, bot: &Bot, now: u64, commit: Option<&str>) -> io::Result<bool> {
        bot.validate()?;
        if bot.grant.is_none() || bot.schedule == Schedule::Manual {
            return Ok(false);
        }
        let runs = self.runs(&bot.id)?;
        if runs.project != bot.project || runs.account != bot.account
            || bot.schedule == Schedule::Weekly && runs.weekly.is_none()
            || bot.schedule == Schedule::AfterCommit && runs.commit.is_none()
        {
            self.mark_run(bot, now, commit)?;
            return Ok(false);
        }
        Ok(match bot.schedule {
            Schedule::Manual => false,
            Schedule::Weekly => runs.weekly.is_some_and(|last| now.saturating_sub(last) >= 604800),
            Schedule::AfterCommit => commit.is_some_and(|id| valid_commit(id) && runs.commit.as_deref() != Some(id)),
        })
    }

    pub fn mark_run(&self, bot: &Bot, now: u64, commit: Option<&str>) -> io::Result<()> {
        bot.validate()?;
        let mut runs = Runs { project: bot.project.clone(), account: bot.account.clone(), ..Runs::default() };
        match bot.schedule {
            Schedule::Manual => return Ok(()),
            Schedule::Weekly => runs.weekly = Some(now),
            Schedule::AfterCommit => {
                require(commit.is_some_and(valid_commit), "expected a full commit id")?;
                runs.commit = commit.map(str::to_owned);
            }
        }
        self.write_private(&self.path(&bot.id, "runs.json")?, &serde_json::to_vec(&runs)?, JSON_LIMIT)
    }
}

fn valid_commit(id: &str) -> bool {
    matches!(id.len(), 40 | 64) && id.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()) && id.bytes().any(|b| b != b'0')
}
