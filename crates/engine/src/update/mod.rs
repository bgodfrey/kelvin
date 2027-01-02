mod bundle;
mod fetch;
#[cfg(test)]
mod gate;
mod journal;
mod side;
mod swap;
mod target;
mod trust;
mod unpack;

use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use ed25519_compact::PublicKey;
use serde::{Deserialize, Serialize};

use crate::update_check::{self, Asset, Release};
use journal::Work;

pub use target::{BUNDLE_ID, INVENTORY as PACKAGE_INVENTORY, MARKER as PACKAGE_MARKER, foreign as unlisted_entries, write_inventory};
pub use trust::sign_sums;
pub(crate) use kelvin_launcher::version::valid_version;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ready {
    pub version: String,
    pub root: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    Manual(String),
    Rejected(String),
    Interrupted(String),
}

impl std::fmt::Display for Failure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (Failure::Manual(reason) | Failure::Rejected(reason) | Failure::Interrupted(reason)) = self;
        formatter.write_str(reason)
    }
}

pub fn stable_cli(program: &Path) -> PathBuf {
    if cfg!(target_os = "macos") {
        return program.to_path_buf();
    }
    if let Some(image) = target::appimage_of(program) {
        return image;
    }
    target::detect(program).map_or_else(|_| program.to_path_buf(), |install| kelvin_launcher::layout::cli_launcher(&install.root))
}

pub(crate) fn release_reply(url: &str) -> Result<(u16, Vec<u8>), String> {
    fetch::api_reply(url)
}

pub fn local_source() -> Result<Option<PathBuf>, String> {
    let Some(folder) = std::env::var_os("KELVIN_UPDATE_SOURCE").filter(|folder| !folder.is_empty()) else { return Ok(None) };
    if !cfg!(debug_assertions) && std::env::var_os("KELVIN_ALLOW_UPDATE_SOURCE").is_none_or(|allowed| allowed != "1") {
        return Err("KELVIN_UPDATE_SOURCE is refused in a release build unless KELVIN_ALLOW_UPDATE_SOURCE=1 is set".to_owned());
    }
    Ok(Some(folder.into()))
}

pub fn local_release(folder: &Path) -> Result<Release, String> {
    let reply = std::fs::read(folder.join("release.json")).map_err(|error| format!("{}: {error}", folder.join("release.json").display()))?;
    let mut release = update_check::release_of(&reply)?;
    let mut assets = Vec::new();
    for entry in std::fs::read_dir(folder).map_err(|error| format!("{}: {error}", folder.display()))?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name != "release.json" && entry.file_type().is_ok_and(|kind| kind.is_file()) {
            assets.push(Asset { url: format!("file:{}", entry.path().display()), name });
        }
    }
    release.assets = assets;
    Ok(release)
}

fn trusted_key() -> Result<PublicKey, String> {
    match (local_source()?, std::env::var("KELVIN_UPDATE_PUBLIC_KEY")) {
        (Some(_), Ok(hex)) => trust::public_key(&hex),
        _ => Ok(trust::compiled_key()),
    }
}

fn current() -> Option<(target::Install, Work)> {
    let install = target::detect(&std::env::current_exe().ok()?).ok()?;
    let work = Work(install.state.clone());
    Some((install, work))
}

fn find<'a>(release: &'a Release, name: &str) -> Option<&'a Asset> {
    release.assets.iter().find(|asset| asset.name == name)
}

fn forget(path: &Path) {
    if let Err(error) = swap::remove(path) {
        eprintln!("kelvin: {error}");
    }
}

fn write_file(path: &Path, bytes: &[u8]) -> Result<(), Failure> {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".new");
    let temporary = path.with_file_name(name);
    std::fs::write(&temporary, bytes).and_then(|()| std::fs::rename(&temporary, path)).map_err(|error| Failure::Interrupted(format!("{}: {error}", path.display())))
}

struct Context<'a> {
    running: &'a str,
    install: &'a target::Install,
    work: &'a Work,
    key: &'a PublicKey,
    stop: &'a AtomicBool,
    chunk: u64,
    pauses: &'a [Duration],
    heard: &'a dyn Fn(u64, u64),
}

#[cfg(target_os = "macos")]
fn unpack_download(folder: &Path, file: &Path, expected: &str, release: &Release, work: &Work) -> Result<(), Failure> {
    match unpack::inspect(file, &work.0) {
        Ok(version) if version == release.version => {
            if let Err(error) = bundle::unpack_early(folder, file, expected, &version, &work.0, unpack::extract) {
                eprintln!("kelvin: the update unpacks when it installs: {error}");
            }
            Ok(())
        }
        Ok(version) => {
            forget(folder);
            Err(Failure::Rejected(format!("the package says it is version {version}, not {}", release.version)))
        }
        Err(fault) if fault.refuses() => {
            forget(folder);
            Err(Failure::Rejected(fault.to_string()))
        }
        Err(fault) => Err(Failure::Interrupted(fault.to_string())),
    }
}

