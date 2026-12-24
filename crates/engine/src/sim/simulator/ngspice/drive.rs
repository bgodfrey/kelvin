// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) eeschema/sim/ngspice.cpp (SetPointBudget, cbSendData, ValuesProduced,
// CodeModelsPath, AttachNetlist) and the run of eeschema/api/api_sch_sim_run.cpp (RUNNER::Start, with its watchdog).

use std::sync::TryLockError;
use std::sync::atomic::AtomicU64;

use super::*;

static BUDGET: AtomicU64 = AtomicU64::new(0);
static VALUES: AtomicU64 = AtomicU64::new(0);
static RELEASE: AtomicBool = AtomicBool::new(true);

const HELD_AT_BUDGET: Duration = Duration::from_secs(10);

#[repr(C)]
pub(super) struct ValuesOfPoint {
    count: c_int,
}

pub(super) type SendData = extern "C" fn(*mut ValuesOfPoint, c_int, c_int, *mut c_void) -> c_int;

pub(super) type SendInitData = extern "C" fn(*mut c_void, c_int, *mut c_void) -> c_int;

pub(super) extern "C" fn plot_begins(_plot: *mut c_void, _id: c_int, _user: *mut c_void) -> c_int {
    0
}

pub(super) extern "C" fn count_values(point: *mut ValuesOfPoint, _count: c_int, _id: c_int, _user: *mut c_void) -> c_int {
    let budget = BUDGET.load(Ordering::Relaxed);
    let Some(point) = (unsafe { point.as_ref() }).filter(|_| budget != 0) else { return 0 };
    let made = u64::try_from(point.count).unwrap_or(1).max(1);
    if VALUES.fetch_add(made, Ordering::SeqCst) + made < budget {
        return 0;
    }
    let since = Instant::now();
    while !RELEASE.load(Ordering::SeqCst) && since.elapsed() < HELD_AT_BUDGET {
        std::thread::sleep(Duration::from_millis(2));
    }
    0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stopped {
    Timeout,
    Abort,
    Budget,
}

pub struct Deck {
    pub before: Vec<String>,
    pub netlist: String,
    pub after_load: Vec<String>,
    pub input_dir: PathBuf,
    pub timeout: Duration,
    pub max_values: u64,
}

pub struct Driven<'l> {
    loaded: &'l Loaded,
    pub stopped: Option<Stopped>,
    pub load_log: String,
    pub load_started: Instant,
    pub run_started: Instant,
    pub run_ended: Instant,
}

pub fn values_produced() -> u64 {
    VALUES.load(Ordering::SeqCst)
}

pub fn busy() -> bool {
    match INSTANCE.try_lock() {
        Err(TryLockError::WouldBlock) => true,
        Err(TryLockError::Poisoned(_)) => false,
        Ok(guard) => guard.as_ref().is_some_and(|loaded| unsafe { (loaded.running)() }),
    }
}

impl Ngspice {
    fn with_loaded<T>(&self, use_loaded: impl FnOnce(&Loaded) -> T) -> Result<T, SimError> {
        let mut guard = INSTANCE.lock().unwrap_or_else(PoisonError::into_inner);
        if EXITED.swap(false, Ordering::SeqCst) {
            unload(guard.take());
        }
        if guard.is_none() {
            *guard = Some(load(&self.library)?);
        }
        Ok(use_loaded(guard.as_ref().expect("loaded above")))
    }

    pub fn code_models(&self) -> Option<PathBuf> {
        code_model_folder(&self.library).map(|folder| std::fs::canonicalize(&folder).unwrap_or(folder))
    }

    pub fn version(&self) -> Result<String, SimError> {
        let text = self.with_loaded(|loaded| loaded.ask("version"))?;
        let version = text.split_once("ngspice-").map(|(_, rest)| rest.chars().take_while(|c| c.is_ascii_alphanumeric() || ".+-".contains(*c)).collect::<String>());
        Ok(version.filter(|version| !version.is_empty()).unwrap_or_else(|| "unknown".to_owned()))
    }

