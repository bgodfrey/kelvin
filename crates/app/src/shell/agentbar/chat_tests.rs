use super::*;

#[test]
fn an_agent_that_dies_without_a_word_wakes_the_window() {
    let dir = crate::test_ref::scratch("agent-dies-silently");
    let script = dir.join("dies.py");
    std::fs::write(&script, "import sys\nsys.exit(3)\n").unwrap();
    let launch = agents::Launch { program: python().into(), args: vec![script.to_string_lossy().into_owned()], env: std::env::vars().collect(), stdin: String::new(), files: Vec::new(), keep: None };
    let (woken, wakes) = std::sync::mpsc::channel();
    let _process = run::Process::start(&launch, &dir, Some(std::sync::Arc::new(move || drop(woken.send(()))))).unwrap();
    wakes.recv_timeout(Duration::from_secs(30)).expect("the window is woken when the agent's output ends");
}

#[test]
fn try_again_asks_the_same_thing_and_keeps_the_words_typed_since() {
    let (mut s, _dir) = with_bar("chat-retry");
    ask(&mut s, "move U1 by 2 mm");
    stop(&mut s);
    s.agent_bar.edit = rune::TextEdit::new("half a thought");
    retry(&mut s);
    assert!(s.agent_bar.running.is_some(), "the request is sent, not only put back in the field");
    assert_eq!(s.agent_bar.conversation.turns.last().unwrap().prompt, "move U1 by 2 mm");
    assert_eq!(s.agent_bar.edit.text, "half a thought");
    stop(&mut s);
}
