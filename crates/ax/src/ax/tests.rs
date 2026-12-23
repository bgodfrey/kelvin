use std::collections::HashSet;
use std::path::PathBuf;

use kelvin_engine::ax::{Doc, Hint, engine_docs, mm};
use kelvin_engine::core::Engine;
use serde_json::{Map, Value, json};

use super::shell::{COMMANDS, parse_flags};
use super::{Format, Out, Syntax, Views, call};

#[test]
fn check_with_fail_on_error_exits_one_on_a_board_with_errors() {
    let dir = scratch("fail-on");
    let board = dir.join("crossing.kicad_pcb");
    std::fs::write(
        &board,
        r#"(kicad_pcb
	(version 20260206)
	(generator "pcbnew")
	(generator_version "10.0")
	(general (thickness 1.6))
	(paper "A4")
	(layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
	(net 0 "")
	(net 1 "VCC")
	(net 2 "GND")
	(segment (start 100 100) (end 140 130) (width 0.25) (layer "F.Cu") (net 1) (uuid "aaaaaaaa-0000-4000-8000-0000000000b1"))
	(segment (start 100 130) (end 140 100) (width 0.25) (layer "F.Cu") (net 2) (uuid "aaaaaaaa-0000-4000-8000-0000000000b2"))
)
"#,
    )
    .unwrap();
    let path = board.to_string_lossy().into_owned();
    assert_eq!(super::shell::run(&["check".to_owned(), "--project".to_owned(), path.clone()]), 0);
    assert_eq!(super::shell::run(&["check".to_owned(), "--project".to_owned(), path, "--fail-on".to_owned(), "error".to_owned()]), 1);
}

