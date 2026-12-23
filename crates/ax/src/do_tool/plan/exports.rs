use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::{cap_text, check_plan, job_call, refused_job};
use crate::cli::bounded;
use crate::do_tool::{Inner, as_json, with_json, with_why};

const WARNINGS_SHOWN: usize = 3;

pub(in crate::do_tool) fn parse(plan: &Value) -> Result<Vec<Value>, String> {
    let steps = plan
        .as_array()
        .filter(|steps| !steps.is_empty() && steps.iter().all(|step| step["command"] == bounded::NAME))
        .ok_or("do takes only job.run exports in plan beside code or setup; run other steps in their own do call. Nothing ran.")?;
    check_plan(steps)?;
    for (at, step) in steps.iter().enumerate() {
        bounded::output_of(&step["args"]).map_err(|error| refused_job(at, &error))?;
    }
    Ok(steps.clone())
}

pub(in crate::do_tool) fn preflight<S>(state: &mut S, inner: Inner<S>, steps: &[Value], why: &Option<String>) -> Result<(), String> {
    let mut claimed: Vec<PathBuf> = Vec::new();
    for (at, step) in steps.iter().enumerate() {
        let mut call = job_call(step, true);
        call["preflight"] = json!(true);
        let checked = inner(state, "query", with_why(with_json(call), why)).and_then(as_json).map_err(|error| refused_job(at, &error))?;
        for path in checked["would_write"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            let path = PathBuf::from(path.to_lowercase());
            if claimed.contains(&path) {
                return Err(refused_job(at, "two exports name the same output, and a job never overwrites"));
            }
            claimed.push(path);
        }
    }
    Ok(())
}

pub(in crate::do_tool) fn skipped(preview: bool) -> Value {
    if preview {
        json!({ "skipped": "a preview writes nothing" })
    } else {
        json!({ "skipped": "not saved, so no export ran", "next": "After the save succeeds, send these exports in their own do {plan} call. Do not repeat the edit." })
    }
}

pub(in crate::do_tool) fn run<S>(state: &mut S, inner: Inner<S>, steps: &[Value], why: &Option<String>) -> Value {
    let named = |step: &Value| bounded::output_of(&step["args"]).unwrap_or_default();
    let mut written = Vec::new();
    for (at, step) in steps.iter().enumerate() {
        match inner(state, "query", with_why(with_json(job_call(step, false)), why)).and_then(as_json) {
            Ok(made) => written.push(receipt(&made)),
            Err(error) => {
                let mut out = json!({ "failed": { "file": named(step), "error": cap_text(&error) } });
                if !written.is_empty() {
                    out["written"] = json!(written);
                }
                let rest: Vec<String> = steps[at + 1..].iter().map(named).collect();
                if !rest.is_empty() {
                    out["not_run"] = json!(rest);
                }
                out["next"] = json!("The design is saved. Fix the cause and send only the unwritten exports in a do {plan} call. Do not repeat the edit.");
                return out;
            }
        }
    }
    json!({ "written": written, "undo": "does not remove these files" })
}

