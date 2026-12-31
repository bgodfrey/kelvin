// Port of KiCad 10.0.8 common/libraries/library_manager.cpp (LIBRARY_MANAGER and LIBRARY_MANAGER_ADAPTER: row lookup, load on first use, reload of a library that changed on disk) and FOOTPRINT_LIBRARY_ADAPTER::IsFootprintLibWritable of pcbnew/footprint_library_adapter.cpp.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::pcb::footprint::Footprint;
use crate::project::Project;
use crate::project::env_vars::{Environment, stock_data_dir};
use crate::project::pcm_libraries::load_global_tables;
use crate::project::user_settings_dir;
use crate::sch::lib_symbol::{LibSymbol, SymbolLib};

use super::footprint::{FootprintLibrary, directory_stamp};
use super::index::{self, IndexEntry, Listing};
use super::search::{SearchHit, hit};
use super::symbol::SymbolLibrary;
use super::tables::{LibraryRow, LibraryScopeName, TableFiles, TableProblem, add_common_settings, merged_rows};
use super::{FileStamp, LibraryError, LibraryKind, split_lib_id};

#[derive(Debug)]
pub(super) struct Cached<T> {
    stamp: Option<FileStamp>,
    checked: Instant,
    result: Result<Arc<T>, LibraryError>,
}

fn loaded<T>(cache: &Cache<T>) -> BTreeMap<String, Cached<T>> {
    let cache = cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    cache.iter().filter_map(|(nickname, cached)| Some((nickname.clone(), Cached { stamp: cached.stamp, checked: cached.checked, result: Ok(cached.result.as_ref().ok()?.clone()) }))).collect()
}

const LOAD_THREADS: usize = 8;
pub(super) const RECHECK_AFTER: Duration = Duration::from_secs(1);

pub(super) type Cache<T> = Mutex<BTreeMap<String, Cached<T>>>;

#[derive(Debug, Clone)]
struct Staged {
    symbols: Arc<SymbolLibrary>,
    footprints: Arc<FootprintLibrary>,
    rows: Option<[LibraryRow; 2]>,
}

type TableStamps = Vec<Option<(PathBuf, FileStamp)>>;

#[derive(Debug)]
pub struct LibraryManager {
    pub environment: Environment,
    project_dir: Option<PathBuf>,
    settings_dir: Option<PathBuf>,
    stock_dir: Option<PathBuf>,
    symbol_rows: Vec<LibraryRow>,
    footprint_rows: Vec<LibraryRow>,
    problems: Vec<TableProblem>,
    symbols: Cache<SymbolLibrary>,
    footprints: Cache<FootprintLibrary>,
    symbol_index: Cache<Vec<IndexEntry>>,
    footprint_index: Cache<Vec<IndexEntry>>,
    pub(super) index_dir: Option<PathBuf>,
    staged: BTreeMap<String, Staged>,
    tables: TableStamps,
}

impl LibraryManager {
    pub fn new(mut environment: Environment, project_dir: Option<&Path>, settings_dir: Option<&Path>, stock_dir: Option<&Path>) -> LibraryManager {
        add_common_settings(&mut environment, settings_dir);
        if let Some(dir) = project_dir {
            environment.set("KIPRJMOD", &dir.to_string_lossy());
        }
        let mut manager = LibraryManager {
            environment,
            project_dir: project_dir.map(Path::to_path_buf),
            settings_dir: settings_dir.map(Path::to_path_buf),
            stock_dir: stock_dir.map(Path::to_path_buf),
            symbol_rows: Vec::new(),
            footprint_rows: Vec::new(),
            problems: Vec::new(),
            symbols: Mutex::default(),
            footprints: Mutex::default(),
            symbol_index: Mutex::default(),
            footprint_index: Mutex::default(),
            index_dir: index::default_dir(),
            staged: BTreeMap::new(),
            tables: TableStamps::new(),
        };
        manager.reload_tables();
        manager
    }

