use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, mpsc};

use kelvin_engine::update::{self, Failure, Ready};
use kelvin_engine::update_check::{self, Asset, DOWNLOADS, Release};
use rune::{Cursor, El, Tx, Waker, el, row, spacer, text};
use rune_kit::glyphs;
use serde_json::{Value, json};

use crate::shell::State;
use crate::shell::feedback::Kind;
use crate::shell::progress::progress_row;
use crate::shell::chrome::{Weight, button, icon_button, surface};
use crate::theme::{motion, radius, size, space, step, text as ty};

const FILE: &str = "kelvin.json";
const RUNNING: &str = env!("CARGO_PKG_VERSION");
const CARD_W: f32 = 320.0;
const CHECK_EVERY: f64 = 60.0 * 60.0;

struct Work {
    receive: mpsc::Receiver<Result<Ready, Failure>>,
    by_user: bool,
    stop: Arc<AtomicBool>,
    percent: Arc<AtomicU8>,
    drawn: u8,
}

impl Work {
    fn new(receive: mpsc::Receiver<Result<Ready, Failure>>, by_user: bool) -> Work {
        Work { receive, by_user, stop: Arc::new(AtomicBool::new(false)), percent: Arc::default(), drawn: 0 }
    }
}

#[derive(Default)]
pub struct Updates {
    pub found: Option<Release>,
    pub card: bool,
    pub ready: Option<Ready>,
    asked_for_it: bool,
    choices: Option<(bool, bool)>,
    offer: bool,
    settings: Option<PathBuf>,
    manual: Option<String>,
    stopped: Option<String>,
    shown: Vec<(String, std::mem::Discriminant<Mode>)>,
    next_check: Option<f64>,
    news: Option<(String, String)>,
    asked: Option<(mpsc::Receiver<Release>, PathBuf)>,
    work: Option<Work>,
    waker: Option<Waker>,
}

fn read(dir: &Path) -> Value {
    crate::kelvin_json::read(dir)
}

pub fn section(dir: &Path, name: &str) -> serde_json::Map<String, Value> {
    read(dir).get(name).and_then(Value::as_object).cloned().unwrap_or_default()
}

pub fn remember_in(dir: &Path, name: &str, key: &str, value: Value) {
    remember_many(dir, name, [(key, value)]);
}

pub fn remember_many<'a>(dir: &Path, name: &str, values: impl IntoIterator<Item = (&'a str, Value)>) {
    if let Err(error) = crate::kelvin_json::update(dir, |settings| {
        let section = crate::kelvin_json::section_mut(settings, name);
        for (key, value) in values {
            section[key] = value;
        }
    }) {
        eprintln!("kelvin: the {name} setting could not be saved to {FILE}: {error}");
    }
}

fn remember(dir: &Path, key: &str, value: Value) {
    remember_in(dir, "update", key, value);
}

fn remembered(settings: &Value) -> Option<Release> {
    let release = settings.pointer("/update/release")?;
    let notes = release["notes"].as_array().map(|notes| notes.iter().filter_map(Value::as_str).map(str::to_owned).collect()).unwrap_or_default();
    let assets = release["assets"]
        .as_array()
        .map(|assets| assets.iter().filter_map(|asset| Some(Asset { name: asset["name"].as_str()?.to_owned(), url: asset["url"].as_str().filter(|url| url.starts_with(DOWNLOADS))?.to_owned() })).collect())
        .unwrap_or_default();
    Some(Release { version: release["version"].as_str()?.to_owned(), page: release["page"].as_str()?.to_owned(), notes, assets })
}

fn remembered_json(release: &Release) -> Value {
    let assets: Vec<Value> = release.assets.iter().map(|asset| json!({ "name": asset.name, "url": asset.url })).collect();
    json!({ "version": release.version, "page": release.page, "notes": release.notes, "assets": assets })
}

fn flag(dir: &Path, pointer: &str) -> bool {
    crate::kelvin_json::try_read(dir).is_ok_and(|settings| settings.pointer(pointer).and_then(Value::as_bool) != Some(false))
}

pub fn allowed(dir: &Path) -> bool {
    flag(dir, "/update/enabled")
}

fn set_answer(dir: &Path, allowed: bool) {
    remember(dir, "enabled", json!(allowed));
}

