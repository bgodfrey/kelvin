use kelvin_ax::attach::tool_name;
use kelvin_ax::ax::{Out, Syntax};
use kelvin_ax::codemode;
use kelvin_engine::ax::{self as facade, Edited};
use kelvin_engine::core::{Applied, Author, Call, Diff, Engine, QUERIES, Transaction, describe};
use kelvin_plugins::{Failure, apart};
use serde::Deserialize;
use serde_json::Value;

use super::owner::Answer;
use super::{BoardChange, State, reply_value, to_value};
use crate::shell::feedback::Kind;

pub(super) fn said(failure: &Failure, named: Option<Out>) -> String {
    match named {
        Some(out) => codemode::failed(failure, &[], out),
        None => failure.to_string(),
    }
}

fn shown(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Array(items) => items.iter().map(|item| item.as_str().map_or_else(|| item.to_string(), str::to_owned)).collect::<Vec<_>>().join(" "),
        other => other.to_string(),
    }
}

fn title(call: &Call) -> &'static str {
    kelvin_engine::core::find_command(&call.command).map_or("Change the design", |def| def.title)
}

fn shown_call(s: &State, call: &Call) -> String {
    let args = &call.args;
    let ids = args["ids"].as_array().into_iter().flatten().chain(args.get("id"));
    let refs = ids.filter_map(Value::as_str).filter_map(kelvin_engine::kiid::Kiid::parse).map(|id| {
        s.names().reference(id).or_else(|| crate::shell::tools::board::description(s, id).map(|(kind, _)| kind)).unwrap_or_else(|| "the item".to_owned())
    }).collect::<Vec<_>>();
    let subject = refs.join(", ");
    if call.command == "item.move" && !subject.is_empty() {
        let mut line = format!("Move {subject}");
        for (axis, negative, positive) in [("dx", "left", "right"), ("dy", "up", "down")] {
            if let Some(nm) = args[axis].as_i64().filter(|n| *n != 0) {
                let direction = if nm < 0 { negative } else { positive };
                let nm = nm.unsigned_abs();
                let fraction = format!("{:06}", nm % 1_000_000);
                let precision = fraction.trim_end_matches('0').len().max(2);
                line.push_str(&format!(" {}.{} mm {direction}", nm / 1_000_000, &fraction[..precision]));
            }
        }
        return line;
    }
    if call.command == "label.add" {
        let kind = crate::shell::names::item_kind(args["kind"].as_str().unwrap_or("label"));
        return format!("Add {} {}", kind.to_lowercase(), args["text"].as_str().unwrap_or_default());
    }
    if subject.is_empty() { title(call).to_owned() } else { format!("{} · {subject}", title(call)) }
}

fn file_line(call: &Call) -> Option<String> {
    let named = kelvin_plugins::file_arguments(&call.command, &call.args);
    if named.is_empty() {
        return None;
    }
    let paths = named.iter().map(|(key, value)| format!("{} {}", key.replace('_', " "), shown(value))).collect::<Vec<_>>().join(", ");
    Some(format!("{} · {paths}", title(call)).chars().map(|c| if c.is_control() { ' ' } else { c }).collect())
}

pub(super) fn card_lines(s: &State, calls: &[Call], asked: &[Call], summary: usize) -> (Vec<String>, usize) {
    let mut lines: Vec<String> = asked.iter().filter_map(file_line).collect();
    let files = lines.len();
    lines.extend(calls.iter().filter(|call| kelvin_plugins::file_arguments(&call.command, &call.args).is_empty()).take(summary.saturating_sub(files)).map(|call| shown_call(s, call)));
    if calls.len() > lines.len() {
        lines.push(format!("and {} more", calls.len() - lines.len()));
    }
    (lines, files)
}

fn query_of<'a>(tool: &str, args: &'a Value) -> Option<(&'a str, &'a Value)> {
    match tool {
        "query" => args["name"].as_str().map(|name| (name, &args["args"])),
        _ => QUERIES.iter().find(|def| tool_name(def.name) == tool).map(|def| (def.name, args)),
    }
}

