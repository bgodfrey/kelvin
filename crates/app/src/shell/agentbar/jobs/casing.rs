mod outline;
mod view;
pub(in crate::shell::agentbar) use view::{actions, card, has_result};

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};

use kelvin_ax::enclosure::{self, Measurements};
use kelvin_engine::pcb::{board::Board, model3d::cache::ModelCache};
use kelvin_render::model3d::fit;
use rune::{FileDialogOptions, FileDialogResult, TextEdit, Tx};

use super::{Bot, State, background};
use crate::shell::View;
use crate::shell::agentbar::tasks;

struct Draft {
    measurements: Measurements,
    cutouts: Vec<usize>,
    sizes: [TextEdit; 3],
    installed: bool,
}

impl Draft {
    fn request(&self) -> Result<enclosure::Request, String> {
        let field = |i: usize| self.sizes[i].text.trim().parse::<f64>().ok().filter(|n| n.is_finite())
            .ok_or_else(|| "Use a number in millimetres for each dimension.".to_owned());
        self.measurements.request(field(0)?, field(1)?, field(2)?, &self.cutouts).map_err(|e| e.to_string())
    }

    fn plan(&self) -> Result<enclosure::Plan, String> {
        self.measurements.plan(&self.request()?).map_err(|e| e.to_string())
    }
}

struct Checked {
    models: Vec<PathBuf>,
    output: Option<PathBuf>,
    openings: Vec<String>,
    findings: Vec<String>,
}

enum ResultView {
    Tools,
    Measured(Draft),
    Checked(Checked),
}

struct Pending {
    title: &'static str,
    board: Arc<Board>,
    revision: u64,
    response: Receiver<Result<ResultView, String>>,
}

#[derive(Default)]
pub(in crate::shell::agentbar) struct Case {
    engine: Option<u64>,
    pending: Option<Pending>,
    draft: Option<Draft>,
    checked: Option<Checked>,
    original: Option<Arc<Board>>,
    revision: u64,
    error: Option<String>,
    shown: bool,
    open_lid: bool,
}

fn case(s: &State) -> &Case { &s.agent_bar.jobs.casing }
fn state(s: &mut State) -> &mut Case { &mut s.agent_bar.jobs.casing }

fn start(s: &mut State, title: &'static str, work: impl FnOnce(&Board, &mut ModelCache) -> Result<ResultView, String> + Send + 'static) {
    if case(s).pending.is_some() { return; }
    state(s).engine = Some(s.engine_nonce);
    let Some(engine) = s.engine.as_ref() else { return };
    let Some((path, board)) = &engine.design().board else {
        state(s).error = Some("Open the board layout before checking a case.".into());
        return;
    };
    let board = board.clone();
    let revision = engine.revision();
    let cache = ModelCache::new(engine.project.as_ref(), path.parent().unwrap_or(Path::new("")));
    let copy = board.clone();
    let response = background(s.waker.clone(), move || work(&copy, &mut cache.with_installed_libraries()));
    let task = state(s);
    task.error = None;
    task.pending = Some(Pending { title, board, revision, response });
}

pub(super) fn poll(s: &mut State) -> bool {
    if case(s).engine.is_some_and(|owner| owner != s.engine_nonce || s.engine.is_none()) {
        *state(s) = Case::default();
        s.viewer3d.set_case_models(Vec::new());
        return true;
    }
    let Some(pending) = &case(s).pending else { return false; };
    let outcome = match pending.response.try_recv() {
        Err(TryRecvError::Empty) => return false,
        Err(TryRecvError::Disconnected) => Err("The case task stopped. Try again.".into()),
        Ok(result) => result,
    };
    let Some(pending) = state(s).pending.take() else { return false };
    let task = state(s);
    match outcome {
        Err(error) => task.error = Some(error),
        Ok(ResultView::Tools) => {
            if let Some(draft) = &mut task.draft { draft.installed = true; }
        }
        Ok(view) => {
            task.revision = pending.revision;
            task.original = Some(pending.board);
            match view {
                ResultView::Measured(draft) => { task.draft = Some(draft); task.checked = None; }
                ResultView::Checked(checked) => { task.checked = Some(checked); task.draft = None; }
                ResultView::Tools => unreachable!(),
            }
            clear_overlay(s);
        }
    }
    true
}

