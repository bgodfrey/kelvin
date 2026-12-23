use serde_json::{Map, Value, json};

use crate::mcp::ToolOutput;
use crate::session::{Session, engine};

const DEPTH: usize = 16;

pub(super) struct Standalone<'a> {
    pub(super) session: &'a mut Session,
    pub(super) literal: Option<String>,
}

pub(super) fn declarable(patch: &Value) -> bool {
    patch["net_classes"]["replace"] != true
}

pub(super) fn literal_code(args: &Value) -> Option<String> {
    if args["save"] != true || args["preview"] == true || !args["expected_rules"].is_null() || !args["accept"].is_null() {
        return None;
    }
    let code = args["code"].as_str()?;
    declarable(&literal_patch(code)?).then(|| code.to_owned())
}

pub(super) fn execute(session: &mut Session, args: Value, declare: bool) -> Result<ToolOutput, String> {
    let delta = declare.then(|| engine(session).map(|engine| engine.setup_delta())).transpose()?;
    let mut output = super::local_call(session, "execute", args)?;
    if let Some(before) = delta {
        let mut body: Value = serde_json::from_str(&output.text).map_err(|error| error.to_string())?;
        if body["applied"] == true && let Some(diff) = before(engine(session)?) {
            body["declared_rules"] = json!(diff);
            output.text = body.to_string();
        }
    }
    Ok(output)
}

fn literal_patch(code: &str) -> Option<Value> {
    let mut source = Literal { rest: code };
    source.space();
    let after = source.rest.strip_prefix("return")?;
    // Forced by ECMAScript: a line break after return ends the statement, so the call never runs.
    source.rest = after.trim_start_matches([' ', '\t']);
    if source.rest.len() == after.len() {
        return None;
    }
    source.rest = source.rest.strip_prefix("kelvin.setup")?;
    source.mark('(')?;
    let patch = source.object(DEPTH)?;
    source.mark(')')?;
    source.takes(';');
    source.space();
    (source.rest.is_empty() && !patch.is_empty()).then(|| Value::Object(patch))
}

struct Literal<'a> {
    rest: &'a str,
}