    pub fn fork(&self) -> LibraryManager {
        LibraryManager {
            environment: self.environment.clone(),
            project_dir: self.project_dir.clone(),
            settings_dir: self.settings_dir.clone(),
            stock_dir: self.stock_dir.clone(),
            symbol_rows: self.symbol_rows.clone(),
            footprint_rows: self.footprint_rows.clone(),
            problems: self.problems.clone(),
            symbols: Mutex::default(),
            footprints: Mutex::default(),
            symbol_index: Mutex::default(),
            footprint_index: Mutex::default(),
            index_dir: self.index_dir.clone(),
            staged: self.staged.clone(),
            tables: self.tables.clone(),
        }
    }

    pub fn share(&self) -> LibraryManager {
        LibraryManager {
            symbols: Mutex::new(loaded(&self.symbols)),
            footprints: Mutex::new(loaded(&self.footprints)),
            symbol_index: Mutex::new(loaded(&self.symbol_index)),
            footprint_index: Mutex::new(loaded(&self.footprint_index)),
            ..self.fork()
        }
    }

    pub fn forget(&mut self, nickname: &str) {
        self.symbols.get_mut().expect("a library load does not panic").remove(nickname);
        self.footprints.get_mut().expect("a library load does not panic").remove(nickname);
        self.symbol_index.get_mut().expect("a library load does not panic").remove(nickname);
        self.footprint_index.get_mut().expect("a library load does not panic").remove(nickname);
    }

    fn table_stamps(&self) -> TableStamps {
        [LibraryKind::Symbol, LibraryKind::Footprint]
            .into_iter()
            .map(|kind| TableFiles::find(kind, self.settings_dir.as_deref(), self.stock_dir.as_deref(), self.project_dir.as_deref()))
            .flat_map(|files| [files.global, files.project])
            .map(|path| path.and_then(|path| FileStamp::of(&path).map(|stamp| (path, stamp))))
            .collect()
    }

    pub fn refresh_tables(&mut self) {
        if self.table_stamps() != self.tables {
            self.reload_tables();
        }
    }

    pub fn reload_tables(&mut self) {
        self.tables = self.table_stamps();
        let mut problems = Vec::new();
        if let Some(dir) = &self.settings_dir {
            for (table, error) in load_global_tables(dir, &self.environment) {
                problems.push(TableProblem { table, message: error.to_string() });
            }
        }
        let mut rows = |kind: LibraryKind| {
            let files = TableFiles::find(kind, self.settings_dir.as_deref(), self.stock_dir.as_deref(), self.project_dir.as_deref());
            let (rows, found) = merged_rows(kind, &files, &self.environment);
            problems.extend(found);
            rows
        };
        let (mut symbol_rows, mut footprint_rows) = (rows(LibraryKind::Symbol), rows(LibraryKind::Footprint));
        for [symbol_row, footprint_row] in self.staged.values().filter_map(|staged| staged.rows.as_ref()) {
            for (list, row) in [(&mut symbol_rows, symbol_row), (&mut footprint_rows, footprint_row)] {
                if !list.iter().any(|known| known.nickname == row.nickname) {
                    list.push(row.clone());
                }
            }
        }
        forget_changed_rows(self.symbols.get_mut().expect("a library load does not panic"), &self.symbol_rows, &symbol_rows);
        forget_changed_rows(self.footprints.get_mut().expect("a library load does not panic"), &self.footprint_rows, &footprint_rows);
        forget_changed_rows(self.symbol_index.get_mut().expect("a library load does not panic"), &self.symbol_rows, &symbol_rows);
        forget_changed_rows(self.footprint_index.get_mut().expect("a library load does not panic"), &self.footprint_rows, &footprint_rows);
        self.symbol_rows = symbol_rows;
        self.footprint_rows = footprint_rows;
        self.problems = problems;
    }