pub fn installs_by_itself(dir: &Path) -> bool {
    flag(dir, "/update/install")
}

fn set_installs_by_itself(dir: &Path, on: bool) {
    remember(dir, "install", json!(on));
}

pub fn save_choices(dir: &Path, updates: (bool, bool), installs: (bool, bool)) {
    if updates.0 != updates.1 {
        set_answer(dir, updates.0);
    }
    if installs.0 != installs.1 {
        set_installs_by_itself(dir, installs.0);
    }
}

pub fn start(updates: &mut Updates, waker: Waker) {
    if kelvin_engine::flatpak::running() || crate::dialogs::session_only() || kelvin_engine::offline::network_is_forbidden() {
        return;
    }
    let Some(dir) = kelvin_engine::project::user_settings_dir() else { return };
    if allowed(&dir) {
        updates.ready = update::remembered(&update_check::running());
        updates.news = news(&dir);
        if let Err(error) = std::thread::Builder::new().name("kelvin-update-tidy".into()).spawn(|| update::tidy(&update_check::running())) {
            eprintln!("kelvin: the cleanup of old versions did not start: {error}");
        }
        if updates.news.is_none() {
            updates.news = update::notices().into_iter().next().map(|text| ("Kelvin kept an old folder".to_owned(), text));
        }
    }
    check(updates, &dir, waker, update_check::latest_release);
    show_once(updates);
}

fn news(dir: &Path) -> Option<(String, String)> {
    let running = update_check::running();
    if let Some((version, reason)) = update::stopped().filter(|(version, _)| update_check::is_later(version, &running)) {
        return Some(("Kelvin did not update".to_owned(), format!("Kelvin {version} was not installed: {reason}. This copy stays on version {running}.")));
    }
    let (version, reason) = update::refusals().into_iter().last()?;
    let told = read(dir).pointer("/update/told").and_then(Value::as_str).map(str::to_owned);
    if told.as_deref() == Some(version.as_str()) || !update_check::is_later(&version, &running) {
        return None;
    }
    remember(dir, "told", json!(version));
    Some(("Kelvin did not update".to_owned(), format!("Kelvin {version} was not installed: {reason}. This copy stays on version {running}.")))
}

fn check(updates: &mut Updates, dir: &Path, waker: Waker, ask: impl FnOnce() -> Result<Release, String> + Send + 'static) {
    if !allowed(dir) {
        return;
    }
    let settings = read(dir);
    let running = update_check::running();
    updates.waker = Some(waker.clone());
    updates.offer = !installs_by_itself(dir);
    updates.settings = Some(dir.to_path_buf());
    updates.found = remembered(&settings).filter(|release| update_check::is_newer(release, &running));
    if updates.found.is_some() {
        decide(updates);
    }
    ask_for_release(updates, dir, waker, ask);
}

pub fn check_again(updates: &mut Updates, now: f64, tx: &mut Tx) {
    let (Some(dir), Some(waker)) = (updates.settings.clone(), updates.waker.clone()) else { return };
    let due = *updates.next_check.get_or_insert(now + CHECK_EVERY);
    if now < due {
        tx.wake_at(due);
        return;
    }
    updates.next_check = Some(now + CHECK_EVERY);
    tx.wake_at(now + CHECK_EVERY);
    if updates.asked.is_none() && wanted(updates.choices, &dir).0 {
        ask_for_release(updates, &dir, waker, update_check::latest_release);
    }
}

fn ask_for_release(updates: &mut Updates, dir: &Path, waker: Waker, ask: impl FnOnce() -> Result<Release, String> + Send + 'static) {
    let (send, receive) = mpsc::channel();
    updates.asked = Some((receive, dir.to_path_buf()));
    let started = std::thread::Builder::new().name("kelvin-update-check".into()).spawn(move || match ask() {
        Ok(release) => {
            if send.send(release).is_ok() {
                waker();
            }
        }
        Err(error) => eprintln!("kelvin: the update check got no answer: {error}"),
    });
    if let Err(error) = started {
        eprintln!("kelvin: the update check did not start: {error}");
    }
}

fn decide(updates: &mut Updates) {
    let Some(release) = updates.found.clone() else { return };
    if !agreed_to_download(updates.choices, updates.settings.as_deref()) || updates.ready.as_ref().is_some_and(|ready| ready.version == release.version) || update::refusals().iter().any(|(version, _)| *version == release.version) {
        return;
    }
    begin_download(updates, release, false);
}

