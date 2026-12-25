use super::*;

#[test]
fn an_agent_that_dies_without_a_word_wakes_the_window() {
    let dir = crate::test_ref::scratch("agent-dies-silently");
    let script = dir.join("dies.py");
    std::fs::write(&script, "import sys\nsys.exit(3)\n").unwrap();
    let launch = agents::Launch { program: python().into(), args: vec![script.to_string_lossy().into_owned()], env: std::env::vars().collect(), stdin: String::new(), files: Vec::new(), keep: None };
    let (woken, wakes) = std::sync::mpsc::channel();
    let _process = run::Process::start(&launch, &dir, Some(std::sync::Arc::new(move || {
        let _ = woken.send(());
    }))).unwrap();
    wakes.recv_timeout(Duration::from_secs(30)).expect("the window is woken when the agent's output ends");
}
