use std::cell::Cell;
use std::panic::{AssertUnwindSafe, PanicHookInfo, catch_unwind, resume_unwind, set_hook, take_hook};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use rune::{El, row, spacer, text};
use rune_kit::glyphs;
use serde_json::{Value, json};

use crate::shell::chrome::{Weight, button, icon_button, surface};
use crate::shell::{State, palette::report};
use crate::theme::{motion, size, space, step, text as ty};

const FILE: &str = "kelvin-crash.json";
const WIDTH: f32 = 320.0;
const SHOWN_CHARS: usize = 160;
const TITLE_CHARS: usize = 80;

static LAST: Mutex<Option<Crash>> = Mutex::new(None);
static RECORDED: Mutex<Option<Crash>> = Mutex::new(None);

thread_local! {
    static CONTAINED: Cell<bool> = const { Cell::new(false) };
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Crash {
    pub version: String,
    pub message: String,
    pub place: String,
}

fn cut(words: &str, most: usize) -> String {
    let line = words.lines().next().unwrap_or_default();
    if line.chars().count() <= most { line.to_owned() } else { format!("{}\u{2026}", line.chars().take(most).collect::<String>().trim_end()) }
}

impl Crash {
    fn new(message: String, place: String) -> Crash {
        Crash { version: env!("CARGO_PKG_VERSION").to_owned(), message, place }
    }

    fn of(info: &PanicHookInfo) -> Crash {
        let payload = info.payload();
        let message = payload.downcast_ref::<&str>().map(|text| (*text).to_owned()).or_else(|| payload.downcast_ref::<String>().cloned());
        Crash::new(message.unwrap_or_else(|| "no message".to_owned()), info.location().map(ToString::to_string).unwrap_or_default())
    }

    fn report(&self, what: &str) -> (String, String) {
        let place = if self.place.is_empty() { "unknown" } else { &self.place };
        let body = format!("{what}\n\nError: {}\nPlace: {place}\nVersion: {}\n\nWhat I was doing: ", self.message, self.version);
        (format!("{}: {}", what.trim_end_matches('.'), cut(&self.message, TITLE_CHARS)), body)
    }
}

fn held(crash: &'static Mutex<Option<Crash>>) -> MutexGuard<'static, Option<Crash>> {
    crash.lock().unwrap_or_else(PoisonError::into_inner)
}

fn write(dir: &Path, crash: &Crash) {
    let kept = json!({ "version": crash.version, "message": crash.message, "place": crash.place });
    let written = std::fs::create_dir_all(dir).and_then(|()| kelvin_engine::atomic_file::write(&dir.join(FILE), kept.to_string().as_bytes()));
    match written {
        Ok(()) => *held(&RECORDED) = Some(crash.clone()),
        Err(error) => eprintln!("kelvin: the error could not be saved to {FILE}: {error}"),
    }
}

fn read(dir: &Path) -> Option<Crash> {
    let kept: Value = serde_json::from_str(&std::fs::read_to_string(dir.join(FILE)).ok()?).ok()?;
    let word = |key: &str| kept.get(key).and_then(Value::as_str).map(str::to_owned);
    Some(Crash { version: word("version")?, message: word("message")?, place: word("place")? })
}

fn forget(dir: &Path) {
    if let Err(error) = std::fs::remove_file(dir.join(FILE))
        && error.kind() != std::io::ErrorKind::NotFound
    {
        eprintln!("kelvin: {FILE} could not be removed: {error}");
    }
}

pub fn watched(dir: Option<PathBuf>, run: impl FnOnce()) {
    let interface = std::thread::current().id();
    let print = take_hook();
    let kept_in = dir.clone();
    set_hook(Box::new(move |info| {
        print(info);
        let crash = Crash::of(info);
        if let Some(dir) = &kept_in
            && std::thread::current().id() == interface
            && !CONTAINED.get()
        {
            write(dir, &crash);
            kelvin_engine::usage::count_crash(dir);
        }
        *held(&LAST) = Some(crash);
    }));
    let ended = catch_unwind(AssertUnwindSafe(run));
    let Some(dir) = dir else {
        return ended.unwrap_or_else(|panic| resume_unwind(panic));
    };
    match ended {
        Ok(()) => closed_normally(),
        Err(panic) => {
            let crash = held(&LAST).take().unwrap_or_else(|| Crash::new(kelvin_engine::threads::panic_message(&panic), String::new()));
            write(&dir, &crash);
            resume_unwind(panic);
        }
    }
}

pub fn closed_normally() {
    if let Some(crash) = held(&RECORDED).take()
        && let Some(dir) = settings()
        && read(&dir) == Some(crash)
    {
        forget(&dir);
    }
}

pub fn contained<T>(work: impl FnOnce() -> T) -> Result<T, Crash> {
    let before = CONTAINED.replace(true);
    let done = catch_unwind(AssertUnwindSafe(work));
    CONTAINED.set(before);
    done.map_err(|panic| held(&LAST).take().unwrap_or_else(|| Crash::new(kelvin_engine::threads::panic_message(&panic), String::new())))
}

fn settings() -> Option<PathBuf> {
    if crate::dialogs::session_only() { None } else { kelvin_engine::project::user_settings_dir() }
}

pub fn record_dir(own_window: bool) -> Option<PathBuf> {
    settings().filter(|_| own_window)
}

pub fn left_behind() -> Option<Crash> {
    let crash = read(&settings()?)?;
    *held(&RECORDED) = Some(crash.clone());
    Some(crash)
}

fn dismiss(s: &mut State) {
    s.crash = None;
    if let Some(dir) = settings() {
        forget(&dir);
    }
}

fn report_it(s: &mut State) {
    if let Some(crash) = s.crash.clone() {
        dismiss(s);
        let (title, body) = crash.report("Kelvin closed by itself.");
        report::open_about(s, &title, &body);
    }
}

pub fn report_3d(s: &mut State) {
    if let Some(crash) = s.viewer3d.drawing_error.clone() {
        let (title, body) = crash.report("The 3D view stopped.");
        report::open_about(s, &title, &body);
    }
}

pub fn card(s: &State) -> Option<El> {
    let crash = s.crash.as_ref().filter(|_| !s.ui.palette_open && !crate::shell::modal_open(s) && s.intro.is_none())?;
    let c = &s.theme.c;
    let k = &s.theme.kit;
    let close = icon_button(c, "crash-close".to_owned(), &glyphs::CLOSE, space::ICON_BUTTON, false).label("Dismiss").help("Dismiss").on_press(|s: &mut State| dismiss(s));
    Some(
        surface(c)
            .key("crash-card")
            .w(WIDTH)
            .px(step::S3)
            .py(step::S3)
            .gap(step::S2)
            .role("status")
            .transition(motion::rise(motion::MODERATE, motion::MODERATE_EXIT, size::DOT))
            .child(row().gap(step::S2).items_center().child(text("Kelvin closed by itself last time").font(ty::BODY_STRONG).color(c.ink)).child(spacer()).child(close))
            .child(text(cut(&report::redacted(&crash.message), SHOWN_CHARS)).font(ty::MONO).color(c.ink).wrap_anywhere())
            .child(text("Open your project again to recover unsaved changes. A report helps fix the error, and nothing is sent until you confirm it.").font(ty::LABEL).color(c.ink_muted).wrap())
            .child(
                row().gap(step::S2)
                    .pt(step::S1)
                    .child(button(k, "crash-report", "Review report", Weight::Primary).on_press(|s: &mut State| report_it(s)))
                    .child(button(k, "crash-dismiss", "Dismiss", Weight::Secondary).on_press(|s: &mut State| dismiss(s))),
            ),
    )
}

pub fn scene(s: &mut State) {
    crate::project_manager::welcome::scene(s);
    s.crash = Some(Crash::new("index out of bounds: the len is 46 but the index is 46".to_owned(), "crates/render/src/model3d/pbr/renderer.rs:737:28".to_owned()));
}

pub fn scene_3d(s: &mut State) {
    s.show_3d_view();
    s.viewer3d.stop_drawing(Crash::new("index out of bounds: the len is 46 but the index is 46".to_owned(), "crates/render/src/model3d/pbr/renderer.rs:737:28".to_owned()));
}
