use serde_json::Value;

use super::{Detailed, Explained, Out, SearchArgs, Searched, Syntax, format_of};

struct Control {
    tool: &'static str,
    call: Option<&'static str>,
    about: &'static str,
}

fn control(query: &str, attached: bool) -> Option<Control> {
    let query = query.trim().trim_end_matches(['?', '.', '!']);
    if query.len() > 160 || query.contains([',', ';', '.', '\n']) {
        return None;
    }
    let query = query.to_ascii_lowercase();
    let words: Vec<_> = query.split_whitespace()
        .filter(|word| !matches!(*word, "how" | "do" | "i" | "can" | "to" | "a" | "an" | "my" | "the" | "please" | "this" | "these" | "just" | "current" | "in" | "mcp"))
        .map(|word| match word {
            "changes" | "change" | "edits" => "edit",
            "previous" => "last",
            "read" | "retrieve" | "get" | "list" | "see" => "show",
            "make" => "create",
            "running" | "long" => "active",
            _ => word,
        })
        .collect();
    let action = |call, about| Control { tool: "do", call: Some(call), about };
    let changes = r#"do {"code":"return kelvin.changes()"}"#;
    let result = match words.as_slice() {
        ["open" | "load", "project" | "board" | "design" | "file"] | ["open"] => {
            if attached {
                Control { tool: "open", call: Some("open {}"), about: "Read the design, selection and view in the app. Switch projects in the app." }
            } else {
                Control { tool: "open", call: Some(r#"open {"path":"."}"#), about: "Read the project summary. Supply a project or board path if needed. An edit can take path directly." }
            }
        }
        ["what", "changed"] | ["what", "did", "edit"] | ["what", "has", "changed"] | ["diff"] | ["show", "diff" | "edit"]
        | ["show", "unsaved" | "pending", "edit"] | ["unsaved" | "pending", "edit"] | ["show", "diff", "of", "edit"] => {
            Control { tool: "kelvin.changes", call: Some(changes), about: "Compare the open design with its saved files. To compare with a checkpoint, pass its name to kelvin.changes." }
        }
        ["save" | "persist"] | ["save" | "persist", "edit" | "design" | "work" | "file" | "files" | "project" | "board"] | ["save", "whole" | "entire", "design" | "project" | "board"] | ["checked", "save"] => {
            action(r#"do {"save":true}"#, "Check and save pending edits, or include save:true with code. Only persisted:true confirms a save. Fix a hold in place without repeating the edit.")
        }
        ["undo"] | ["undo", "last" | "edit"] | ["undo" | "revert", "last", "edit" | "step" | "action"] => {
            action(r#"do {"undo":"undo"}"#, "Undo the last edit in memory. A no-op added no step, so undo after a no-op would remove earlier work.")
        }
        ["redo"] | ["redo", "edit" | "last" | "undo"] | ["redo", "last", "edit" | "undo" | "step" | "action"] => {
            action(r#"do {"undo":"redo"}"#, "Redo the edit just undone in memory.")
        }
        ["undo", "all" | "everything"] | ["undo", "all", "edit"] => {
            action(r#"do {"undo":"all"}"#, "Take back this session's edits in memory. Inspect kelvin.changes() first. This does not revert Git or restore files.")
        }
        ["discard" | "abandon", "edit" | "draft"] | ["discard" | "abandon", "unsaved", "edit"] => {
            if attached {
                action(changes, "Inspect pending changes. Use undo for your own edits. The app controls discarding the open design.")
            } else {
                action(changes, "Inspect pending changes first. Only if asked to abandon all unsaved work, open the same path with discard:true. Never discard to retry.")
            }
        }
        ["recover" | "recovery"] | ["recover" | "load" | "restore", "draft"] | ["recover" | "restore", "unsaved", "edit" | "work"] => {
            if attached {
                Control { tool: "open", call: Some("open {}"), about: "Review the current design. Use the app for draft recovery." }
            } else {
                action(r#"do {"path":".","recover":"load"}"#, "Load a recovery draft into memory. Replace path with the project path. Inspect kelvin.changes() before deciding to save.")
            }
        }
        ["checkpoint"] | ["create" | "set" | "add" | "save", "checkpoint"] | ["create" | "set" | "add", "checkpoint", "before", "editing" | "edit"] => {
            action(r#"do {"checkpoint":"before"}"#, "Choose a fresh name. Include checkpoint with code to mark the state just before the edit. Return to the mark with undo set to 'to:before'.")
        }
        ["restore" | "revert" | "load", "checkpoint"] | ["undo" | "rollback" | "revert" | "restore", "checkpoint", "before"] | ["roll", "back", "checkpoint"] => {
            action(r#"do {"undo":"to:before"}"#, "Replace before with a checkpoint made in this session. Later steps are undone in memory.")
        }
        ["preview"] | ["preview", "edit" | "script" | "command"] | ["dry", "run"] | ["test", "without", "saving"] => {
            action(r#"do {"preview":true,"code":"return kelvin.changes()"}"#, "Replace code with the proposed edit. Preview rolls back the design before rendering and cannot save. Read the returned changes.")
        }
        ["render"] | ["picture" | "image" | "screenshot", "of", "board" | "design"] | ["show", "picture" | "image" | "screenshot", "of", "board" | "design"] => {
            Control { tool: "render", call: Some("render {}"), about: "See the open design. For a picture in the same call as an edit, include look:true or look with a reference." }
        }
        ["retry", "key" | "edit" | "request"] | ["idempotency"] | ["idempotency", "key"] => {
            action(r#"do {"key":"edit-1","code":"return kelvin.changes()"}"#, "Use a fresh key on the first call. Retry the same request with the same key in the same session. Inspect state if the key expired.")
        }
        ["job" | "jobs"] | ["show" | "wait" | "poll", "job" | "jobs"] | ["job", "status" | "progress"] | ["show", "progress" | "status", "for", "job"] | ["wait", "for", "job"] => {
            action(r#"do {"job":"j1","wait":120}"#, "Use the returned job ID on the same server. One long wait avoids polling. Waiting does not extend the run limit. There is no job list.")
        }
        ["stop" | "cancel", "job" | "routing" | "route" | "autoroute" | "run"] | ["stop" | "cancel", "active", "job" | "run" | "route"] => {
            if attached {
                Control { tool: "do", call: None, about: "Use Stop the agent in the app. An attached call cannot stop a running job." }
            } else {
                action(r#"do {"job":"j1","stop":true}"#, "Use the running job ID. Stopping the router keeps checked copper. Only add drop_copper:true if asked to discard this run's copper.")
            }
        }
        ["timeout" | "wait" | "limit"] | ["time", "limit"] | ["set" | "increase" | "extend", "time", "limit"] | ["set" | "increase", "timeout"] => {
            action(r#"do {"limit":180,"wait":180,"code":"return kelvin.changes()"}"#, "Set limit (1 to 900 seconds) at launch. Wait up to 300 seconds per call. A running job cannot be extended.")
        }
        ["result" | "results" | "result_id" | "snapshot" | "truncation"] | ["show", "result" | "results" | "result_id" | "snapshot"] | ["show", "large" | "kept" | "saved" | "full" | "truncated", "result" | "results"] | ["show", "result", "by", "id"] | ["page", "result" | "results"] | ["explain", "truncation"] => {
            action(r#"do {"job":"r1","from":0}"#, r#"Use the returned result_id and next_from. Select a field with select:"/rows/0" or reuse the original as params.snapshot with snapshot:"r1" and code. The snapshot is historical."#)
        }
        _ => return None,
    };
    Some(result)
}

pub fn session_search(args: &Value, attached: bool) -> Option<String> {
    let help = control(args.get("query")?.as_str()?, attached)?;
    let mut args = args.clone();
    let out = Out { format: format_of(&mut args).ok()?, syntax: Syntax::Do };
    let args: SearchArgs = serde_json::from_value(args).ok()?;
    if args.limit == Some(0) {
        return None;
    }
    let first = args.from.unwrap_or_default() == 0;
    let recipe = help.call.filter(|_| first).map(str::to_owned);
    let via = if help.tool.starts_with("kelvin.") { "execute" } else { "mcp" };
    if args.detail {
        let results = first.then(|| Explained {
            name: help.tool.to_owned(), via, about: help.about.to_owned(), example: None,
            read: None, effect: None, call: None, returns: None, args: Vec::new(),
        }).into_iter().collect();
        Some(out.text(&Detailed { needs: Vec::new(), recipe, matches: 1, showing: None, next_from: None, results, also: Vec::new() }, &[]))
    } else {
        let results = first.then(|| format!("{} [{via}] {}", help.tool, help.about)).into_iter().collect();
        Some(out.text(&Searched { needs: Vec::new(), matches: 1, showing: None, recipe, next_from: None, results }, &[]))
    }
}