pub(crate) fn scratch(name: &str) -> PathBuf {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let folder = std::env::temp_dir().join(format!("kelvin-{name}-{}-{}", std::process::id(), NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

pub(crate) fn copied(project: &str, test: &str, board: impl Fn(String) -> String) -> PathBuf {
    let source = PathBuf::from(std::env::var("KELVIN_REF").expect("KELVIN_REF is set")).join("kicad/demos").join(project);
    let dir = scratch(&format!("ax-{test}"));
    for entry in std::fs::read_dir(&source).unwrap().flatten().filter(|entry| entry.path().is_file()) {
        let path = entry.path();
        let target = dir.join(entry.file_name());
        if path.extension().is_some_and(|ext| ext == "kicad_pcb") {
            std::fs::write(&target, board(std::fs::read_to_string(&path).unwrap())).unwrap();
        } else {
            std::fs::copy(&path, &target).unwrap();
        }
    }
    dir.join(format!("{project}.kicad_pro"))
}

struct Crawl {
    engine: Engine,
    views: Views,
    docs: Vec<Doc>,
    syntax: Syntax,
    ran: HashSet<(u64, String)>,
    followed: usize,
    failures: Vec<String>,
}

impl Crawl {
    fn new(project: &PathBuf, syntax: Syntax) -> Crawl {
        Crawl { engine: Engine::open(project).unwrap(), views: Views::default(), docs: engine_docs(), syntax, ran: HashSet::new(), followed: 0, failures: Vec::new() }
    }

    fn ask(&mut self, tool: &str, args: &Value) -> Result<Value, Value> {
        let mut args = args.clone();
        args.as_object_mut().expect("arguments are a map").insert("format".into(), json!("json"));
        match call(Some(&mut self.engine), &mut self.views, &self.docs, tool, args, self.syntax) {
            Ok(reply) => Ok(serde_json::from_str(&reply.text).unwrap_or_else(|_| panic!("{tool} replies in JSON: {}", reply.text))),
            Err(error) => Err(serde_json::from_str(&error).unwrap_or_else(|_| panic!("{tool} fails in JSON: {error}"))),
        }
    }

    fn seed(&mut self, tool: &str, args: Value) {
        self.visit("seed", tool, &args, 2, false);
    }

    fn visit(&mut self, origin: &str, tool: &str, args: &Value, depth: usize, from_hint: bool) {
        let label = format!("{tool} {args}");
        let reads = !matches!(tool, "edit" | "undo" | "save");
        if from_hint && reads && !self.ran.insert((self.engine.revision(), label.clone())) {
            return;
        }
        let (next, failed) = match self.ask(tool, args) {
            Ok(reply) => (reply["next"].clone(), None),
            Err(error) => (error["next"].clone(), Some(error)),
        };
        if let Some(error) = &failed {
            let hint = error["hint"].as_str().unwrap_or_default();
            if hint.contains('{') {
                self.failures.push(format!("{label}\n  the error hint holds a call in prose: {hint}"));
            }
            if from_hint {
                self.failures.push(format!("{origin}\n  -> {label}\n  -> {error}"));
            }
        }
        if depth == 0 {
            return;
        }
        for hint in next.as_array().into_iter().flatten() {
            self.followed += 1;
            let (tool, args) = (hint["tool"].as_str().expect("a hint names its tool"), &hint["args"]);
            match self.printed(tool, args).and_then(|(tool, args)| internal(&tool, &args)) {
                Ok((tool, args)) => self.visit(&label, &tool, &args, depth - 1, true),
                Err(problem) => self.failures.push(format!("{label}\n  -> {problem}")),
            }
        }
    }

    fn printed(&self, tool: &str, args: &Value) -> Result<(String, Value), String> {
        let leak = |text: &str| -> &'static str { Box::leak(text.to_owned().into_boxed_str()) };
        let hint = Hint { tool: leak(tool), why: "", args: args.as_object().expect("hint arguments are a map").iter().map(|(name, value)| (leak(name), value.clone())).collect() };
        let text = Out { format: Format::Toon, syntax: self.syntax }.call(&hint);
        let read = match self.syntax {
            Syntax::Mcp | Syntax::Do => mcp_call(&text)?,
            Syntax::Shell => shell_call(&text)?,
        };
        if read.0 != tool || !same(&read.1, args) {
            return Err(format!("the hint {text:?} reads back as {read:?}, not {tool} {args}"));
        }
        Ok(read)
    }
}

fn internal(tool: &str, args: &Value) -> Result<(String, Value), String> {
    if tool != "execute" && !(tool == "do" && args.get("code").is_some()) {
        return Ok((tool.to_owned(), args.clone()));
    }
    let code = args["code"].as_str().ok_or("an execute hint holds code")?;
    let (name, rest) = code.strip_prefix("return kelvin.").and_then(|rest| rest.split_once('(')).ok_or_else(|| format!("{code:?} is not one kelvin call"))?;
    let inner = rest.strip_suffix(')').ok_or_else(|| format!("{code:?} is not one kelvin call"))?;
    let mut flow = Flow { text: inner, at: 0 };
    let first = flow.value()?;
    let second = if flow.eat(',') { Some(flow.value()?) } else { None };
    if !flow.rest().trim().is_empty() {
        return Err(format!("{code:?} holds more than one call"));
    }
    match name {
        "find" => Ok(("find".to_owned(), first)),
        "query" => Ok(("query".to_owned(), json!({ "name": first, "args": second.unwrap_or_else(|| json!({})) }))),
        other => Err(format!("kelvin.{other} is not a call that a hint makes")),
    }
}

fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(x, y)| same(x, y)),
        (Value::Object(x), Value::Object(y)) => x.len() == y.len() && x.iter().all(|(key, value)| y.get(key).is_some_and(|other| same(value, other))),
        _ => a == b,
    }
}

fn mcp_call(text: &str) -> Result<(String, Value), String> {
    let (tool, rest) = text.split_once(' ').unwrap_or((text, ""));
    if rest.is_empty() {
        return Ok((tool.to_owned(), json!({})));
    }
    let mut flow = Flow { text: rest, at: 0 };
    let args = flow.value()?;
    if flow.at != rest.len() || !args.is_object() {
        return Err(format!("{text:?} is not one call"));
    }
    Ok((tool.to_owned(), args))
}

struct Flow<'a> {
    text: &'a str,
    at: usize,
}

