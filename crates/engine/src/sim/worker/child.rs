use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::Value;

use crate::sch::eeschema_helpers::{LoadedSchematic, load_schematic_texts};
use crate::sim::files;
use crate::sim::simulator::ngspice::Ngspice;

use super::{REPLY_LIMIT, Request, Tag, lock, receive, send, spawn};

const STACK: usize = 64 << 20;
const REQUEST_LIMIT: usize = 1 << 30;

type Run = fn(&LoadedSchematic, &str, &Value) -> Result<Value, Value>;

struct Line {
    from: File,
    to: File,
}

impl Line {
    fn say(&mut self, tag: Tag, body: &[u8]) -> i32 {
        i32::from(send(&mut self.to, tag, body).is_err())
    }

    fn ask(&mut self, path: &Path) -> io::Result<Option<Vec<u8>>> {
        let Some(text) = path.to_str() else { return Ok(None) };
        send(&mut self.to, Tag::Ask, text.as_bytes())?;
        match receive(&mut self.from, REQUEST_LIMIT)? {
            (Tag::Bytes, bytes) => Ok(Some(bytes)),
            _ => Ok(None),
        }
    }
}

fn load(request: &Request) -> Result<LoadedSchematic, String> {
    let sheets = request.sheets.iter().map(|(file, text)| (file.clone(), text.clone().into_bytes())).collect();
    let loaded = load_schematic_texts(&request.root, request.project.clone(), sheets).map_err(|error| error.to_string())?;
    match loaded.schematic.errors.first() {
        Some(problem) => Err(format!("The open schematic could not be handed to the simulation: {problem}")),
        None => Ok(loaded),
    }
}

fn answer(request: &Request, run: Run) -> (Tag, Vec<u8>) {
    #[cfg(debug_assertions)]
    if let Some(found) = super::probe::run(&request.name, &request.args) {
        return (Tag::Done, found.to_string().into_bytes());
    }
    let result = match load(request) {
        Ok(loaded) => run(&loaded, &request.name, &request.args),
        Err(why) => return (Tag::Broken, why.into_bytes()),
    };
    let (tag, value) = match result {
        Ok(value) => (Tag::Done, value),
        Err(value) => (Tag::Failed, value),
    };
    let body = value.to_string().into_bytes();
    if body.len() > REPLY_LIMIT {
        let why = format!("The result is {} MB and the most is {} MB. Ask for fewer signals, a shorter time or a larger step.", body.len() >> 20, REPLY_LIMIT >> 20);
        return (Tag::Broken, why.into_bytes());
    }
    (tag, body)
}

fn prepare(library: &Path) -> Result<(), String> {
    let randomness_is_ready = std::collections::HashMap::<u8, u8>::new();
    drop(randomness_is_ready);
    Ngspice::load_before_lock(library).map_err(|error| error.0)?;
    let own = std::env::current_exe().map_err(|error| error.to_string())?;
    if File::open(&own).is_err() {
        return Err("the worker cannot read its own program before the lock, so the lock cannot be proven".to_string());
    }
    lock::apply().map_err(|error| format!("This system did not lock the simulation worker, so an agent cannot run a simulation here: {error}"))?;
    if File::open(&own).is_ok() {
        return Err("This system did not lock the simulation worker, so an agent cannot run a simulation here: files stayed open to it".to_string());
    }
    Ok(())
}

pub fn serve(words: &[String], run: Run) -> i32 {
    let Some((library, handles)) = words.split_first() else { return 2 };
    let Ok((from, to)) = spawn::pipes_of_worker(handles) else { return 2 };
    let mut line = Line { from, to };
    if let Err(why) = prepare(&PathBuf::from(library)) {
        return line.say(Tag::Broken, why.as_bytes());
    }
    let working = std::thread::Builder::new().stack_size(STACK).spawn(move || {
        if line.say(Tag::Ready, env!("CARGO_PKG_VERSION").as_bytes()) != 0 {
            return 1;
        }
        let request = match receive(&mut line.from, REQUEST_LIMIT) {
            Ok((Tag::Request, body)) => serde_json::from_slice::<Request>(&body),
            _ => return 1,
        };
        let request = match request {
            Ok(request) => request,
            Err(error) => return line.say(Tag::Broken, error.to_string().as_bytes()),
        };
        let line = Arc::new(Mutex::new(line));
        let asking = line.clone();
        files::serve_from(Box::new(move |path| asking.lock().unwrap_or_else(PoisonError::into_inner).ask(path).unwrap_or(None)));
        let (tag, body) = std::panic::catch_unwind(|| answer(&request, run)).unwrap_or_else(|_| (Tag::Broken, b"The simulation worker failed inside.".to_vec()));
        line.lock().unwrap_or_else(PoisonError::into_inner).say(tag, &body)
    });
    working.map_or(1, |thread| thread.join().unwrap_or(1))
}