#[cfg(not(target_os = "macos"))]
fn unpack_download(folder: &Path, file: &Path, expected: &str, release: &Release, _work: &Work) -> Result<(), Failure> {
    if let Err(failure) = side::stage(folder, file, expected, &release.version) {
        if matches!(failure, Failure::Rejected(_)) {
            forget(folder);
        }
        return Err(failure);
    }
    forget(file);
    Ok(())
}

fn prepare_in(release: &Release, context: &Context) -> Result<Ready, Failure> {
    let Context { running, install, work, key, stop, chunk, pauses, heard } = *context;
    if !valid_version(&release.version) {
        return Err(Failure::Rejected(format!("{} is not a version number", release.version)));
    }
    if !update_check::is_newer(release, running) {
        return Err(Failure::Interrupted(format!("{} is not newer than {running}", release.version)));
    }
    let name = unpack::ASSET.ok_or_else(|| Failure::Manual("there is no automatic update for this computer".to_owned()))?;
    let archive = find(release, name).ok_or_else(|| Failure::Manual(format!("this release has no download for this computer ({name})")))?;
    let (Some(sums), Some(signature)) = (find(release, trust::SUMS), find(release, trust::SIGNATURE)) else {
        return Err(Failure::Manual("this release was not signed for automatic updates".to_owned()));
    };
    let sums_bytes = fetch::small(sums).map_err(Failure::Interrupted)?;
    let signature_bytes = fetch::small(signature).map_err(Failure::Interrupted)?;
    trust::verify_sums(&sums_bytes, &signature_bytes, key).map_err(Failure::Rejected)?;
    let expected = trust::expected_hash(&String::from_utf8_lossy(&sums_bytes), name).map_err(Failure::Rejected)?;

    std::fs::create_dir_all(&work.0).map_err(|error| Failure::Interrupted(format!("{}: {error}", work.0.display())))?;
    let Some(_slot) = journal::download_slot(work).map_err(Failure::Interrupted)? else {
        return Err(Failure::Interrupted("another copy of Kelvin is downloading an update".to_owned()));
    };
    let folder = work.0.join(&release.version);
    std::fs::create_dir_all(&folder).map_err(|error| Failure::Interrupted(format!("{}: {error}", folder.display())))?;
    write_file(&folder.join(trust::SUMS), &sums_bytes)?;
    write_file(&folder.join(trust::SIGNATURE), &signature_bytes)?;
    let file = folder.join(name);
    let staged = !cfg!(target_os = "macos") && side::staged(&folder, &expected, &release.version);
    if !staged && !(file.is_file() && trust::hash_of(&file).is_ok_and(|hash| hash == expected)) {
        forget(&file);
        let incoming = folder.join("incoming");
        let resumed = folder.join("incoming.part").exists();
        let fetched = || {
            fetch::download(archive, &incoming, stop, chunk, pauses, heard).map_err(Failure::Interrupted)?;
            side::failpoint("downloaded");
            trust::hash_of(&incoming).map_err(Failure::Interrupted)
        };
        let mut hash = fetched()?;
        if hash != expected && resumed {
            forget(&incoming);
            hash = fetched()?;
        }
        if hash != expected {
            forget(&folder);
            return Err(Failure::Rejected(format!("{name} does not match its checksum in SHA256SUMS")));
        }
        std::fs::rename(&incoming, &file).map_err(|error| Failure::Interrupted(format!("{}: {error}", file.display())))?;
        side::failpoint("archive-verified");
    }
    if !staged {
        heard(1, 1);
        unpack_download(&folder, &file, &expected, release, work)?;
    }
    let ready = Ready { version: release.version.clone(), root: install.root.clone() };
    let json = serde_json::to_vec(&ready).map_err(|error| Failure::Interrupted(error.to_string()))?;
    write_file(&folder.join("ready.json"), &json)?;
    side::failpoint("ready-written");
    Ok(ready)
}

pub fn prepare(release: &Release, stop: &AtomicBool, heard: &dyn Fn(u64, u64)) -> Result<Ready, Failure> {
    if crate::flatpak::running() {
        return Err(Failure::Manual("Flatpak updates it. Run `flatpak update dev.kelvin.Kelvin` or use your software center".to_owned()));
    }
    let exe = std::env::current_exe().map_err(|error| Failure::Manual(error.to_string()))?;
    if target::appimage_of(&exe).is_some() {
        return Err(Failure::Manual("it runs from an AppImage. Download the new AppImage from the release page and use it in place of this one".to_owned()));
    }
    let install = target::detect(&exe).map_err(Failure::Manual)?;
    target::writable(&install).map_err(Failure::Manual)?;
    let work = Work(install.state.clone());
    let key = trusted_key().map_err(Failure::Rejected)?;
    let running = update_check::running();
    let result = prepare_in(release, &Context { running: &running, install: &install, work: &work, key: &key, stop, chunk: fetch::CHUNK, pauses: &fetch::PAUSES, heard });
    if let Err(Failure::Rejected(reason)) = &result {
        swap::refuse(&work.refused(), &release.version, reason);
    }
    result
}

fn refused_versions(work: &Work) -> Vec<String> {
    refusals_in(work).into_iter().map(|(version, _)| version).collect()
}

