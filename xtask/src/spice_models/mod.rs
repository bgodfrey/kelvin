mod corpus;
mod examples;
mod pspice_data;

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::fs_util::oracle_dir;
use corpus::{Entry, Example, entries};

const MOST: Duration = Duration::from_secs(300);

struct Verdict {
    word: String,
    detail: String,
    rows: Vec<String>,
}

fn folders() -> (PathBuf, PathBuf) {
    let root = oracle_dir("spice-models");
    (root.join("downloads"), root.join("work"))
}

pub(crate) fn one(id: &str) -> ExitCode {
    let (cache, work) = folders();
    let Some(entry) = entries().into_iter().find(|entry| entry.id == id) else { return ExitCode::from(2) };
    let (word, detail, rows) = match entry.files(&cache, &work) {
        Ok(files) => examples::run(&entry, &files),
        Err(error) => ("no-file", error, Vec::new()),
    };
    for row in rows {
        println!("row\t{row}");
    }
    println!("verdict\t{word}\t{}", detail.replace(['\n', '\t'], " "));
    ExitCode::SUCCESS
}

fn apart(id: &str) -> Verdict {
    let failed = |detail: String| Verdict { word: "fails".into(), detail, rows: Vec::new() };
    let program = std::env::current_exe().expect("the running program has a path");
    let mut child = match Command::new(program).args(["spice-models", "--one", id]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() {
        Ok(child) => child,
        Err(error) => return failed(format!("could not start: {error}")),
    };
    let mut pipe = child.stdout.take().expect("the output is piped");
    let reader = std::thread::spawn(move || {
        let mut text = Vec::new();
        let _ = pipe.read_to_end(&mut text);
        String::from_utf8_lossy(&text).into_owned()
    });
    let since = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if since.elapsed() < MOST => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let text = reader.join().unwrap_or_default();
    let rows = text.lines().filter_map(|line| line.strip_prefix("row\t")).map(str::to_owned).collect();
    match (text.lines().find_map(|line| line.strip_prefix("verdict\t")).and_then(|rest| rest.split_once('\t')), status) {
        (Some((word, detail)), _) => Verdict { word: word.into(), detail: detail.into(), rows },
        (None, None) => failed(format!("no result in {} s", MOST.as_secs())),
        (None, Some(status)) => failed(format!("the simulator ended the program: {status}")),
    }
}

pub(crate) fn run(args: &[&str]) -> ExitCode {
    let (cache, _) = folders();
    let (only, results) = match args {
        [] => (None, None),
        ["--only", only] => (Some(*only), None),
        ["--results", file] => (None, Some(Path::new(*file))),
        _ => {
            eprintln!("usage: cargo xtask spice-models [--only TEXT | --results FILE]");
            return ExitCode::from(2);
        }
    };
    fs::create_dir_all(&cache).expect("create the download folder");
    let chosen: Vec<Entry> = entries().into_iter().filter(|entry| only.is_none_or(|only| entry.id.contains(only))).collect();
    let mut found = Vec::new();
    let queue = Mutex::new(chosen.iter());
    let workers = std::thread::available_parallelism().map_or(1, usize::from);
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                let (queue, cache) = (&queue, &cache);
                scope.spawn(move || {
                    let mut own = Vec::new();
                    loop {
                        let Some(entry) = queue.lock().expect("no worker panics").next() else { return own };
                        let verdict = match entry.fetch(cache) {
                            Ok(()) => apart(entry.id),
                            Err(detail) => Verdict { word: "no-file".into(), detail, rows: Vec::new() },
                        };
                        own.push((entry, verdict));
                    }
                })
            })
            .collect();
        for handle in handles {
            found.extend(handle.join().expect("no worker panics"));
        }
    });
    found.sort_by_key(|(entry, _)| entry.id);
    let mut words: BTreeMap<&str, usize> = BTreeMap::new();
    let mut table = String::from("id\tmaker\tmodel\tverdict\tdetail\n");
    let mut wrong = 0;
    for (entry, verdict) in &found {
        *words.entry(verdict.word.as_str()).or_default() += 1;
        let right = if matches!(entry.example, Example::Locked) { "locked" } else { "match" };
        wrong += usize::from(verdict.word != right);
        println!("{:24} {:28} {:8} {}", entry.id, entry.model, verdict.word, verdict.detail);
        for row in verdict.rows.iter().filter(|row| only.is_some() || row.ends_with("\tno")) {
            println!("{:24}   {}", "", row.replace('\t', "  "));
        }
        table.push_str(&format!("{}\t{}\t{}\t{}\t{}\n", entry.id, entry.maker, entry.model, verdict.word, verdict.detail));
        for row in &verdict.rows {
            table.push_str(&format!("{}\t\t\trow\t{}\n", entry.id, row.replace('\t', " ")));
        }
    }
    let counts: Vec<String> = words.iter().map(|(word, count)| format!("{count} {word}")).collect();
    println!("{} models: {}", found.len(), counts.join(", "));
    if let Some(file) = results {
        fs::write(file, table).expect("write the results");
    }
    if wrong == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
