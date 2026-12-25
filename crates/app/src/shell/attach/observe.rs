
use kelvin_ax::ax::{Started, Syntax, Views};
use serde_json::{Value, json};

use super::owner::Answer;
use super::{State, outside, reply_value};

pub(super) const OBSERVE: &str = "observe";
const OBSERVED: [&str; 2] = ["summary", "check"];
const MOST: usize = 8;

pub(super) fn steps<'a>(tool: &'a str, args: &'a Value) -> Vec<(&'a str, &'a Value)> {
    match args["calls"].as_array() {
        Some(calls) if tool == OBSERVE => calls.iter().map(|call| (call["tool"].as_str().unwrap_or_default(), &call["args"])).collect(),
        _ => vec![(tool, args)],
    }
}

fn run(steps: Vec<Started>, views: &mut Views, stopped: impl Fn() -> bool) -> Vec<Value> {
    steps
        .into_iter()
        .map_while(|step| {
            (!stopped()).then(|| match step {
                Started::Done(reply) => reply,
                Started::Away(job) => job(views),
            })
        })
        .map(|reply| match reply {
            Ok(reply) => json!({ "ok": reply_value(reply) }),
            Err(error) => json!({ "error": error }),
        })
        .collect()
}

impl State {
    pub(super) fn agent_observe(&mut self, session: u64, args: &Value, reply: Answer) {
        let calls = steps(OBSERVE, args);
        if calls.is_empty() || calls.len() > MOST || calls.iter().any(|(tool, _)| !OBSERVED.contains(tool)) {
            let _ = reply.send(Err(format!("argument `calls`: 1 to {MOST} calls of {}", OBSERVED.join(" or "))));
            return;
        }
        let mut prepared = Vec::new();
        for (tool, args) in calls {
            let step = self.observation(session, tool, args.clone());
            let ends = tool == "summary" && matches!(step, Started::Done(Err(_)));
            prepared.push(step);
            if ends {
                break;
            }
        }
        self.agent_away(session, reply, move |views, stopped| {
            Ok(json!({ "replies": run(prepared, views, stopped) }))
        });
    }

    fn observation(&mut self, session: u64, tool: &str, mut args: Value) -> Started {
        if let Some(refusal) = outside::barred(tool, &args) {
            return Started::Done(Err(refusal));
        }
        if let Some(map) = args.as_object_mut() {
            map.remove("why");
        }
        if let Err(refusal) = self.admit_agent(session, tool, &mut args) {
            return Started::Done(Err(refusal));
        }
        if tool == "summary" && args["of"].is_null() {
            return Started::Done(self.digest_seen(args));
        }
        kelvin_ax::ax::start(self.engine.as_mut(), &mut self.agents.views, &[], tool, args, Syntax::Mcp)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use kelvin_ax::ax::Reply;

    use super::*;
    use crate::shell::attach::level::allow_every_level;
    use crate::shell::attach::tests::{ask, pic_programmer};
    use crate::shell::open;

    fn opened(test: &str) -> (State, std::path::PathBuf) {
        let project = pic_programmer(test);
        let mut s = State::blank();
        s.install(open::open(&project, s.look(), None).unwrap());
        s.agents.seat(1, "Probe");
        (s, project)
    }

    fn answer(s: &mut State, tool: &str, args: Value) -> Result<Value, String> {
        ask(s, tool, args).recv_timeout(Duration::from_secs(300)).unwrap_or_else(|_| panic!("{tool}: no answer"))
    }

    fn report(reply: &Value) -> Value {
        let mut report: Value = serde_json::from_str(reply["text"].as_str().unwrap()).unwrap();
        report.as_object_mut().unwrap().remove("took_ms");
        report
    }

    #[test]
    fn contract_a_batch_answers_what_the_single_calls_answer_at_one_revision() {
        let (mut s, project) = opened("observe-same");
        let check = json!({ "erc": false, "per_rule": 1000, "identities": true, "format": "json" });
        let mut saved = check.clone();
        saved["saved"] = json!(true);
        let mut erc = check.clone();
        erc["erc"] = json!(true);
        let calls = [("summary", json!({ "format": "json" })), ("check", saved), ("check", check), ("check", erc)];
        let singles: Vec<Value> = calls.iter().map(|(tool, args)| report(&answer(&mut s, tool, args.clone()).unwrap())).collect();
        let asked: Vec<Value> = calls.iter().map(|(tool, args)| json!({ "tool": tool, "args": args })).collect();
        let batch = answer(&mut s, OBSERVE, json!({ "calls": asked })).unwrap();
        let replies: Vec<Value> = batch["replies"].as_array().unwrap().iter().map(|reply| report(&reply["ok"])).collect();
        assert_eq!(replies, singles);
        let revision = s.engine.as_ref().unwrap().revision();
        assert!(replies[1..].iter().all(|report| report["revision"] == revision), "{replies:?}");
        std::fs::remove_dir_all(project.parent().unwrap()).unwrap();
    }

    #[test]
    fn contract_a_batch_with_any_other_tool_runs_nothing() {
        let (mut s, project) = opened("observe-only");
        allow_every_level(&mut s);
        let board = std::fs::read(project.with_extension("kicad_pcb")).unwrap();
        let revision = s.engine.as_ref().unwrap().revision();
        let summary = json!({ "tool": "summary", "args": {} });
        for other in ["edit", "save", "undo", "execute", "item_move", OBSERVE] {
            let calls = json!([summary, { "tool": other, "args": { "calls": [{ "command": "item.move", "args": { "ids": ["pcb:U1"], "dx": "1mm" } }] } }]);
            let refused = answer(&mut s, OBSERVE, json!({ "calls": calls })).expect_err(other);
            assert!(refused.contains("1 to 8 calls of summary or check"), "{other}: {refused}");
        }
        assert!(answer(&mut s, OBSERVE, json!({ "calls": vec![summary; MOST + 1] })).is_err());
        assert!(answer(&mut s, OBSERVE, json!({ "calls": [] })).is_err());
        assert!(s.agents.pending.is_none() && s.doc.agent.proposal.is_none());
        assert_eq!(s.engine.as_ref().unwrap().revision(), revision);
        assert_eq!(std::fs::read(project.with_extension("kicad_pcb")).unwrap(), board);
        std::fs::remove_dir_all(project.parent().unwrap()).unwrap();
    }

    #[test]
    fn contract_a_focus_that_fails_ends_the_batch_before_the_check() {
        let (mut s, project) = opened("observe-focus");
        let calls = json!([{ "tool": "summary", "args": {} }, { "tool": "summary", "args": { "of": "NOPE99" } }, { "tool": "check", "args": {} }]);
        let batch = answer(&mut s, OBSERVE, json!({ "calls": calls })).unwrap();
        let replies = batch["replies"].as_array().unwrap();
        assert_eq!(replies.len(), 2, "{batch}");
        assert!(replies[1]["error"].is_string(), "{batch}");
        std::fs::remove_dir_all(project.parent().unwrap()).unwrap();
    }

    #[test]
    fn contract_a_cancel_between_checks_runs_no_further_check() {
        let ran = Arc::new(AtomicUsize::new(0));
        let job = || {
            let ran = ran.clone();
            Started::Away(Box::new(move |_| {
                ran.fetch_add(1, Ordering::SeqCst);
                Ok(Reply { text: "{}".into(), images: Vec::new() })
            }))
        };
        let asked = Cell::new(0);
        let replies = run(vec![job(), job(), job()], &mut Views::default(), || asked.replace(asked.get() + 1) >= 1);
        assert_eq!((replies.len(), ran.load(Ordering::SeqCst)), (1, 1));
    }
}