fn begin_download(updates: &mut Updates, release: Release, by_user: bool) {
    if let Some(work) = updates.work.as_mut() {
        work.by_user |= by_user;
        return;
    }
    updates.manual = None;
    updates.stopped = None;
    let (send, receive) = mpsc::channel();
    let waker = updates.waker.clone();
    let work = Work::new(receive, by_user);
    let (stop, percent) = (work.stop.clone(), work.percent.clone());
    let started = std::thread::Builder::new().name("kelvin-update-download".into()).spawn(move || {
        let result = update::prepare(&release, &stop, &|have, total| {
            percent.store((have * 100 / total.max(1)) as u8, Ordering::Relaxed);
            if let Some(waker) = &waker {
                waker();
            }
        });
        if send.send(result).is_ok()
            && let Some(waker) = waker
        {
            waker();
        }
    });
    match started {
        Ok(_) => updates.work = Some(work),
        Err(error) => eprintln!("kelvin: the update download did not start: {error}"),
    }
}

pub fn stop_automatic_download(updates: &mut Updates) {
    if let Some(work) = updates.work.as_ref().filter(|work| !work.by_user) {
        work.stop.store(true, Ordering::SeqCst);
    }
}

pub fn remember_choices(updates: &mut Updates, enabled: bool, installs: bool) {
    updates.choices = Some((enabled, installs));
    updates.offer = !installs;
}

fn wanted(choices: Option<(bool, bool)>, dir: &Path) -> (bool, bool) {
    choices.unwrap_or_else(|| (allowed(dir), installs_by_itself(dir)))
}

pub fn stop_if_switched_off(updates: &mut Updates, dir: &Path) {
    let (enabled, installs) = wanted(updates.choices, dir);
    if !enabled {
        updates.asked = None;
    }
    if !enabled || !installs {
        stop_automatic_download(updates);
    }
}

fn agreed_to_download(choices: Option<(bool, bool)>, settings: Option<&Path>) -> bool {
    match (choices, settings) {
        (Some((enabled, installs)), _) => enabled && installs,
        (None, Some(dir)) => allowed(dir) && installs_by_itself(dir),
        (None, None) => kelvin_engine::project::user_settings_dir().is_none_or(|dir| allowed(&dir) && installs_by_itself(&dir)),
    }
}

pub fn poll(updates: &mut Updates) -> bool {
    let (choices, settings) = (updates.choices, updates.settings.clone());
    let changed = poll_check(updates) | poll_work(updates, move || agreed_to_download(choices, settings.as_deref()));
    if changed {
        show_once(updates);
    }
    changed
}

fn show_once(updates: &mut Updates) {
    let Some((release, mode)) = mode(updates) else { return };
    let state = (release.version, std::mem::discriminant(&mode));
    if !updates.shown.contains(&state) {
        updates.shown.push(state);
        updates.card = true;
    }
}

fn poll_check(updates: &mut Updates) -> bool {
    let Some((receive, dir)) = &updates.asked else { return false };
    let release = match receive.try_recv() {
        Ok(release) => release,
        Err(mpsc::TryRecvError::Empty) => return false,
        Err(mpsc::TryRecvError::Disconnected) => {
            updates.asked = None;
            return false;
        }
    };
    if !wanted(updates.choices, dir).0 {
        updates.asked = None;
        return false;
    }
    remember(dir, "release", remembered_json(&release));
    updates.asked = None;
    updates.found = Some(release).filter(|release| update_check::is_newer(release, &update_check::running()));
    decide(updates);
    updates.found.is_some()
}

