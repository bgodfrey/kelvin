// Port of KiCad 10.0.8 kicad/project_tree_pane.cpp (onRunSelectedJobsFile) and kicad/cli/command_jobset_run.cpp: Run Jobs on a jobset file of the project tree.

use crate::shell::explain::{ErrorKind, explain};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use kelvin_ax::cli::{Outcome, execute};

use super::Prompt;
use crate::shell::State;
use crate::shell::feedback::Kind;

pub struct Run {
    pub jobset: PathBuf,
    pub done: Receiver<Outcome>,
}

pub fn run(s: &mut State, jobset: &Path) {
    start(s, jobset, None);
}

pub fn start(s: &mut State, jobset: &Path, destination: Option<&str>) {
    if s.refused_view_only("Jobs not started") {
        return;
    }
    let Some(project) = s.manager.project().map(Path::to_path_buf) else { return };
    if s.manager.jobs.is_some() {
        return;
    }
    let mut words: Vec<String> = ["kicad-cli", "jobset", "run", "-f"].map(str::to_owned).into();
    words.push(jobset.to_string_lossy().into_owned());
    if let Some(destination) = destination {
        words.extend(["--output".to_owned(), destination.to_owned()]);
    }
    words.push(project.to_string_lossy().into_owned());
    let (send, done) = channel();
    s.manager.jobs = Some(Run { jobset: jobset.to_path_buf(), done });
    s.say(Kind::Progress, "Run Jobs", format!("Running {}.", name(jobset)));
    let monitor = s.background_jobs.clone();
    let job = monitor.create("Running jobs");
    job.report(&name(jobset));
    if rune::is_headless() || cfg!(test) {
        let _ = send.send(execute(&words));
        monitor.remove(&job);
        take(s);
        return;
    }
    let waker = s.waker.clone();
    std::thread::Builder::new()
        .name("kelvin-jobset".into())
        .spawn(move || {
            let _ = send.send(execute(&words));
            monitor.remove(&job);
            if let Some(waker) = waker {
                waker();
            }
        })
        .expect("the jobset thread starts");
}

fn name(jobset: &Path) -> String {
    jobset.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()
}

pub fn take(s: &mut State) -> bool {
    let Some(run) = &s.manager.jobs else { return false };
    let outcome = match run.done.try_recv() {
        Ok(outcome) => outcome,
        Err(TryRecvError::Empty) => return false,
        Err(TryRecvError::Disconnected) => Outcome { code: 1, stderr: "The jobset thread stopped.".to_owned(), ..Outcome::default() },
    };
    let jobset = run.jobset.clone();
    s.manager.jobs = None;
    for mut destination in outcome.jobset_log.clone() {
        for job in &mut destination.jobs {
            job.messages = job.messages.lines().map(strip_colors).collect::<Vec<_>>().join("\n");
            if !job.success {
                eprintln!("kelvin: {}", job.messages);
            }
        }
        s.manager.run_logs.retain(|(path, kept)| *path != jobset || kept.id != destination.id);
        s.manager.run_logs.push((jobset.clone(), destination));
    }
    let title = format!("Run Jobs: {}", name(&jobset));
    let summary = outcome.stdout.lines().map(strip_colors).rev().find(|line| line.contains("jobs succeeded")).unwrap_or_default();
    if outcome.code == 0 {
        s.say(Kind::Info, title, summary);
    } else {
        let errors: Vec<String> = outcome.stderr.lines().map(strip_colors).filter(|line| !line.is_empty()).collect();
        let issue = explain(ErrorKind::Job, &errors.join("\n"), Some(&jobset));
        s.manager.prompt = Some(Prompt::Failed { title: issue.title, message: [summary, issue.cause].into_iter().filter(|line| !line.is_empty()).collect::<Vec<_>>().join("\n") });
    }
    true
}

fn strip_colors(line: &str) -> String {
    let mut text = String::new();
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            for c in chars.by_ref() {
                if c == 'm' {
                    break;
                }
            }
        } else {
            text.push(c);
        }
    }
    text.trim().to_owned()
}