impl Flow<'_> {
    fn rest(&self) -> &str {
        &self.text[self.at..]
    }

    fn eat(&mut self, c: char) -> bool {
        self.at += self.rest().len() - self.rest().trim_start().len();
        let found = self.rest().starts_with(c);
        if found {
            self.at += 1;
        }
        found
    }

    fn value(&mut self) -> Result<Value, String> {
        let text = self.text;
        let unclosed = move || format!("an unclosed list in {text:?}");
        if self.eat('{') {
            let mut map = Map::new();
            if self.eat('}') {
                return Ok(Value::Object(map));
            }
            loop {
                let key = match self.quoted()? {
                    Some(key) => key,
                    None => self.word(),
                };
                if !self.eat(':') {
                    return Err(format!("no colon after {key:?} in {:?}", self.text));
                }
                map.insert(key, self.value()?);
                if self.eat(',') {
                    continue;
                }
                return if self.eat('}') { Ok(Value::Object(map)) } else { Err(unclosed()) };
            }
        }
        if self.eat('[') {
            let mut items = Vec::new();
            if self.eat(']') {
                return Ok(Value::Array(items));
            }
            loop {
                items.push(self.value()?);
                if self.eat(',') {
                    continue;
                }
                return if self.eat(']') { Ok(Value::Array(items)) } else { Err(unclosed()) };
            }
        }
        if let Some(text) = self.quoted()? {
            return Ok(Value::String(text));
        }
        if self.rest().starts_with('"') {
            let mut stream = serde_json::Deserializer::from_str(self.rest()).into_iter::<Value>();
            let value = stream.next().ok_or("an empty string")?.map_err(|error| error.to_string())?;
            self.at += stream.byte_offset();
            return Ok(value);
        }
        let word = self.word();
        if word.is_empty() {
            return Err(format!("no value at byte {} of {:?}", self.at, self.text));
        }
        Ok(serde_json::from_str(&word).unwrap_or(Value::String(word)))
    }

    fn quoted(&mut self) -> Result<Option<String>, String> {
        self.at += self.rest().len() - self.rest().trim_start().len();
        let Some(body) = self.rest().strip_prefix('\'') else { return Ok(None) };
        let mut text = String::new();
        let mut chars = body.char_indices();
        while let Some((at, c)) = chars.next() {
            match c {
                '\\' => text.extend(chars.next().map(|(_, next)| next)),
                '\'' => {
                    self.at += at + 2;
                    return Ok(Some(text));
                }
                c => text.push(c),
            }
        }
        Err(format!("an unclosed string in {:?}", self.text))
    }

    fn word(&mut self) -> String {
        self.at += self.rest().len() - self.rest().trim_start().len();
        let end = self.rest().find([',', ':', ']', '}', ' ']).unwrap_or(self.rest().len());
        let word = self.rest()[..end].to_owned();
        self.at += end;
        word
    }
}

fn shell_words(line: &str) -> Vec<String> {
    let (mut words, mut word, mut quoted, mut escaped, mut any) = (Vec::new(), String::new(), false, false, false);
    for c in line.chars() {
        match c {
            _ if escaped => {
                word.push(c);
                escaped = false;
            }
            '\\' if !quoted => escaped = true,
            '\'' => {
                quoted = !quoted;
                any = true;
            }
            ' ' if !quoted => {
                if any || !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
                any = false;
            }
            c => word.push(c),
        }
    }
    if any || !word.is_empty() {
        words.push(word);
    }
    words
}

fn shell_call(text: &str) -> Result<(String, Value), String> {
    let words = shell_words(text);
    let [kelvin, ax, verb, rest @ ..] = words.as_slice() else { return Err(format!("{text:?} is not a kelvin ax line")) };
    if (kelvin.as_str(), ax.as_str()) != ("kelvin", "ax") {
        return Err(format!("{text:?} is not a kelvin ax line"));
    }
    let command = COMMANDS.iter().find(|command| command.name == verb).ok_or_else(|| format!("{text:?}: the shell has no command {verb}"))?;
    let parsed = parse_flags(Some(command), rest).map_err(|error| format!("{text:?}: {error}"))?;
    Ok((command.tool.to_owned(), Value::Object(parsed.args)))
}