fn poll_work(updates: &mut Updates, agreed: impl Fn() -> bool) -> bool {
    let Some(work) = &mut updates.work else { return false };
    let result = match work.receive.try_recv() {
        Ok(result) => result,
        Err(mpsc::TryRecvError::Empty) => {
            let percent = work.percent.load(Ordering::Relaxed);
            return std::mem::replace(&mut work.drawn, percent) != percent;
        }
        Err(mpsc::TryRecvError::Disconnected) => Err(Failure::Interrupted("the download thread ended".to_owned())),
    };
    let (by_user, cancelled) = (work.by_user, work.stop.load(Ordering::SeqCst));
    updates.work = None;
    match result {
        Ok(ready) if by_user || agreed() => {
            updates.asked_for_it |= by_user;
            updates.ready = Some(ready);
        }
        Ok(_) => {}
        Err(Failure::Manual(reason)) => updates.manual = Some(reason),
        Err(Failure::Rejected(reason)) => {
            kelvin_engine::usage::report(kelvin_engine::usage::Seen::Failed(kelvin_engine::usage::Fault::Update));
            let version = updates.found.take().map_or_else(String::new, |release| release.version);
            updates.card = false;
            updates.news = Some(("Kelvin did not update".to_owned(), format!("Kelvin {version} was not installed: {reason}. The download was deleted and this copy stays on version {RUNNING}.")));
        }
        Err(Failure::Interrupted(reason)) => {
            eprintln!("kelvin: the update download stopped: {reason}");
            updates.stopped = (!cancelled).then_some(reason);
            updates.card |= by_user;
        }
    }
    true
}

pub fn announce(s: &mut State) -> bool {
    let Some((title, detail)) = s.updates.news.take() else { return false };
    s.say(Kind::Refusal { near: None }, title, detail);
    true
}

pub fn ready_scene(s: &mut State) {
    scene(&mut s.updates, true);
}

pub fn welcome_scene(s: &mut State) {
    crate::project_manager::welcome::scene(s);
    ready_scene(s);
}

pub fn downloading_scene(s: &mut State) {
    welcome_scene(s);
    s.updates.ready = None;
    let (send, receive) = mpsc::channel();
    std::mem::forget(send);
    s.updates.work = Some(Work { drawn: 45, percent: Arc::new(AtomicU8::new(45)), ..Work::new(receive, false) });
}

pub fn stopped_scene(s: &mut State) {
    manual_scene(s);
    s.updates.manual = None;
    s.updates.stopped = Some("the server answered 503".to_owned());
}

pub fn manual_scene(s: &mut State) {
    scene(&mut s.updates, false);
}

fn scene(updates: &mut Updates, ready: bool) {
    let version = "0.3.0".to_owned();
    updates.found = Some(Release {
        page: format!("https://github.com/hridaya423/kelvin/releases/tag/v{version}"),
        notes: vec!["What changed is listed on the release page.".to_owned(), "The update installs when Kelvin restarts.".to_owned()],
        assets: Vec::new(),
        version: version.clone(),
    });
    if ready {
        updates.ready = Some(Ready { version, root: PathBuf::from("Kelvin") });
    } else {
        updates.manual = Some("the folder C:\\Program Files is not writable".to_owned());
    }
    updates.card = true;
}

fn remind_later(s: &mut State) {
    s.updates.card = false;
    if s.updates.ready.is_none() && s.updates.work.is_none() {
        s.updates.found = None;
    }
}

fn open_release_page(s: &mut State) {
    s.updates.card = false;
    let Some(release) = &s.updates.found else { return };
    let page = release.page.clone();
    if !crate::remote_symbols::open_in_browser(&page) {
        s.say(Kind::Refusal { near: None }, "Update", format!("The release page could not be opened: {page}"));
    }
}

fn download_now(s: &mut State) {
    if let Some(release) = s.updates.found.clone() {
        begin_download(&mut s.updates, release, true);
    }
}

fn restart_now(s: &mut State) {
    if update::open_elsewhere() {
        s.say(Kind::Refusal { near: None }, "Kelvin cannot update yet", "Another Kelvin window is open or a kelvin command is running. Close it, then choose Restart now again. If you see no other window, end agent sessions that started before the last update.".to_owned());
        return;
    }
    s.updates.card = false;
    crate::shell::leaving::restart(s);
}

fn consents(dir: Option<&Path>, relaunch: bool, asked_for_it: bool, choices: Option<(bool, bool)>) -> bool {
    relaunch
        || dir.is_none_or(|dir| {
            let (enabled, installs) = wanted(choices, dir);
            enabled && (installs || asked_for_it)
        })
}