pub(super) fn simulates(tool: &str, args: &Value) -> bool {
    query_of(tool, args).is_some_and(|(name, _)| apart::runs_apart(name))
}

pub(super) fn barred(tool: &str, args: &Value) -> Option<String> {
    let mcp = Some(Out { format: Default::default(), syntax: Syntax::Mcp });
    if let Some(failure) = query_of(tool, args).and_then(|(name, args)| kelvin_plugins::barred_query(name, args)) {
        return Some(said(&failure, mcp));
    }
    let previews = tool == "preview_batch" || (tool == "edit" && args["preview"].as_bool() == Some(true));
    let calls = previews.then(|| Vec::<Call>::deserialize(&args["calls"]).ok()).flatten()?;
    kelvin_plugins::refused_in_preview(&calls).err().map(|failure| said(&failure, mcp.filter(|_| tool == "edit")))
}

pub(super) fn apply_for_agent(engine: &mut Engine, calls: Vec<Call>, agent: Author, named: Option<Out>) -> Result<(Value, Applied), (String, String)> {
    match named {
        Some(out) => facade::apply_resolved(engine, calls, agent).map(|(edited, applied)| (serde_json::json!({ "text": out.text(&edited, &edited.next) }), applied)).map_err(|error| (out.error(&error), error.cause)),
        None => engine.apply(Transaction { label: describe(&calls), author: agent, calls }).map(|applied| (to_value(&applied), applied)).map_err(|error| (error.to_string(), error.to_string())),
    }
}

pub(super) fn unchanged_reply(revision: u64, description: String, named: Option<Out>, diff: Diff) -> Value {
    match named {
        Some(out) => {
            let unchanged = Edited { revision, applied: false, description, warnings: Vec::new(), added: 0, changed: 0, removed: 0, steps: None, stopped_at: None, unrouted: None, items: Vec::new(), output: Vec::new(), next: Vec::new() };
            serde_json::json!({ "text": out.text(&unchanged, &[]) })
        }
        None => serde_json::json!({ "diff": diff }),
    }
}

impl State {
    pub(super) fn agent_simulates(&mut self, session: u64, tool: &str, args: Value, reply: Answer) {
        if self.native.running() {
            let _ = reply.send(Err("a script is at work on the design, so this simulation would see its unfinished edits; try again when the script is done".to_owned()));
            return;
        }
        let aside = self.engine.as_ref().expect("admission needs the open project").aside();
        let name = query_of(tool, &args).filter(|_| tool != "query").map(|(name, _)| name.to_owned());
        self.agent_away(session, reply, move |_, stopped| match name {
            Some(name) => apart::query(&aside, &name, &args, stopped).map_err(|error| error.to_string()),
            None => kelvin_ax::ax::simulation(&aside, args, Syntax::Mcp, stopped).map(reply_value),
        });
    }

    pub(super) fn nothing_to_review(&mut self, session: u64, calls: Vec<Call>, named: Option<Out>, reply: Answer, diff: Diff) {
        if kelvin_plugins::runs_alone(&calls) {
            let author = self.agent_name(session);
            return self.run_alone(calls, author, named, reply);
        }
        let revision = self.engine.as_ref().map_or(0, Engine::revision);
        let _ = reply.send(Ok(unchanged_reply(revision, describe(&calls), named, diff)));
    }

    fn run_alone(&mut self, calls: Vec<Call>, author: String, named: Option<Out>, reply: Answer) {
        let title = describe(&calls);
        let engine = self.engine.as_mut().expect("a proposal needs a project");
        let board = match apply_for_agent(engine, calls, Author::Agent { name: author.clone() }, named) {
            Ok((answer, applied)) => {
                let board = self.board_change(&applied.diff);
                let _ = reply.send(Ok(answer));
                self.say(Kind::Agent, "Run for an agent", format!("{title}, by {author}."));
                board
            }
            Err((answer, cause)) => {
                let _ = reply.send(Err(answer));
                let words = self.refusal_words(cause);
                self.say(Kind::Refusal { near: None }, "The agent's call failed", words);
                BoardChange::None
            }
        };
        self.refresh(board);
    }
}

#[cfg(test)]
mod tests;