fn stale(s: &State) -> Option<String> {
    let task = case(s);
    let engine = s.engine.as_ref()?;
    if task.revision == engine.revision() { return None; }
    let board = &engine.design().board.as_ref()?.1;
    let before = task.original.as_ref()?;
    let Some(checked) = &task.checked else { return Some("The board changed. Measure it again before building.".into()) };
    let moved = fit::stale_openings(before, board, &checked.openings);
    Some(if moved.is_empty() { "The board changed. Check the fit again.".into() } else {
        format!("{} moved. Check the opening against the new position.", moved.join(", "))
    })
}

pub(super) fn measure(s: &mut State) {
    start(s, "Measuring the board and parts…", |board, cache| {
        let measurements = enclosure::measure(board, cache);
        let cutouts = measurements.connectors();
        Ok(ResultView::Measured(Draft { measurements, cutouts, sizes: ["2", "1", "2"].map(TextEdit::new), installed: enclosure::tools_ready() }))
    });
}

fn install(s: &mut State) {
    if cfg!(test) || rune::is_headless() || kelvin_engine::offline::network_is_forbidden() {
        state(s).error = Some("Connect to the internet to install the case tools.".into());
        return;
    }
    start(s, "Installing the case tools…", |_, _| {
        enclosure::install_tools().map_err(|e| e.to_string())?;
        Ok(ResultView::Tools)
    });
}

fn check(board: &Board, cache: &mut ModelCache, models: Vec<PathBuf>, output: Option<PathBuf>, openings: Vec<String>) -> Result<ResultView, String> {
    let findings = enclosure::check_models(board, cache, &models)?;
    Ok(ResultView::Checked(Checked { models, output, openings, findings }))
}

fn build(s: &mut State) {
    if let Some(message) = stale(s) { state(s).error = Some(message); return; }
    let Some(draft) = &case(s).draft else { return };
    let request = match draft.plan().and_then(|_| draft.request()) {
        Ok(request) => request,
        Err(problem) => { state(s).error = Some(problem); return; }
    };
    let openings = draft.cutouts.iter().map(|&i| draft.measurements.candidates[i].reference.clone()).collect();
    let Some(home) = &s.agent_bar.home else { return };
    let folder = home.work.join("cases").join(super::super::run_id());
    start(s, "Building the base and lid…", move |board, cache| {
        let measured = enclosure::measure(board, cache);
        let output = enclosure::make(&measured, &request, &folder).map_err(|e| e.to_string())?;
        let models = ["base.step","lid.step"].map(|file| output.join(file)).to_vec();
        check(board, cache, models, Some(output), openings)
    });
}

fn load(s: &mut State, tx: &mut Tx) {
    let options = FileDialogOptions { title: "Check a case against this board".into(), ..Default::default() }.filter("STEP model", &["step", "stp"]);
    let engine = s.engine_nonce;
    tx.open_file(options, move |s: &mut State, result: FileDialogResult, _: &mut Tx| {
        if s.engine_nonce != engine { return; }
        match result {
            Ok(Some(file)) => inspect_file(s, file),
            Ok(None) => {}
            Err(error) => state(s).error = Some(error.to_string()),
        }
    });
}

pub(in crate::shell::agentbar) fn inspect_built(s: &mut State, output: PathBuf, openings: Vec<String>) {
    start(s, "Checking the base and lid…", move |board, cache| {
        let models = ["base.step", "lid.step"].map(|file| output.join(file)).to_vec();
        check(board, cache, models, Some(output), openings)
    });
}

fn inspect_file(s: &mut State, file: PathBuf) {
    start(s, "Checking the case against every part…", move |board, cache| {
        let references = board.footprints.iter().filter(|fp| fp.reference().starts_with(['J','P'])).map(|fp| fp.reference().to_owned()).collect();
        check(board, cache, vec![file], None, references)
    });
}

pub(in crate::shell::agentbar) fn clear_overlay(s: &mut State) {
    if !case(s).shown { return; }
    state(s).shown = false;
    state(s).open_lid = false;
    s.viewer3d.set_case_models(Vec::new());
    if s.ui.view == View::Board3d { s.start_3d_build(false); }
}

fn display(s: &mut State) {
    if case(s).shown && s.ui.view == View::Board3d && tasks::inspecting(s) {
        clear_overlay(s);
    } else {
        show(s, false);
    }
}

fn show(s: &mut State, open_lid: bool) {
    let Some(checked) = &case(s).checked else { return; };
    let mut paths = checked.models.clone();
    if open_lid { paths.truncate(1); }
    if !tasks::inspecting(s) { tasks::inspect(s); }
    s.viewer3d.set_case_models(paths);
    state(s).shown = true;
    state(s).open_lid = open_lid;
    s.set_view(View::Board3d);
    s.start_3d_build(false);
}