    pub fn stage(&mut self, nickname: &str, symbols: SymbolLib, footprint_name: &str, footprint: Footprint, rows: Option<[LibraryRow; 2]>) -> Result<(), LibraryError> {
        if let Some([symbol_row, footprint_row]) = &rows {
            self.symbol_rows.push(symbol_row.clone());
            self.footprint_rows.push(footprint_row.clone());
        }
        let dir = self.library_path(LibraryKind::Footprint, nickname)?;
        let base = match self.staged.get(nickname) {
            Some(staged) => Some(staged.footprints.clone()),
            None => self.footprint_library(nickname).ok(),
        };
        let mut held = base.as_ref().map(|base| base.held_footprints().clone()).unwrap_or_default();
        held.insert(footprint_name.to_string(), footprint);
        let footprints = Arc::new(FootprintLibrary::with_held(base.as_deref(), nickname, &dir, held));
        let symbols = Arc::new(SymbolLibrary::of(nickname, FileStamp { modified: None, len: 0, files: 0 }, symbols));
        let kept = self.staged.remove(nickname).and_then(|staged| staged.rows);
        self.staged.insert(nickname.to_string(), Staged { symbols, footprints, rows: rows.or(kept) });
        Ok(())
    }

    pub fn staged(&self, nickname: &str) -> Option<(&SymbolLib, &FootprintLibrary)> {
        self.staged.get(nickname).map(|staged| (&staged.symbols.lib, staged.footprints.as_ref()))
    }

    pub fn unstage_all(&mut self) {
        if !self.staged.is_empty() {
            self.staged.clear();
            self.reload_tables();
        }
    }

    pub fn for_project(project: &Project) -> LibraryManager {
        let dir = project.path.parent().map(Path::to_path_buf);
        LibraryManager::new(project.environment.clone(), dir.as_deref(), user_settings_dir().as_deref(), stock_data_dir().as_deref())
    }

    pub fn for_directory(project_dir: Option<&Path>) -> LibraryManager {
        LibraryManager::new(Environment::from_process(), project_dir, user_settings_dir().as_deref(), stock_data_dir().as_deref())
    }

    pub fn global_table_file(&self, kind: LibraryKind) -> Option<PathBuf> {
        self.settings_dir.as_ref().map(|dir| dir.join(kind.table_file()))
    }

    pub fn table_path(&self, kind: LibraryKind, scope: LibraryScopeName) -> Option<PathBuf> {
        match scope {
            LibraryScopeName::Global => self.global_table_file(kind),
            LibraryScopeName::Project => self.project_dir.as_ref().map(|dir| dir.join(kind.table_file())),
        }
    }

    pub fn rows(&self, kind: LibraryKind) -> &[LibraryRow] {
        match kind {
            LibraryKind::Symbol => &self.symbol_rows,
            LibraryKind::Footprint => &self.footprint_rows,
        }
    }

    pub fn problems(&self) -> &[TableProblem] {
        &self.problems
    }

    pub fn row(&self, kind: LibraryKind, nickname: &str) -> Result<&LibraryRow, LibraryError> {
        self.rows(kind)
            .iter()
            .find(|row| row.nickname == nickname)
            .ok_or_else(|| LibraryError::NoSuchLibrary { kind, nickname: nickname.to_string() })
    }

    pub fn chooser_rows(&self, kind: LibraryKind) -> impl Iterator<Item = &LibraryRow> {
        self.rows(kind).iter().filter(|row| !row.disabled && !row.hidden)
    }

    fn enabled_row(&self, kind: LibraryKind, nickname: &str) -> Result<&LibraryRow, LibraryError> {
        let row = self.row(kind, nickname)?;
        if row.disabled { Err(LibraryError::Disabled(nickname.to_string())) } else { Ok(row) }
    }

    pub fn symbol_library(&self, nickname: &str) -> Result<Arc<SymbolLibrary>, LibraryError> {
        if let Some(staged) = self.staged.get(nickname) {
            return Ok(staged.symbols.clone());
        }
        let row = self.enabled_row(LibraryKind::Symbol, nickname)?;
        cached(&self.symbols, row, || FileStamp::of(&row.path), |row| SymbolLibrary::load(row, &|id| self.symbol(&id.format()).ok()))
    }