    pub fn drive<T>(&self, deck: &Deck, abort: &AtomicBool, read: impl FnOnce(&Driven) -> T) -> Result<T, SimError> {
        self.with_loaded(|loaded| {
            loaded.halt_running();
            output().clear();
            VALUES.store(0, Ordering::SeqCst);
            STARTED.store(false, Ordering::SeqCst);
            FINISHED.store(false, Ordering::SeqCst);
            run_text(loaded, "destroy all");
            run_text(loaded, "remcirc");
            output().clear();
            let load_started = Instant::now();
            loaded.attach(deck);
            let load_log = output().clone();
            let run_started = Instant::now();
            let stopped = if EXITED.load(Ordering::SeqCst) { None } else { loaded.run_within(deck, abort) };
            read(&Driven { loaded, stopped, load_log, load_started, run_started, run_ended: Instant::now() })
        })
    }
}

impl Loaded {
    fn attach(&self, deck: &Deck) {
        if let (Some(set), Ok(dir)) = (self.input_path, CString::new(deck.input_dir.to_string_lossy().as_bytes())) {
            unsafe { set(dir.as_ptr()) };
        }
        deck.before.iter().for_each(|command| {
            run_text(self, command);
        });
        let mut owned: Vec<CString> = deck.netlist.lines().map(|line| CString::new(line.replace('\0', "")).expect("no nul")).collect();
        let mut lines: Vec<*mut c_char> = owned.iter_mut().map(|line| line.as_ptr().cast_mut()).chain([std::ptr::null_mut()]).collect();
        unsafe { (self.circ)(lines.as_mut_ptr()) };
        deck.after_load.iter().for_each(|command| {
            run_text(self, command);
        });
    }

    fn run_within(&self, deck: &Deck, abort: &AtomicBool) -> Option<Stopped> {
        VALUES.store(0, Ordering::SeqCst);
        RELEASE.store(false, Ordering::SeqCst);
        BUDGET.store(deck.max_values, Ordering::SeqCst);
        let launched = run_text(self, "bg_run");
        let started = Instant::now();
        let stopped = loop {
            if self.run_ended(launched) {
                break None;
            }
            if abort.load(Ordering::SeqCst) {
                break Some(Stopped::Abort);
            }
            if deck.max_values != 0 && values_produced() >= deck.max_values {
                break Some(Stopped::Budget);
            }
            if started.elapsed() > deck.timeout {
                break Some(Stopped::Timeout);
            }
            std::thread::sleep(Duration::from_millis(1));
        };
        RELEASE.store(true, Ordering::SeqCst);
        BUDGET.store(0, Ordering::SeqCst);
        match stopped {
            Some(_) => self.halt(launched),
            None => self.settle(),
        }
        stopped
    }
}

impl Driven<'_> {
    pub fn exited(&self) -> bool {
        EXITED.load(Ordering::SeqCst)
    }

    pub fn log(&self) -> String {
        output().clone()
    }

    pub fn command(&self, command: &str) {
        run_text(self.loaded, command);
    }

    pub fn log_since(&self, length: usize) -> String {
        let log = output();
        log[length.min(log.len())..].to_owned()
    }

    pub fn current_plot(&self) -> String {
        unsafe { (self.loaded.cur_plot)().as_ref().map(|first| CStr::from_ptr(first).to_string_lossy().into_owned()) }.unwrap_or_default()
    }

    pub fn vector_names(&self) -> Vec<String> {
        CString::new(self.current_plot()).map(|plot| text_array(unsafe { (self.loaded.all_vecs)(plot.as_ptr().cast_mut()) })).unwrap_or_default()
    }

    pub fn vector(&self, name: &str) -> Option<Vector> {
        self.loaded.vector_at(name, name)
    }
}
