use serde_json::json;

use super::{Inner, facts_of};

pub(super) fn guard<S>(state: &mut S, inner: Inner<S>, local: bool, if_revision: Option<u64>) -> Result<(), String> {
    let (true, Some(saw)) = (local, if_revision) else { return Ok(()) };
    match facts_of(state, inner)?.stamp.0 {
        Some(now) if now != saw => Err(json!({ "error": "stale_revision", "applied": false, "you_saw": saw, "now": now, "next": "open {} reads the design as it is now; then repeat the edit. Nothing was changed." }).to_string()),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::super::{Answer, Keys, run, said};

    struct Session {
        revision: u64,
        ran: Vec<String>,
    }

    fn call(session: &mut Session, tool: &str, _args: Value) -> Result<Answer, String> {
        let reply = match tool {
            "summary" => json!({"board": {}, "revision": session.revision}),
            "execute" => {
                session.ran.push(tool.to_owned());
                json!({"revision": session.revision, "result": 1})
            }
            "check" => json!({"revision": session.revision}),
            other => panic!("unexpected {other}"),
        };
        Ok(said(reply.to_string()))
    }

    #[test]
    fn a_script_that_names_an_older_revision_is_refused_before_it_runs() {
        let mut session = Session { revision: 7, ran: Vec::new() };
        let refused = run(&mut session, &mut Keys::local(), call, json!({"code": "return 1", "if_revision": 6})).unwrap_err();
        let refusal: Value = serde_json::from_str(&refused).unwrap();
        assert_eq!((refusal["error"].as_str(), refusal["applied"].as_bool(), refusal["you_saw"].as_u64(), refusal["now"].as_u64()), (Some("stale_revision"), Some(false), Some(6), Some(7)));
        assert!(session.ran.is_empty(), "{:?}", session.ran);
    }

}