    pub fn footprint_library(&self, nickname: &str) -> Result<Arc<FootprintLibrary>, LibraryError> {
        if let Some(staged) = self.staged.get(nickname) {
            return Ok(staged.footprints.clone());
        }
        let row = self.enabled_row(LibraryKind::Footprint, nickname)?;
        cached(&self.footprints, row, || directory_stamp(&row.path), FootprintLibrary::load)
    }

    pub fn loaded_symbol_library(&self, nickname: &str) -> Option<Arc<SymbolLibrary>> {
        self.staged.get(nickname).map(|staged| staged.symbols.clone()).or_else(|| peek(&self.symbols, nickname))
    }

    pub fn loaded_footprint_library(&self, nickname: &str) -> Option<Arc<FootprintLibrary>> {
        self.staged.get(nickname).map(|staged| staged.footprints.clone()).or_else(|| peek(&self.footprints, nickname))
    }

    pub fn all_listed(&self, kind: LibraryKind) -> bool {
        self.chooser_rows(kind).all(|row| match kind {
            LibraryKind::Symbol => holds(&self.symbols, &row.nickname) || holds(&self.symbol_index, &row.nickname),
            LibraryKind::Footprint => holds(&self.footprints, &row.nickname) || holds(&self.footprint_index, &row.nickname),
        })
    }

    pub fn unread(&self, kind: LibraryKind, nickname: &str) -> bool {
        let held = match kind {
            LibraryKind::Symbol => holds(&self.symbols, nickname),
            LibraryKind::Footprint => holds(&self.footprints, nickname),
        };
        !held && !self.staged.contains_key(nickname) && self.enabled_row(kind, nickname).is_ok()
    }

    pub fn load_all(&self, kind: LibraryKind) {
        self.load_all_counting(kind, &AtomicUsize::new(0));
    }

    pub fn listed_symbol_count(&self) -> usize {
        self.chooser_rows(LibraryKind::Symbol).filter_map(|row| self.listed(LibraryKind::Symbol, &row.nickname)).map(|listing| listing.len()).sum()
    }

    pub fn symbol_units(&self, nickname: &str, name: &str) -> i32 {
        let listing = self.listed(LibraryKind::Symbol, nickname).or_else(|| self.symbol_library(nickname).ok().map(Listing::Symbols));
        listing.and_then(|listing| (0..listing.len()).map(|at| listing.entry(at)).find(|entry| entry.name == name).map(|entry| entry.units)).unwrap_or(0)
    }

    pub fn load_count(&self, kind: LibraryKind) -> usize {
        self.chooser_rows(kind).count()
    }

    pub fn load_all_counting(&self, kind: LibraryKind, done: &AtomicUsize) {
        self.load_all_reporting(kind, &|_| {
            done.fetch_add(1, Ordering::Relaxed);
        });
    }

    pub fn load_all_reporting(&self, kind: LibraryKind, loaded: &(dyn Fn(usize) + Sync)) {
        self.each_row(kind, loaded, |row| match kind {
            LibraryKind::Symbol => drop(self.symbol_library(&row.nickname)),
            LibraryKind::Footprint => drop(self.footprint_library(&row.nickname)),
        });
    }

    pub fn list_all_reporting(&self, kind: LibraryKind, listed: &(dyn Fn(usize) + Sync)) {
        self.each_row(kind, listed, |row| drop(self.listing(kind, row)));
    }

    fn each_row(&self, kind: LibraryKind, done: &(dyn Fn(usize) + Sync), read: impl Fn(&LibraryRow) + Sync) {
        let rows: Vec<&LibraryRow> = self.chooser_rows(kind).collect();
        let next = AtomicUsize::new(0);
        let finished = AtomicUsize::new(0);
        std::thread::scope(|scope| {
            for _ in 0..LOAD_THREADS.min(rows.len()) {
                scope.spawn(|| {
                    while let Some(row) = rows.get(next.fetch_add(1, Ordering::Relaxed)) {
                        read(row);
                        done(finished.fetch_add(1, Ordering::Relaxed) + 1);
                    }
                });
            }
        });
    }

