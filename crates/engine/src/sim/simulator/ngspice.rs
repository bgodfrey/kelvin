// Port of KiCad 10.0.8 eeschema/sim/ngspice.cpp. KiCad loads ngspice as a shared library, starts a circuit with
// `ngSpice_Circ`, runs it in the background thread of the library with `bg_run`, and reads the plots with
// `ngSpice_AllPlots`, `ngSpice_AllVecs` and `ngGet_Vec_Info`. Kelvin does the same.

use std::ffi::{CStr, CString, OsString, c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use crate::sim::{SimError, files, includes};

use super::SimType;
use super::raw::{Data, RawPlot, Vector};

pub mod drive;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompatibilityMode {
    UserConfig,
    Ngspice,
    Pspice,
    Ltspice,
    LtPspice,
    Hspice,
}

impl CompatibilityMode {
    pub fn from_setting(value: i64) -> Option<CompatibilityMode> {
        use CompatibilityMode::*;
        [UserConfig, Ngspice, Pspice, Ltspice, LtPspice, Hspice].get(usize::try_from(value).ok()?).copied()
    }

    pub fn setting_commands(self) -> Vec<String> {
        let command = match self {
            CompatibilityMode::UserConfig => return Vec::new(),
            CompatibilityMode::Ngspice => "unset ngbehavior",
            CompatibilityMode::Pspice => "set ngbehavior=psa",
            CompatibilityMode::Ltspice => "set ngbehavior=lta",
            CompatibilityMode::LtPspice => "set ngbehavior=ltpsa",
            CompatibilityMode::Hspice => "set ngbehavior=hsa",
        };
        vec![command.to_string()]
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Ngspice {
    pub library: PathBuf,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Session {
    pub before: Vec<String>,
    pub netlist: String,
    pub after_load: Vec<String>,
    pub after_run: Vec<String>,
    pub input_dir: Option<PathBuf>,
    pub timeout: Option<Duration>,
    pub live: Live<SimResults>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Plot {
    pub name: String,
    pub raw: RawPlot,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SimResults {
    pub log: String,
    pub plots: Vec<Plot>,
    pub current_plot: String,
}

pub const CANCELLED: &str = "The simulation was stopped.";

pub const REFRESH_INTERVAL: Duration = Duration::from_millis(50);

pub struct Live<T>(pub Option<std::sync::Arc<dyn Fn(T) + Send + Sync>>);

impl<T> Clone for Live<T> {
    fn clone(&self) -> Self {
        Live(self.0.clone())
    }
}

impl<T> Default for Live<T> {
    fn default() -> Self {
        Live(None)
    }
}

impl<T> std::fmt::Debug for Live<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Live({})", if self.0.is_some() { "set" } else { "none" })
    }
}

impl<T> PartialEq for Live<T> {
    fn eq(&self, _: &Live<T>) -> bool {
        true
    }
}

#[derive(Debug, Clone, Default)]
pub struct CancelFlag(pub Option<std::sync::Arc<AtomicBool>>);

impl PartialEq for CancelFlag {
    fn eq(&self, _: &CancelFlag) -> bool {
        true
    }
}

pub const NOT_FOUND: &str = "The simulator library, ngspice, was not found.";

const RAN_QUIT: &str = "The circuit ended the simulator, so it cannot run again. Remove `quit` from the circuit.";
const LOG_LIMIT: usize = 4 << 20;

const LOAD_FAILED: &str = "Unable to load ngspice shared library. Please check your install.";

#[cfg(windows)]
const LIBRARY_NAMES: &[&str] = &["ngspice.dll"];
#[cfg(any(target_os = "macos", test))]
const MAC_NAMES: &[&str] = &["libngspice.dylib", "libngspice.0.dylib"];
#[cfg(any(target_os = "macos", test))]
const MAC_FOLDERS: &[&str] = &[
    "/opt/homebrew/lib",
    "/usr/local/lib",
    "/Applications/KiCad/KiCad.app/Contents/PlugIns/sim",
    "/Applications/KiCad/KiCad.app/Contents/Frameworks",
];
#[cfg(target_os = "macos")]
const LIBRARY_NAMES: &[&str] = MAC_NAMES;
#[cfg(all(unix, not(target_os = "macos")))]
const LIBRARY_NAMES: &[&str] = &["libngspice.so", "libngspice.so.0"];

const CODE_MODEL_FOLDERS: &[&str] = &["../eeschema/ngspice", "../lib/ngspice", "../../lib/ngspice", "lib/ngspice", "ngspice"];
const SPICEINIT_FOLDERS: &[&str] = &[".", "../share/kicad", "../share", "../../share/kicad", "../../share"];
// Forced by ngspice: `ngSpice_Init` runs these from the current folder, and `ngSpice_nospiceinit` or `ngSpice_nospinit` before it crashes the library.
const WORKING_FOLDER_INIT_FILES: &[&str] = &[".spiceinit", "spice.rc", "spinit", "../share/ngspice/scripts/spinit"];

type SendChar = extern "C" fn(*mut c_char, c_int, *mut c_void) -> c_int;
type ControlledExit = extern "C" fn(c_int, bool, bool, c_int, *mut c_void) -> c_int;
type ReallocLock = unsafe extern "C" fn() -> c_int;
type BgThreadRunning = extern "C" fn(bool, c_int, *mut c_void) -> c_int;

#[repr(C)]
#[derive(Clone, Copy)]
struct NgComplex {
    real: f64,
    imag: f64,
}

#[repr(C)]
struct VectorInfo {
    name: *mut c_char,
    kind: c_int,
    flags: i16,
    real: *mut f64,
    complex: *mut NgComplex,
    length: c_int,
}

struct Loaded {
    _library: libloading::Library,
    command: unsafe extern "C" fn(*mut c_char) -> c_int,
    circ: unsafe extern "C" fn(*mut *mut c_char) -> c_int,
    vec_info: unsafe extern "C" fn(*mut c_char) -> *mut VectorInfo,
    realloc_locks: Option<(ReallocLock, ReallocLock)>,
    input_path: Option<unsafe extern "C" fn(*const c_char) -> c_int>,
    cur_plot: unsafe extern "C" fn() -> *mut c_char,
    all_plots: unsafe extern "C" fn() -> *mut *mut c_char,
    all_vecs: unsafe extern "C" fn(*mut c_char) -> *mut *mut c_char,
    running: unsafe extern "C" fn() -> bool,
}

static INSTANCE: Mutex<Option<Loaded>> = Mutex::new(None);
static OUTPUT: Mutex<String> = Mutex::new(String::new());
static STARTED: AtomicBool = AtomicBool::new(false);
static FINISHED: AtomicBool = AtomicBool::new(false);
static EXITED: AtomicBool = AtomicBool::new(false);
static LOCKED: OnceLock<Ngspice> = OnceLock::new();
static EXITED_AT: Mutex<Option<Instant>> = Mutex::new(None);

const EXIT_SETTLE: Duration = Duration::from_secs(1);
const HALT_SETTLE: Duration = Duration::from_millis(500);
const THREAD_END_LIMIT: Duration = Duration::from_secs(30);

fn output() -> MutexGuard<'static, String> {
    OUTPUT.lock().unwrap_or_else(PoisonError::into_inner)
}

extern "C" fn send_char(what: *mut c_char, _id: c_int, _user: *mut c_void) -> c_int {
    if what.is_null() {
        return 0;
    }
    let text = unsafe { CStr::from_ptr(what) }.to_string_lossy();
    let line = ["stdout ", "stderr "].iter().find(|prefix| text.len() >= prefix.len() && text[..prefix.len()].eq_ignore_ascii_case(prefix)).map_or(&*text, |prefix| &text[prefix.len()..]);
    let mut log = output();
    if log.len() > LOG_LIMIT && files::served() {
        return 0;
    }
    log.push_str(line);
    log.push('\n');
    0
}

extern "C" fn send_stat(_what: *mut c_char, _id: c_int, _user: *mut c_void) -> c_int {
    0
}

extern "C" fn controlled_exit(_status: c_int, _immediate: bool, _exit_on_quit: bool, _id: c_int, _user: *mut c_void) -> c_int {
    *EXITED_AT.lock().unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
    EXITED.store(true, Ordering::SeqCst);
    0
}

extern "C" fn background_thread_running(finished: bool, _id: c_int, _user: *mut c_void) -> c_int {
    if finished {
        FINISHED.store(true, Ordering::SeqCst);
    } else {
        STARTED.store(true, Ordering::SeqCst);
    }
    0
}

fn candidate_folders(directory: Option<PathBuf>, path: Option<OsString>) -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> = directory.into_iter().collect();
    if let Some(dir) = std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf)) {
        folders.extend([dir.join("ngspice").join("bin"), dir.join("ngspice"), dir]);
    }
    folders.extend(crate::project::env_vars::install_bin_dir());
    #[cfg(target_os = "macos")]
    folders.extend(MAC_FOLDERS.iter().map(PathBuf::from));
    #[cfg(target_os = "linux")]
    folders.extend(["/usr/lib", "/usr/lib/x86_64-linux-gnu", "/usr/local/lib"].map(PathBuf::from));
    if let Some(path) = path {
        folders.extend(std::env::split_paths(&path).filter(|dir| dir.is_absolute()));
    }
    folders
}