pub fn plan(s: &mut State, accepted: Option<Ready>) -> Option<(Ready, Option<Vec<String>>)> {
    let relaunch = accepted.is_some();
    if rune::is_headless() || !consents(kelvin_engine::project::user_settings_dir().as_deref(), relaunch, s.updates.asked_for_it, s.updates.choices) {
        return None;
    }
    let ready = match accepted {
        Some(accepted) => {
            if s.updates.ready.as_ref() == Some(&accepted) {
                s.updates.ready = None;
            }
            accepted
        }
        None => s.updates.ready.take()?,
    };
    let reopen = s.manager.project().filter(|project| project.is_file()).map(|project| vec![project.to_string_lossy().into_owned()]);
    Some((ready, relaunch.then(|| reopen.unwrap_or_default())))
}

pub fn finish(plan: Option<(Ready, Option<Vec<String>>)>) {
    let Some((ready, relaunch)) = plan else { return };
    let Err(error) = install(&ready, relaunch.clone()) else { return };
    eprintln!("kelvin: the update could not be installed: {error}");
    if let Some(arguments) = relaunch
        && let Err(error) = update::open_again(&ready.version, &error.to_string(), &arguments)
    {
        eprintln!("kelvin: Kelvin did not open again: {error}");
    }
}

#[cfg(not(test))]
fn install(ready: &Ready, relaunch: Option<Vec<String>>) -> Result<(), Failure> {
    update::install(ready, relaunch)
}

#[cfg(test)]
thread_local! {
    static INSTALLED: std::cell::RefCell<Vec<(String, Option<Vec<String>>)>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(test)]
fn install(ready: &Ready, relaunch: Option<Vec<String>>) -> Result<(), Failure> {
    INSTALLED.with(|installed| installed.borrow_mut().push((ready.version.clone(), relaunch)));
    Ok(())
}

#[cfg(test)]
pub(crate) fn installed() -> Vec<(String, Option<Vec<String>>)> {
    INSTALLED.with(|installed| installed.borrow().clone())
}

#[cfg(test)]
pub(crate) fn ready_for_tests(version: &str) -> Ready {
    Ready { version: version.to_owned(), root: PathBuf::from("Kelvin") }
}

#[cfg(test)]
pub(crate) fn automatic_download_for_tests(updates: &mut Updates) -> Arc<AtomicBool> {
    let (_send, receive) = mpsc::channel();
    let work = Work::new(receive, false);
    let stop = work.stop.clone();
    updates.work = Some(work);
    stop
}

enum Mode {
    Ready,
    Downloading,
    Manual(String),
    Offer,
}

fn mode(updates: &Updates) -> Option<(Release, Mode)> {
    if let Some(ready) = &updates.ready {
        let release = updates.found.clone().filter(|found| found.version == ready.version).unwrap_or_else(|| Release { version: ready.version.clone(), page: String::new(), notes: Vec::new(), assets: Vec::new() });
        return Some((release, Mode::Ready));
    }
    let release = updates.found.clone()?;
    let mode = if updates.work.is_some() {
        Mode::Downloading
    } else if let Some(reason) = &updates.manual {
        Mode::Manual(reason.clone())
    } else if updates.offer || updates.stopped.is_some() {
        Mode::Offer
    } else {
        return None;
    };
    Some((release, mode))
}