    pub(super) fn listed(&self, kind: LibraryKind, nickname: &str) -> Option<Listing> {
        match kind {
            LibraryKind::Symbol => self.loaded_symbol_library(nickname).map(Listing::Symbols).or_else(|| peek(&self.symbol_index, nickname).map(Listing::Indexed)),
            LibraryKind::Footprint => self.loaded_footprint_library(nickname).map(Listing::Footprints).or_else(|| peek(&self.footprint_index, nickname).map(Listing::Indexed)),
        }
    }

    fn listing(&self, kind: LibraryKind, row: &LibraryRow) -> Result<Listing, LibraryError> {
        let nickname = &row.nickname;
        match kind {
            LibraryKind::Symbol if row.library_type != "KiCad" || self.loaded_symbol_library(nickname).is_some() => self.symbol_library(nickname).map(Listing::Symbols),
            LibraryKind::Footprint if row.library_type != "KiCad" || self.loaded_footprint_library(nickname).is_some() => self.footprint_library(nickname).map(Listing::Footprints),
            LibraryKind::Symbol => cached(&self.symbol_index, row, || FileStamp::of(&row.path), |row| {
                index::indexed(self.index_dir.as_deref(), kind, row, || SymbolLibrary::load(row, &|id| self.symbol(&id.format()).ok()).map(|library| Listing::Symbols(Arc::new(library))))
                    .map(Arc::unwrap_or_clone)
            })
            .map(Listing::Indexed),
            LibraryKind::Footprint => cached(&self.footprint_index, row, || directory_stamp(&row.path), |row| {
                index::indexed(self.index_dir.as_deref(), kind, row, || FootprintLibrary::load(row).map(|library| Listing::Footprints(Arc::new(library)))).map(Arc::unwrap_or_clone)
            })
            .map(Listing::Indexed),
        }
    }

    pub(crate) fn with_names<T>(&self, kind: LibraryKind, nickname: &str, read: impl FnOnce(&mut dyn Iterator<Item = &str>) -> T) -> Result<T, LibraryError> {
        Ok(read(&mut self.current_listing(kind, nickname)?.names()))
    }

    fn current_listing(&self, kind: LibraryKind, nickname: &str) -> Result<Listing, LibraryError> {
        match (self.staged.get(nickname), kind) {
            (Some(staged), LibraryKind::Symbol) => Ok(Listing::Symbols(staged.symbols.clone())),
            (Some(staged), LibraryKind::Footprint) => Ok(Listing::Footprints(staged.footprints.clone())),
            (None, _) => self.listing(kind, self.enabled_row(kind, nickname)?),
        }
    }

    pub fn library_hits(&self, kind: LibraryKind, nickname: &str) -> Result<Vec<SearchHit>, LibraryError> {
        let listing = self.current_listing(kind, nickname)?;
        Ok((0..listing.len()).map(|at| listing.entry(at)).map(|entry| hit(nickname, entry.name, entry.description, entry.keywords, if kind == LibraryKind::Symbol { entry.pins } else { entry.pads })).collect())
    }

    pub fn symbol_hit(&self, lib_id: &str, power: bool) -> Option<SearchHit> {
        let (nickname, name) = split_lib_id(lib_id).ok()?;
        let listing = self.current_listing(LibraryKind::Symbol, nickname).ok()?;
        (0..listing.len()).map(|at| listing.entry(at)).find(|entry| entry.name == name).filter(|entry| entry.power == power).map(|entry| hit(nickname, entry.name, entry.description, entry.keywords, 0))
    }