fn locate_from_env(env: impl Fn(&str) -> Option<OsString>, names: &[&str]) -> Result<Ngspice, SimError> {
    let mut directory = None;
    if let Some(library) = env("KELVIN_NGSPICE").map(PathBuf::from) {
        if library.is_dir() {
            directory = Some(library);
        } else if library.extension().is_some_and(|ext| !ext.eq_ignore_ascii_case("exe")) {
            return if library.is_file() { Ok(Ngspice { library }) } else { Err(SimError(format!("KELVIN_NGSPICE names '{}', which is not a file", library.display()))) };
        }
    }
    lookup(candidate_folders(directory, env("PATH")), names)
}

fn lookup(folders: Vec<PathBuf>, names: &[&str]) -> Result<Ngspice, SimError> {
    folders.into_iter()
        .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
        .find(|candidate| candidate.is_file())
        .map(|library| Ngspice { library })
        .ok_or_else(|| SimError(NOT_FOUND.to_string()))
}

#[cfg(target_os = "linux")]
fn load_bundled_openmp(path: &Path) {
    static OPENMP: OnceLock<Option<libloading::Library>> = OnceLock::new();
    OPENMP.get_or_init(|| {
        let runtime = path.parent()?.join("libgomp.so.1");
        runtime.is_file().then(|| unsafe { libloading::Library::new(runtime) }.ok()).flatten()
    });
}

