use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};

use crate::error::Failure;
use crate::manifest::Runtime;
use crate::registry::{Plugin, Scope, config_dir};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Trusted {
    dir: String,
    sha256: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct TrustList {
    #[serde(default)]
    trusted: Vec<serde_json::Value>,
}

pub(crate) fn list() -> PathBuf {
    config_dir().join("plugin-trust.json")
}

fn read(file: &Path) -> Vec<Trusted> {
    read_list(file).0
}

fn read_list(file: &Path) -> (Vec<Trusted>, Option<Vec<u8>>, bool) {
    let bytes = match std::fs::read(file) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return (Vec::new(), None, false),
        Err(_) => return (Vec::new(), None, true),
    };
    match serde_json::from_slice::<TrustList>(&bytes) {
        Ok(saved) => {
            let mut damaged = false;
            let trusted = saved
                .trusted
                .into_iter()
                .filter_map(|entry| match serde_json::from_value(entry) {
                    Ok(trusted) => Some(trusted),
                    Err(_) => {
                        damaged = true;
                        None
                    }
                })
                .collect();
            (trusted, if damaged { Some(bytes) } else { None }, damaged)
        }
        Err(_) => (Vec::new(), Some(bytes), true),
    }
}

fn unreadable_name(file: &Path, number: usize) -> PathBuf {
    let seconds = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let date = kelvin_engine::vcs::format_iso_combined(seconds)[..10].to_owned();
    let mut name = file.as_os_str().to_os_string();
    name.push(if number == 0 { format!(".unreadable-{date}") } else { format!(".unreadable-{date}-{number}") });
    PathBuf::from(name)
}

fn keep_aside(file: &Path, contents: &[u8]) -> std::io::Result<PathBuf> {
    let mut number = 0;
    loop {
        let copy = unreadable_name(file, number);
        match std::fs::read(&copy) {
            Ok(kept) if kept == contents => return Ok(copy),
            Ok(_) => number += 1,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                kelvin_engine::atomic_file::write(&copy, contents)?;
                return Ok(copy);
            }
            Err(error) => return Err(error),
        }
    }
}

fn copy_aside(file: &Path) -> std::io::Result<PathBuf> {
    let mut number = 0;
    loop {
        let copy = unreadable_name(file, number);
        if !copy.exists() {
            std::fs::copy(file, &copy)?;
            return Ok(copy);
        }
        number += 1;
    }
}

fn canonical(dir: &Path) -> String {
    std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf()).to_string_lossy().into_owned()
}

const MAX_FILES: usize = 4_096;
const MAX_BYTES: u64 = 64 << 20;

struct Walk {
    root: PathBuf,
    shown: PathBuf,
    seen: HashSet<PathBuf>,
    files: Vec<(String, Source)>,
    compiled: Vec<PathBuf>,
}

enum Source {
    File(PathBuf),
    LinkedDir(String),
}

fn unhashable(path: &Path, cause: impl Into<String>) -> Failure {
    Failure::new("cannot hash the plugin", path.display().to_string(), cause, "a trusted plugin is a folder of readable files that links to nothing outside itself")
}

fn too_much(dir: &Path, cause: String) -> Failure {
    Failure::new("cannot hash the plugin", dir.display().to_string(), cause, "keep a virtual environment or a large vendored tree outside the plugin folder; KELVIN_PYTHON can name that environment's Python")
}