fn refusals_in(work: &Work) -> Vec<(String, String)> {
    let Ok(text) = std::fs::read_to_string(work.refused()) else { return Vec::new() };
    text.lines().filter_map(|line| line.split_once('\t')).map(|(version, reason)| (version.to_owned(), reason.to_owned())).collect()
}

pub fn refusals() -> Vec<(String, String)> {
    current().map(|(_, work)| refusals_in(&work)).unwrap_or_default()
}

fn newest_first(a: &Ready, b: &Ready) -> Ordering {
    if update_check::is_later(&a.version, &b.version) {
        Ordering::Greater
    } else if update_check::is_later(&b.version, &a.version) {
        Ordering::Less
    } else {
        Ordering::Equal
    }
}

fn remembered_in(work: &Work, root: &Path, running: &str) -> Option<Ready> {
    let name = if cfg!(target_os = "macos") { unpack::ASSET? } else { "unit" };
    let refused = refused_versions(work);
    std::fs::read_dir(&work.0)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let version = entry.file_name().into_string().ok()?;
            if !valid_version(&version) || !update_check::is_later(&version, running) || refused.contains(&version) {
                return None;
            }
            let ready: Ready = serde_json::from_slice(&std::fs::read(entry.path().join("ready.json")).ok()?).ok()?;
            (ready.version == version && ready.root == root && std::fs::symlink_metadata(entry.path().join(name)).is_ok()).then_some(ready)
        })
        .max_by(newest_first)
}

pub fn remembered(running: &str) -> Option<Ready> {
    let (install, work) = current()?;
    let held = side::held(&install, running);
    remembered_in(&work, &install.root, &held)
}

pub fn open_elsewhere() -> bool {
    cfg!(target_os = "macos") && current().is_some_and(|(install, _)| bundle::open_elsewhere(&install.root))
}

pub fn install(ready: &Ready, relaunch: Option<Vec<String>>) -> Result<(), Failure> {
    let (install, work) = current().ok_or_else(|| Failure::Manual("this program is not an installed Kelvin package".to_owned()))?;
    if install.root != ready.root || !valid_version(&ready.version) {
        return Err(Failure::Interrupted("the downloaded update no longer fits this install".to_owned()));
    }
    if cfg!(target_os = "macos") { bundle::install(&install, &work, ready, relaunch) } else { side::install(&install, &work, &update_check::running(), ready, relaunch) }
}

pub fn stopped() -> Option<(String, String)> {
    let (_, work) = current()?;
    let text = std::fs::read_to_string(work.stopped()).ok()?;
    forget(&work.stopped());
    text.split_once('\t').map(|(version, reason)| (version.to_owned(), reason.to_owned()))
}

pub fn open_again(version: &str, reason: &str, arguments: &[String]) -> Result<(), Failure> {
    let (install, work) = current().ok_or_else(|| Failure::Manual("this program is not an installed Kelvin package".to_owned()))?;
    swap::stopped(&work, version, reason);
    if cfg!(target_os = "macos") {
        let program = target::app_program(&install.root);
        swap::spawn_detached(&program, arguments, None, None).map(|_| ()).map_err(|error| Failure::Interrupted(format!("{}: {error}", program.display())))
    } else {
        side::start(&install, &update_check::running(), arguments)
    }
}

pub fn run_helper(args: &[String]) -> i32 {
    let outcome = match args {
        [id] if journal::valid_id(id) && cfg!(target_os = "macos") => trusted_key().and_then(|key| bundle::run_helper(id, &key)),
        _ => Err("this command runs only for an update of the app on a Mac, started by Kelvin itself".to_owned()),
    };
    match outcome {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("kelvin update: {error}");
            1
        }
    }
}

pub fn recover() {
    let Some((install, work)) = current() else { return };
    if cfg!(target_os = "macos") {
        bundle::recover(&install, &work);
    } else {
        side::tidy(&install, &work, &update_check::running());
    }
}

pub fn begin_launch(running: &str) {
    let Some((install, work)) = current() else { return };
    if cfg!(target_os = "macos") {
        bundle::begin_launch(&install, &work);
    } else {
        side::begin(&install, running);
    }
}

pub fn forwarded() {
    if let Some((install, _)) = current().filter(|_| !cfg!(target_os = "macos")) {
        side::forwarded(&install, &update_check::running());
    }
}

pub fn present() -> Result<(), String> {
    let Some((install, _)) = current() else { return Ok(()) };
    if cfg!(target_os = "macos") { bundle::hold(&install.root) } else { side::join(&install, &update_check::running()) }
}

pub fn started() {
    if let Some((install, _)) = current().filter(|_| !cfg!(target_os = "macos")) {
        side::confirm(&install, &update_check::running());
    }
}

pub fn tidy(running: &str) {
    let Some((install, work)) = current() else { return };
    if cfg!(target_os = "macos") { bundle::tidy(&work, running) } else { side::tidy(&install, &work, running) }
}

pub fn notices() -> Vec<String> {
    current().filter(|_| !cfg!(target_os = "macos")).map(|(install, _)| side::notices(&install)).unwrap_or_default()
}

#[cfg(all(test, not(target_os = "macos")))]
pub(self) mod tests;