fn open_library(path: &Path) -> Result<libloading::Library, SimError> {
    #[cfg(target_os = "linux")]
    load_bundled_openmp(path);
    #[cfg(windows)]
    let library = unsafe { libloading::os::windows::Library::load_with_flags(path, 0x0000_0008).map(libloading::Library::from) };
    #[cfg(not(windows))]
    let library = unsafe { libloading::Library::new(path) };
    library.map_err(|_| SimError(LOAD_FAILED.to_string()))
}

fn refuse_working_folder_init(folder: &Path, homes: &[OsString]) -> Result<(), SimError> {
    let Some(name) = WORKING_FOLDER_INIT_FILES.iter().find(|name| folder.join(name).exists()) else { return Ok(()) };
    let here = std::fs::canonicalize(folder).ok();
    if here.is_some() && homes.iter().any(|home| std::fs::canonicalize(home).ok() == here) {
        return Ok(());
    }
    Err(SimError(format!("The simulator was not started: ngspice would run '{name}' from the current folder. Remove or rename that file, or start Kelvin from another folder.")))
}

fn run_text(loaded: &Loaded, command: &str) -> bool {
    let Ok(command) = CString::new(command) else { return false };
    unsafe { (loaded.command)(command.as_ptr().cast_mut()) == 0 }
}

fn altered_device(command: &str) -> Option<String> {
    let device = command.strip_prefix("alter @").or_else(|| command.strip_prefix("altermod @"))?;
    device.split(['[', '=']).next().map(str::to_lowercase)
}

fn text_array(array: *mut *mut c_char) -> Vec<String> {
    let mut names = Vec::new();
    let mut at = array;
    while !at.is_null() && unsafe { !(*at).is_null() } {
        names.push(unsafe { CStr::from_ptr(*at) }.to_string_lossy().into_owned());
        at = unsafe { at.add(1) };
    }
    names
}

fn first_folder_with(base: &Path, folders: &[&str], file: &str) -> Option<PathBuf> {
    folders.iter().map(|folder| base.join(folder)).find(|folder| folder.join(file).is_file())
}

fn code_model_folder(library: &Path) -> Option<PathBuf> {
    first_folder_with(library.parent().unwrap_or(Path::new(".")), CODE_MODEL_FOLDERS, "spice2poly.cm")
}

