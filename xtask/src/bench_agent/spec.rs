use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::arms::ArmSpec;
use super::prng::Rng;
use super::{app, change, design, fabcheck, library, review, route, setup, sim};
use crate::fs_util::copy_tree;
use crate::bench_ax::CLOSING;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Family {
    Design,
    Route,
    Review,
    Change,
    Setup,
    Library,
    Sim,
    Fabcheck,
    App,
}

impl Family {
    pub const ALL: [Family; 9] = [Family::Design, Family::Route, Family::Review, Family::Change, Family::Setup, Family::Library, Family::Sim, Family::Fabcheck, Family::App];

    pub fn name(self) -> &'static str {
        match self {
            Family::Design => "design",
            Family::Route => "route",
            Family::Review => "review",
            Family::Change => "change",
            Family::Setup => "setup",
            Family::Library => "library",
            Family::Sim => "sim",
            Family::Fabcheck => "fabcheck",
            Family::App => "app",
        }
    }

    pub fn parse(word: &str) -> Result<Family, String> {
        Family::ALL.into_iter().find(|family| family.name() == word).ok_or_else(|| format!("family {word:?} is not design, route, review, change, setup, library, sim, fabcheck or app"))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Variant {
    Generated,
    Frozen,
    Sealed,
}

impl Variant {
    pub fn name(self) -> &'static str {
        match self {
            Variant::Generated => "generated",
            Variant::Frozen => "frozen",
            Variant::Sealed => "sealed",
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Expect {
    Design(design::Wanted),
    Route(route::Wanted),
    Review(review::Wanted),
    Change(change::Wanted),
    Setup(setup::Wanted),
    Library(library::Wanted),
    Sim(sim::Wanted),
    Fabcheck(fabcheck::Wanted),
    App(app::Wanted),
}

#[derive(Serialize, Deserialize)]
pub struct Job {
    pub family: Family,
    pub variant: Variant,
    pub seed: u64,
    pub name: String,
    pub prompt: String,
    pub expect: Expect,
}

#[derive(Default)]
pub struct Seeding {
    pub copy: Option<PathBuf>,
    pub write: Vec<(String, String)>,
}

pub struct Generated {
    pub job: Job,
    pub seeding: Seeding,
}

pub struct Request<'a> {
    pub family: Family,
    pub variant: Variant,
    pub seed: u64,
    pub source: Option<&'a Path>,
}

pub struct Draft {
    pub name: String,
    pub prompt: String,
    pub expect: Expect,
    pub seeding: Seeding,
}

pub fn generate(request: &Request) -> Result<Generated, String> {
    let mut rng = Rng::new(request.seed);
    let draft = match (request.variant, request.family) {
        (Variant::Sealed, family) => sealed(family, &mut rng, request.source.ok_or("a sealed job needs the folder of the sealed specs")?)?,
        (Variant::Frozen, family) => frozen(family)?,
        (Variant::Generated, Family::Design) => design::generate(&mut rng)?,
        (Variant::Generated, Family::Route) => route::generate(&mut rng)?,
        (Variant::Generated, Family::Review) => review::generate(&mut rng, false)?,
        (Variant::Generated, Family::Change) => change::generate(request.source.ok_or("a change job needs --from <the run folder of a finished design job>")?)?,
        (Variant::Generated, Family::Setup) => setup::generate(&mut rng)?,
        (Variant::Generated, Family::Library) => library::generate(&mut rng)?,
        (Variant::Generated, Family::Sim) => sim::generate(&mut rng)?,
        (Variant::Generated, Family::Fabcheck) => fabcheck::generate(&mut rng)?,
        (Variant::Generated, Family::App) => app::generate(&mut rng, request.source)?,
    };
    let job = Job { family: request.family, variant: request.variant, seed: request.seed, name: draft.name, prompt: draft.prompt, expect: draft.expect };
    Ok(Generated { job, seeding: draft.seeding })
}

fn frozen(family: Family) -> Result<Draft, String> {
    match family {
        Family::Design => design::frozen(),
        Family::Route => route::frozen(),
        Family::Review => review::frozen(),
        Family::Change => Err("there is no frozen change job".into()),
        Family::Setup => Err("there is no frozen setup job".into()),
        Family::Library => Err("there is no frozen library job".into()),
        Family::Sim => Err("there is no frozen sim job".into()),
        Family::Fabcheck => Err("there is no frozen fabcheck job".into()),
        Family::App => Err("there is no frozen app job".into()),
    }
}

#[derive(Deserialize)]
struct Sealed {
    family: Family,
    name: String,
    project: Option<PathBuf>,
    prompt: String,
    expect: Expect,
}

fn sealed(family: Family, rng: &mut Rng, pool: &Path) -> Result<Draft, String> {
    let mut files: Vec<PathBuf> = fs::read_dir(pool).map_err(|e| format!("read {}: {e}", pool.display()))?.flatten().map(|entry| entry.path()).filter(|path| path.extension().is_some_and(|ext| ext == "json")).collect();
    files.sort();
    let mut specs = Vec::new();
    for file in files {
        let text = fs::read_to_string(&file).map_err(|e| format!("read {}: {e}", file.display()))?;
        let spec: Sealed = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))?;
        if spec.family == family {
            specs.push(spec);
        }
    }
    if specs.is_empty() {
        return Err(format!("{} holds no sealed {} job", pool.display(), family.name()));
    }
    let spec = specs.swap_remove(rng.below(specs.len()));
    let seeding = Seeding { copy: spec.project.map(|project| pool.join(project)), write: Vec::new() };
    Ok(Draft { name: spec.name, prompt: spec.prompt, expect: spec.expect, seeding })
}