#[test]
fn every_hint_runs_as_written() {
    let project = copied("pic_programmer", "hints", |board| board);
    let mut mcp = Crawl::new(&project, Syntax::Mcp);
    let (x, y) = {
        let board = &mcp.engine.design().board.as_ref().unwrap().1;
        let u1 = board.footprints.iter().find(|footprint| footprint.reference() == "U1").unwrap();
        (mm(u1.pos.x.into()), mm(u1.pos.y.into()))
    };
    let moved = json!([{ "command": "item.move", "args": { "ids": ["U1"], "dx": 1 } }]);
    let seeds = [
        ("summary", json!({})),
        ("summary", json!({ "of": "U1" })),
        ("summary", json!({ "of": "U1.8" })),
        ("summary", json!({ "of": "GND" })),
        ("find", json!({})),
        ("find", json!({ "kind": "net" })),
        ("find", json!({ "kind": "track", "ref": "U1" })),
        ("find", json!({ "kind": "via" })),
        ("find", json!({ "kind": "symbol", "ref": "R*" })),
        ("find", json!({ "ref": "C*", "net": "/pic_sockets/VCC_PIC", "near": "U1.8" })),
        ("find", json!({ "near": [x, y] })),
        ("find", json!({ "near": "U1" })),
        ("find", json!({ "near": "GND", "radius": 1 })),
        ("find", json!({ "kind": "pad", "ref": "ZZ*" })),
        ("check", json!({ "parts": ["U1"] })),
        ("check", json!({ "near": "U1", "radius": 3 })),
        ("check", json!({ "erc": true, "per_rule": 1 })),
        ("check", json!({ "per_rule": 1 })),
        ("render", json!({ "focus": "U1" })),
        ("edit", json!({ "preview": true, "calls": moved })),
        ("edit", json!({ "calls": moved })),
        ("search", json!({ "query": "move item" })),
        ("query", json!({ "name": "item.properties", "args": { "id": "U1" } })),
        ("summary", json!({ "of": "NOPE" })),
        ("summary", json!({ "of": "U1.99" })),
        ("find", json!({ "kind": "zone", "ref": "U1" })),
        ("find", json!({ "kind": "symbol", "layer": "F.Cu" })),
        ("find", json!({ "near": "/NOT_A_NET" })),
        ("check", json!({ "radius": 2 })),
        ("render", json!({ "violation": 999 })),
        ("render", json!({ "focus": "NOPE" })),
        ("edit", json!({ "calls": [{ "command": "item.nope", "args": {} }] })),
        ("edit", json!({ "calls": [{ "command": "item.move", "args": { "ids": ["U1"], "dx": "3 parsecs" } }] })),
        ("edit", json!({ "calls": [{ "command": "item.move", "args": { "ids": ["GND"], "dx": 1 } }] })),
        ("query", json!({ "name": "nope" })),
        ("query", json!({ "name": "item.properties", "args": { "nope": 1 } })),
    ];
    for (tool, args) in seeds {
        mcp.seed(tool, args);
    }
    let twin = copied("pic_programmer", "hints-twin", |board| board.replacen("(property \"Reference\" \"R2\"", "(property \"Reference\" \"R1\"", 1));
    let mut twins = Crawl::new(&twin, Syntax::Mcp);
    for (tool, args) in [
        ("summary", json!({ "of": "R1" })),
        ("find", json!({ "near": "R1" })),
        ("check", json!({ "parts": ["R1"] })),
        ("render", json!({ "focus": "R1" })),
        ("edit", json!({ "preview": true, "calls": [{ "command": "item.move", "args": { "ids": ["R1"], "dx": 1 } }] })),
    ] {
        twins.seed(tool, args);
    }
    let mut shell = Crawl::new(&project, Syntax::Shell);
    for (tool, args) in [
        ("summary", json!({})),
        ("summary", json!({ "of": "U1" })),
        ("summary", json!({ "of": "NOPE" })),
        ("find", json!({ "near": "U1" })),
        ("find", json!({ "ref": "C*", "net": "/pic_sockets/VCC_PIC", "near": "U1.8" })),
        ("check", json!({ "parts": ["U1"] })),
        ("check", json!({ "erc": true, "per_rule": 1 })),
    ] {
        shell.seed(tool, args);
    }
    let failures: Vec<String> = [&mcp, &twins, &shell].iter().flat_map(|crawl| crawl.failures.clone()).collect();
    assert!(failures.is_empty(), "{} hints failed:\n{}", failures.len(), failures.join("\n"));
    assert!(mcp.followed > 15 && twins.followed >= 10 && shell.followed > 20, "followed {} {} {}", mcp.followed, twins.followed, shell.followed);
    for path in [project, twin] {
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}

#[test]
fn a_save_that_drops_bus_aliases_warns_and_its_hint_runs_project_create_so_the_next_save_keeps_them() {
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../engine/tests/data/bus-alias-v9");
    let dir = scratch("ax-no-project");
    for name in ["alias.kicad_sch", "sub.kicad_sch"] {
        std::fs::copy(fixture.join(name), dir.join(name)).unwrap();
    }
    let mut engine = Engine::open(&dir.join("alias.kicad_sch")).unwrap();
    let (mut views, docs) = (Views::default(), engine_docs());
    let mut ask = |engine: &mut Engine, tool: &str, mut args: Value| -> Value {
        args["format"] = json!("json");
        let reply = call(Some(engine), &mut views, &docs, tool, args, Syntax::Mcp).unwrap_or_else(|error| panic!("{tool}: {error}"));
        serde_json::from_str(&reply.text).unwrap()
    };
    let saved = ask(&mut engine, "save", json!({}));
    assert_eq!(saved["written"], json!(["alias.kicad_sch", "sub.kicad_sch"]));
    let warning = saved["warning"].as_str().expect("the reply warns");
    assert!(warning.contains("(ADDR, DATA)") && warning.contains("project.create"), "{warning}");
    let hint = &saved["next"][0];
    assert_eq!(hint["tool"], "edit");
    let edited = ask(&mut engine, "edit", hint["args"].clone());
    assert!(dir.join("alias.kicad_pro").is_file() && dir.join("alias.kicad_prl").is_file(), "{edited}");
    let found = ask(&mut engine, "search", json!({ "query": "project.create" }));
    assert!(found.to_string().contains("project.create"), "search lists the command: {found}");
    let saved = ask(&mut engine, "save", json!({}));
    assert!(saved.get("warning").is_none(), "{saved}");
    let project: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("alias.kicad_pro")).unwrap()).unwrap();
    assert_eq!(project["schematic"]["bus_aliases"], json!({ "ADDR": ["A0", "A1"], "DATA": ["D0", "D1"] }));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_save_outside_the_project_is_refused() {
    let project = copied("pic_programmer", "render-escape", |board| board);
    let dir = project.parent().unwrap().to_path_buf();
    std::fs::create_dir_all(dir.join("review")).unwrap();
    std::fs::write(dir.join("review/bad.png"), b"not a picture").unwrap();
    let mut engine = Engine::open(&project).unwrap();
    let (mut views, docs) = (Views::default(), engine_docs());
    for (save, want) in [("../escape.png", "pictures are saved inside the project folder"), ("/tmp/escape.png", "pictures are saved inside the project folder"), ("notes.txt", ".png"), ("review/bad.png", "not a PNG"), (".git/hooks/x.png", "version control")] {
        let refused = call(Some(&mut engine), &mut views, &docs, "render", json!({ "save": save, "format": "json" }), Syntax::Mcp).unwrap_err();
        assert!(refused.contains(want), "{save}: {refused}");
    }
    assert!(!dir.join("../escape.png").exists() && !PathBuf::from("/tmp/escape.png").exists());
}