fn forward(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn unload(loaded: Option<Loaded>) {
    let Some(loaded) = loaded else { return };
    let waited = Instant::now();
    while unsafe { (loaded.running)() } && waited.elapsed() < Duration::from_secs(30) {
        std::thread::sleep(Duration::from_millis(10));
    }
    let exited = EXITED_AT.lock().unwrap_or_else(PoisonError::into_inner).take();
    if let Some(remaining) = exited.and_then(|at| EXIT_SETTLE.checked_sub(at.elapsed())) {
        std::thread::sleep(remaining);
    }
    drop(loaded);
}

fn realloc_locks(find: impl Fn(&[u8]) -> Option<ReallocLock>) -> Option<(ReallocLock, ReallocLock)> {
    find(b"ngSpice_LockRealloc\0").zip(find(b"ngSpice_UnlockRealloc\0"))
}

fn load(path: &Path) -> Result<Loaded, SimError> {
    let homes: Vec<OsString> = ["HOME", "USERPROFILE"].into_iter().filter_map(std::env::var_os).collect();
    refuse_working_folder_init(Path::new("."), &homes)?;
    let library = open_library(path)?;
    macro_rules! symbol {
        ($name:literal) => {
            *unsafe { library.get(concat!($name, "\0").as_bytes()) }.map_err(|_| SimError(LOAD_FAILED.to_string()))?
        };
    }
    let init: unsafe extern "C" fn(Option<SendChar>, Option<SendChar>, Option<ControlledExit>, Option<drive::SendData>, Option<drive::SendInitData>, Option<BgThreadRunning>, *mut c_void) -> c_int = symbol!("ngSpice_Init");
    let loaded = Loaded {
        command: symbol!("ngSpice_Command"),
        circ: symbol!("ngSpice_Circ"),
        vec_info: symbol!("ngGet_Vec_Info"),
        realloc_locks: realloc_locks(|name| unsafe { library.get(name) }.ok().map(|symbol| *symbol)),
        input_path: unsafe { library.get(b"ngCM_Input_Path\0") }.ok().map(|symbol| *symbol),
        cur_plot: symbol!("ngSpice_CurPlot"),
        all_plots: symbol!("ngSpice_AllPlots"),
        all_vecs: symbol!("ngSpice_AllVecs"),
        running: symbol!("ngSpice_running"),
        _library: library,
    };
    let counted = crate::backplane::compatible().then_some(drive::count_values as drive::SendData);
    let begins = counted.map(|_| drive::plot_begins as drive::SendInitData);
    unsafe { init(Some(send_char), Some(send_stat), Some(controlled_exit), counted, begins, Some(background_thread_running), std::ptr::null_mut()) };
    let base = path.parent().unwrap_or(Path::new("."));
    let code_models = code_model_folder(path);
    if let Some(folder) = &code_models {
        run_text(&loaded, &format!("set __CMPATH=\"{}\"", forward(folder)));
    }
    let spiceinit = SPICEINIT_FOLDERS.iter().map(|folder| base.join(folder).join("spiceinit")).find_map(|file| std::fs::read_to_string(file).ok());
    match (&spiceinit, &code_models) {
        (Some(text), _) => text.lines().for_each(|line| {
            run_text(&loaded, line);
        }),
        (None, Some(folder)) => {
            let mut files: Vec<PathBuf> = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path()).filter(|file| file.is_file()).collect();
            files.sort();
            for file in files {
                run_text(&loaded, &format!("codemodel '{}'", forward(&file)));
            }
        }
        (None, None) => {}
    }
    run_text(&loaded, "set noaskquit");
    run_text(&loaded, "set nomoremode");
    let mut empty: Vec<CString> = vec![CString::new("*").expect("no nul"), CString::new(".end").expect("no nul")];
    let mut lines: Vec<*mut c_char> = empty.iter_mut().map(|line| line.as_ptr().cast_mut()).chain([std::ptr::null_mut()]).collect();
    unsafe { (loaded.circ)(lines.as_mut_ptr()) };
    Ok(loaded)
}

struct NgspiceLockRealloc<'a>(&'a Loaded);

impl<'a> NgspiceLockRealloc<'a> {
    fn new(loaded: &'a Loaded) -> NgspiceLockRealloc<'a> {
        if let Some((lock, _)) = loaded.realloc_locks {
            unsafe { lock() };
        }
        NgspiceLockRealloc(loaded)
    }
}

impl Drop for NgspiceLockRealloc<'_> {
    fn drop(&mut self) {
        if let Some((_, unlock)) = self.0.realloc_locks {
            unsafe { unlock() };
        }
    }
}

impl Loaded {
    fn ask(&self, command: &str) -> String {
        let before = output().len();
        run_text(self, command);
        let mut log = output();
        let asked = log[before.min(log.len())..].trim().to_string();
        log.truncate(before);
        asked
    }

    fn circuit_was_not_parsed(&self) -> bool {
        const NONE: &str = "no circuit loaded";
        self.ask("showmod kelvin").contains(NONE) && !self.ask("state").contains(NONE)
    }

    // Forced by ngspice 36: `alter` and `altermod` end the program when the circuit was not parsed; the line is the one that ngspice 46 prints then.
    fn tune(&self, command: &str) {
        match altered_device(command).filter(|_| self.circuit_was_not_parsed()) {
            Some(device) => output().push_str(&format!("Error: no such device or model name {device}\n")),
            None => {
                run_text(self, command);
            }
        }
    }

    fn vector(&self, plot: &str, name: &str) -> Option<Vector> {
        self.vector_at(&format!("{plot}.{name}"), name)
    }

