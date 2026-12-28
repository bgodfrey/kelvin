use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use kelvin_engine::background_jobs::BackgroundJob;
use kelvin_engine::parts::lceda::{self, FetchedDevice, ModelRef};
use kelvin_engine::parts::lceda_shop::{self, CatalogNode};
use kelvin_engine::parts::partreel::{self, FetchedReel};
use kelvin_engine::parts::{Fetcher, ImportReport, PartError, PartLibrary, search};
use kelvin_engine::pcb::footprint::{Footprint, Model3d};
use kelvin_engine::sch::lib_symbol::LibSymbol;
use rune::{Pixels, TextEdit};

use super::{PARTS_FOOTPRINT, PARTS_SYMBOL, State};
use crate::theme::schematic::sheet_colors;

mod online;
mod rows;
mod view;

use rows::{join_rows, mall_part_row};

pub(super) const TILE_W: f32 = 138.0;
pub(super) const TILE_H: f32 = 130.0;
const PAGE_SIZE: u64 = 20;
const SHORTEST_QUERY: usize = 2;
const LOOKUP_LIMIT: usize = 50;
const DEBOUNCE_SECS: f64 = 0.25;
const PARTS_HEIGHT: f32 = 420.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    All,
    Mall,
    Eda,
    Reel,
}