pub fn card(s: &State) -> Option<El> {
    let (release, mode) = mode(&s.updates)?;
    if !s.updates.card || s.ui.palette_open || crate::shell::modal_open(s) || s.intro.is_some() || s.first_run.is_some() {
        return None;
    }
    let c = &s.theme.c;
    let k = &s.theme.kit;
    let close = icon_button(c, "update-close".to_owned(), &glyphs::CLOSE, space::ICON_BUTTON, false)
        .label("Close")
        .help(if matches!(mode, Mode::Ready) { "Later" } else { "Remind me later" })
        .on_press(|s: &mut State| remind_later(s));
    let notes: Vec<El> = if release.notes.is_empty() {
        vec![text("The release page lists what changed in this version.").font(ty::LABEL).color(c.ink).wrap()]
    } else {
        release.notes.iter().map(|line| text(line).font(ty::LABEL).color(c.ink).wrap()).collect()
    };
    let (title, line) = match &mode {
        Mode::Ready => (format!("Kelvin {} is ready", release.version), if cfg!(target_os = "macos") { "Restart to finish the update. Unsaved changes get the usual save prompt first. Kelvin keeps this version in ~/Library/Application Support/Kelvin/previous until the next update, in case the new one does not open.".to_owned() } else { "Restart to finish the update. Unsaved changes get the usual save prompt first.".to_owned() }),
        Mode::Downloading => (format!("Kelvin {} is available", release.version), "Keep working. Kelvin installs it when you restart.".to_owned()),
        Mode::Manual(reason) => (format!("Kelvin {} is available", release.version), format!("Kelvin cannot update this copy by itself: {reason}. This copy is version {RUNNING}.")),
        Mode::Offer => {
            let line = s.updates.stopped.as_ref().map_or_else(|| format!("This copy is version {RUNNING}. Kelvin downloads the update in the background and installs it when you restart."), |reason| format!("The download did not finish: {reason}. This copy is version {RUNNING}."));
            (format!("Kelvin {} is available", release.version), line)
        }
    };
    let buttons = match &mode {
        Mode::Ready => row().gap(step::S2).pt(step::S1).child(button(k, "update-later", "Later", Weight::Secondary).on_press(remind_later)).child(button(k, "update-install", "Restart now", Weight::Primary).on_press(restart_now)),
        Mode::Downloading => row().gap(step::S2).pt(step::S1).child(button(k, "update-later", "Close", Weight::Secondary).on_press(remind_later)),
        Mode::Manual(_) => row().gap(step::S2).pt(step::S1).child(button(k, "update-later", "Remind me later", Weight::Secondary).on_press(remind_later)).child(button(k, "update-install", "Open release page", Weight::Primary).on_press(open_release_page)),
        Mode::Offer => row().gap(step::S2).pt(step::S1).child(button(k, "update-later", "Remind me later", Weight::Secondary).on_press(remind_later)).child(button(k, "update-install", if s.updates.stopped.is_some() { "Try again" } else { "Download update" }, Weight::Primary).on_press(download_now)),
    };
    Some(
        surface(c)
            .key("update-card")
            .w(CARD_W)
            .px(step::S3)
            .py(step::S3)
            .gap(step::S2)
            .role("status")
            .label(title.clone())
            .transition(motion::rise(motion::MODERATE, motion::MODERATE_EXIT, size::DOT))
            .child(row().gap(step::S2).items_center().child(text(title).font(ty::BODY_STRONG).color(c.ink)).child(spacer()).child(close))
            .children(notes)
            .child(text(line).font(ty::LABEL).color(c.ink).wrap())
            .children(s.updates.work.as_ref().map(|work| match work.drawn {
                100 => progress_row(c, "Unpacking", None, None, None, None),
                percent => progress_row(c, &format!("Downloading \u{b7} {percent}%"), None, Some(f32::from(percent) / 100.0), None, None),
            }))
            .child(buttons),
    )
}

