use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::Duration;

use kelvin_engine::core::Engine;
use kelvin_engine::datasheet_check::{self as check, CheckError, Listed, Report, sheets};
use kelvin_engine::parts::datasheet::text::{Page, pages};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::apart;
use crate::clock::Clock;
use crate::datasheet;
use crate::enclosure::script;
use crate::error::Failure;
use crate::host::{HostState, parse};
use crate::policy::{Permission, Permissions};
use crate::sim::SimRun;

const LIST_BYTES: usize = 5_000;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Paging {
    #[serde(default)]
    from: Option<usize>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Sheets {
    #[serde(default)]
    urls: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Withdrawn {
    id: u32,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Unchecked {
    items: Vec<check::Unchecked>,
}

pub(crate) type Downloaded = Result<Vec<sheets::Fetched>, CheckError>;
pub(crate) type Fetch = fn(&Path, &[String], &AtomicBool) -> Downloaded;

const MOST_ADDRESSES: usize = 8;
const PDF_STACK: usize = 8 << 20;

pub(crate) struct Datasheets {
    pub(crate) pages: HashMap<PathBuf, Vec<Page>>,
    pub(crate) fetch: Fetch,
    pub(crate) fetched: Option<Downloaded>,
    pub(crate) made: Option<Result<Made, Failure>>,
}

impl Default for Datasheets {
    fn default() -> Datasheets {
        Datasheets { pages: HashMap::new(), fetch: sheets::fetch, fetched: None, made: None }
    }
}

pub(crate) struct Made {
    pub(crate) assembly: Option<crate::assembly::Pending>,
    pub(crate) reply: Value,
    pub(crate) files: Vec<(String, Vec<u8>)>,
    pub(crate) gone: Vec<String>,
}

impl Made {
    pub(crate) fn said(reply: Value) -> Made {
        Made { assembly: None, reply, files: Vec::new(), gone: Vec::new() }
    }
}

pub(crate) type Work = Box<dyn FnOnce(&AtomicBool) -> Result<Made, Failure> + Send>;

fn begin(op: &str, engine: &Engine, state: &HostState, args: Value) -> Option<Result<Work, Failure>> {
    if op.starts_with("assembly_") { return Some(crate::assembly::begin(op, engine, state, args)); }
    match crate::order::begin(op, engine, &state.permissions, args.clone()) {
        Some(begun) => Some(begun.map(|work| Box::new(move |stop: &AtomicBool| work(stop).map(Made::said)) as Work)),
        None => script::begin(op, engine, state, args),
    }
}

pub(crate) enum Prepared {
    Fetched(Downloaded),
    Read(PathBuf, Option<Vec<Page>>),
    Simulated(Result<Value, Failure>),
    Made(Result<Made, Failure>),
}

pub(crate) struct Aside {
    done: Receiver<Prepared>,
    stop: Arc<AtomicBool>,
}

impl Aside {
    fn start(work: impl FnOnce(&AtomicBool) -> Prepared + Send + 'static) -> Option<Aside> {
        let (sender, done) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let told = stop.clone();
        std::thread::Builder::new().stack_size(PDF_STACK).spawn(move || {
            let _ = sender.send(work(&told));
        }).ok()?;
        Some(Aside { done, stop })
    }

    pub(crate) fn wait(&self, patience: Duration) -> Result<Option<Prepared>, ()> {
        match self.done.recv_timeout(patience) {
            Ok(done) => Ok(Some(done)),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => Err(()),
        }
    }
}

impl Drop for Aside {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn download_asked(engine: &Engine, permissions: &Permissions, op: &str, args: &str) -> Option<(PathBuf, Vec<String>)> {
    let urls = serde_json::from_str::<Sheets>(args).ok()?.urls?;
    let may = permissions.require(Permission::FilesRead, op).is_ok() && (permissions.level().is_some() || permissions.require(Permission::Network, op).is_ok());
    let project = engine.design().dir.clone();
    (may && urls.len() <= MOST_ADDRESSES && sheets::downloads_allowed(&project)).then_some((project, urls))
}

fn pdf_asked(engine: &Engine, state: &HostState, op: &str, args: &str) -> Option<PathBuf> {
    if !matches!(op, "check_report" | "datasheet" | "datasheet_read") {
        return None;
    }
    let args: Value = serde_json::from_str(args).ok()?;
    let path = match op {
        "check_report" => sheets::locate(&engine.design().dir, args["datasheet"].as_str()?.trim_start_matches(".kelvin/datasheets/"))?,
        _ => datasheet::resolve(op, args["file"].as_str()?, engine, &state.reach, &state.permissions).ok()?,
    };
    (!state.datasheets.pages.contains_key(&path)).then_some(path)
}

fn simulation(engine: &Engine, permissions: &Permissions, clocks: [Arc<Clock>; 2], op: &str, args: &str) -> Option<Aside> {
    let given: Value = serde_json::from_str(args).ok()?;
    let args: SimRun = parse(op, given.clone()).ok()?;
    let strict = permissions.simulates_strictly();
    if permissions.require(Permission::SchematicRead, op).is_err() || !strict && permissions.require(Permission::ProgramsOpen, op).is_err() {
        return None;
    }
    let begun = apart::script(engine, args, given, strict);
    let job = engine.run_job();
    Aside::start(move |told| {
        let stop = || told.load(Ordering::Relaxed) || job.cancelled() || clocks.iter().any(|clock| clock.must_interrupt());
        Prepared::Simulated(begun.and_then(|run| run(&stop)))
    })
}

pub(crate) fn aside(engine: &Engine, state: &HostState, clocks: [Arc<Clock>; 2], op: &str, args: &str) -> Option<Aside> {
    if state.simulates_apart(op) {
        return simulation(engine, &state.permissions, clocks, op, args);
    }
    if op == "check_datasheets" {
        let (project, urls) = download_asked(engine, &state.permissions, op, args)?;
        let fetch = state.datasheets.fetch;
        return Aside::start(move |stop| Prepared::Fetched(fetch(&project, &urls, stop)));
    }
    if let Some(begun) = begin(op, engine, state, serde_json::from_str(args).ok()?) {
        return Aside::start(move |stop| Prepared::Made(begun.and_then(|work| work(stop))));
    }
    let path = pdf_asked(engine, state, op, args)?;
    Aside::start(move |_| {
        let read = std::fs::read(&path).ok().filter(|bytes| bytes.starts_with(b"%PDF-")).and_then(|bytes| pages(&bytes).ok());
        Prepared::Read(path, read)
    })
}

fn failed(op: &str, error: CheckError) -> Failure {
    let hint = match error {
        CheckError::Unknown(_) => "use the references and pin numbers that kelvin.check.design() lists",
        CheckError::NotAllowed(_) => "ask the user to allow datasheet downloads: the button in Kelvin's Checks panel, or `kelvin check allow PROJECT`",
        _ => "read the message and call again",
    };
    Failure::new("the datasheet check refused this", op, error.to_string(), hint)
}

fn design(engine: &Engine, permissions: &Permissions, args: Paging) -> Result<Value, Failure> {
    permissions.require_any_read("kelvin.check.design")?;
    check::design_page(engine, args.from.unwrap_or(0)).map(|page| json!(page)).map_err(|error| failed("kelvin.check.design", error))
}

fn withdraw(engine: &Engine, permissions: &Permissions, args: Withdrawn) -> Result<Value, Failure> {
    permissions.require_any_read("kelvin.check.withdraw")?;
    check::withdraw(engine, args.id).map(|()| json!({ "withdrawn": args.id })).map_err(|error| failed("kelvin.check.withdraw", error))
}

fn report(engine: &Engine, permissions: &Permissions, read: &HashMap<PathBuf, Vec<Page>>, args: Report) -> Result<Value, Failure> {
    permissions.require_any_read("kelvin.check.report")?;
    check::report_reading(engine, args, read).map(|done| json!(done)).map_err(|error| failed("kelvin.check.report", error))
}

fn row(listed: &Listed) -> Value {
    let finding = &listed.finding;
    let mut row = json!({ "id": listed.id, "parts": finding.parts, "pins": finding.pins, "claim": finding.claim });
    if listed.dismissed {
        row["dismissed"] = json!(finding.reason.clone().unwrap_or_default());
    }
    if listed.out_of_date {
        row["out_of_date"] = json!(true);
    }
    if let Some(why) = &finding.unproven {
        row["not_proven_because"] = json!(why);
    }
    row
}

fn findings(engine: &Engine, permissions: &Permissions, args: Paging) -> Result<Value, Failure> {
    permissions.require_any_read("kelvin.check.findings")?;
    let held = check::findings(engine).map_err(|error| failed("kelvin.check.findings", error))?;
    let from = args.from.unwrap_or(0).min(held.len());
    let mut rows = Vec::new();
    let mut bytes = 0;
    for listed in &held[from..] {
        let row = row(listed);
        bytes += row.to_string().len();
        if !rows.is_empty() && bytes > LIST_BYTES {
            break;
        }
        rows.push(row);
    }
    let end = from + rows.len();
    let mut reply = json!({ "findings": rows, "total": held.len() });
    if let Some(message) = check::incomplete(engine) {
        reply["incomplete"] = json!(message);
    }
    if end < held.len() {
        reply["next_from"] = json!(end);
    }
    Ok(reply)
}

fn unchecked(engine: &Engine, permissions: &Permissions, args: Unchecked) -> Result<Value, Failure> {
    permissions.require_any_read("kelvin.check.unchecked")?;
    check::set_unchecked(engine, args.items).map(|parts| json!({ "parts": parts })).map_err(|error| failed("kelvin.check.unchecked", error))
}

fn datasheets(engine: &Engine, permissions: &Permissions, fetched: Option<Downloaded>, fetch: Fetch, args: Sheets) -> Result<Value, Failure> {
    const OP: &str = "kelvin.check.datasheets";
    permissions.require(Permission::FilesRead, OP)?;
    let project = &engine.design().dir;
    if let Some(urls) = args.urls {
        if permissions.level().is_none() {
            permissions.require(Permission::Network, OP)?;
        }
        if urls.len() > MOST_ADDRESSES {
            return Err(Failure::new("bad arguments", OP, "more than 8 addresses", "ask for the datasheets of one or a few chips at a time"));
        }
        return fetched.unwrap_or_else(|| fetch(&project, &urls, &AtomicBool::new(false))).map(|done| json!({ "downloaded": done })).map_err(|error| failed(OP, error));
    }
    let stored: Vec<Value> = sheets::stored(&project).into_iter().map(|sheet| json!({ "file": format!(".kelvin/datasheets/{}", sheet.file), "url": sheet.url })).collect();
    Ok(json!({ "downloads_allowed": sheets::downloads_allowed(&project), "stored": stored }))
}

pub(crate) fn call(op: &str, engine: &Engine, state: &mut HostState, args: Value) -> Option<Result<Value, Failure>> {
    let made = state.datasheets.made.take().or_else(|| begin(op, engine, state, args.clone()).map(|begun| begun.and_then(|work| work(&AtomicBool::new(false)))));
    if let Some(made) = made {
        return Some(made.and_then(|mut made| {
            if let Some(pending) = made.assembly.take() { pending.save(state)?; }
            if matches!(op, "assembly_guide" | "assembly_package") { return crate::assembly_guide::keep(engine, state, made, op); }
            script::keep(engine, state.reach.dry, &mut state.outputs, made)
        }));
    }
    let (fetched, fetch) = (state.datasheets.fetched.take(), state.datasheets.fetch);
    let permissions = &state.permissions;
    Some(match op {
        "check_design" => parse(op, args).and_then(|args| design(engine, permissions, args)),
        "check_report" => parse(op, args).and_then(|args| report(engine, permissions, &state.datasheets.pages, args)),
        "check_withdraw" => parse(op, args).and_then(|args| withdraw(engine, permissions, args)),
        "check_findings" => parse(op, args).and_then(|args| findings(engine, permissions, args)),
        "check_unchecked" => parse(op, args).and_then(|args| unchecked(engine, permissions, args)),
        "check_datasheets" => parse(op, args).and_then(|args| datasheets(engine, permissions, fetched, fetch, args)),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use crate::tests::engine;
    use crate::{Mode, Progress, Script, Session};

    #[test]
    fn a_slow_datasheet_download_holds_neither_the_window_nor_the_engine_and_stop_ends_it() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::time::Instant;
        use kelvin_engine::datasheet_check::sheets::{self, Fetched};
        static STOPPED: AtomicBool = AtomicBool::new(false);
        fn slow(_: &std::path::Path, urls: &[String], stop: &AtomicBool) -> Result<Vec<Fetched>, kelvin_engine::datasheet_check::CheckError> {
            let started = Instant::now();
            while started.elapsed() < Duration::from_millis(800) && !stop.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(5));
            }
            STOPPED.store(stop.load(Ordering::Relaxed), Ordering::Relaxed);
            Ok(urls.iter().map(|url| Fetched { url: url.clone(), file: Some("slow.pdf".to_owned()), error: None }).collect())
        }
        kelvin_engine::project::protect_user_settings();
        let mut engine = engine("slow-datasheet");
        sheets::allow_downloads(&engine.design().dir).unwrap();
        let source = "return kelvin.check.datasheets({urls: ['https://www.ti.com/a.pdf']}).downloaded[0].file";
        for stopped in [false, true] {
            let mut session = Session::start(&mut engine, Script::agent(source, crate::Caller::User), Mode::Preview).unwrap();
            session.set_fetch(slow);
            let (mut progress, mut longest, started) = (Progress::Waiting, Duration::ZERO, Instant::now());
            while progress != Progress::Done {
                let before = Instant::now();
                progress = session.step(&mut engine, Duration::from_millis(4), false);
                if progress == Progress::Heavy {
                    assert!(stopped || started.elapsed() >= Duration::from_millis(700), "the pending download was handed to the step that holds the engine");
                    progress = session.step(&mut engine, Duration::from_millis(4), true);
                }
                longest = longest.max(before.elapsed());
                if stopped && started.elapsed() > Duration::from_millis(300) {
                    session.stop_handle().stop();
                }
            }
            assert!(longest < Duration::from_millis(400), "one step took {longest:?}");
            let outcome = session.finish(&mut engine);
            if stopped {
                assert!(outcome.result.is_err_and(|failure| failure.to_string().contains("stopped")));
                std::thread::sleep(Duration::from_millis(200));
                assert!(STOPPED.load(Ordering::Relaxed), "the download went on after Stop");
            } else {
                assert_eq!(outcome.result.unwrap(), Some(serde_json::json!("slow.pdf")));
            }
        }
    }
}