pub struct PartsPanel {
    pub query: TextEdit,
    pub source: Source,
    pub page: u64,
    pub total: u64,
    pub pages: Option<u64>,
    pub source_note: Option<String>,
    pub rows: Vec<PartRow>,
    pub cursor: usize,
    pub stage: Stage,
    pub catalogs: Vec<CatalogNode>,
    pub catalog: Option<i64>,
    pub catalog_name: String,
    pub expanded: Option<i64>,
    pub catalogs_state: Option<CatalogState>,
    pub preview: PreviewState,
    asked: Option<Ask>,
    pending: Option<String>,
    pending_since: f64,
    job: Option<PartsJob>,
    catalog_job: Option<PartsJob>,
    preview_job: Option<PartsJob>,
    model_job: Option<PartsJob>,
    photo_job: Option<PartsJob>,
    import_job: Option<PartsJob>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CatalogState {
    Loading,
    Ready,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct PartRow {
    pub number: String,
    pub title: String,
    pub mpn: String,
    pub package: String,
    pub manufacturer: String,
    pub library_class: String,
    pub price: Option<f64>,
    pub stock: Option<u64>,
    pub image: Option<String>,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Stage {
    Idle,
    Waiting,
    Found,
    Failed { message: String, retry: Option<String> },
    Importing(String),
    Imported(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum PreviewStage {
    Empty,
    Waiting,
    Ready,
    Failed(String),
}

pub struct PreviewState {
    pub number: String,
    pub stage: PreviewStage,
    pub shown_symbol: bool,
    pub shown_footprint: bool,
    pub photo: Option<Pixels>,
    pub three_d: bool,
    pub footprint3d: Option<Footprint>,
    pub model: Option<ModelRef>,
    pub model_requested: bool,
    pub notes: Vec<String>,
}

impl Default for PreviewState {
    fn default() -> PreviewState {
        PreviewState { number: String::new(), stage: PreviewStage::Empty, shown_symbol: false, shown_footprint: false, photo: None, three_d: false, footprint3d: None, model: None, model_requested: false, notes: Vec::new() }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Ask {
    source: Source,
    query: String,
    catalog: Option<i64>,
    page: u64,
}

struct PartsJob {
    reply: Receiver<Reply>,
    job: Arc<BackgroundJob>,
}

enum Fetched {
    Lceda(Box<FetchedDevice>),
    Reel(Box<FetchedReel>),
}

enum Reply {
    Searched { ask: Ask, result: Result<SearchPayload, PartError> },
    Imported { number: String, project: PathBuf, result: Result<Fetched, String> },
    Photo { number: String, photo: Option<(u32, u32, Vec<u8>)> },
    Catalogs(Result<Vec<CatalogNode>, String>),
    Preview { number: String, result: Result<PreviewPayload, String> },
    Model { number: String, result: Result<Model3d, String> },
}

struct SearchPayload {
    total: u64,
    pages: Option<u64>,
    note: Option<String>,
    rows: Vec<PartRow>,
}

struct PreviewPayload {
    symbol: Box<LibSymbol>,
    footprint: Box<Footprint>,
    model: Option<ModelRef>,
    photo: Option<String>,
    notes: Vec<String>,
}

impl Default for PartsPanel {
    fn default() -> PartsPanel {
        PartsPanel {
            query: TextEdit::default(),
            source: Source::Mall,
            page: 1,
            total: 0,
            pages: None,
            source_note: None,
            rows: Vec::new(),
            cursor: 0,
            stage: Stage::Idle,
            catalogs: Vec::new(),
            catalog: None,
            catalog_name: String::new(),
            expanded: None,
            catalogs_state: None,
            preview: PreviewState::default(),
            asked: None,
            pending: None,
            pending_since: 0.0,
            job: None,
            catalog_job: None,
            preview_job: None,
            model_job: None,
            photo_job: None,
            import_job: None,
        }
    }
}

pub fn shown(s: &State) -> bool {
    s.parts_panel.is_some() && s.ui.view == super::View::Schematic
}

pub fn toggle(s: &mut State) {
    if s.parts_panel.is_some() {
        let via = super::dock::via_of(s);
        if super::dock::bottom_tab(s) == super::dock::BottomTab::Parts && super::dock::bottom_visible(s) && s.ui.view == super::View::Schematic {
            super::dock::toggle(s, super::dock::Side::Bottom, via);
        } else if s.ui.view == super::View::Schematic {
            super::dock::open_tab(s, super::dock::BottomTab::Parts, via);
        }
        return;
    }
    if s.ui.view != super::View::Schematic || s.engine.is_none() {
        return;
    }
    s.parts_panel = Some(Box::new(PartsPanel::default()));
    {
        let layout = super::dock::layout_mut(s);
        layout.bottom_h = layout.bottom_h.max(PARTS_HEIGHT);
    }
    let via = super::dock::via_of(s);
    super::dock::open_tab(s, super::dock::BottomTab::Parts, via);
}

pub fn view(s: &State) -> Option<rune::El> {
    view::view(s)
}

fn drop_slot(s: &mut State, slot: fn(&mut PartsPanel) -> &mut Option<PartsJob>) {
    let job = s.parts_panel.as_mut().and_then(|panel| slot(panel).take());
    if let Some(job) = job {
        s.background_jobs.remove(&job.job);
    }
}

fn drop_job(s: &mut State) {
    drop_slot(s, |panel| &mut panel.job);
}

fn spawn(s: &State, name: &str, work: impl FnOnce() -> Reply + Send + 'static) -> Option<PartsJob> {
    let waker = s.waker.clone()?;
    let job = s.background_jobs.create(name);
    let (send, reply) = channel();
    std::thread::Builder::new()
        .name("kelvin-parts-panel".into())
        .spawn(move || {
            if send.send(work()).is_ok() {
                waker();
            }
        })
        .expect("the parts panel thread starts");
    Some(PartsJob { reply, job })
}

pub(super) fn edited(s: &mut State, tx: &mut rune::Tx) {
    let Some(panel) = s.parts_panel.as_mut() else { return };
    let typed = panel.query.text.trim().to_owned();
    if panel.asked.as_ref().is_none_or(|ask| ask.query != typed) {
        panel.page = 1;
        panel.cursor = 0;
    }
    panel.pending = Some(typed);
    panel.pending_since = s.ui.now;
    tx.wake_after(Duration::from_millis(250));
}

fn desired(panel: &PartsPanel) -> Option<Ask> {
    let query = panel.query.text.trim().to_owned();
    let page = panel.page.max(1);
    match panel.source {
        Source::Mall => {
            if query.chars().count() >= SHORTEST_QUERY || (panel.catalog.is_some() && query.is_empty()) {
                Some(Ask { source: Source::Mall, query, catalog: panel.catalog, page })
            } else {
                None
            }
        }
        Source::Eda | Source::All | Source::Reel => {
            if query.chars().count() >= SHORTEST_QUERY {
                Some(Ask { source: panel.source, query, catalog: None, page })
            } else {
                None
            }
        }
    }
}

fn drop_preview_jobs(s: &mut State) {
    drop_slot(s, |panel| &mut panel.preview_job);
    drop_slot(s, |panel| &mut panel.model_job);
    drop_slot(s, |panel| &mut panel.photo_job);
}

fn clear_preview(s: &mut State) {
    drop_preview_jobs(s);
    if let Some(panel) = s.parts_panel.as_mut() {
        panel.preview = PreviewState::default();
    }
}

pub(super) fn submit(s: &mut State) {
    if let Some(panel) = s.parts_panel.as_mut() {
        panel.pending = None;
    }
    refresh(s);
}

fn refresh(s: &mut State) -> bool {
    let wanted = match s.parts_panel.as_ref() {
        Some(panel) => desired(panel),
        None => return false,
    };
    let Some(ask) = wanted else {
        let changed = match s.parts_panel.as_mut() {
            Some(panel) if !(panel.asked.is_none() && panel.rows.is_empty() && panel.stage == Stage::Idle) => {
                panel.rows.clear();
                panel.total = 0;
                panel.cursor = 0;
                panel.asked = None;
                panel.stage = Stage::Idle;
                true
            }
            _ => false,
        };
        if changed {
            drop_job(s);
            clear_preview(s);
        }
        return changed;
    };
    let same = s.parts_panel.as_ref().is_some_and(|panel| panel.asked.as_ref() == Some(&ask) && !matches!(panel.stage, Stage::Waiting | Stage::Failed { .. }));
    if same {
        return false;
    }
    start_search(s, ask);
    true
}

fn start_search(s: &mut State, ask: Ask) {
    drop_job(s);
    let label = match ask.source {
        Source::Mall => format!("Searching LCSC Mall for {}", ask.query),
        Source::Eda => format!("Searching LCEDA for {}", ask.query),
        Source::Reel => format!("Searching PartReel for {}", ask.query),
        Source::All => format!("Searching LCSC and PartReel for {}", ask.query),
    };
    let fetcher = Fetcher::for_user();
    let work_ask = ask.clone();
    match spawn(s, &label, move || search_work(&fetcher, work_ask)) {
        Some(job) => {
            if let Some(panel) = s.parts_panel.as_mut() {
                panel.asked = Some(ask);
                panel.stage = Stage::Waiting;
                panel.job = Some(job);
            }
        }
        None => {
            let reply = search_work(&Fetcher::for_user(), ask.clone());
            if let Some(panel) = s.parts_panel.as_mut() {
                panel.asked = Some(ask);
                panel.stage = Stage::Waiting;
            }
            apply(s, reply);
        }
    }
}

fn search_work(fetcher: &Fetcher, ask: Ask) -> Reply {
    let result = match ask.source {
        Source::Mall => {
            let catalog = ask.catalog.map(|id| id.to_string());
            lceda_shop::search_mall(fetcher, &ask.query, catalog.as_deref(), ask.page, PAGE_SIZE)
                .map(|found| SearchPayload { total: found.total, pages: None, note: None, rows: found.items.into_iter().map(mall_part_row).collect() })
        }
        Source::Eda => lceda::search_devices(fetcher, &ask.query, ask.page, PAGE_SIZE).map(|devices| {
            let lookup = search(fetcher, &ask.query, LOOKUP_LIMIT).ok();
            SearchPayload { total: devices.total, pages: None, note: None, rows: join_rows(devices.items, lookup.as_ref()) }
        }),
        Source::Reel => online::search_reel(fetcher, &ask.query, ask.page),
        Source::All => online::search_all(fetcher, &ask.query, ask.page),
    };
    Reply::Searched { ask, result }
}

pub(super) fn select_row(s: &mut State, at: usize) {
    let missed = match s.parts_panel.as_mut() {
        Some(panel) => {
            let changed = panel.cursor != at;
            panel.cursor = at;
            changed || matches!(panel.preview.stage, PreviewStage::Failed(_))
        }
        None => false,
    };
    if missed {
        request_preview(s);
    }
}

fn top_category(catalogs: &[CatalogNode], id: i64) -> i64 {
    catalogs.iter().find(|node| node.id == id || node.children.iter().any(|child| child.id == id)).map_or(id, |node| node.id)
}

fn expanded_after_category_click(catalogs: &[CatalogNode], clicked: i64, same: bool, expanded: Option<i64>) -> Option<i64> {
    let top = top_category(catalogs, clicked);
    if same && expanded == Some(top) { None } else { Some(top) }
}

pub(super) fn select_category(s: &mut State, id: Option<i64>, name: String) {
    let same = s.parts_panel.as_ref().is_some_and(|panel| panel.catalog == id && panel.source == Source::Mall);
    if same {
        if let Some(panel) = s.parts_panel.as_mut() {
            if let Some(clicked) = id {
                panel.expanded = expanded_after_category_click(&panel.catalogs, clicked, true, panel.expanded);
            }
        }
        return;
    }
    let Some(panel) = s.parts_panel.as_mut() else { return };
    panel.source = Source::Mall;
    panel.catalog = id;
    panel.catalog_name = name;
    panel.expanded = id.map(|clicked| expanded_after_category_click(&panel.catalogs, clicked, false, panel.expanded)).unwrap_or(None);
    panel.page = 1;
    panel.cursor = 0;
    panel.asked = None;
    panel.rows.clear();
    panel.total = 0;
    panel.stage = Stage::Idle;
    drop_job(s);
    clear_preview(s);
    refresh(s);
}

pub(super) fn set_source(s: &mut State, source: Source) {
    let same = s.parts_panel.as_ref().is_some_and(|panel| panel.source == source);
    if same {
        return;
    }
    let Some(panel) = s.parts_panel.as_mut() else { return };
    panel.source = source;
    if source != Source::Mall {
        panel.catalog = None;
        panel.catalog_name.clear();
        panel.expanded = None;
    }
    panel.page = 1;
    panel.cursor = 0;
    panel.asked = None;
    panel.rows.clear();
    panel.total = 0;
    panel.stage = Stage::Idle;
    drop_job(s);
    clear_preview(s);
    refresh(s);
}

pub(super) fn reload_catalogs(s: &mut State) {
    drop_slot(s, |panel| &mut panel.catalog_job);
    if let Some(panel) = s.parts_panel.as_mut() {
        panel.catalogs.clear();
        panel.catalogs_state = None;
    }
}

pub(super) fn retry_preview(s: &mut State) {
    if let Some(panel) = s.parts_panel.as_mut() {
        panel.preview = PreviewState::default();
    }
    request_preview(s);
}

fn request_preview(s: &mut State) {
    if rune::is_headless() {
        return;
    }
    let Some(row) = s.parts_panel.as_ref().and_then(|panel| panel.rows.get(panel.cursor).cloned()) else { return };
    let number = row.number.clone();
    if number.is_empty() {
        return;
    }
    if s.parts_panel.as_ref().is_some_and(|panel| panel.preview.number == number && panel.preview.stage != PreviewStage::Empty) {
        return;
    }
    drop_preview_jobs(s);
    if s.waker.is_none() {
        return;
    }
    let fetcher = Fetcher::for_user();
    let photo = row.image.clone();
    let work_number = number.clone();
    let Some(job) = spawn(s, &format!("Loading preview of {number}"), move || preview_work(&fetcher, work_number, photo)) else { return };
    if let Some(panel) = s.parts_panel.as_mut() {
        panel.preview = PreviewState { number, stage: PreviewStage::Waiting, ..PreviewState::default() };
        panel.preview_job = Some(job);
    }
}

fn preview_work(fetcher: &Fetcher, number: String, photo_fallback: Option<String>) -> Reply {
    if online::is_partreel(&number) {
        let result = online::preview(fetcher, &number);
        return Reply::Preview { number, result };
    }
    let result = lceda::preview_device(fetcher, &number).map_err(|error| error.to_string()).map(|preview| {
        let photo = preview.photo.clone().or(photo_fallback);
        PreviewPayload { symbol: Box::new(preview.symbol), footprint: Box::new(preview.footprint), model: preview.model, photo, notes: Vec::new() }
    });
    Reply::Preview { number, result }
}

fn decode_photo(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let photo = image::load_from_memory(bytes).ok()?.to_rgba8();
    let (width, height) = photo.dimensions();
    Some((width, height, photo.into_raw()))
}

pub fn open_row(s: &mut State, at: usize) {
    let number = s.parts_panel.as_ref().and_then(|panel| panel.rows.get(at)).map(|row| row.number.clone());
    if let Some(number) = number {
        start_import(s, number);
    }
}

fn start_import(s: &mut State, number: String) {
    if number.is_empty() || s.parts_panel.as_ref().is_none_or(|panel| panel.import_job.is_some()) {
        return;
    }
    let project = match project_library(s) {
        Ok((project, _)) => project,
        Err(message) => {
            if let Some(panel) = s.parts_panel.as_mut() {
                panel.stage = Stage::Failed { message, retry: Some(number) };
            }
            return;
        }
    };
    let fetcher = Fetcher::for_user();
    if s.waker.is_none() {
        let reply = import_work(project, &fetcher, number);
        apply(s, reply);
        return;
    }
    let asked = number.clone();
    let Some(job) = spawn(s, &format!("Importing {} from {}", online::part_name(&number), online::source_name(&number)), move || import_work(project, &fetcher, asked)) else { return };
    if let Some(panel) = s.parts_panel.as_mut() {
        panel.stage = Stage::Importing(number);
        panel.import_job = Some(job);
    }
}

fn project_library(s: &State) -> Result<(PathBuf, PartLibrary), String> {
    let engine = s.engine.as_ref().ok_or("Open a project first.".to_owned())?;
    if engine.parts_library_has_unsaved_edits() {
        return Err("The kelvin-parts library has unsaved edits. Save it in the symbol editor, then import again.".to_owned());
    }
    let dir = engine.design().dir.clone();
    let library = PartLibrary::open(&dir).map_err(|error| error.to_string())?;
    Ok((dir, library))
}

fn import_work(project: PathBuf, fetcher: &Fetcher, number: String) -> Reply {
    let fetched = if online::is_partreel(&number) {
        partreel::fetch(fetcher, &number).map(|part| Fetched::Reel(Box::new(part)))
    } else {
        lceda::fetch_device(fetcher, &number).map(|part| Fetched::Lceda(Box::new(part)))
    };
    Reply::Imported { number, project, result: fetched.map_err(|error| error.to_string()) }
}

fn commit_import(s: &mut State, project: &Path, fetched: Fetched) -> Result<ImportReport, String> {
    let (dir, library) = project_library(s)?;
    if dir != project {
        return Err("Another project was opened during the download. Nothing was written.".to_owned());
    }
    let (report, writes) = match fetched {
        Fetched::Reel(part) => partreel::plan_fetched(&library, *part, false).map(|planned| (planned.report, planned.writes)),
        Fetched::Lceda(part) => lceda::plan_fetched_device(&library, *part, false).map(|imported| (imported.report, imported.writes)),
    }
    .map_err(|error| error.to_string())?;
    s.engine.as_mut().ok_or("Open a project first.".to_owned())?.write_parts(writes)?;
    Ok(report)
}

pub(super) fn take(s: &mut State, now: f64) -> bool {
    let mut changed = collect(s, |panel| &mut panel.job);
    changed |= collect(s, |panel| &mut panel.catalog_job);
    changed |= collect(s, |panel| &mut panel.preview_job);
    changed |= collect(s, |panel| &mut panel.photo_job);
    changed |= collect(s, |panel| &mut panel.model_job);
    changed |= collect(s, |panel| &mut panel.import_job);
    changed |= ensure_catalogs(s);
    let due = {
        let Some(panel) = s.parts_panel.as_mut() else { return changed };
        match panel.pending.clone() {
            Some(pending) if rune::is_headless() || now - panel.pending_since >= DEBOUNCE_SECS => {
                panel.pending = None;
                Some(pending)
            }
            _ => None,
        }
    };
    if due.is_some() {
        changed |= refresh(s);
    }
    changed
}

fn collect(s: &mut State, slot: fn(&mut PartsPanel) -> &mut Option<PartsJob>) -> bool {
    let Some(job) = s.parts_panel.as_mut().and_then(|panel| slot(panel).as_ref()) else { return false };
    let received = if rune::is_headless() { job.reply.recv().map_err(|_| TryRecvError::Disconnected) } else { job.reply.try_recv() };
    if matches!(received, Err(TryRecvError::Empty)) {
        return false;
    }
    drop_slot(s, slot);
    if let Ok(reply) = received {
        apply(s, reply);
    }
    true
}

fn ensure_catalogs(s: &mut State) -> bool {
    if rune::is_headless() {
        return false;
    }
    if s.parts_panel.as_ref().is_none_or(|panel| panel.catalogs_state.is_some() || panel.catalog_job.is_some()) {
        return false;
    }
    let fetcher = Fetcher::for_user();
    let Some(job) = spawn(s, "Loading LCSC categories", move || Reply::Catalogs(lceda_shop::catalog_tree(&fetcher).map_err(|error| error.to_string()))) else { return false };
    if let Some(panel) = s.parts_panel.as_mut() {
        panel.catalogs_state = Some(CatalogState::Loading);
        panel.catalog_job = Some(job);
    }
    true
}

fn page_count(panel: &PartsPanel) -> u64 {
    panel.pages.filter(|_| panel.total > 0).unwrap_or_else(|| panel.total.div_ceil(PAGE_SIZE)).max(1)
}

pub fn go_page(s: &mut State, delta: i64) {
    let next = {
        let Some(panel) = s.parts_panel.as_mut() else { return };
        let pages = page_count(panel);
        (i64::try_from(panel.page).unwrap_or(1) + delta).clamp(1, i64::try_from(pages).unwrap_or(1)) as u64
    };
    {
        let Some(panel) = s.parts_panel.as_mut() else { return };
        if next == panel.page {
            return;
        }
        panel.page = next;
        panel.cursor = 0;
        panel.asked = None;
    }
    clear_preview(s);
    refresh(s);
}

pub(super) fn escape_clears(s: &mut State) {
    if let Some(panel) = s.parts_panel.as_mut() {
        panel.query = TextEdit::default();
        panel.page = 1;
        panel.rows.clear();
        panel.total = 0;
        panel.cursor = 0;
        panel.catalog = None;
        panel.catalog_name.clear();
        panel.expanded = None;
        panel.asked = None;
        panel.stage = Stage::Idle;
    }
    drop_job(s);
    clear_preview(s);
}

pub(super) fn retry(s: &mut State) {
    let retry = s.parts_panel.as_ref().and_then(|panel| match &panel.stage {
        Stage::Failed { retry: Some(number), .. } => Some(number.clone()),
        _ => None,
    });
    if let Some(number) = retry {
        start_import(s, number);
        return;
    }
    if let Some(panel) = s.parts_panel.as_mut() {
        panel.asked = None;
    }
    refresh(s);
}

fn apply(s: &mut State, reply: Reply) {
    match reply {
        Reply::Searched { ask, result } => {
            let accepted = s.parts_panel.as_ref().is_some_and(|panel| panel.asked.as_ref() == Some(&ask));
            if !accepted {
                return;
            }
            let has_rows = match result {
                Ok(payload) => {
                    if let Some(panel) = s.parts_panel.as_mut() {
                        panel.rows = payload.rows;
                        panel.total = payload.total;
                        panel.pages = payload.pages;
                        panel.source_note = payload.note;
                        panel.cursor = panel.cursor.min(panel.rows.len().saturating_sub(1));
                        if !matches!(panel.stage, Stage::Failed { retry: Some(_), .. }) {
                            panel.stage = Stage::Found;
                        }
                    }
                    s.parts_panel.as_ref().is_some_and(|panel| !panel.rows.is_empty())
                }
                Err(error) => {
                    if let Some(panel) = s.parts_panel.as_mut() {
                        panel.rows.clear();
                        panel.total = 0;
                        panel.cursor = 0;
                        panel.stage = Stage::Failed { message: sentence(&error.to_string()), retry: None };
                    }
                    false
                }
            };
            clear_preview(s);
            if has_rows {
                request_preview(s);
            }
        }
        Reply::Imported { number, project, result } => match result.and_then(|fetched| commit_import(s, &project, fetched)) {
            Ok(outcome) => {
                let mut message = format!("Imported {} as {}.", online::part_name(&number), outcome.symbol_id);
                if !outcome.footprint_id.is_empty() {
                    message.push_str(&format!(" Footprint: {}.", outcome.footprint_id));
                }
                if let Some(model) = &outcome.model {
                    message.push_str(&format!(" 3D model: {}.", model.rsplit('/').next().unwrap_or(model)));
                }
                for note in &outcome.notes {
                    message.push(' ');
                    message.push_str(&sentence(note));
                }
                if let Some(panel) = s.parts_panel.as_mut() {
                    panel.stage = Stage::Imported(message);
                }
                super::tools::start_symbol_place(s, outcome.symbol_id, false);
            }
            Err(error) => {
                if let Some(panel) = s.parts_panel.as_mut() {
                    panel.stage = Stage::Failed { message: sentence(&error), retry: Some(number) };
                }
            }
        },
        Reply::Catalogs(result) => {
            if let Some(panel) = s.parts_panel.as_mut() {
                match result {
                    Ok(nodes) => {
                        panel.catalogs = nodes;
                        panel.catalogs_state = Some(CatalogState::Ready);
                    }
                    Err(message) => panel.catalogs_state = Some(CatalogState::Failed(message)),
                }
            }
        }
        Reply::Preview { number, result } => apply_preview(s, number, result),
        Reply::Model { number, result } => apply_model(s, number, result),
        Reply::Photo { number, photo } => {
            if let (Some(panel), Some((width, height, rgba))) = (s.parts_panel.as_mut().filter(|panel| panel.preview.number == number), photo) {
                let pixels = Pixels::new();
                pixels.set(width, height, rgba);
                panel.preview.photo = Some(pixels);
            }
        }
    }
}

fn apply_preview(s: &mut State, number: String, result: Result<PreviewPayload, String>) {
    if s.parts_panel.as_ref().is_none_or(|panel| panel.preview.number != number) {
        return;
    }
    let payload = match result {
        Ok(payload) => payload,
        Err(message) => {
            if let Some(panel) = s.parts_panel.as_mut() {
                panel.preview.stage = PreviewStage::Failed(message);
            }
            return;
        }
    };
    let PreviewPayload { symbol, footprint, model, photo, notes } = payload;
    let symbol_scene = build_symbol_scene(s, &symbol);
    let footprint_scene = build_footprint_scene(s, &footprint);
    let (symbol_ok, footprint_ok) = (symbol_scene.is_some(), footprint_scene.is_some());
    if let Some(shown) = symbol_scene {
        let canvas = &mut s.canvases[PARTS_SYMBOL];
        canvas.scene = shown.scene;
        canvas.jump_to((shown.camera.center, shown.camera.pixels_per_nm));
    }
    if let Some(shown) = footprint_scene {
        let canvas = &mut s.canvases[PARTS_FOOTPRINT];
        canvas.scene = shown.scene;
        canvas.jump_to((shown.camera.center, shown.camera.pixels_per_nm));
    }
    let three_d = model.is_some() || !footprint.models.is_empty();
    let footprint_for_3d = three_d.then(|| (*footprint).clone());
    if let Some(panel) = s.parts_panel.as_mut() {
        panel.preview.stage = PreviewStage::Ready;
        panel.preview.shown_symbol = symbol_ok;
        panel.preview.shown_footprint = footprint_ok;
        panel.preview.three_d = three_d;
        panel.preview.footprint3d = footprint_for_3d;
        panel.preview.model = model;
        panel.preview.model_requested = false;
        panel.preview.notes = notes;
    }
    if let Some(url) = photo {
        request_photo(s, number, url);
    }
}

fn request_photo(s: &mut State, number: String, url: String) {
    let fetcher = Fetcher::for_user();
    let label = format!("Loading the photo of {number}");
    let Some(job) = spawn(s, &label, move || Reply::Photo { number, photo: lceda_shop::fetch_image(&fetcher, &url).ok().and_then(|bytes| decode_photo(&bytes)) }) else { return };
    if let Some(panel) = s.parts_panel.as_mut() {
        panel.photo_job = Some(job);
    }
}

pub(super) fn request_model_3d(s: &mut State) {
    let Some(panel) = s.parts_panel.as_ref() else { return };
    if panel.model_job.is_some() || !panel.preview.three_d {
        return;
    }
    let number = panel.preview.number.clone();
    let viewer = &s.viewer3d.preview;
    if panel.preview.model_requested && viewer.lib_id == model_key(&number) && (viewer.built.is_some() || viewer.building()) {
        return;
    }
    let Some(reference) = panel.preview.model.clone() else {
        show_model(s, None);
        return;
    };
    if rune::is_headless() {
        return;
    }
    let fetcher = Fetcher::for_user();
    let work_number = number.clone();
    let Some(job) = spawn(s, &format!("Loading the 3D model of {number}"), move || {
        let result = lceda::preview_model(&fetcher, &reference).map_err(|error| error.to_string());
        Reply::Model { number: work_number, result }
    }) else { return };
    if let Some(panel) = s.parts_panel.as_mut() {
        panel.preview.model_requested = true;
        panel.preview.notes.clear();
        panel.model_job = Some(job);
    }
}

fn apply_model(s: &mut State, number: String, result: Result<Model3d, String>) {
    let Some(panel) = s.parts_panel.as_mut().filter(|panel| panel.preview.number == number) else { return };
    match result {
        Ok(model) => {
            panel.preview.model = None;
            show_model(s, Some(model));
        }
        Err(message) => {
            panel.preview.model_requested = false;
            panel.preview.notes = vec![sentence(&format!("no 3D model: {message}"))];
        }
    }
}

fn model_key(number: &str) -> String {
    format!("parts-panel:{number}")
}

fn show_model(s: &mut State, model: Option<Model3d>) {
    let Some(panel) = s.parts_panel.as_mut() else { return };
    let Some(footprint) = panel.preview.footprint3d.as_mut() else { return };
    footprint.models.extend(model);
    let footprint = footprint.clone();
    let key = model_key(&panel.preview.number);
    panel.preview.model_requested = true;
    s.start_parts_3d(&key, footprint);
}

fn build_symbol_scene(s: &State, symbol: &LibSymbol) -> Option<kelvin_render::library::Preview> {
    let overriding = s.override_item_colors();
    let colors = sheet_colors(s.ui.layer_colors, &s.theme.c, s.ui.user_theme.as_deref());
    let appearance = &s.ui.eeschema;
    kelvin_render::library::symbol_preview(symbol, 1, 1, (TILE_W as u32, TILE_H as u32), |render| {
        render.apply_appearance(appearance);
        render.layer_colors = colors.into_iter().collect();
        render.override_item_colors = overriding;
    })
}

fn build_footprint_scene(s: &State, footprint: &Footprint) -> Option<kelvin_render::library::Preview> {
    use kelvin_engine::pcb::{item::Drawing, text::FieldId};
    let mut footprint = footprint.clone();
    footprint.drawings.retain(|drawing| !matches!(drawing, Drawing::Text(text) if matches!(text.base.text.as_str(), "${REFERENCE}" | "${VALUE}" | "%R" | "%V")));
    for field in &mut footprint.fields {
        if matches!(field.id, FieldId::Reference | FieldId::Value) {
            field.text.base.visible = false;
        }
    }
    kelvin_render::library::footprint_preview(&footprint, s.ui.layer_colors.board(s.theme.c.appearance), (TILE_W as u32, TILE_H as u32))
}

fn sentence(message: &str) -> String {
    let mut letters = message.chars();
    let first: String = letters.next().map(|first| first.to_uppercase().collect()).unwrap_or_default();
    format!("{first}{}.", letters.as_str().trim_end_matches('.'))
}

pub(super) fn grouped(value: u64) -> String {
    let digits = value.to_string();
    let parts: Vec<&str> = digits.as_bytes().rchunks(3).rev().map(|group| std::str::from_utf8(group).unwrap_or_default()).collect();
    parts.join(",")
}

fn sample_catalogs() -> Vec<CatalogNode> {
    let node = |id: i64, name: &str, children: &[(i64, &str)]| CatalogNode {
        id,
        name: name.to_owned(),
        children: children.iter().map(|(cid, cname)| CatalogNode { id: *cid, name: (*cname).to_owned(), children: Vec::new() }).collect(),
    };
    vec![
        node(312, "Capacitors", &[(313, "Chip MLCC"), (431, "Radial monolithic MLCC"), (418, "SMD aluminium electrolytic")]),
        node(308, "Resistors", &[(439, "Chip resistors"), (11239, "Through-hole resistors"), (909, "Current sense resistors and shunts")]),
        node(365, "Connectors", &[(11068, "Wire-to-board headers"), (11067, "Housings (wire-to-board, wire-to-wire)")]),
        node(319, "Diodes", &[(321, "Zener diodes"), (373, "Schottky diodes"), (370, "Rectifier diodes")]),
        node(380, "Power management", &[(387, "Linear regulators (LDO)"), (13516, "PFC controllers"), (13517, "Synchronous rectifier controllers")]),
        node(450, "Optoelectronics", &[(528, "LEDs")]),
        node(316, "Inductors, coils and transformers", &[(337, "Chip inductors"), (544, "Power inductors")]),
        node(953, "Boards and tools", &[(11135, "Development boards"), (11136, "Debug probes and programmers")]),
        node(500, "Memory", &[(502, "EEPROM"), (501, "NOR FLASH")]),
        node(513, "Sensors", &[(11046, "Pressure sensors")]),
        node(11304, "Relays", &[(531, "Power relays")]),
        node(11220, "Function modules", &[(11230, "Audio and video modules"), (11231, "Motor driver modules")]),
    ]
}

pub fn scene(s: &mut State, query: &str, stage: Stage) {
    s.set_view(super::View::Schematic);
    toggle(s);
    if let Some(panel) = s.parts_panel.as_mut() {
        panel.query = TextEdit::new(query);
        panel.source = Source::Mall;
        panel.stage = stage;
        panel.catalogs = sample_catalogs();
        panel.catalogs_state = Some(CatalogState::Ready);
        panel.catalog = None;
        panel.expanded = None;
        panel.preview = PreviewState::default();
    }
}

fn demo_preview(s: &mut State) {
    let Some(engine) = s.engine.as_ref() else { return };
    let Ok(symbol) = engine.libraries().symbol("kelvin-parts:AMS1117-3.3") else { return };
    let footprint_name = symbol.field_by_name("Footprint").map(|field| field.text.text.clone()).unwrap_or_default();
    let Ok(footprint) = engine.libraries().footprint(&footprint_name) else { return };
    let number = "C2891839".to_owned();
    if let Some(panel) = s.parts_panel.as_mut() {
        panel.preview.number = number.clone();
    }
    let payload = PreviewPayload { symbol: Box::new(symbol), footprint: Box::new(footprint), model: None, photo: None, notes: Vec::new() };
    apply_preview(s, number, Ok(payload));
    request_model_3d(s);
}

pub fn scene_found(s: &mut State) {
    s.set_view(super::View::Schematic);
    toggle(s);
    if let Some(panel) = s.parts_panel.as_mut() {
        panel.query = TextEdit::new("AMS1117-3.3");
        panel.source = Source::Mall;
        panel.page = 1;
        panel.total = 61;
        panel.cursor = 0;
        panel.stage = Stage::Found;
        panel.catalogs = sample_catalogs();
        panel.catalogs_state = Some(CatalogState::Ready);
        panel.catalog = Some(380);
        panel.catalog_name = "Power management".into();
        panel.expanded = Some(380);
        panel.rows = vec![
            PartRow { number: "C2891839".into(), title: "AMS1117-3.3".into(), mpn: "AMS1117-3.3".into(), package: "SOT-223".into(), manufacturer: "YONGYUTAI".into(), library_class: "Extended".into(), price: Some(0.0629), stock: Some(14914), image: None, description: "3.3V 1A 12V".into() },
            PartRow { number: "C5205141".into(), title: "AMS1117-3.3V_C5205141".into(), mpn: "AMS1117-3.3V".into(), package: "SOT-223".into(), manufacturer: "JSMSEMI".into(), library_class: "Extended".into(), price: Some(0.052), stock: Some(67416), image: None, description: "3.3V 1A".into() },
            PartRow { number: "C55488493".into(), title: "AMS1117-3.3V_C55488493".into(), mpn: "AMS1117-3.3V".into(), package: "SOT-223".into(), manufacturer: "TDD".into(), library_class: "Extended".into(), price: Some(0.0533), stock: Some(8302), image: None, description: "3.3V 1A".into() },
            PartRow { number: "C9900003397".into(), title: "AMS1117-3.3-YJLTY".into(), mpn: "AMS1117-3.3".into(), package: "SOT-223-3".into(), manufacturer: String::new(), library_class: "Extended".into(), price: None, stock: None, image: None, description: "3.3V 1A".into() },
        ];
    }
    demo_preview(s);
}

pub fn scene_dark(s: &mut State) {
    scene_found(s);
    s.show_appearance_of_app(crate::theme::Appearance::Cold);
}
