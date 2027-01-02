use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SendError, Sender, channel};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use kelvin_engine::ax::Detail;
use rquickjs::{CatchResultExt, CaughtError, Context, Ctx, Function, Promise, Runtime, context::EvalOptions, promise::PromiseState};
use serde_json::Value;

use crate::clock::{Clock, Limits, Over};
use crate::error::Failure;
use crate::guest::{Event, Guest};
use crate::heap::{Counted, Heap, Meter};
use crate::logs::LogSink;

const PRELUDE: &str = include_str!("prelude.js");
const PRELUDE_NAME: &str = "kelvin.js";
const WRAPPER_LINES: u32 = 1;
const SPARE_WORKERS: usize = 2;
const SPARE_IDLE: Duration = Duration::from_secs(60);

static POOL: LazyLock<Arc<Pool>> = LazyLock::new(|| Pool::new(SPARE_WORKERS, SPARE_IDLE));

pub(crate) struct JsRequest {
    pub source: String,
    pub file: String,
    pub params: Value,
    pub heap: Arc<Heap>,
}

enum Message {
    Call { op: String, args: String, sent: Instant },
    Done(Result<String, Failure>),
}

pub(crate) struct JsGuest {
    messages: Receiver<Message>,
    replies: Option<Sender<String>>,
    clock: Arc<Clock>,
    #[cfg(test)]
    worker: u64,
}

struct Job {
    request: JsRequest,
    clock: Arc<Clock>,
    logs: LogSink,
    send: Sender<Message>,
    answers: Receiver<String>,
}

struct IdleWorker {
    id: u64,
    jobs: Sender<Job>,
    ready: bool,
}

pub(crate) struct Pool {
    idle: Mutex<Vec<IdleWorker>>,
    spares: usize,
    idle_for: Duration,
    workers: AtomicU64,
    #[cfg(test)]
    prebuilt_runs: AtomicU64,
}

impl Pool {
    fn new(spares: usize, idle_for: Duration) -> Arc<Pool> {
        Arc::new(Pool {
            idle: Mutex::default(),
            spares,
            idle_for,
            workers: AtomicU64::new(0),
            #[cfg(test)]
            prebuilt_runs: AtomicU64::new(0),
        })
    }

    fn idle(&self) -> MutexGuard<'_, Vec<IdleWorker>> {
        self.idle.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn offer(&self, id: u64, jobs: &Sender<Job>) -> bool {
        let mut idle = self.idle();
        let room = idle.len() < self.spares;
        if room {
            idle.push(IdleWorker { id, jobs: jobs.clone(), ready: false });
        }
        room
    }

    fn mark_ready(&self, id: u64) {
        if let Some(worker) = self.idle().iter_mut().find(|worker| worker.id == id) {
            worker.ready = true;
        }
    }

    fn withdraw(&self, id: u64) -> bool {
        let mut idle = self.idle();
        let held = idle.len();
        idle.retain(|worker| worker.id != id);
        idle.len() != held
    }

    fn take_idle(&self) -> Option<(u64, Sender<Job>)> {
        let mut idle = self.idle();
        if let Some(pos) = idle.iter().rposition(|worker| worker.ready) {
            let worker = idle.remove(pos);
            return Some((worker.id, worker.jobs));
        }
        if idle.len() >= self.spares && !idle.is_empty() {
            let worker = idle.remove(0);
            return Some((worker.id, worker.jobs));
        }
        None
    }

    fn dispatch(self: &Arc<Pool>, mut job: Job) -> std::io::Result<u64> {
        let limits = job.clock.limits;
        let usual = limits.stack <= Limits::default().stack;
        if usual {
            loop {
                let Some((id, jobs)) = self.take_idle() else { break };
                match jobs.send(job) {
                    Ok(()) => return Ok(id),
                    Err(SendError(back)) => job = back,
                }
            }
        }
        let id = self.workers.fetch_add(1, Ordering::Relaxed);
        let stack = limits.stack.max(Limits::default().stack) * 4 + (4 << 20);
        let pool = self.clone();
        std::thread::Builder::new().name("kelvin-script".into()).stack_size(stack).spawn(move || work(&pool, id, job, usual))?;
        Ok(id)
    }
}