    fn vector_at(&self, at: &str, name: &str) -> Option<Vector> {
        let wanted = CString::new(at).ok()?;
        let _lock = NgspiceLockRealloc::new(self);
        let info = unsafe { (self.vec_info)(wanted.as_ptr().cast_mut()).as_ref() }?;
        let length = usize::try_from(info.length).unwrap_or(0);
        let data = if !info.real.is_null() {
            Data::Real(unsafe { std::slice::from_raw_parts(info.real, length) }.to_vec())
        } else if !info.complex.is_null() {
            Data::Complex(unsafe { std::slice::from_raw_parts(info.complex, length) }.iter().map(|value| (value.real, value.imag)).collect())
        } else {
            Data::Real(Vec::new())
        };
        let kind = match info.kind {
            1 => "time",
            2 => "frequency",
            3 => "voltage",
            4 => "current",
            _ => "notype",
        };
        Some(Vector { name: name.to_string(), kind: kind.to_string(), data })
    }

    fn collect(&self, log: String) -> SimResults {
        let current = unsafe { (self.cur_plot)().as_ref().map(|first| CStr::from_ptr(first).to_string_lossy().into_owned()) }.unwrap_or_default();
        // Forced by ngspice 36: the first command after a run prints "Background thread stopped" before its own answer.
        self.ask("echo");
        let mut plots = Vec::new();
        let mut shown = current.clone();
        // Forced by ngspice 36: `setplot` ends the program when the circuit was not parsed, and then the current plot is the only one.
        let mut show = |name: &str| {
            if shown != name {
                run_text(self, &format!("setplot {name}"));
                shown = name.to_string();
            }
        };
        for name in text_array(unsafe { (self.all_plots)() }) {
            let Ok(plot) = CString::new(name.clone()) else { continue };
            let vectors = text_array(unsafe { (self.all_vecs)(plot.as_ptr().cast_mut()) }).iter().filter_map(|vector| self.vector(&name, vector)).collect();
            show(&name);
            let title = self.ask("echo $curplottitle");
            let plot_name = self.ask("echo $curplotname");
            plots.push(Plot { name, raw: RawPlot { title, plot_name, vectors } });
        }
        show(&current);
        SimResults { log, plots, current_plot: current }
    }

    fn snapshot(&self) -> SimResults {
        let current = unsafe { (self.cur_plot)().as_ref().map(|first| CStr::from_ptr(first).to_string_lossy().into_owned()) }.unwrap_or_default();
        let vectors = match CString::new(current.clone()) {
            Ok(plot) => text_array(unsafe { (self.all_vecs)(plot.as_ptr().cast_mut()) }).iter().filter_map(|vector| self.vector(&current, vector)).collect(),
            Err(_) => Vec::new(),
        };
        let plot = Plot { name: current.clone(), raw: RawPlot { title: String::new(), plot_name: String::new(), vectors } };
        SimResults { log: output().clone(), plots: vec![plot], current_plot: current }
    }

    fn run_ended(&self, launched: bool) -> bool {
        FINISHED.load(Ordering::SeqCst) || EXITED.load(Ordering::SeqCst) || ((!launched || STARTED.load(Ordering::SeqCst)) && !unsafe { (self.running)() })
    }

    fn halt(&self, launched: bool) {
        let since = Instant::now();
        while launched && !STARTED.load(Ordering::SeqCst) && !self.run_ended(launched) && since.elapsed() < THREAD_END_LIMIT {
            std::thread::sleep(Duration::from_millis(2));
        }
        self.halt_running();
        std::thread::sleep(HALT_SETTLE);
    }