pub fn full_prompt(job: &Job, spec: &ArmSpec) -> String {
    if job.variant != Variant::Frozen {
        if matches!(&job.expect, Expect::App(wanted) if matches!(wanted.kind, app::Kind::Review(_))) {
            return job.prompt.clone();
        }
        if job.family == Family::App {
            return format!("{}\n\n{CLOSING}", job.prompt.trim());
        }
        return format!("{}\n\n{} Work only in this trial. Stop only your own child processes by individual PID, never by name.\n\n{CLOSING}", job.prompt.trim(), spec.note);
    }
    match (spec.name, job.prompt.split_once("shell command). ")) {
        ("kicad-bare", Some((_, task))) => format!("{}\n\n{task}", spec.note),
        _ => job.prompt.clone(),
    }
}

pub fn fill(seeding: &Seeding, folder: &Path) -> Result<(), String> {
    fs::create_dir_all(folder).map_err(|e| format!("create {}: {e}", folder.display()))?;
    if let Some(from) = &seeding.copy {
        copy_tree(from, folder).map_err(|e| e.to_string())?;
        make_writable(folder)?;
    }
    for (name, text) in &seeding.write {
        let target = folder.join(name);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
        }
        fs::write(&target, text).map_err(|e| format!("write {name}: {e}"))?;
    }
    Ok(())
}

fn make_writable(folder: &Path) -> Result<(), String> {
    for entry in fs::read_dir(folder).map_err(|e| e.to_string())?.flatten() {
        let path = entry.path();
        let mut permissions = fs::metadata(&path).map_err(|e| e.to_string())?.permissions();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            permissions.set_mode(permissions.mode() | 0o200);
        }
        #[cfg(windows)]
        permissions.set_readonly(false);
        fs::set_permissions(&path, permissions).map_err(|e| format!("make {} writable: {e}", path.display()))?;
        if path.is_dir() {
            make_writable(&path)?;
        }
    }
    Ok(())
}

pub fn glob(pattern: &str, text: &str) -> bool {
    let (pattern, text) = (pattern.to_lowercase(), text.to_lowercase());
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return pattern == text;
    }
    let Some(mut rest) = text.strip_prefix(parts[0]) else { return false };
    for middle in &parts[1..parts.len() - 1] {
        match rest.find(middle) {
            Some(at) => rest = &rest[at + middle.len()..],
            None => return false,
        }
    }
    rest.ends_with(parts[parts.len() - 1])
}