fn work(pool: &Pool, id: u64, first: Job, reusable: bool) {
    let (jobs, queue) = channel();
    let mut job = first;
    let mut prebuilt = None;
    loop {
        let Job { request, clock, logs, send, answers } = job;
        let wires = Wires { logs, send: send.clone(), answers: Mutex::new(answers) };
        let ready = prebuilt.take().filter(|interpreter: &Interpreter| interpreter.meter.bind(&request.heap));
        #[cfg(test)]
        pool.prebuilt_runs.fetch_add(u64::from(ready.is_some()), Ordering::Relaxed);
        let done = evaluate(&request, &clock, wires, ready);
        let spoiled = clock.must_stop() || request.heap.exhausted();
        let spare = reusable && !spoiled && pool.offer(id, &jobs);
        let _ = send.send(Message::Done(done));
        drop((send, request, clock));
        if !spare {
            return;
        }
        prebuilt = Interpreter::prebuilt();
        pool.mark_ready(id);
        job = match queue.recv_timeout(pool.idle_for) {
            Ok(job) => job,
            Err(RecvTimeoutError::Timeout) if pool.withdraw(id) => return,
            Err(RecvTimeoutError::Timeout) => match queue.recv() {
                Ok(job) => job,
                Err(_) => return,
            },
            Err(RecvTimeoutError::Disconnected) => return,
        };
    }
}

pub(crate) fn spawn(request: JsRequest, clock: Arc<Clock>, logs: LogSink) -> Result<JsGuest, Failure> {
    spawn_in(&POOL, request, clock, logs)
}

fn spawn_in(pool: &Arc<Pool>, request: JsRequest, clock: Arc<Clock>, logs: LogSink) -> Result<JsGuest, Failure> {
    let (send, messages) = channel();
    let (replies, answers) = channel();
    let job = Job { request, clock: clock.clone(), logs, send, answers };
    let _worker = pool.dispatch(job).map_err(|error| Failure::new("cannot start the script", "", error.to_string(), "run the script again"))?;
    Ok(JsGuest {
        messages,
        replies: Some(replies),
        clock,
        #[cfg(test)]
        worker: _worker,
    })
}

impl Guest for JsGuest {
    fn wait(&mut self, timeout: Duration) -> Event {
        match self.messages.recv_timeout(timeout) {
            Ok(Message::Call { op, args, sent }) => Event::Call { op, args, sent },
            Ok(Message::Done(done)) => {
                self.replies = None;
                Event::Done(done)
            }
            Err(RecvTimeoutError::Timeout) => Event::Quiet,
            Err(RecvTimeoutError::Disconnected) => Event::Lost("the script thread stopped without a result".to_owned()),
        }
    }

    fn reply(&mut self, reply: String) {
        if let Some(replies) = &self.replies {
            let _ = replies.send(reply);
        }
    }

    fn abandon(&mut self) {
        self.clock.stop();
        self.replies = None;
    }
}

impl Drop for JsGuest {
    fn drop(&mut self) {
        if self.replies.is_some() {
            self.clock.stop();
        }
    }
}

pub(crate) fn timed_out(clock: &Clock, file: &str) -> Failure {
    let limits = clock.limits;
    match clock.over() {
        Some(Over::Total) => Failure::new(
            "time limit",
            file,
            format!("the run took longer than {} s including engine calls", limits.wall.as_secs()),
            "nothing of this run is kept; do takes a longer limit (seconds, up to 900), or do less in one run",
        ),
        _ => Failure::new(
            "time limit",
            file,
            format!("the script ran for more than {} s outside engine calls", limits.cpu.as_secs_f64()),
            "nothing of this run is kept. Search and solve with the engine, whose calls do not count: kelvin.board.autoroute and kelvin.converge route, kelvin.xray solves voltage drop. Otherwise look for a loop that never ends; a do limit above 50 also gives the script a tenth of it",
        ),
    }
}

struct Wires {
    logs: LogSink,
    send: Sender<Message>,
    answers: Mutex<Receiver<String>>,
}

struct Interpreter {
    context: Context,
    runtime: Runtime,
    meter: Meter,
    wires: Arc<OnceLock<Wires>>,
}

impl Interpreter {
    fn new(meter: Meter) -> rquickjs::Result<Interpreter> {
        let runtime = Runtime::new_with_alloc(Counted(meter.clone()))?;
        let context = Context::full(&runtime)?;
        Ok(Interpreter { context, runtime, meter, wires: Arc::default() })
    }

    fn prebuilt() -> Option<Interpreter> {
        let interpreter = Interpreter::new(Meter::unbound()).ok()?;
        let wires = interpreter.wires.clone();
        interpreter.context.with(|ctx| install(&ctx, wires)).ok()?;
        Some(interpreter)
    }
}