    fn halt_running(&self) {
        let since = Instant::now();
        while unsafe { (self.running)() } && since.elapsed() < THREAD_END_LIMIT {
            run_text(self, "bg_halt");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn settle(&self) {
        let since = Instant::now();
        while unsafe { (self.running)() } && since.elapsed() < THREAD_END_LIMIT {
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn wait(&self, launched: bool, cancel: Option<&AtomicBool>, timeout: Option<Duration>, live: &Live<SimResults>) -> Result<(), SimError> {
        let started = Instant::now();
        let mut refreshed = started;
        let stop = |message: String| {
            self.halt(launched);
            Err(SimError(message))
        };
        loop {
            if self.run_ended(launched) {
                self.settle();
                return Ok(());
            }
            if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
                return stop(CANCELLED.to_string());
            }
            if let Some(limit) = timeout.filter(|limit| started.elapsed() > *limit) {
                return stop(format!("ngspice did not finish within {limit:?}"));
            }
            if let Some(show) = &live.0
                && self.realloc_locks.is_some()
                && refreshed.elapsed() >= REFRESH_INTERVAL
            {
                show(self.snapshot());
                refreshed = Instant::now();
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

impl Ngspice {
    pub fn library(&self) -> &Path {
        &self.library
    }

    pub fn locate() -> Result<Ngspice, SimError> {
        Ngspice::locate_with(None)
    }

    pub fn load_before_lock(library: &Path) -> Result<(), SimError> {
        let ngspice = Ngspice { library: library.to_path_buf() };
        *INSTANCE.lock().unwrap_or_else(PoisonError::into_inner) = Some(load(library)?);
        LOCKED.set(ngspice).map_err(|_| SimError("ngspice is loaded already".to_string()))
    }

    pub fn locate_with(named: Option<&str>) -> Result<Ngspice, SimError> {
        if let Some(loaded) = LOCKED.get() {
            return Ok(loaded.clone());
        }
        if let Some(path) = named.filter(|path| !path.trim().is_empty()) {
            let library = PathBuf::from(path.trim());
            return if library.is_file() { Ok(Ngspice { library }) } else { Err(SimError(format!("'{}' is not a file.", library.display()))) };
        }
        locate_from_env(|key| std::env::var_os(key), LIBRARY_NAMES)
    }

    pub fn run(&self, session: &Session) -> Result<SimResults, SimError> {
        self.run_with(session, None)
    }

    pub fn run_with(&self, session: &Session, cancel: Option<&AtomicBool>) -> Result<SimResults, SimError> {
        let expanded = match files::served() {
            true => Some(includes::inline(&session.netlist, session.input_dir.as_deref(), includes::LibLines::of(&session.before))?),
            false => None,
        };
        let netlist = expanded.as_deref().unwrap_or(&session.netlist);
        let mut guard = INSTANCE.lock().unwrap_or_else(PoisonError::into_inner);
        if EXITED.swap(false, Ordering::SeqCst) {
            unload(guard.take());
        }
        if guard.is_none() {
            if LOCKED.get().is_some() {
                return Err(SimError(RAN_QUIT.to_string()));
            }
            *guard = Some(load(&self.library)?);
        }
        let loaded = guard.as_ref().expect("loaded above");
        loaded.halt_running();
        output().clear();
        STARTED.store(false, Ordering::SeqCst);
        FINISHED.store(false, Ordering::SeqCst);
        run_text(loaded, "destroy all");
        run_text(loaded, "remcirc");
        if let (Some(set), Some(dir)) = (loaded.input_path, session.input_dir.as_deref()) {
            if let Ok(dir) = CString::new(dir.to_string_lossy().as_bytes()) {
                unsafe { set(dir.as_ptr()) };
            }
        }
        let stopped = || EXITED.load(Ordering::SeqCst);
        let ended = |log: String| SimResults { log, plots: Vec::new(), current_plot: String::new() };
        for command in &session.before {
            run_text(loaded, command);
        }
        if stopped() {
            return Ok(ended(std::mem::take(&mut *output())));
        }
        let mut owned: Vec<CString> = netlist.lines().map(|line| CString::new(line.replace('\0', "")).expect("no nul")).collect();
        let mut lines: Vec<*mut c_char> = owned.iter_mut().map(|line| line.as_ptr().cast_mut()).chain([std::ptr::null_mut()]).collect();
        unsafe { (loaded.circ)(lines.as_mut_ptr()) };
        if stopped() {
            return Ok(ended(std::mem::take(&mut *output())));
        }
        for command in &session.after_load {
            loaded.tune(command);
        }
        if stopped() {
            return Ok(ended(std::mem::take(&mut *output())));
        }
        let launched = run_text(loaded, "bg_run");
        loaded.wait(launched, cancel, session.timeout, &session.live)?;
        for command in &session.after_run {
            run_text(loaded, command);
        }
        if stopped() {
            return Ok(ended(std::mem::take(&mut *output())));
        }
        let log = std::mem::take(&mut *output());
        Ok(loaded.collect(log))
    }
}

fn find_vector<'p>(plot: &'p RawPlot, name: &str) -> Option<&'p Data> {
    let lower = name.to_lowercase();
    let inner = |prefix: &str| lower.strip_prefix(prefix).and_then(|rest| rest.strip_suffix(')')).map(str::to_string);
    let candidates = [Some(lower.clone()), inner("v("), inner("i(").map(|name| format!("{name}#branch"))];
    candidates.iter().flatten().find_map(|candidate| plot.vectors.iter().find(|v| v.name.to_lowercase() == *candidate)).map(|v| &v.data)
}

impl SimResults {
    pub fn plot(&self, name: &str) -> Option<&Plot> {
        self.plots.iter().find(|plot| plot.name == name)
    }

    fn current(&self) -> Option<&RawPlot> {
        self.plot(&self.current_plot).map(|plot| &plot.raw)
    }

    pub fn all_vectors(&self) -> Vec<String> {
        self.current().map(|plot| plot.vectors.iter().map(|v| v.name.clone()).collect()).unwrap_or_default()
    }

    fn values<T>(&self, name: &str, max_len: Option<usize>, real: impl Fn(f64) -> T, complex: impl Fn(f64, f64) -> Option<T>) -> Vec<T> {
        if max_len == Some(0) {
            return Vec::new();
        }
        let Some(data) = self.current().and_then(|plot| find_vector(plot, name)) else { return Vec::new() };
        let length = max_len.map_or(data.len(), |max| max.min(data.len()));
        match data {
            Data::Real(values) => values[..length].iter().map(|&v| real(v)).collect(),
            Data::Complex(values) => values[..length].iter().filter_map(|&(re, im)| complex(re, im)).collect(),
        }
    }

    pub fn get_complex_vector(&self, name: &str, max_len: Option<usize>) -> Vec<(f64, f64)> {
        self.values(name, max_len, |v| (v, 0.0), |re, im| Some((re, im)))
    }

    pub fn get_real_vector(&self, name: &str, max_len: Option<usize>) -> Vec<f64> {
        self.values(name, max_len, |v| v, |re, _| Some(re))
    }

    pub fn get_gain_vector(&self, name: &str, max_len: Option<usize>) -> Vec<f64> {
        self.values(name, max_len, |v| v, |re, im| Some(re.hypot(im)))
    }

    pub fn get_phase_vector(&self, name: &str, max_len: Option<usize>) -> Vec<f64> {
        self.values(name, max_len, |_| 0.0, |re, im| Some(im.atan2(re)))
    }

    pub fn get_x_axis(&self, sim_type: SimType) -> String {
        match sim_type {
            SimType::Ac | SimType::Sp | SimType::Noise | SimType::Fft => "frequency".to_string(),
            SimType::Dc => self.all_vectors().into_iter().find(|v| v.to_lowercase().ends_with("-sweep")).unwrap_or_else(|| "sweep".to_string()),
            SimType::Tran => "time".to_string(),
            _ => String::new(),
        }
    }
}

#[cfg(test)]
mod discovery_tests {
    use super::*;

    #[test]
    fn kelvin_ngspice_directory_wins_over_path() {
        let root = std::env::temp_dir().join(crate::kiid::Kiid::random().to_string());
        let dir = root.join("ngspice.bundle");
        std::fs::create_dir_all(&dir).unwrap();
        let expected = dir.join("libngspice.dylib");
        std::fs::write(&expected, []).unwrap();
        std::fs::write(root.join("libngspice.dylib"), []).unwrap();
        let found = locate_from_env(|key| match key {
            "KELVIN_NGSPICE" => Some(dir.clone().into_os_string()),
            "PATH" => Some(root.clone().into_os_string()),
            _ => None,
        }, MAC_NAMES);
        std::fs::remove_dir_all(root).unwrap();
        assert_eq!(found.unwrap().library, expected);
    }

    #[test]
    fn contract_an_init_file_in_the_working_folder_stops_the_simulator_unless_the_folder_is_home() {
        let root = std::env::temp_dir().join(crate::kiid::Kiid::random().to_string());
        let folder = root.join("project");
        std::fs::create_dir_all(&folder).unwrap();
        let clean = refuse_working_folder_init(&folder, &[]);
        let mut refused = Vec::new();
        for name in [".spiceinit", "spice.rc", "spinit", "../share/ngspice/scripts/spinit"] {
            let file = folder.join(name);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, "echo kelvin_marker\n").unwrap();
            refused.push((name, refuse_working_folder_init(&folder, &[root.clone().into_os_string()])));
            std::fs::remove_file(file).unwrap();
        }
        std::fs::write(folder.join(".spiceinit"), "echo kelvin_marker\n").unwrap();
        let at_home = refuse_working_folder_init(&folder, &[folder.clone().into_os_string()]);
        std::fs::remove_dir_all(root).unwrap();
        assert_eq!(clean, Ok(()));
        assert_eq!(at_home, Ok(()));
        for (name, result) in refused {
            let error = result.expect_err(name).0;
            assert!(error.contains(&format!("'{name}'")), "{error}");
        }
    }

    #[test]
    fn contract_a_relative_path_entry_loads_no_library_from_the_working_folder() {
        let folders = candidate_folders(None, Some(std::env::join_paths(["", ".", "kelvin-relative"]).unwrap()));
        assert!(!folders.iter().any(|dir| dir.as_os_str().is_empty() || dir == Path::new(".") || dir == Path::new("kelvin-relative")), "{folders:?}");
    }

    #[test]
    fn mac_search_finds_the_versioned_library_in_kicad_frameworks() {
        let root = std::env::temp_dir().join(crate::kiid::Kiid::random().to_string());
        let expected = root.join("Applications/KiCad/KiCad.app/Contents/Frameworks/libngspice.0.dylib");
        std::fs::create_dir_all(expected.parent().unwrap()).unwrap();
        std::fs::write(&expected, []).unwrap();
        let folders = MAC_FOLDERS.iter().map(|dir| root.join(dir.trim_start_matches('/'))).collect();
        let found = lookup(folders, MAC_NAMES);
        std::fs::remove_dir_all(root).unwrap();
        assert_eq!(found.unwrap().library, expected);
    }

    static STEPS: Mutex<Vec<&str>> = Mutex::new(Vec::new());
    static SAMPLE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    static CHECKS: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

    fn step(name: &'static str) -> c_int {
        STEPS.lock().unwrap().push(name);
        0
    }

    unsafe extern "C" fn stand_in_lock() -> c_int {
        step("lock")
    }

    unsafe extern "C" fn stand_in_unlock() -> c_int {
        SAMPLE.store(9f64.to_bits(), Ordering::SeqCst);
        step("unlock")
    }

    unsafe extern "C" fn stand_in_vector(_name: *mut c_char) -> *mut VectorInfo {
        step("find");
        SAMPLE.store(1f64.to_bits(), Ordering::SeqCst);
        Box::leak(Box::new(VectorInfo { name: std::ptr::null_mut(), kind: 1, flags: 0, real: SAMPLE.as_ptr().cast(), complex: std::ptr::null_mut(), length: 1 }))
    }

    unsafe extern "C" fn stand_in_text(_: *mut c_char) -> c_int {
        0
    }

    unsafe extern "C" fn stand_in_circuit(_: *mut *mut c_char) -> c_int {
        0
    }

    unsafe extern "C" fn stand_in_plot() -> *mut c_char {
        c"tran1".as_ptr().cast_mut()
    }

    unsafe extern "C" fn stand_in_names(_: *mut c_char) -> *mut *mut c_char {
        Box::leak(Box::new([c"time".as_ptr().cast_mut(), std::ptr::null_mut()])).as_mut_ptr()
    }

    unsafe extern "C" fn stand_in_plots() -> *mut *mut c_char {
        std::ptr::null_mut()
    }

    unsafe extern "C" fn stand_in_running() -> bool {
        CHECKS.fetch_sub(1, Ordering::SeqCst) > 0
    }

    #[test]
    fn contract_a_plot_is_read_while_the_run_goes_only_between_both_realloc_locks() {
        let _alone = INSTANCE.lock().unwrap_or_else(PoisonError::into_inner);
        let quit_before = EXITED.swap(false, Ordering::SeqCst);
        #[cfg(windows)]
        let own = || libloading::os::windows::Library::this().unwrap().into();
        #[cfg(unix)]
        let own = || libloading::os::unix::Library::this().into();
        for (has_lock, has_unlock) in [(true, true), (true, false), (false, true), (false, false)] {
            let locks = realloc_locks(|name| match name {
                b"ngSpice_LockRealloc\0" => has_lock.then_some(stand_in_lock as ReallocLock),
                _ => has_unlock.then_some(stand_in_unlock as ReallocLock),
            });
            let loaded = Loaded {
                _library: own(),
                command: stand_in_text,
                circ: stand_in_circuit,
                vec_info: stand_in_vector,
                realloc_locks: locks,
                input_path: None,
                cur_plot: stand_in_plot,
                all_plots: stand_in_plots,
                all_vecs: stand_in_names,
                running: stand_in_running,
            };
            FINISHED.store(false, Ordering::SeqCst);
            STEPS.lock().unwrap().clear();
            CHECKS.store(40, Ordering::SeqCst);
            let live = Live(Some(std::sync::Arc::new(|shown: SimResults| {
                assert_eq!(shown.plots[0].raw.vectors[0].data, Data::Real(vec![1.0]), "the values are copied before the unlock");
                step("show");
            }) as std::sync::Arc<dyn Fn(SimResults) + Send + Sync>));
            loaded.wait(false, None, None, &live).unwrap();
            let steps = std::mem::take(&mut *STEPS.lock().unwrap());
            if has_lock && has_unlock {
                assert!(!steps.is_empty() && steps.chunks(4).all(|read| read == ["lock", "find", "unlock", "show"]), "{steps:?}");
            } else {
                assert!(steps.is_empty(), "lock {has_lock}, unlock {has_unlock}: {steps:?}");
            }
        }
        EXITED.store(quit_before, Ordering::SeqCst);
    }
}