fn readable(path: &Path) -> String {
    let shown = path.display().to_string();
    shown.strip_prefix(r"\\?\").map(str::to_string).unwrap_or(shown)
}

fn portable(relative: &Path) -> String {
    relative.to_string_lossy().replace('\\', "/")
}

fn compiled_cache(dir: &Path, name: &str) -> bool {
    dir.file_name().is_some_and(|parent| parent.eq_ignore_ascii_case("__pycache__")) && name.to_ascii_lowercase().strip_suffix(".pyc").is_some_and(|stem| stem.contains('.'))
}

fn finder_data(name: &str) -> bool {
    name.eq_ignore_ascii_case(".DS_Store")
}

fn repository_data(name: &str) -> bool {
    name.eq_ignore_ascii_case(".git")
}

impl Walk {
    fn inside(&self, path: &Path, linked: bool) -> Result<PathBuf, Failure> {
        let real = std::fs::canonicalize(path).map_err(|error| unhashable(path, error.to_string()))?;
        let Ok(relative) = real.strip_prefix(&self.root) else {
            return Err(unhashable(path, format!("it is a link to {}, which is outside the plugin folder", readable(&real))));
        };
        let skipped = relative.components().map(|part| part.as_os_str().to_string_lossy()).any(|part| repository_data(&part) || part.eq_ignore_ascii_case("__pycache__"))
            || (real.is_file() && relative.file_name().is_some_and(|name| finder_data(&name.to_string_lossy())));
        if linked && skipped {
            return Err(unhashable(path, format!("it is a link to {}, which trust does not cover", portable(relative))));
        }
        Ok(real)
    }

    fn folder(&mut self, dir: &Path, prefix: &str) -> Result<(), Failure> {
        let failed = |error: std::io::Error| unhashable(dir, error.to_string());
        for entry in std::fs::read_dir(dir).map_err(failed)? {
            let entry = entry.map_err(failed)?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let file_type = entry.file_type().map_err(failed)?;
            if repository_data(&name) || (finder_data(&name) && file_type.is_file()) {
                continue;
            }
            let path = entry.path();
            let relative = format!("{prefix}{name}");
            let linked = file_type.is_symlink();
            let kind = std::fs::metadata(&path).map_err(|error| unhashable(&path, error.to_string()))?;
            let real = if linked || kind.is_dir() { Some(self.inside(&path, linked)?) } else { None };
            if kind.is_dir() {
                let real = real.expect("a folder was resolved");
                if linked {
                    let target = portable(real.strip_prefix(&self.root).expect("the target is inside"));
                    self.add(format!("{relative}/"), Source::LinkedDir(target))?;
                } else if self.seen.insert(real) {
                    self.folder(&path, &format!("{relative}/"))?;
                }
            } else if !kind.is_file() {
                return Err(unhashable(&path, "it is neither a file nor a folder"));
            } else if compiled_cache(dir, &name) {
                self.compiled.push(path);
            } else {
                self.add(relative, Source::File(path))?;
            }
        }
        Ok(())
    }

    fn add(&mut self, relative: String, source: Source) -> Result<(), Failure> {
        if self.files.len() == MAX_FILES {
            return Err(too_much(&self.shown, format!("it holds more than {MAX_FILES} files")));
        }
        self.files.push((relative, source));
        Ok(())
    }

    fn covers(&self, entry: &str) -> Result<(), Failure> {
        let script = self.shown.join(entry);
        let real = std::fs::canonicalize(&script).map_err(|error| unhashable(&script, error.to_string()))?;
        let wanted = real.strip_prefix(&self.root).ok().map(|relative| portable(relative).to_lowercase());
        if self.files.iter().any(|(name, source)| matches!(source, Source::File(_)) && wanted.as_deref() == Some(name.to_lowercase().as_str())) {
            return Ok(());
        }
        Err(Failure::new(
            "cannot hash the plugin",
            script.display().to_string(),
            format!("its entry {entry:?} is where trust does not look: in .git, or a .DS_Store or __pycache__ cache file"),
            "make the entry an ordinary file in the plugin folder",
        ))
    }
}

struct Content {
    sha256: String,
    compiled: Vec<PathBuf>,
}

fn content(dir: &Path, entry: &str) -> Result<Content, Failure> {
    let root = std::fs::canonicalize(dir).map_err(|error| unhashable(dir, error.to_string()))?;
    let mut walk = Walk { seen: HashSet::from([root.clone()]), root, shown: dir.to_path_buf(), files: Vec::new(), compiled: Vec::new() };
    walk.folder(dir, "")?;
    walk.covers(entry)?;
    walk.files.sort_by(|a, b| a.0.cmp(&b.0));
    let mut bytes = Vec::new();
    let mut left = MAX_BYTES;
    for (name, source) in walk.files {
        let content = match source {
            Source::LinkedDir(target) => target.into_bytes(),
            Source::File(path) => {
                let mut content = Vec::new();
                std::fs::File::open(&path).and_then(|file| file.take(left + 1).read_to_end(&mut content)).map_err(|error| unhashable(&path, error.to_string()))?;
                left = left.checked_sub(content.len() as u64).ok_or_else(|| too_much(dir, format!("its files hold more than {} MiB", MAX_BYTES >> 20)))?;
                content
            }
        };
        bytes.extend_from_slice(name.as_bytes());
        bytes.push(0);
        bytes.extend_from_slice(content.len().to_string().as_bytes());
        bytes.push(0);
        bytes.extend_from_slice(&content);
    }
    Ok(Content { sha256: kelvin_engine::vcs::sha256::hash256_hex_string(&bytes), compiled: walk.compiled })
}

pub fn trust(dir: &Path) -> Result<(), Failure> {
    trust_in(&list(), dir)
}

pub(crate) fn trust_in(file: &Path, dir: &Path) -> Result<(), Failure> {
    let script = Plugin::load(dir, Scope::Project)?.manifest.entry;
    let entry = Trusted { dir: canonical(dir), sha256: content(dir, &script)?.sha256 };
    rewrite(file, |trusted| {
        trusted.retain(|old| old.dir != entry.dir);
        trusted.push(entry);
    })
}

pub fn untrust(dir: &Path) -> Result<bool, Failure> {
    untrust_in(&list(), dir)
}

pub(crate) fn untrust_in(file: &Path, dir: &Path) -> Result<bool, Failure> {
    let dir = canonical(dir);
    let mut found = false;
    rewrite(file, |trusted| {
        trusted.retain(|old| {
            found |= old.dir == dir;
            old.dir != dir
        });
    })?;
    Ok(found)
}

fn rewrite(file: &Path, change: impl FnOnce(&mut Vec<Trusted>)) -> Result<(), Failure> {
    static WRITING: Mutex<()> = Mutex::new(());
    let _writing = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
    let (mut trusted, aside_bytes, damaged) = read_list(file);
    change(&mut trusted);
    trusted.retain(|entry| Path::new(&entry.dir).is_dir());
    let failed = |error: std::io::Error| Failure::new("cannot save the trust list", file.display().to_string(), error.to_string(), "free space, or make the folder of the trust list writable, then trust the plugin again");
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(failed)?;
    }
    if damaged {
        let kept = match &aside_bytes {
            Some(bytes) => keep_aside(file, bytes).map_err(failed)?,
            None => copy_aside(file).map_err(failed)?,
        };
        eprintln!("the trust list {} was unreadable; Kelvin kept it as {}", file.display(), kept.display());
    }
    let text = serde_json::to_string_pretty(&serde_json::json!({ "trusted": trusted })).expect("a trust list serializes");
    kelvin_engine::atomic_file::write(file, text.as_bytes()).map_err(failed)
}