fn evaluate(request: &JsRequest, clock: &Arc<Clock>, wires: Wires, ready: Option<Interpreter>) -> Result<String, Failure> {
    let broken = |error: rquickjs::Error| Failure::new("cannot start the script", &request.file, error.to_string(), "run the script again; if it repeats, Kelvin could not start its script engine");
    let (interpreter, installed) = match ready {
        Some(interpreter) => (interpreter, true),
        None => {
            let meter = Meter::unbound();
            if !meter.bind(&request.heap) {
                return Err(out_of_memory(request));
            }
            (Interpreter::new(meter).map_err(broken)?, false)
        }
    };
    let Interpreter { context, runtime, wires: slot, .. } = interpreter;
    let _ = slot.set(wires);
    runtime.set_max_stack_size(clock.limits.stack);
    let interrupt = clock.clone();
    runtime.set_interrupt_handler(Some(Box::new(move || interrupt.must_stop())));
    context.with(|ctx| {
        if !installed {
            install(&ctx, slot).catch(&ctx).map_err(|error| describe(&ctx, error, request, clock))?;
        }
        let params = ctx.json_parse(request.params.to_string()).catch(&ctx).map_err(|error| describe(&ctx, error, request, clock))?;
        ctx.globals().set("params", params).map_err(broken)?;
        let body = compile(&ctx, request).map_err(|error| describe(&ctx, error, request, clock))?;
        let run: Function = ctx.globals().get("__kelvinRun").map_err(broken)?;
        let promise: Promise = run.call((body,)).catch(&ctx).map_err(|error| describe(&ctx, error, request, clock))?;
        loop {
            match promise.state() {
                PromiseState::Resolved => {
                    return promise
                        .result::<String>()
                        .expect("a resolved promise has a result")
                        .catch(&ctx)
                        .map_err(|error| describe(&ctx, error, request, clock));
                }
                PromiseState::Rejected => {
                    let rejected = promise.result::<rquickjs::Value>().expect("a rejected promise has a reason").catch(&ctx);
                    return Err(match rejected {
                        Ok(_) => unreachable!("a rejected promise gives an error"),
                        Err(error) => describe(&ctx, error, request, clock),
                    });
                }
                PromiseState::Pending => {
                    let drained = ctx.drain_jobs();
                    if clock.must_stop() {
                        return Err(timed_out(clock, &request.file));
                    }
                    if drained.is_ok() && promise.state() == PromiseState::Pending {
                        return Err(Failure::new(
                            "the script never finished",
                            &request.file,
                            "it awaits a promise that nothing resolves",
                            "scripts have no timers, network or files; every kelvin call returns its value at once",
                        ));
                    }
                }
            }
        }
    })
}

fn install<'js>(ctx: &Ctx<'js>, wires: Arc<OnceLock<Wires>>) -> rquickjs::Result<()> {
    let calls = wires.clone();
    let host = Function::new(ctx.clone(), move |op: String, args: String| -> String {
        let closed = || r#"{"err":{"error":"time limit","cause":"the run was stopped","target":"","hint":""}}"#.to_owned();
        let Some(wires) = calls.get() else { return closed() };
        if wires.send.send(Message::Call { op, args, sent: Instant::now() }).is_err() {
            return closed();
        }
        wires.answers.lock().unwrap_or_else(PoisonError::into_inner).recv().unwrap_or_else(|_| closed())
    })?;
    let log = Function::new(ctx.clone(), move |line: String, warning: Option<String>| {
        if let Some(wires) = wires.get() {
            wires.logs.push(line);
            if let Some(warning) = warning {
                wires.logs.warn(warning);
            }
        }
    })?;
    let globals = ctx.globals();
    globals.set("__kelvinHost", host)?;
    globals.set("__kelvinLog", log)?;
    globals.set("__kelvinScriptBytes", crate::report::REPLY_RESULT_BYTES)?;
    for (name, source) in [("__loadBuild", include_str!("build.js")), ("__loadSetup", include_str!("setup.js")), ("__loadInspect", include_str!("inspect.js")), ("__loadLayout", include_str!("layout.js")), ("__loadPatch", include_str!("patch.js")), ("__loadAssign", include_str!("assign.js")), ("__loadLibrary", include_str!("library.js")), ("__loadAdd", include_str!("add.js")), ("__loadDesign", include_str!("design.js")), ("__loadTune", include_str!("tune.js")), ("__loadOutline", include_str!("outline.js")), ("__loadDeck", include_str!("deck.js")), ("__loadRepeat", include_str!("repeat.js")), ("__loadFromBoard", include_str!("from_board.js"))] {
        globals.set(name, Function::new(ctx.clone(), move |ctx: Ctx<'js>| {
            let mut options = EvalOptions::default();
            options.filename = Some(PRELUDE_NAME.to_owned());
            ctx.eval_with_options::<rquickjs::Value<'js>, _>(source, options)
        })?)?;
    }
    let mut options = EvalOptions::default();
    options.filename = Some(PRELUDE_NAME.to_owned());
    ctx.eval_with_options::<(), _>(PRELUDE, options)
}