pub fn notice(s: &State) -> Option<El> {
    let (release, mode) = mode(&s.updates)?;
    let c = &s.theme.c;
    let words = match mode {
        Mode::Ready => format!("Restart to update to Kelvin {}", release.version),
        Mode::Downloading => format!("Downloading Kelvin {}", release.version),
        Mode::Manual(_) | Mode::Offer => format!("Kelvin {} is available", release.version),
    };
    Some(
        row().key("status-update")
            .px(step::S1H)
            .h(space::STATUS_H - 4.0)
            .gap(step::S1H)
            .items_center()
            .radius(radius::ROW)
            .hover(c.hover).press(c.pressed)
            .cursor(Cursor::Pointer)
            .role("button")
            .label(words.clone())
            .help("About this update")
            .on_press(|s: &mut State| s.updates.card = !s.updates.card)
            .child(el().size(6.0, 6.0).radius(radius::FULL).fill(c.accent))
            .child(text(words).font(ty::LABEL).color(c.ink)),
    )
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    use super::*;

    fn release(version: &str) -> Release {
        Release { version: version.to_owned(), page: format!("https://github.com/hridaya423/kelvin/releases/tag/v{version}"), notes: Vec::new(), assets: Vec::new() }
    }

    fn settle(updates: &mut Updates) {
        let started = Instant::now();
        while updates.asked.is_some() || updates.work.is_some() {
            poll(updates);
            assert!(started.elapsed() < Duration::from_secs(10), "the check did not end");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn a_settings_file_edited_into_another_shape_does_not_stop_the_start() {
        let dir = crate::test_ref::scratch("update-shape");
        std::fs::create_dir_all(&dir).unwrap();
        for text in ["[]", "{ not json"] {
            std::fs::write(dir.join(FILE), text).unwrap();
            remember(&dir, "checked", json!(7));
            assert_eq!(std::fs::read_to_string(dir.join(FILE)).unwrap(), text, "a file that is not a JSON object is left as it is: {text}");
            assert_eq!(read(&dir).pointer("/update/checked"), None, "reading still answers with defaults: {text}");
            assert!(crate::preferences::appearance::save(&dir, crate::theme::Appearance::Cold).is_err(), "{text}");
            assert_eq!(std::fs::read_to_string(dir.join(FILE)).unwrap(), text, "{text}");
        }
        let text = r#"{"update":5}"#;
        std::fs::write(dir.join(FILE), text).unwrap();
        remember(&dir, "checked", json!(7));
        assert_eq!(read(&dir).pointer("/update/checked"), Some(&json!(7)), "{text}");
        crate::preferences::appearance::save(&dir, crate::theme::Appearance::Cold).unwrap();
        assert_eq!(crate::preferences::appearance::load(&dir), crate::theme::Appearance::Cold, "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_release_that_came_out_after_the_last_check_is_found_at_the_next_start_and_the_preference_switches_the_check_off() {
        let dir = crate::test_ref::scratch("update-notice");
        crate::preferences::appearance::save(&dir, crate::theme::Appearance::Cold).unwrap();
        set_answer(&dir, true);
        let asked = Arc::new(AtomicUsize::new(0));
        let ask = |version: &'static str| {
            let asked = asked.clone();
            move || {
                asked.fetch_add(1, Ordering::SeqCst);
                Ok(release(version))
            }
        };
        let waker: Waker = Arc::new(|| {});

        let mut first = Updates::default();
        check(&mut first, &dir, waker.clone(), ask("99.0.0"));
        settle(&mut first);
        assert_eq!(first.found, Some(release("99.0.0")));

        let mut soon = Updates::default();
        check(&mut soon, &dir, waker.clone(), ask("99.1.0"));
        settle(&mut soon);
        assert_eq!((asked.load(Ordering::SeqCst), soon.found), (2, Some(release("99.1.0"))), "a start right after another one asks again");

        let mut latest = Updates::default();
        check(&mut latest, &dir, waker.clone(), ask(RUNNING));
        settle(&mut latest);
        assert_eq!((asked.load(Ordering::SeqCst), latest.found), (3, None), "the running version is the latest one: no notice");
        assert_eq!(crate::preferences::appearance::load(&dir), crate::theme::Appearance::Cold, "the other settings of kelvin.json stay");

        set_answer(&dir, false);
        let mut off = Updates::default();
        check(&mut off, &dir, waker, ask("99.2.0"));
        settle(&mut off);
        assert_eq!((asked.load(Ordering::SeqCst), off.found), (3, None), "switched off: no request and no notice");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_ready_update_installs_on_a_plain_quit_only_while_the_user_still_agrees_to_it() {
        let dir = crate::test_ref::scratch("update-consent");
        assert!(consents(Some(&dir), false, false, None), "a fresh settings folder: updates and the install switch are on");
        set_installs_by_itself(&dir, false);
        assert!(!consents(Some(&dir), false, false, None), "the install switch was turned off after the download");
        assert!(consents(Some(&dir), false, true, None), "the user pressed Download update");
        assert!(consents(Some(&dir), true, false, None), "Restart now is the answer of the moment");
        set_answer(&dir, false);
        assert!(!consents(Some(&dir), false, true, None), "the user switched the updates off");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_settings_file_that_cannot_be_read_is_no_agreement_to_download_or_to_install() {
        let dir = crate::test_ref::scratch("update-unreadable");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(FILE), "{ not json").unwrap();
        assert!(!allowed(&dir) && !installs_by_itself(&dir), "the defaults are not assumed when the file cannot be read");
        assert!(!consents(Some(&dir), false, true, None), "not even for a download the user asked for");
        assert!(consents(Some(&dir), true, false, None), "pressing Restart now is still the answer of the moment");
        std::fs::remove_file(dir.join(FILE)).unwrap();
        assert!(allowed(&dir) && installs_by_itself(&dir), "no file at all is a fresh start");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn switching_updates_or_installing_by_itself_off_stops_the_download_that_runs_by_itself_and_leaving_them_on_does_not() {
        let dir = crate::test_ref::scratch("update-switch");
        std::fs::create_dir_all(&dir).unwrap();
        for (settings, stopped) in [("{}", false), (r#"{"update":{"enabled":false}}"#, true), (r#"{"update":{"install":false}}"#, true)] {
            std::fs::write(dir.join(FILE), settings).unwrap();
            let (_send, receive) = mpsc::channel();
            let mut updates = Updates { work: Some(Work::new(receive, false)), ..Updates::default() };
            stop_if_switched_off(&mut updates, &dir);
            assert_eq!(updates.work.as_ref().unwrap().stop.load(Ordering::SeqCst), stopped, "{settings}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_download_that_finishes_after_the_user_withdrew_consent_is_dropped_and_one_the_user_asked_for_is_kept() {
        for (by_user, agreed, kept) in [(false, false, false), (false, true, true), (true, false, true)] {
            let (send, receive) = mpsc::channel();
            let mut updates = Updates { found: Some(release("99.0.0")), work: Some(Work::new(receive, by_user)), ..Updates::default() };
            send.send(Ok(ready_for_tests("99.0.0"))).unwrap();
            poll_work(&mut updates, || agreed);
            assert_eq!((updates.ready.is_some(), updates.work.is_none()), (kept, true), "by_user {by_user}, agreed {agreed}");
        }
    }

    #[test]
    fn a_check_that_answers_after_the_user_switched_updates_off_leaves_no_notice_and_no_record() {
        let dir = crate::test_ref::scratch("update-late-check");
        std::fs::create_dir_all(&dir).unwrap();
        for (enabled, noticed) in [(false, false), (true, true)] {
            let (send, receive) = mpsc::channel();
            let mut updates = Updates { offer: true, asked: Some((receive, dir.clone())), ..Updates::default() };
            remember_choices(&mut updates, enabled, false);
            send.send(release("99.0.0")).unwrap();
            poll_check(&mut updates);
            assert_eq!(updates.found.is_some(), noticed, "enabled {enabled}");
            assert_eq!(remembered(&read(&dir)).is_some(), noticed, "enabled {enabled}");
            assert!(updates.asked.is_none());
            let _ = std::fs::remove_file(dir.join(FILE));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_update_that_is_found_after_the_user_withdrew_the_consent_to_install_it_is_not_downloaded_and_one_found_with_consent_is() {
        for (choices, downloads) in [((true, false), false), ((false, true), false), ((true, true), true)] {
            let mut updates = Updates { found: Some(release("99.0.0")), offer: false, ..Updates::default() };
            remember_choices(&mut updates, choices.0, choices.1);
            decide(&mut updates);
            assert_eq!(updates.work.is_some(), downloads, "choices {choices:?}: a window that says no wins over what was read when the check began");
        }
    }

    #[test]
    fn only_a_download_that_the_user_asked_for_counts_as_agreement_to_install_it() {
        for (by_user, agreed) in [(false, false), (true, true)] {
            let (send, receive) = mpsc::channel();
            let mut updates = Updates { found: Some(release("99.0.0")), work: Some(Work::new(receive, by_user)), ..Updates::default() };
            send.send(Ok(ready_for_tests("99.0.0"))).unwrap();
            assert!(poll(&mut updates));
            assert_eq!((updates.ready.is_some(), updates.asked_for_it), (true, agreed), "by_user {by_user}");
            assert!(updates.card, "the card opens by itself once the update can be installed");
        }
    }

    #[test]
    fn a_download_that_fails_by_itself_offers_another_try_and_one_that_was_cancelled_does_not() {
        for (cancelled, offered) in [(false, true), (true, false)] {
            let (send, receive) = mpsc::channel();
            let mut updates = Updates { found: Some(release("99.0.0")), work: Some(Work::new(receive, false)), ..Updates::default() };
            if cancelled {
                stop_automatic_download(&mut updates);
            }
            send.send(Err(Failure::Interrupted("offline".to_owned()))).unwrap();
            poll(&mut updates);
            assert_eq!((updates.card, matches!(mode(&updates), Some((_, Mode::Offer)))), (offered, offered), "cancelled {cancelled}");
        }
    }
}