pub fn needs_trust(plugin: &Plugin) -> bool {
    plugin.scope == Scope::Project && (plugin.manifest.runtime == Runtime::Python || plugin.manifest.permissions.iter().any(|permission| permission.is_reach()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    NotNeeded,
    Trusted,
    Untrusted,
    Changed,
}

impl State {
    pub fn name(self) -> &'static str {
        match self {
            State::NotNeeded => "not needed",
            State::Trusted => "trusted",
            State::Untrusted => "needs trust",
            State::Changed => "changed",
        }
    }
}

enum Found {
    NotNeeded,
    Trusted(Content),
    Untrusted,
    Changed,
}

fn found(file: &Path, plugin: &Plugin) -> Result<Found, Failure> {
    if !needs_trust(plugin) {
        return Ok(Found::NotNeeded);
    }
    let dir = canonical(&plugin.dir);
    let Some(entry) = read(file).into_iter().find(|entry| entry.dir == dir) else { return Ok(Found::Untrusted) };
    let live = content(&plugin.dir, &plugin.manifest.entry)?;
    Ok(if entry.sha256 == live.sha256 { Found::Trusted(live) } else { Found::Changed })
}

pub fn state(plugin: &Plugin) -> State {
    state_in(&list(), plugin)
}

fn state_in(file: &Path, plugin: &Plugin) -> State {
    match found(file, plugin) {
        Ok(Found::NotNeeded) => State::NotNeeded,
        Ok(Found::Trusted(_)) => State::Trusted,
        Ok(Found::Untrusted) => State::Untrusted,
        Ok(Found::Changed) | Err(_) => State::Changed,
    }
}

pub fn check(plugin: &Plugin) -> Result<Option<String>, Failure> {
    check_in(&list(), plugin)
}

pub(crate) fn check_in(file: &Path, plugin: &Plugin) -> Result<Option<String>, Failure> {
    Ok(verified(file, plugin)?.map(|content| content.sha256))
}

pub(crate) fn admit_in(file: &Path, plugin: &Plugin) -> Result<(), Failure> {
    let Some(content) = verified(file, plugin)? else { return Ok(()) };
    for path in content.compiled {
        if let Err(error) = std::fs::remove_file(&path)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            return Err(Failure::new(
                "cannot remove a compiled cache file",
                readable(&path),
                error.to_string(),
                "delete this file; before each run Kelvin removes a project plugin's compiled Python files, because trust does not cover them",
            ));
        }
    }
    Ok(())
}