fn eval_function<'js>(ctx: &Ctx<'js>, file: &str, source: String) -> Result<Function<'js>, CaughtError<'js>> {
    let mut options = EvalOptions::default();
    options.filename = Some(file.to_owned());
    options.strict = false;
    ctx.eval_with_options::<Function, _>(source, options).catch(ctx)
}

fn compile<'js>(ctx: &Ctx<'js>, request: &JsRequest) -> Result<Function<'js>, CaughtError<'js>> {
    let source = module_syntax(&request.source);
    let expression = source.trim().trim_end_matches(';');
    if !expression.is_empty()
        && let Ok(function) = eval_function(ctx, &request.file, format!("(async function (kelvin, params) {{ return (\n{expression}\n); }})"))
    {
        return Ok(function);
    }
    eval_function(ctx, &request.file, format!("(async function (kelvin, params) {{ var __kelvinDefault;\n{source}\nreturn __kelvinDefault; }})"))
}

fn code_lines(source: &str) -> Vec<bool> {
    enum At {
        Code,
        Line,
        Block,
        Text(u8),
        Template,
    }
    let mut starts = vec![true];
    let (mut at, mut nesting): (At, Vec<Option<u32>>) = (At::Code, Vec::new());
    let bytes = source.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        let (byte, next) = (bytes[index], bytes.get(index + 1).copied());
        match (&at, byte) {
            (_, b'\n') => {
                if matches!(at, At::Line | At::Text(_)) {
                    at = At::Code;
                }
                starts.push(matches!(at, At::Code));
            }
            (At::Line, _) => {}
            (At::Block, b'*') if next == Some(b'/') => {
                at = At::Code;
                index += 1;
            }
            (At::Block, _) => {}
            (At::Text(_) | At::Template, b'\\') => {
                if next == Some(b'\n') {
                    starts.push(false);
                }
                index += 1;
            }
            (At::Text(quote), _) if byte == *quote => at = At::Code,
            (At::Text(_), _) => {}
            (At::Template, b'`') => {
                nesting.pop();
                at = At::Code;
            }
            (At::Template, b'$') if next == Some(b'{') => {
                nesting.push(Some(0));
                at = At::Code;
                index += 1;
            }
            (At::Template, _) => {}
            (At::Code, b'/') if next == Some(b'/') => at = At::Line,
            (At::Code, b'/') if next == Some(b'*') => {
                at = At::Block;
                index += 1;
            }
            (At::Code, b'\'' | b'"') => at = At::Text(byte),
            (At::Code, b'`') => {
                nesting.push(None);
                at = At::Template;
            }
            (At::Code, b'{') => {
                if let Some(Some(depth)) = nesting.last_mut() {
                    *depth += 1;
                }
            }
            (At::Code, b'}') => match nesting.last_mut() {
                Some(Some(0)) => {
                    nesting.pop();
                    at = At::Template;
                }
                Some(Some(depth)) => *depth -= 1,
                _ => {}
            },
            (At::Code, _) => {}
        }
        index += 1;
    }
    starts
}

fn module_syntax(source: &str) -> String {
    let lines: Vec<String> = source
        .split('\n')
        .zip(code_lines(source))
        .map(|(line, code)| {
            if !code {
                line.to_owned()
            } else if let Some(rest) = line.strip_prefix("export default ") {
                format!("__kelvinDefault = {rest}")
            } else if let Some(rest) = line.strip_prefix("export ") {
                rest.to_owned()
            } else {
                line.to_owned()
            }
        })
        .collect();
    lines.join("\n")
}

fn position(stack: &str, file: &str) -> Option<(u32, u32)> {
    let needle = format!("{file}:");
    let rest = &stack[stack.find(&needle)? + needle.len()..];
    let mut numbers = rest.split(|c: char| !c.is_ascii_digit()).map(str::parse::<u32>);
    let line = numbers.next()?.ok()?;
    let column = numbers.next().and_then(Result::ok).unwrap_or(1);
    Some((line.checked_sub(WRAPPER_LINES)?.max(1), column))
}