#[test]
fn a_render_of_a_board_with_broken_rules_says_that_drc_did_not_run() {
    let project = copied("pic_programmer", "render-broken-rules", |board| board);
    std::fs::write(project.with_extension("kicad_dru"), "(version 1)(rule \"x\" (constraint clearance (min 0.2mm)) (condition \"A.NetClass == 'HV'\"").unwrap();
    let mut engine = Engine::open(&project).unwrap();
    let (mut views, docs) = (Views::default(), engine_docs());
    let reply = call(Some(&mut engine), &mut views, &docs, "render", json!({ "annotate": ["drc"], "format": "json" }), Syntax::Mcp).unwrap();
    let picture: Value = serde_json::from_str(&reply.text).unwrap();
    let drawn = picture["drawn"].to_string();
    assert!(drawn.contains("drc: not checked, DRC incomplete"), "{picture}");
}

fn half_loaded_project(test: &str) -> PathBuf {
    let head = "(kicad_sch (version 20250114) (generator \"eeschema\") (uuid \"11111111-1111-4111-8111-111111111111\") (paper \"A4\") (lib_symbols)\n";
    let sheet = "(sheet (at 127 76.2) (size 12.7 12.7) (uuid \"55555555-5555-4555-8555-555555555555\") (property \"Sheetname\" \"SUB\" (at 127 75 0)) (property \"Sheetfile\" \"sub.kicad_sch\" (at 127 90 0)))\n";
    let dir = scratch(&format!("ax-half-{test}"));
    std::fs::write(dir.join("t.kicad_sch"), format!("{head}{sheet})\n")).unwrap();
    std::fs::write(dir.join("sub.kicad_sch"), format!("{head}(not_a_schematic_item))\n")).unwrap();
    dir
}

fn half_loaded_call(state: &mut (Engine, Views), tool: &str, args: Value) -> Result<crate::do_tool::Answer, String> {
    let reply = call(Some(&mut state.0), &mut state.1, &engine_docs(), tool, args, Syntax::Mcp)?;
    Ok(crate::do_tool::Answer { text: reply.text, png_base64: Vec::new() })
}

