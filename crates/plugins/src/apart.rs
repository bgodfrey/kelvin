use std::path::Path;

use kelvin_engine::core::{Args, CommandError, Engine, find_query};
use kelvin_engine::sch::eeschema_helpers::LoadedSchematic;
use kelvin_engine::sim::simulator::queries::{WORKER_QUERIES, worker_query};
use kelvin_engine::sim::strict;
use kelvin_engine::sim::worker::{self, Limits, Request, Stop, Worker, longest_wait};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::error::Failure;
use crate::host::Host;
use crate::sim::{self, SimRun, TARGET};

pub use kelvin_engine::sim::worker::ARGUMENT as SIM_WORKER;

pub(crate) const OWN_SIMULATOR: &str = "an agent runs only the simulator that Kelvin found";

pub fn sim_worker(words: &[String]) -> i32 {
    worker::serve(words, answer)
}

fn answer(loaded: Option<LoadedSchematic>, folder: &Path, name: &str, args: &Value) -> Result<Value, Value> {
    let missing = || json!({ "refused": "the project has no schematic" });
    if name == TARGET {
        let args = SimRun::deserialize(args).map_err(|error| json!(sim::failure(error.to_string())))?;
        return sim::run_on(|| loaded.ok_or_else(|| sim::failure(missing().to_string())), folder, args, || false).map_err(|failure| json!(failure));
    }
    let loaded = loaded.ok_or_else(missing)?;
    worker_query(&loaded, name, args).map_err(|error| match error {
        CommandError::Argument { name, reason } => json!({ "argument": name, "reason": reason }),
        other => json!({ "refused": other.to_string() }),
    })
}

pub fn runs_apart(name: &str) -> bool {
    WORKER_QUERIES.contains(&name)
}

fn timed(args: &mut Value, asked: u64) -> Limits {
    let timeout = longest_wait(asked);
    if let Some(args) = args.as_object_mut() {
        args.insert("timeout".to_owned(), json!(timeout));
    }
    Limits::of(timeout)
}

fn asked_timeout(name: &str, args: &Value) -> Result<u64, CommandError> {
    let def = find_query(name).ok_or_else(|| CommandError::UnknownCommand(name.to_owned()))?;
    Ok(Args::parse(def.args, args)?.int("timeout").max(1).unsigned_abs())
}

pub fn query(engine: &Engine, name: &str, args: &Value, stop: &dyn Fn() -> bool) -> Result<Value, CommandError> {
    if !runs_apart(name) {
        return Err(CommandError::UnknownCommand(name.to_owned()));
    }
    let mut args = if args.is_null() { json!({}) } else { args.clone() };
    if !args["ngspice"].is_null() {
        return Err(CommandError::argument("ngspice", OWN_SIMULATOR.to_owned()));
    }
    let asked = asked_timeout(name, &args)?;
    let limits = timed(&mut args, asked);
    let request = Request::of(engine, name, args)?;
    let worker = Worker::installed()?;
    worker.run(&request, &engine.design().dir, limits, stop).map_err(|stopped| match stopped {
        Stop::Cancelled => CommandError::Refused("the simulation was stopped".to_owned()),
        Stop::Broken(why) => CommandError::Refused(why),
        Stop::Failed(found) => match (found["argument"].as_str(), found["reason"].as_str()) {
            (Some(name), Some(reason)) => CommandError::argument(name, reason.to_owned()),
            _ => CommandError::Refused(found["refused"].as_str().unwrap_or("the simulation failed").to_owned()),
        },
    })
}

impl Host<'_> {
    pub(crate) fn simulate(&mut self, args: SimRun) -> Result<Value, Failure> {
        if self.state.simulates_apart("sim_run") {
            return self.state.simulated.take().unwrap_or_else(|| Err(sim::failure("the simulation did not start".to_owned())));
        }
        let (clock, interrupt, job) = (self.state.clock.clone(), self.state.interrupt.clone(), self.engine.run_job());
        sim::run(self.engine, args, move || job.cancelled() || interrupt.as_ref().is_some_and(|reporter| reporter.is_cancelled()) || clock.must_interrupt())
    }
}

pub(crate) fn script(engine: &Engine, args: SimRun, given: Value, strict: bool) -> Result<impl FnOnce(&dyn Fn() -> bool) -> Result<Value, Failure> + Send + use<>, Failure> {
    if args.ngspice.is_some() {
        return Err(Failure::new("not allowed for an agent", TARGET, OWN_SIMULATOR, "leave ngspice out"));
    }
    if strict && let Some(command) = &args.command && let Err(refused) = strict::netlist(&format!("title\n{command}")) {
        return Err(sim::failed(refused.to_string(), None));
    }
    let mut given = if given.is_null() { Value::Object(Map::new()) } else { given };
    let limits = timed(&mut given, args.timeout.unwrap_or(sim::DEFAULT_TIMEOUT));
    let mut request = match args.netlist {
        Some(_) => Request::without_schematic(engine, TARGET, given),
        None => Request::of(engine, TARGET, given).map_err(|error| sim::failure(error.to_string()))?,
    };
    request.strict = strict;
    let project = engine.design().dir.clone();
    Ok(move |stop: &dyn Fn() -> bool| {
        Worker::installed().map_err(|error| Stop::Broken(error.into())).and_then(|worker| worker.run(&request, &project, limits, stop)).or_else(|stopped| match stopped {
            Stop::Cancelled => Ok(sim::cancelled(args.command.as_deref(), &["cancelled".to_owned()])),
            Stop::Broken(why) => Err(sim::failure(why)),
            Stop::Failed(found) => {
                let text = |key: &str| found[key].as_str().unwrap_or_default();
                Err(Failure::new(text("error"), text("target"), text("cause"), text("hint")))
            }
        })
    })
}
