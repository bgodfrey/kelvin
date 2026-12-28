use std::io::{self, Write};
use std::path::Path;
use std::sync::{Arc, mpsc};
use std::time::Duration;

use serde_json::{Value, json};

use super::{AgentMode, Asked, Event, State, about_to_write, listen};
use crate::shell::open;

mod person;

fn fixture() -> Result<(State, bool, person::Person), String> {
    let run = std::env::current_dir().map_err(|e| e.to_string())?;
    let root = run.canonicalize().map_err(|e| e.to_string())?;
    if !rune::is_headless() || std::env::var_os(kelvin_ax::attach::TOKEN_VAR).is_some() || !std::env::temp_dir().canonicalize().is_ok_and(|temp| temp == root.join("client")) {
        return Err("the benchmark host needs a private client folder and a fresh attach token".into());
    }
    let job: Value = serde_json::from_slice(&std::fs::read(run.join("job.json")).map_err(|e| format!("read benchmark job: {e}"))?).map_err(|e| e.to_string())?;
    let kind = &job["expect"]["app"]["kind"];
    let accept = match (job["family"].as_str(), kind.get("Review"), kind.get("Change")) {
        (Some("app"), Some(_), None) => false,
        (Some("app"), None, Some(_)) => true,
        _ => return Err("expected an app review or change job".into()),
    };
    let name = job["name"].as_str().filter(|name| Path::new(name).file_name().is_some_and(|file| file == *name)).ok_or("invalid benchmark project name")?;
    let work = run.join("work");
    let file = format!("{name}.kicad_pro");
    let project = work.join(&file);
    if !run.join("seed").join(&file).is_file() || !project.canonicalize().is_ok_and(|resolved| resolved == root.join("work").join(&file)) {
        return Err(format!("expected an isolated project copy at {}", project.display()));
    }
    let mut state = State::blank();
    let mode = match job["mode"].as_str() {
        None | Some("review") => AgentMode::Review,
        Some("auto") => AgentMode::ApplyThenReview,
        Some("trusted") => AgentMode::TrustedLive,
        Some(other) => return Err(format!("unknown agent mode {other}")),
    };
    let opened = open::open(&project, state.look(), None)?;
    if opened.engine.design().dir != work {
        return Err("benchmark design is outside work".into());
    }
    state.install(opened);
    crate::shell::agentbar::follow_project(&mut state);
    crate::shell::agentbar::set_mode(&mut state, mode);
    state.ui.outside_review = mode;
    let mut person = person::Person::new(&job)?;
    person.act(&mut state, 0)?;
    Ok((state, accept, person))
}

fn allowed(state: &State, tool: &str) -> Result<(), String> {
    match tool {
        "observe" | "summary" | "check" | "render" | "search" | "execute" | "edit" | "query" | "undo" => Ok(()),
        "save" => {
            let engine = state.engine.as_ref().ok_or("no benchmark project")?;
            let writes = about_to_write(engine);
            for path in writes.documents.into_iter().map(|(_, path)| path).chain(writes.rules).chain(writes.project) {
                let relative = path.strip_prefix(&engine.design().dir).ok().and_then(Path::to_str).ok_or("save outside benchmark project")?;
                kelvin_plugins::inside(engine, "save", relative).map_err(|error| error.to_string())?;
            }
            Ok(())
        }
        _ => Err(format!("{tool} is unavailable in the isolated benchmark project")),
    }
}

pub(crate) fn serve() -> Result<(), String> {
    kelvin_engine::offline::forbid_network();
    kelvin_engine::project::protect_user_settings();
    kelvin_engine::cache::turn_off();
    let (stop, stopped) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = io::stdin().read_line(&mut String::new());
        let _ = stop.send(());
    });
    let (mut state, accept, mut person) = fixture()?;
    let listener = listen(0, None, Arc::new(|| {})).map_err(|e| format!("start private listener: {e}"))?;
    state.agents.owners = listener.owners;
    println!("{}", json!({"port": listener.port, "token": listener.token.text()}));
    io::stdout().flush().map_err(|e| e.to_string())?;
    let mut proposals = 0;
    let mut calls = 0;
    while let Err(mpsc::RecvTimeoutError::Timeout) = stopped.recv_timeout(Duration::from_millis(5)) {
        for event in listener.events.try_iter() {
            if let Event::Call(Asked { tool, reply, .. }) = &event {
                if let Err(error) = allowed(&state, tool) {
                    let _ = reply.send(Err(error));
                    continue;
                }
                calls += 1;
            }
            let called = matches!(event, Event::Call(_));
            state.agent_event(event);
            if called {
                state.agent_events();
                person.act(&mut state, calls)?;
            }
        }
        state.agent_events();
        state.plugins_poll();
        state.take_plugin_run();
        person.act(&mut state, calls)?;
        if state.doc.agent.proposal.is_some() {
            proposals += 1;
            state.settle_proposal(person.accepts(accept));
        }
    }
    person.finish(&mut state)?;
    drop(state);
    println!("{}", json!({"calls": calls, "proposals": proposals, "decision": if accept { "accept" } else { "reject" }}));
    Ok(())
}