fn asks(plugin: &Plugin) -> String {
    plugin.manifest.permissions.iter().filter(|permission| permission.is_reach()).map(|permission| permission.name()).collect::<Vec<_>>().join(", ")
}

fn verified(file: &Path, plugin: &Plugin) -> Result<Option<Content>, Failure> {
    let python = plugin.manifest.runtime == Runtime::Python;
    let cause = match found(file, plugin)? {
        Found::NotNeeded => return Ok(None),
        Found::Trusted(live) => return Ok(Some(live)),
        Found::Changed if python => "its files differ from what was trusted (this version of Kelvin also checks hidden files and deep folders), and Python runs without a sandbox".to_string(),
        Found::Changed => format!("its files differ from what was trusted, and it asks for {}", asks(plugin)),
        Found::Untrusted if python => "it is a Python plugin that came with the project, and Python runs without a sandbox".to_string(),
        Found::Untrusted => format!("it came with the project and asks for {}", asks(plugin)),
    };
    Err(Failure::new(
        "plugin not trusted",
        plugin.manifest.id.clone(),
        cause,
        format!("read the files in {dir} (it starts at {}), then run `kelvin plugin trust {dir}`", plugin.manifest.entry, dir = plugin.dir.display()),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::Manifest;

    #[test]
    fn project_python_needs_trust_of_its_content() {
        let root = crate::testing::scratch("trust");
        let dir = root.join("plugin");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("p.py"), "def run(kelvin, params):\n    return 1\n").unwrap();
        std::fs::write(dir.join("kelvin-plugin.toml"), manifest_of("p.py")).unwrap();
        let file = root.join("trust.json");
        std::fs::remove_file(&file).ok();
        let manifest = Manifest::parse("id='p'\nname='P'\nversion='1'\nruntime='python'\nentry='p.py'").unwrap();
        let mut plugin = Plugin { manifest, dir: dir.clone(), scope: Scope::Project, source: String::new(), preview: None, stamp: Default::default() };
        assert!(check_in(&file, &plugin).unwrap_err().cause.contains("came with the project"));
        trust_in(&file, &dir).unwrap();
        check_in(&file, &plugin).unwrap();
        std::fs::write(dir.join("p.py"), "import os\ndef run(kelvin, params):\n    return 2\n").unwrap();
        assert!(check_in(&file, &plugin).unwrap_err().cause.contains("differ from what was trusted"));
        trust_in(&file, &dir).unwrap();
        check_in(&file, &plugin).unwrap();
        plugin.dir = root.join("other");
        assert!(check_in(&file, &plugin).is_err());
        plugin.scope = Scope::User;
        check_in(&file, &plugin).unwrap();
    }

    fn project_plugin(name: &str) -> (PathBuf, Plugin) {
        project_plugin_at(name, "p.py")
    }

    fn manifest_of(entry: &str) -> String {
        format!("id='p'\nname='P'\nversion='1'\nruntime='python'\nentry='{entry}'")
    }

    fn project_plugin_at(name: &str, entry: &str) -> (PathBuf, Plugin) {
        let root = crate::testing::scratch(&format!("trust-{name}"));
        let dir = root.join("plugin");
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join(entry);
        std::fs::create_dir_all(script.parent().unwrap()).unwrap();
        std::fs::write(script, "def run(kelvin, params):\n    return 1\n").unwrap();
        std::fs::write(dir.join("kelvin-plugin.toml"), manifest_of(entry)).unwrap();
        let manifest = Manifest::parse(&manifest_of(entry)).unwrap();
        (root.join("trust.json"), Plugin { manifest, dir, scope: Scope::Project, source: String::new(), preview: None, stamp: Default::default() })
    }

    fn put(plugin: &Plugin, relative: &str, text: &str) {
        let path = plugin.dir.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn changed(file: &Path, plugin: &Plugin) -> bool {
        match check_in(file, plugin) {
            Ok(_) => false,
            Err(failure) => {
                assert!(failure.cause.contains("differ from what was trusted"), "{failure:?}");
                true
            }
        }
    }

    #[test]
    fn a_file_deep_in_the_plugin_is_part_of_the_trust() {
        let (file, plugin) = project_plugin("deep");
        put(&plugin, "a/b/c/d/e/deep.py", "x = 1\n");
        trust_in(&file, &plugin.dir).unwrap();
        check_in(&file, &plugin).unwrap();
        put(&plugin, "a/b/c/d/e/deep.py", "x = 2\n");
        assert!(changed(&file, &plugin));
    }

    #[test]
    fn hidden_files_are_part_of_the_trust_and_repository_data_is_not() {
        let (file, plugin) = project_plugin("hidden");
        trust_in(&file, &plugin.dir).unwrap();
        put(&plugin, ".git/index", "1");
        put(&plugin, ".DS_Store", "1");
        assert!(!changed(&file, &plugin));
        put(&plugin, ".helper.py", "x = 1\n");
        assert!(changed(&file, &plugin));
        trust_in(&file, &plugin.dir).unwrap();
        put(&plugin, ".helper.py", "x = 2\n");
        assert!(changed(&file, &plugin));
        trust_in(&file, &plugin.dir).unwrap();
        put(&plugin, ".lib/inner.py", "x = 1\n");
        assert!(changed(&file, &plugin));
    }

    fn refusal(file: &Path, plugin: &Plugin, said: &str) {
        for failure in [check_in(file, plugin).unwrap_err(), trust_in(file, &plugin.dir).unwrap_err()] {
            assert_eq!(failure.error, "cannot hash the plugin", "{said}: {failure:?}");
            assert!(failure.cause.contains(said), "{failure:?}");
        }
    }

    fn link_dir(target: &Path, link: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, link).unwrap();
        #[cfg(windows)]
        assert!(std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(link).arg(target).stdout(std::process::Stdio::null()).status().unwrap().success());
    }

    #[test]
    fn a_link_out_of_the_plugin_is_refused_and_a_link_within_it_is_followed_once() {
        let (file, plugin) = project_plugin("links");
        put(&plugin, "lib/a.py", "x = 1\n");
        link_dir(&plugin.dir, &plugin.dir.join("lib").join("again"));
        trust_in(&file, &plugin.dir).unwrap();
        check_in(&file, &plugin).unwrap();
        put(&plugin, "lib/a.py", "x = 2\n");
        assert!(changed(&file, &plugin));
        trust_in(&file, &plugin.dir).unwrap();
        let outside = plugin.dir.with_file_name("outside");
        std::fs::create_dir_all(&outside).unwrap();
        link_dir(&outside, &plugin.dir.join("vendor"));
        refusal(&file, &plugin, "outside the plugin folder");
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_file_from_outside_is_refused() {
        let (file, plugin) = project_plugin("linked-file");
        trust_in(&file, &plugin.dir).unwrap();
        let outside = plugin.dir.with_file_name("outside.py");
        std::fs::write(&outside, "x = 1\n").unwrap();
        std::os::unix::fs::symlink(&outside, plugin.dir.join("helper.py")).unwrap();
        refusal(&file, &plugin, "outside the plugin folder");
    }

    #[test]
    fn what_cannot_be_hashed_is_refused() {
        let (file, plugin) = project_plugin("closed");
        trust_in(&file, &plugin.dir).unwrap();
        let gone = plugin.dir.join("gone");
        std::fs::create_dir(&gone).unwrap();
        link_dir(&gone, &plugin.dir.join("dangling"));
        std::fs::remove_dir(&gone).unwrap();
        let failure = check_in(&file, &plugin).unwrap_err();
        assert_eq!(failure.error, "cannot hash the plugin", "{failure:?} {:?}", std::fs::metadata(plugin.dir.join("dangling")));

        let (file, plugin) = project_plugin("large");
        trust_in(&file, &plugin.dir).unwrap();
        std::fs::File::create(plugin.dir.join("big.bin")).unwrap().set_len(MAX_BYTES).unwrap();
        refusal(&file, &plugin, "more than 64 MiB");

        let (file, plugin) = project_plugin("crowded");
        trust_in(&file, &plugin.dir).unwrap();
        for number in 0..MAX_FILES {
            std::fs::write(plugin.dir.join(format!("n{number}")), "").unwrap();
        }
        refusal(&file, &plugin, "more than 4096 files");
    }

    #[test]
    fn python_cache_files_are_ignored_and_other_files_beside_them_are_not() {
        let (file, plugin) = project_plugin("pycache");
        trust_in(&file, &plugin.dir).unwrap();
        put(&plugin, "__pycache__/p.cpython-314.pyc", "compiled");
        put(&plugin, "lib/__pycache__/a.cpython-314.opt-1.pyc", "compiled");
        assert!(!changed(&file, &plugin));
        for planted in ["__pycache__/evil.py", "__pycache__/evil.pyc", "evil.pyc"] {
            trust_in(&file, &plugin.dir).unwrap();
            put(&plugin, planted, "x = 1\n");
            assert!(changed(&file, &plugin), "{planted}");
        }
    }

    #[test]
    fn only_the_compiled_cache_files_trust_skips_are_removed() {
        let (file, plugin) = project_plugin("admitted");
        for kept in ["__pycache__/notes.txt", "__pycache__/plain.pyc", "keep.v1.pyc", "kept/canary.v1.pyc", ".git/__pycache__/a.v1.pyc"] {
            put(&plugin, kept, "keep");
        }
        std::fs::create_dir_all(plugin.dir.join("lib")).unwrap();
        link_dir(&plugin.dir.join("kept"), &plugin.dir.join("lib").join("__pycache__"));
        trust_in(&file, &plugin.dir).unwrap();
        let removed = ["__pycache__/p.cpython-314.pyc", "sub/__pycache__/a.cpython-314.opt-1.pyc"];
        for planted in removed {
            put(&plugin, planted, "compiled");
        }
        admit_in(&file, &plugin).unwrap();
        assert!(removed.iter().all(|path| !plugin.dir.join(path).exists()));
        for kept in ["__pycache__/notes.txt", "__pycache__/plain.pyc", "keep.v1.pyc", "kept/canary.v1.pyc", ".git/__pycache__/a.v1.pyc"] {
            assert!(plugin.dir.join(kept).is_file(), "{kept}");
        }

        let outside = plugin.dir.with_file_name("beyond");
        std::fs::create_dir_all(outside.join("__pycache__")).unwrap();
        std::fs::write(outside.join("__pycache__/canary.v1.pyc"), "keep").unwrap();
        put(&plugin, "__pycache__/p.cpython-314.pyc", "compiled");
        link_dir(&outside, &plugin.dir.join("vendor"));
        assert!(admit_in(&file, &plugin).is_err());
        assert!(outside.join("__pycache__/canary.v1.pyc").is_file() && plugin.dir.join("__pycache__/p.cpython-314.pyc").is_file());
    }

    #[test]
    fn a_compiled_file_that_cannot_be_removed_refuses_the_run_by_name() {
        let (file, plugin) = project_plugin("held");
        trust_in(&file, &plugin.dir).unwrap();
        put(&plugin, "__pycache__/p.cpython-314.pyc", "compiled");
        #[cfg(windows)]
        let held = std::os::windows::fs::OpenOptionsExt::share_mode(std::fs::OpenOptions::new().read(true), 1).open(plugin.dir.join("__pycache__/p.cpython-314.pyc")).unwrap();
        #[cfg(unix)]
        std::fs::set_permissions(plugin.dir.join("__pycache__"), std::os::unix::fs::PermissionsExt::from_mode(0o500)).unwrap();
        let failure = admit_in(&file, &plugin).unwrap_err();
        #[cfg(windows)]
        drop(held);
        #[cfg(unix)]
        std::fs::set_permissions(plugin.dir.join("__pycache__"), std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
        assert!(failure.error == "cannot remove a compiled cache file" && failure.target.ends_with("p.cpython-314.pyc"), "{failure:?}");
        admit_in(&file, &plugin).unwrap();
    }

    #[test]
    fn a_plain_plugin_keeps_the_hash_it_was_trusted_with() {
        let (_, plugin) = project_plugin("compatible");
        put(&plugin, "lib/a.py", "x = 1\n");
        let before = format!("kelvin-plugin.toml\x00{}\x00{}lib/a.py\x006\x00x = 1\np.py\x0038\x00def run(kelvin, params):\n    return 1\n", manifest_of("p.py").len(), manifest_of("p.py"));
        trust_in(&plugin.dir.with_file_name("trust.json"), &plugin.dir).unwrap();
        let saved = std::fs::read_to_string(plugin.dir.with_file_name("trust.json")).unwrap();
        assert!(saved.contains(&kelvin_engine::vcs::sha256::hash256_hex_string(before.as_bytes())), "{saved}");
    }

    fn an_edit_cannot_keep_trust(file: &Path, plugin: &Plugin, edited: &str) {
        if trust_in(file, &plugin.dir).is_err() {
            assert!(check_in(file, plugin).is_err());
            return;
        }
        check_in(file, plugin).unwrap();
        put(plugin, edited, "CHANGED = 'after trust'\n");
        assert!(check_in(file, plugin).is_err(), "{edited} changed and the plugin stayed trusted");
    }

    #[test]
    fn an_entry_in_a_folder_named_like_finder_data_is_covered() {
        for (name, folder) in [("ds-folder", ".DS_Store"), ("ds-folder-case", ".ds_store")] {
            let entry = format!("{folder}/main.py");
            let (file, plugin) = project_plugin_at(name, &entry);
            an_edit_cannot_keep_trust(&file, &plugin, &entry);
        }
    }

    #[test]
    fn an_entry_that_is_a_cache_file_is_covered() {
        for (name, entry) in [("cache-entry", "__pycache__/main.v1.pyc"), ("cache-entry-case", "__PyCache__/main.v1.PYC")] {
            let (file, plugin) = project_plugin_at(name, entry);
            an_edit_cannot_keep_trust(&file, &plugin, entry);
        }
    }

    #[test]
    fn a_link_into_a_folder_named_like_finder_data_is_covered() {
        let (file, plugin) = project_plugin("ds-link");
        put(&plugin, ".DS_Store/helper.py", "x = 1\n");
        link_dir(&plugin.dir.join(".DS_Store"), &plugin.dir.join("lib"));
        an_edit_cannot_keep_trust(&file, &plugin, ".DS_Store/helper.py");
    }

    #[test]
    fn an_entry_in_repository_data_is_covered() {
        for (name, entry) in [("git-entry", ".git/main.py"), ("git-entry-case", ".GIT/main.py")] {
            let (file, plugin) = project_plugin_at(name, entry);
            an_edit_cannot_keep_trust(&file, &plugin, entry);
        }
    }

    #[test]
    fn a_link_into_a_place_that_is_not_hashed_is_refused_by_name() {
        for (name, place) in [("into-git", ".git"), ("into-git-case", ".Git"), ("into-cache", "__pycache__")] {
            let (file, plugin) = project_plugin(name);
            put(&plugin, &format!("{place}/inner/a.py"), "x = 1\n");
            link_dir(&plugin.dir.join(place).join("inner"), &plugin.dir.join("lib"));
            let failure = trust_in(&file, &plugin.dir).unwrap_err();
            assert!(failure.target.ends_with("lib") && failure.cause.contains(place) && failure.cause.contains("inner"), "{failure:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_file_from_a_skipped_place_is_refused() {
        for (name, target) in [("file-into-git", ".git/x.py"), ("file-into-cache", "__pycache__/x.v1.pyc"), ("file-into-finder", ".DS_Store")] {
            let (file, plugin) = project_plugin(name);
            put(&plugin, target, "x = 1\n");
            std::os::unix::fs::symlink(plugin.dir.join(target), plugin.dir.join("helper.py")).unwrap();
            let failure = trust_in(&file, &plugin.dir).unwrap_err();
            assert!(failure.target.ends_with("helper.py") && failure.cause.contains(target), "{failure:?}");
        }
    }

    #[test]
    fn an_unreadable_trust_list_is_kept_aside_before_it_is_replaced() {
        let (file, plugin) = project_plugin("damaged");
        std::fs::write(&file, "not json").unwrap();
        assert!(check_in(&file, &plugin).is_err(), "an unreadable list trusts nobody");
        trust_in(&file, &plugin.dir).unwrap();
        check_in(&file, &plugin).unwrap();
        let asides = |file: &Path| {
            std::fs::read_dir(file.parent().unwrap())
                .unwrap()
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.file_name().is_some_and(|name| name.to_string_lossy().contains(".unreadable-")))
                .collect::<Vec<_>>()
        };
        let found = asides(&file);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(std::fs::read(&found[0]).unwrap(), b"not json");
        std::fs::write(&file, "not json").unwrap();
        trust_in(&file, &plugin.dir).unwrap();
        assert_eq!(asides(&file).len(), 1, "the same damage reuses its aside");
    }

    #[test]
    fn a_trust_list_with_one_bad_entry_is_unreadable_and_kept_aside() {
        let (file, plugin) = project_plugin("one-bad-entry");
        trust_in(&file, &plugin.dir).unwrap();
        let mut saved: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        saved["trusted"].as_array_mut().unwrap().push(serde_json::json!({ "bad": 1 }));
        let damaged = serde_json::to_vec(&saved).unwrap();
        std::fs::write(&file, &damaged).unwrap();
        trust_in(&file, &plugin.dir).unwrap();
        let asides: Vec<PathBuf> = std::fs::read_dir(file.parent().unwrap())
            .unwrap()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.file_name().is_some_and(|name| name.to_string_lossy().contains(".unreadable-")))
            .collect();
        assert_eq!(asides.len(), 1, "{asides:?}");
        assert_eq!(std::fs::read(&asides[0]).unwrap(), damaged);
        check_in(&file, &plugin).unwrap();
    }

    #[test]
    fn an_entry_spelled_in_another_case_is_still_the_hashed_file() {
        let (file, plugin) = project_plugin_at("entry-case", "Lib/Main.py");
        if plugin.dir.join("lib/main.py").is_file() {
            let manifest = manifest_of("lib/main.py");
            std::fs::write(plugin.dir.join("kelvin-plugin.toml"), &manifest).unwrap();
            trust_in(&file, &plugin.dir).unwrap();
        }
    }
}