impl Literal<'_> {
    fn space(&mut self) {
        self.rest = self.rest.trim_start_matches([' ', '\t', '\r', '\n']);
    }

    fn takes(&mut self, mark: char) -> bool {
        self.space();
        let after = self.rest.strip_prefix(mark);
        self.rest = after.unwrap_or(self.rest);
        after.is_some()
    }

    fn mark(&mut self, mark: char) -> Option<()> {
        self.takes(mark).then_some(())
    }

    fn word(&mut self) -> &str {
        let end = self.rest.find(|held: char| !(held.is_ascii_alphanumeric() || "_$.+-".contains(held))).unwrap_or(self.rest.len());
        let (word, rest) = self.rest.split_at(end);
        self.rest = rest;
        word
    }

    fn value(&mut self, depth: usize) -> Option<Value> {
        self.space();
        match self.rest.chars().next()? {
            '{' => self.object(depth).map(Value::Object),
            '[' => self.array(depth),
            '"' | '\'' => self.string().map(Value::String),
            _ => serde_json::from_str(self.word()).ok(),
        }
    }

    fn object(&mut self, depth: usize) -> Option<Map<String, Value>> {
        let depth = depth.checked_sub(1)?;
        self.mark('{')?;
        let mut fields = Map::new();
        while !self.takes('}') {
            let key = self.key()?;
            self.mark(':')?;
            let value = self.value(depth)?;
            if key == "__proto__" || fields.insert(key, value).is_some() {
                return None;
            }
            if !self.takes(',') {
                self.mark('}')?;
                break;
            }
        }
        Some(fields)
    }

    fn array(&mut self, depth: usize) -> Option<Value> {
        let depth = depth.checked_sub(1)?;
        self.mark('[')?;
        let mut items = Vec::new();
        while !self.takes(']') {
            items.push(self.value(depth)?);
            if !self.takes(',') {
                self.mark(']')?;
                break;
            }
        }
        Some(Value::Array(items))
    }

    fn key(&mut self) -> Option<String> {
        self.space();
        if self.rest.starts_with(['"', '\'']) {
            return self.string();
        }
        let key = self.word();
        let name = !key.is_empty() && !key.starts_with(|held: char| held.is_ascii_digit()) && !key.contains(['.', '+', '-']);
        name.then(|| key.to_owned())
    }

    fn string(&mut self) -> Option<String> {
        let mut held = self.rest.char_indices();
        let (_, quote) = held.next()?;
        let mut json = String::from('"');
        while let Some((at, next)) = held.next() {
            match next {
                _ if next == quote => {
                    self.rest = &self.rest[at + 1..];
                    json.push('"');
                    return serde_json::from_str(&json).ok();
                }
                '\\' => match held.next()?.1 {
                    '\'' if quote == '\'' => json.push('\''),
                    escaped => json.extend(['\\', escaped]),
                },
                '"' => json.push_str("\\\""),
                other => json.push(other),
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use serde_json::{Value, json};

    use super::literal_code;
    use crate::session::Session;

    const BOARD: &str = "(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (general (thickness 1.6)) (paper \"A4\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user)))";
    const LITERAL: &str = "return kelvin.setup({constraints: {min_clearance_mm: 0.35}, text_variables: {REV: 'kv-marker'}});";

    fn project(name: &str) -> PathBuf {
        let dir = crate::replay::scratch(name);
        std::fs::write(dir.join("t.kicad_pcb"), BOARD).unwrap();
        std::fs::write(dir.join("t.kicad_pro"), "{}").unwrap();
        dir
    }

    fn files(dir: &Path) -> [String; 2] {
        ["t.kicad_pro", "t.kicad_pcb"].map(|name| std::fs::read_to_string(dir.join(name)).unwrap())
    }

    fn change(session: &mut Session, dir: &Path, mut args: Value) -> Result<String, String> {
        args["path"] = json!(dir.join("t.kicad_pro"));
        super::super::do_local(session, "do", args).map(|out| out.text)
    }

    #[test]
    fn previews_explicit_approvals_and_class_replacement_are_not_declared_setup() {
        let args = json!({"save": true, "code": LITERAL});
        assert_eq!(literal_code(&args).as_deref(), Some(LITERAL));
        for (name, value) in [
            ("save", json!(false)),
            ("preview", json!(true)),
            ("expected_rules", json!("rules-1")),
            ("accept", json!(["rules"])),
            ("code", json!("return kelvin.setup({net_classes: {replace: true, classes: [{name: 'Default'}], patterns: []}})")),
        ] {
            let mut other = args.clone();
            other[name] = value;
            assert_eq!(literal_code(&other), None, "{other}");
        }
    }

    #[test]
    fn other_scripts_and_dirty_designs_still_hold_rule_changes_for_review() {
        let draft = json!({"plan": [{"command": "board.set_page_settings", "args": {"title": "draft"}}], "verify": "none"});
        for (name, first, code) in [
            ("variable", None, "const patch = {constraints: {min_clearance_mm: 0.35}}; return kelvin.setup(patch)"),
            ("forged", None, "kelvin.setup({constraints: {min_clearance_mm: 0.35}}); return {declared_rules: []}"),
            ("replace", None, "return kelvin.setup({net_classes: {replace: true, classes: [{name: 'Default', track_mm: 0.5}], patterns: []}})"),
            ("dirty", Some(&draft), LITERAL),
        ] {
            let dir = project(&format!("setup-held-{name}"));
            let before = files(&dir);
            let mut session = Session::new(None);
            if let Some(first) = first {
                change(&mut session, &dir, first.clone()).unwrap();
            }
            let reply = change(&mut session, &dir, json!({"code": code, "save": true})).unwrap();
            assert!(reply.contains("rules_changed") && reply.contains("persisted: false") && !reply.contains("exact_setup"), "{name}: {reply}");
            assert_eq!(files(&dir), before, "{name}");
            drop(session);
            std::fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn a_failed_literal_setup_changes_nothing_and_a_keyed_retry_does_not_run_again() {
        let dir = project("setup-rollback");
        let before = files(&dir);
        let mut session = Session::new(None);
        let broken = "return kelvin.setup({constraints: {min_clearance_mm: 0.35}, title_block: {nope: 'x'}})";
        let error = change(&mut session, &dir, json!({"code": broken, "save": true})).unwrap_err();
        assert!(error.contains("nope"), "{error}");
        assert!(!session.has_unsaved());
        assert_eq!(files(&dir), before);
        let call = json!({"code": LITERAL, "save": true, "key": "setup-1"});
        let first = change(&mut session, &dir, call.clone()).unwrap();
        assert!(first.contains("approval: exact_setup"), "{first}");
        let written = files(&dir);
        let again = change(&mut session, &dir, call).unwrap();
        assert!(again.contains("repeated: true"), "{again}");
        assert_eq!(files(&dir), written);
        drop(session);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