fn receipt(made: &Value) -> Value {
    let root = made["source"]["path"].as_str().and_then(|source| Path::new(source).parent());
    let short = |path: &Value| {
        let text = path.as_str().unwrap_or_default();
        root.and_then(|root| Path::new(text).strip_prefix(root).ok()).map_or_else(|| text.to_owned(), |below| below.to_string_lossy().replace('\\', "/"))
    };
    let mut rows = made["written"].as_array().into_iter().flatten();
    let first = rows.next().unwrap_or(&Value::Null);
    let mut out = json!({ "file": short(&first["path"]), "bytes": first["bytes"] });
    let also: Vec<String> = rows.map(|row| short(&row["path"])).collect();
    if !also.is_empty() {
        out["also"] = json!(also);
    }
    for key in ["note", "left"] {
        if !made[key].is_null() {
            out[key] = made[key].clone();
        }
    }
    let warnings: Vec<&str> = made["log"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|line| {
            let lower = line.to_ascii_lowercase();
            lower.contains("warning") || lower.contains("error")
        })
        .take(WARNINGS_SHOWN)
        .collect();
    if !warnings.is_empty() {
        out["log"] = json!(warnings);
    }
    out
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use crate::do_keys::Keys;
    use crate::do_tool::{Answer, run};

    #[derive(Default)]
    struct Session {
        log: Vec<(String, Value)>,
        new_error: bool,
        refuse_preflight: bool,
        fail_output: Option<&'static str>,
    }

    fn call(session: &mut Session, tool: &str, args: Value) -> Result<Answer, String> {
        session.log.push((tool.to_owned(), args.clone()));
        let value = match tool {
            "summary" => json!({ "board": {}, "unsaved": ["a.kicad_pcb"] }),
            "check" if session.new_error && args["saved"] != true => json!({ "errors": 1, "warnings": 0, "rules": [{ "rule": "clearance", "severity": "error", "count": 1, "violations": [{ "items": "A, B" }] }] }),
            "check" => json!({ "errors": 0, "warnings": 0, "rules": [] }),
            "execute" => json!({ "applied": args["preview"] != true }),
            "save" => json!({ "saved": ["a.kicad_pcb"] }),
            "query" => {
                let output = args["args"]["argv"][4].as_str().unwrap().to_owned();
                if args["preflight"] == true {
                    if session.refuse_preflight {
                        return Err(format!("{output} already exists"));
                    }
                    json!({ "would_write": [format!("/p/{output}")] })
                } else {
                    if session.fail_output == Some(output.as_str()) {
                        return Err("disk full".to_owned());
                    }
                    json!({ "written": [{ "path": format!("/p/{output}"), "bytes": 7, "sha256": "f".repeat(64) }], "source": { "path": "/p/a.kicad_pcb" }, "log": ["Loading board"] })
                }
            }
            _ => panic!("unexpected {tool}"),
        };
        Ok(Answer { text: value.to_string(), png_base64: Vec::new() })
    }

    fn export(output: &str) -> Value {
        json!({ "command": "job.run", "args": { "argv": ["pcb", "export", "ipcd356", "-o", output, "a.kicad_pcb"] } })
    }

    fn edit_and_export(outputs: &[&str]) -> Value {
        json!({ "code": "x", "save": true, "plan": outputs.iter().map(|output| export(output)).collect::<Vec<_>>() })
    }

    fn order(session: &Session) -> Vec<&str> {
        session.log.iter().filter(|(tool, _)| tool != "check" && tool != "summary").map(|(tool, args)| if tool == "query" && args["preflight"] == true { "preflight" } else { tool.as_str() }).collect()
    }

    #[test]
    fn contract_exports_run_only_after_the_save_and_the_receipt_is_relative() {
        let mut session = Session::default();
        let text = run(&mut session, &mut Keys::default(), call, edit_and_export(&["out/a.d356"])).unwrap().text;
        assert_eq!(order(&session), ["preflight", "execute", "save", "query"], "{text}");
        assert!(text.contains("persisted: true") && text.contains("out/a.d356") && !text.contains("/p/out") && !text.contains("ffff"), "{text}");
    }

    #[test]
    fn contract_a_held_save_or_a_preview_writes_no_export() {
        for preview in [false, true] {
            let mut session = Session { new_error: true, ..Default::default() };
            let mut args = edit_and_export(&["out/a.d356"]);
            args["preview"] = json!(preview);
            let text = run(&mut session, &mut Keys::default(), call, args).unwrap().text;
            assert_eq!(order(&session), ["preflight", "execute"], "{text}");
            assert!(text.contains("persisted: false") && text.contains("skipped"), "{text}");
        }
    }

    #[test]
    fn contract_an_export_that_would_be_refused_stops_before_the_edit_and_the_checkpoint() {
        for (refuse_preflight, outputs) in [(true, ["a.d356", "b.d356"]), (false, ["out/a.d356", "out/A.d356"])] {
            let mut session = Session { refuse_preflight, ..Default::default() };
            let mut args = edit_and_export(&outputs);
            args["checkpoint"] = json!("before");
            let error = run(&mut session, &mut Keys::default(), call, args).unwrap_err();
            assert!(error.contains("job.run") && error.contains("no step ran"), "{error}");
            assert!(order(&session).iter().all(|tool| *tool == "preflight"), "{:?}", session.log);
        }
    }

    #[test]
    fn contract_a_failed_export_says_what_was_written_and_what_did_not_run() {
        let mut session = Session { fail_output: Some("b.d356"), ..Default::default() };
        let text = run(&mut session, &mut Keys::default(), call, edit_and_export(&["a.d356", "b.d356", "c.d356"])).unwrap().text;
        assert_eq!(order(&session).iter().filter(|tool| **tool == "query").count(), 2, "{text}");
        for said in ["persisted: true", "disk full", "written", "not_run", "c.d356", "Do not repeat the edit"] {
            assert!(text.contains(said), "{said}: {text}");
        }
    }

}