#[test]
fn an_agent_save_names_the_half_loaded_sheet_and_leaves_its_file() {
    let dir = half_loaded_project("save");
    let before = std::fs::read(dir.join("sub.kicad_sch")).unwrap();
    let mut state = (Engine::open(&dir.join("t.kicad_sch")).unwrap(), Views::default());
    state.0.mark_unsaved(kelvin_engine::core::DocId::Screen(0));

    let saved = half_loaded_call(&mut state, "save", json!({ "format": "json" })).unwrap();
    let saved: Value = serde_json::from_str(&saved.text).unwrap();
    assert_eq!(saved["written"], json!(["t.kicad_sch"]), "{saved}");
    assert!(saved["not_written"][0].as_str().is_some_and(|why| why.contains("sub.kicad_sch") && why.contains("Expecting")), "{saved}");
    assert_eq!(std::fs::read(dir.join("sub.kicad_sch")).unwrap(), before);

    state.0.mark_unsaved(kelvin_engine::core::DocId::Screen(0));
    let done = crate::do_tool::run(&mut state, &mut crate::do_keys::Keys::default(), half_loaded_call, json!({ "save": true, "verify": "none" })).unwrap();
    assert!(done.text.contains("not_written") && done.text.contains("sub.kicad_sch"), "{}", done.text);
    assert_eq!(std::fs::read(dir.join("sub.kicad_sch")).unwrap(), before);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_agent_save_titles_the_local_history_and_writes_the_same_bytes_as_an_untitled_save() {
    let save = |test: &str, author: Option<&str>| {
        let project = copied("ecc83", test, |board| board).with_file_name("ecc83-pp.kicad_pro");
        let mut engine = Engine::open(&project).unwrap();
        engine.set_agent_run(Some(1));
        let (mut views, docs) = (Views::default(), engine_docs());
        let footprint = engine.design().pcb().footprints[0].uuid.to_string();
        let mut ask = |engine: &mut Engine, tool: &str, mut args: Value| -> Value {
            args["format"] = json!("json");
            let reply = call(Some(engine), &mut views, &docs, tool, args, Syntax::Mcp).unwrap_or_else(|error| panic!("{tool}: {error}"));
            serde_json::from_str(&reply.text).unwrap()
        };
        ask(&mut engine, "edit", json!({ "calls": [{ "command": "item.move", "args": { "ids": [footprint], "dx": 1_000_000 } }] }));
        let args = author.map_or_else(|| json!({}), |author| json!({ "author": author }));
        let saved = ask(&mut engine, "save", args);
        let dir = project.parent().unwrap().to_path_buf();
        let board = std::fs::read(project.with_extension("kicad_pcb")).unwrap();
        (saved, board, dir)
    };
    let (plain, plain_board, plain_dir) = save("untitled", None);
    let (titled, titled_board, titled_dir) = save("titled", Some("Claude"));
    assert_eq!(plain_board, titled_board);
    assert!(plain.get("history").is_none(), "{plain}");
    let title = titled["history"].as_str().expect("the save says what it recorded");
    assert!(title.starts_with("Agent Claude: ") && title.ends_with(" (1 step)"), "{titled}");
    let history = kelvin_engine::vcs::LocalHistory::with_config(&titled_dir, kelvin_engine::vcs::HistoryConfig::load());
    let latest = history.snapshots().first().map(|snapshot| snapshot.message.clone()).unwrap_or_default();
    assert!(latest.starts_with(title), "the local history holds {latest:?}, not {title:?}");
    let _ = std::fs::remove_dir_all(&plain_dir);
    let _ = std::fs::remove_dir_all(&titled_dir);
}

#[test]
fn nested_query_pages_preserve_whole_rows_and_the_last_page() {
    let nested = json!({"units":["nm"], "groups":[{"name":"top", "nets":["a","b","c"]}]});
    let (last, more) = super::trimmed(nested, 2, 1);
    assert!(!more);
    assert_eq!(last, json!({"units":["nm"], "groups":[{"name":"top", "nets":{"showing":"1 of 3","from":2,"items":["c"]}}]}));
    let rows = json!({"group": {"box":[0,0,4,6], "pins": [{"at":[1,2]},{"at":[3,4]},{"at":[5,6]}], "unit":"nm"}});
    let (first, more) = super::trimmed(rows.clone(), 0, 1);
    assert!(more);
    assert_eq!(first["group"]["pins"]["items"], json!([{"at":[1,2]}]));
    let (last, more) = super::trimmed(rows, 2, 1);
    assert!(!more);
    assert_eq!(last["group"], json!({"box":[0,0,4,6], "pins":{"showing":"1 of 3","from":2,"items":[{"at":[5,6]}]}, "unit":"nm"}));
}
