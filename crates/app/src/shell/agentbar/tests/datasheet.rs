use super::*;

#[test]
fn the_datasheet_check_sends_its_instructions_to_the_agent_and_shows_the_finding_it_reports() {
    use crate::shell::checks::datasheets;
    let (mut s, dir) = with_bar("datasheet-run");
    s.agent_bar.edit = rune::TextEdit::new("half a question");
    datasheets::open(&mut s);
    let stale = vec![kelvin_engine::datasheet_check::Unchecked { parts: vec!["U1".to_owned()], why: "the last reading".to_owned() }];
    kelvin_engine::datasheet_check::set_unchecked(s.engine.as_ref().unwrap(), stale).unwrap();
    datasheets::start(&mut s);
    assert!(s.agent_bar.running.is_some(), "the run starts: {:?}", s.agent_bar.problem);
    assert_eq!(kelvin_engine::datasheet_check::unchecked(s.engine.as_ref().unwrap()).unwrap(), None, "a new reading starts without the old list");
    let started = Instant::now();
    while s.agent_bar.running.is_some() {
        assert!(started.elapsed() < Duration::from_secs(60), "timed out; turns: {:?}", s.agent_bar.history.active.turns);
        let finished = s.take_engine_back() || s.finish_edit();
        let spoke = s.agent_events() | s.plugins_poll() | s.take_plugin_run();
        datasheets::poll(&mut s, spoke | finished);
        poll(&mut s);
        std::thread::sleep(Duration::from_millis(10));
    }
    let turn = s.agent_bar.history.active.turns.last().unwrap().clone();
    assert_eq!(turn.prompt, datasheets::ASKED);
    assert!(turn.reply.starts_with("Reported one finding."), "{turn:?}");
    assert_eq!(s.checks.datasheets.board_marks().map(|marks| marks.len()), Some(1));
    assert_eq!(s.agent_bar.edit.text, "half a question");
    let project = s.agent_bar.project.clone().unwrap();
    let record: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("work").join(store::key_of(&project)).join("stand-in-record.json")).unwrap()).unwrap();
    assert_eq!(record["prompt"], kelvin_engine::datasheet_check::PROMPT);
    let asked = |record: &serde_json::Value, word: &str| record["argv"].as_array().unwrap().iter().any(|arg| arg.as_str().unwrap().contains(word));
    assert!(!asked(&record, "WebSearch"), "no consent, no search: {record}");
    let file = dir.join("work").join(store::key_of(&project)).join("stand-in-record.json");
    let chat = |s: &mut State| {
        ask(s, "how many parts");
        until(s, "the answer", |s| s.agent_bar.running.is_none());
        serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap()
    };
    assert!(!asked(&chat(&mut s), "WebSearch"));
    assert!(s.agent_bar.warm.is_some());
    kelvin_engine::datasheet_check::sheets::allow_downloads(&s.engine.as_ref().unwrap().design().dir).unwrap();
    let resumed = chat(&mut s);
    assert!(asked(&resumed, "mcp__kelvin,WebSearch") && asked(&resumed, "--resume"), "{}", resumed["argv"]);
    let run = s.agent_bar.warm.as_ref().expect("the allowed chat stays warm").run.clone();
    chat(&mut s);
    assert_eq!(s.agent_bar.warm.as_ref().unwrap().run, run);
    std::fs::remove_file(&file).unwrap();
    datasheets::start(&mut s);
    while s.agent_bar.running.is_some() {
        assert!(started.elapsed() < Duration::from_secs(120), "timed out; turns: {:?}", s.agent_bar.history.active.turns);
        let finished = s.take_engine_back() || s.finish_edit();
        let spoke = s.agent_events() | s.plugins_poll() | s.take_plugin_run();
        datasheets::poll(&mut s, spoke | finished);
        poll(&mut s);
        std::thread::sleep(Duration::from_millis(10));
    }
    let record: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    assert!(asked(&record, "mcp__kelvin,WebSearch"), "the user allowed it: {record}");
    assert!(s.agent_bar.warm.is_none(), "a separate check never becomes the chat process");
}

#[test]
fn the_chat_bar_keeps_its_arguments_and_only_a_project_with_consent_gets_web_search() {
    let agent = |like| agents::Agent { name: "A".into(), like, program: PathBuf::from("/bin/x"), args: Vec::new(), env: Vec::new(), configured: false };
    let default = models::Choice::default();
    let ask = |search| Ask { choice: &default, prompt: "p", session: None, kelvin: Path::new("/k/kelvin"), target: agents::Target::Editor { port: 4000, token: "t" }, run: "r", work: Path::new("/w"), search };
    let mcp = json!({ "mcpServers": { "kelvin": { "type": "stdio", "command": "/k/kelvin", "args": ["mcp", "--attach", "4000"], "env": { "KELVIN_AGENT_NAME": "A", "KELVIN_AGENT_RUN": "r" } } } }).to_string();
    let chat = agent(Like::Claude).launch(&ask(false), Vec::new()).args;
    assert_eq!(chat, ["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--setting-sources", "user", "--mcp-config", &mcp, "--strict-mcp-config", "--tools", "", "--allowedTools", "mcp__kelvin", "--append-system-prompt", agents::BRIEF]);
    assert_eq!(agent(Like::Droid).launch(&ask(false), Vec::new()).args, ["exec", "-o", "stream-json", "--cwd", "/w", "--only-tools", "MCP:kelvin", "--auto", "high", "--append-system-prompt", agents::BRIEF]);
    for (like, off, on) in [(Like::Claude, "", "WebSearch"), (Like::Codex, "web_search=\"disabled\"", "web_search=\"cached\""), (Like::Droid, "MCP:kelvin", "MCP:kelvin,WebSearch"), (Like::OpenCode, "0", "1")] {
        let quiet = agent(like).launch(&ask(false), Vec::new()).args;
        let searching = agent(like).launch(&ask(true), Vec::new()).args;
        let changed: Vec<(&str, &str)> = quiet.iter().zip(&searching).filter(|(a, b)| a != b).map(|(a, b)| (a.as_str(), b.as_str())).collect();
        assert_eq!(quiet.len(), searching.len(), "{like:?}");
        assert_eq!(changed.first(), Some(&(off, on)), "{like:?}");
        assert_eq!(changed.len(), if like == Like::Claude { 2 } else { 1 }, "{like:?}: {changed:?}");
    }
}