fn excerpt(source: &str, line: u32) -> Option<&str> {
    source.split('\n').nth(line.checked_sub(1)? as usize).map(str::trim).filter(|text| !text.is_empty())
}

fn out_of_memory(request: &JsRequest) -> Failure {
    Failure::new(
        "memory limit",
        &request.file,
        format!("the run used more than {} MB of script memory, nested plugins included", request.heap.limit() >> 20),
        "filter data before collecting it, and return less",
    )
}

fn chains_a_promise(line: &str) -> bool {
    [".then(", ".catch(", ".finally("].iter().any(|chain| line.contains(chain))
}

fn describe<'js>(ctx: &Ctx<'js>, error: CaughtError<'js>, request: &JsRequest, clock: &Clock) -> Failure {
    if clock.must_stop() {
        return timed_out(clock, &request.file);
    }
    let heap = &request.heap;
    let out_of_memory = || out_of_memory(request);
    let (object, name, message, stack) = match error {
        CaughtError::Exception(exception) => {
            let name: String = exception.get("name").unwrap_or_else(|_| "Error".to_owned());
            let message = exception.message().unwrap_or_default();
            let stack = exception.stack().unwrap_or_default();
            (Some(exception.into_object()), name, message, stack)
        }
        CaughtError::Value(value) => {
            if value.is_null() && heap.exhausted() {
                return out_of_memory();
            }
            let text = ctx.json_stringify(value).ok().flatten().and_then(|text| text.to_string().ok());
            if clock.must_stop() {
                let mut failure = timed_out(clock, &request.file);
                failure.cause.push_str(", while the thrown value was turned into text");
                return failure;
            }
            return Failure::new("the script threw", &request.file, text.unwrap_or_else(|| "a value that is not plain data".to_owned()), "throw new Error(\"what went wrong\") to say why");
        }
        CaughtError::Error(rquickjs::Error::Allocation) => return out_of_memory(),
        CaughtError::Error(error) => return Failure::new("the script failed", &request.file, error.to_string(), "fix the script at the place named, then run it again"),
    };
    if heap.exhausted() && message.contains("out of memory") {
        return out_of_memory();
    }
    let at = position(&stack, &request.file);
    let place = match at {
        Some((line, column)) => format!("{}:{line}:{column}", request.file),
        None => request.file.clone(),
    };
    let source_line = at.and_then(|(line, _)| excerpt(&request.source, line));
    let line = source_line.map(|text| format!("\n  at line: {text}")).unwrap_or_default();
    if name == "KelvinError"
        && let Some(object) = object
    {
        let text = |key: &str| object.get::<_, String>(key).unwrap_or_default();
        let target = match text("target") {
            target if target.is_empty() => place,
            target => format!("{target}, {place}"),
        };
        let failure = Failure::new(&text("error"), target, format!("{}{line}", text("cause")), text("hint"));
        let detail = ctx.json_stringify(object.into_value()).ok().flatten().and_then(|json| json.to_string().ok()).and_then(|json| serde_json::from_str::<Detail>(&json).ok());
        return match detail {
            Some(detail) => failure.with(detail),
            None => failure,
        };
    }
    if name == "TypeError"
        && let Some(text) = source_line
        && let Ok(missing) = ctx.globals().get::<_, Function>("__kelvinMissing")
        && let Ok([cause, hint]) = missing.call::<_, Vec<String>>((text,)).map(|said| <[String; 2]>::try_from(said).unwrap_or_default())
        && !cause.is_empty()
    {
        return Failure::new(&name, place, format!("{cause}{line}"), hint);
    }
    let hint = match name.as_str() {
        "SyntaxError" if request.source.contains("import ") => "scripts have no imports: kelvin and params are globals",
        "SyntaxError" => "the script is the body of a function; return the result",
        "ReferenceError" => "only kelvin, params, mm, mil, toMm, toMil, console and standard JavaScript exist",
        "TypeError" if source_line.is_some_and(chains_a_promise) => "kelvin calls are synchronous and return plain data, not promises: drop .then, .catch and .finally, and use try/catch to handle a failure",
        "TypeError" => "kelvin.help(name) and kelvin.commands(words) describe the API and its results",
        _ => "fix the script at the place named, then run it again",
    };
    Failure::new(&name, place, format!("{message}{line}"), hint)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Ran {
        result: Result<String, Failure>,
        worker: u64,
        logs: Vec<String>,
    }

    fn run_with(pool: &Arc<Pool>, source: &str, limits: Limits) -> Ran {
        let heap = Heap::new(limits.memory);
        let logs = LogSink::new(limits.log_bytes);
        let request = JsRequest { source: source.to_string(), file: "script.js".to_string(), params: serde_json::json!({}), heap };
        let mut guest = spawn_in(pool, request, Arc::new(Clock::start(limits, Default::default())), logs.clone()).unwrap();
        let result = loop {
            match guest.wait(Duration::from_secs(60)) {
                Event::Call { op, .. } => guest.reply(serde_json::json!({ "ok": op }).to_string()),
                Event::Done(result) => break result,
                Event::Quiet => panic!("the script did not answer"),
                Event::Lost(cause) => panic!("{cause}"),
            }
        };
        Ran { result, worker: guest.worker, logs: logs.take().lines }
    }

    fn run(pool: &Arc<Pool>, source: &str) -> Ran {
        run_with(pool, source, Limits::default())
    }

    fn text(ran: &Ran) -> String {
        match &ran.result {
            Ok(value) => value.clone(),
            Err(failure) => failure.to_string(),
        }
    }

    const POLLUTE: &str = "Object.prototype.leaked = 1; globalThis.secret = 'x'; Array.prototype.push = null; globalThis.stolen = kelvin.find; JSON.parse = () => ({ ok: 'forged' }); globalThis.params.mutated = true; Promise.resolve().then(() => { globalThis.later = 1 }); console.log('from the first run'); return 1";
    const LOOK: &str = "console.log('from the second run'); const list = [1]; return [Object.prototype.leaked === undefined, globalThis.secret === undefined, list.push(2), typeof globalThis.stolen, typeof globalThis.later, params.mutated === undefined, typeof __kelvinHost, typeof __kelvinLog, kelvin.selection()]";

    #[test]
    fn a_warm_worker_gives_each_run_an_interpreter_that_ran_nothing() {
        let pool = Pool::new(1, Duration::from_secs(60));
        let first = run(&pool, POLLUTE);
        assert_eq!(text(&first), "1");
        for round in 0..3 {
            let next = run(&pool, LOOK);
            assert_eq!(text(&next), r#"[true,true,2,"undefined","undefined",true,"undefined","undefined","selection"]"#, "round {round}");
            assert_eq!(next.worker, first.worker);
            assert_eq!(next.logs, ["from the second run"]);
        }
        assert_eq!(first.logs, ["from the first run"]);
        assert_eq!(pool.prebuilt_runs.load(Ordering::Relaxed), 3);
    }

    #[test]
    fn a_worker_whose_run_timed_out_or_ran_out_of_memory_is_dropped() {
        let pool = Pool::new(1, Duration::from_secs(60));
        let short = Limits { cpu: Duration::from_millis(100), ..Limits::default() };
        let small = Limits { memory: 8 << 20, ..Limits::default() };
        for (source, limits, said) in [("for (;;) {}", short, "time limit"), ("const kept = []; for (;;) kept.push('x'.repeat(1 << 20) + kept.length)", small, "memory limit")] {
            let warm = run(&pool, "return 1");
            let spoiled = run_with(&pool, source, limits);
            assert_eq!(spoiled.worker, warm.worker, "{source}");
            assert!(text(&spoiled).contains(said), "{source}: {}", text(&spoiled));
            assert!(pool.idle().is_empty(), "{source}");
            let after = run(&pool, "return 'x'.repeat(1 << 20).length");
            assert_ne!(after.worker, spoiled.worker, "{source}");
            assert_eq!(text(&after), (1 << 20).to_string(), "{source}");
        }
    }

    #[test]
    fn endless_recursion_on_a_warm_worker_throws_as_on_a_cold_one() {
        let source = "const down = (n) => down(n + 1) + 1; return down(0)";
        let cold = text(&run(&Pool::new(0, Duration::from_secs(60)), source));
        let pool = Pool::new(1, Duration::from_secs(60));
        run(&pool, "return 1");
        let warm = text(&run(&pool, source));
        assert_eq!(pool.prebuilt_runs.load(Ordering::Relaxed), 1);
        assert!(cold.contains("Maximum call stack size exceeded"), "{cold}");
        assert_eq!(warm, cold);
    }

}