    pub(super) fn listings(&self, kind: LibraryKind, rows: &[&LibraryRow]) -> Vec<Result<Listing, LibraryError>> {
        let next = AtomicUsize::new(0);
        let found: Vec<OnceLock<Result<Listing, LibraryError>>> = rows.iter().map(|_| OnceLock::new()).collect();
        std::thread::scope(|scope| {
            for _ in 0..LOAD_THREADS.min(rows.len()) {
                scope.spawn(|| {
                    loop {
                        let at = next.fetch_add(1, Ordering::Relaxed);
                        let Some((row, slot)) = rows.get(at).zip(found.get(at)) else { break };
                        slot.get_or_init(|| self.listing(kind, row));
                    }
                });
            }
        });
        found.into_iter().map(|slot| slot.into_inner().expect("every row is listed")).collect()
    }

    pub fn adopt(&self, loaded: LibraryManager) -> bool {
        if self.tables != loaded.tables {
            return false;
        }
        take_new(&self.symbols, loaded.symbols)
            | take_new(&self.footprints, loaded.footprints)
            | take_new(&self.symbol_index, loaded.symbol_index)
            | take_new(&self.footprint_index, loaded.footprint_index)
    }

    pub fn symbol(&self, lib_id: &str) -> Result<LibSymbol, LibraryError> {
        let (nickname, name) = split_lib_id(lib_id)?;
        self.symbol_library(nickname)?.flattened(name)
    }

    pub fn footprint(&self, lib_id: &str) -> Result<Footprint, LibraryError> {
        let (nickname, name) = split_lib_id(lib_id)?;
        self.footprint_library(nickname)?.footprint(name)
    }

    pub fn is_footprint_lib_writable(&self, nickname: &str) -> bool {
        self.footprint_library(nickname).is_ok_and(|library| std::fs::metadata(&library.dir).is_ok_and(|meta| meta.is_dir() && !meta.permissions().readonly()))
    }

    pub fn library_path(&self, kind: LibraryKind, nickname: &str) -> Result<PathBuf, LibraryError> {
        Ok(self.row(kind, nickname)?.path.clone())
    }
}

fn forget_changed_rows<T>(cache: &mut BTreeMap<String, Cached<T>>, old: &[LibraryRow], new: &[LibraryRow]) {
    for row in old.iter().filter(|row| !new.contains(row)) {
        cache.remove(&row.nickname);
    }
}

fn peek<T>(cache: &Cache<T>, nickname: &str) -> Option<Arc<T>> {
    cache.lock().expect("a library load does not panic").get(nickname).and_then(|entry| entry.result.as_ref().ok().cloned())
}

fn holds<T>(cache: &Cache<T>, nickname: &str) -> bool {
    cache.lock().expect("a library load does not panic").contains_key(nickname)
}

fn take_new<T>(kept: &Cache<T>, loaded: Cache<T>) -> bool {
    let mut kept = kept.lock().expect("a library load does not panic");
    let mut changed = false;
    for (nickname, library) in loaded.into_inner().expect("a library load does not panic") {
        if let Some(previous) = kept.get(&nickname) {
            if previous.checked >= library.checked {
                continue;
            }
            changed |= previous.stamp != library.stamp || previous.result.is_ok() != library.result.is_ok();
        } else {
            changed = true;
        }
        kept.insert(nickname, library);
    }
    changed
}

pub(super) fn cached<T>(
    cache: &Cache<T>,
    row: &LibraryRow,
    stamp_of: impl FnOnce() -> Option<FileStamp>,
    load: impl FnOnce(&LibraryRow) -> Result<T, LibraryError>,
) -> Result<Arc<T>, LibraryError> {
    let stamp = {
        let mut cache = cache.lock().expect("a library load does not panic");
        match cache.get_mut(&row.nickname) {
            Some(entry) if entry.checked.elapsed() < RECHECK_AFTER => return entry.result.clone(),
            Some(entry) => {
                let stamp = stamp_of();
                if entry.stamp == stamp && !entry.result.as_ref().is_err_and(LibraryError::awaits_permission) {
                    entry.checked = Instant::now();
                    return entry.result.clone();
                }
                stamp
            }
            None => stamp_of(),
        }
    };
    let result = load(row).map(Arc::new);
    cache.lock().expect("a library load does not panic").insert(row.nickname.clone(), Cached { stamp, checked: Instant::now(), result: result.clone() });
    result
}
