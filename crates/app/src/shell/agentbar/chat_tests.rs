use super::*;

#[test]
fn docked_chat_scrolls_the_full_thread_and_keeps_one_draft() {
    fn press(rt: &mut rune::Runtime<State>, key: &str) {
        let [x, y, w, h] = rect_of(rt, key);
        rt.button_down(x + w/2.0, y + h/2.0, rune::PointerButton::Primary);
        rt.button_up(x + w/2.0, y + h/2.0, rune::PointerButton::Primary);
        frames(rt, 20);
    }
    let mut rt = runtime(1300.0, 800.0);
    rt.update(|s: &mut State, _| {
        let path = crate::test_ref::demo_for("docked-chat", "pic_programmer/pic_programmer.kicad_pro");
        s.install(open::open(Path::new(path), s.look(), None).unwrap());
        s.manager.shown = false;
        scenes::history(s);
        let mut sample = s.agent_bar.conversation.turns[0].clone();
        sample.reply = format!("{}\n\n| Part | Value |\n|---|---|\n| U1 | **Chip** |\n\n```rust\nlet a = 1;\n```\n\nEnd of reply", "A paragraph.\n\n".repeat(12));
        sample.steps = vec!["check".into(); 12];
        s.agent_bar.conversation.turns = vec![sample; 6];
    });
    frames(&mut rt, 30);
    let draft = rt.state.agent_bar.edit.text.clone();
    press(&mut rt, "history-chat-open");
    assert!(on_screen(&rt, "agent-chat"));
    assert!(rt.state.agent_bar.edit.focused, "typing goes on in the chat, not on the board");
    assert!(!on_screen(&rt, "agent-bar-row"));
    assert_eq!(rt.elements().iter().filter(|e| !e.exiting && e.key.as_deref() == Some("agent-input")).count(), 1);
    let input = rect_of(&rt, "agent-input");
    let [x,y,w,h] = rect_of(&rt, "chat-thread");
    let top = rect_of(&rt, "chat-turn-0")[1];
    assert!(top < y);
    rt.wheel_event(rune::WheelEvent::new(0.0, 15000.0).at(x+w/2.0, y+h/2.0));
    frames(&mut rt, 60);
    assert!(rect_of(&rt, "chat-turn-0")[1] >= y-1.0, "can reach the oldest request");
    assert_eq!(input, rect_of(&rt, "agent-input"));
    press(&mut rt, "chat-steps-0");
    assert!(on_screen(&rt, "chat-step-0-11"));
    rt.key(rune::KeyEvent { key: rune::Key::Text("t".into()), mods: rune::Mods::default() });
    frames(&mut rt, 5);
    assert!(rt.state.agent_bar.edit.focused);
    assert_eq!(rt.state.agent_bar.edit.text, format!("{draft}t"), "a letter typed after a click in the chat is no board shortcut");
    let draft = format!("{draft}t");
    press(&mut rt, "chat-steps-0");
    assert!(!on_screen(&rt, "chat-step-0-11"));
    press(&mut rt, "chat-latest");
    assert!(rect_of(&rt, "chat-turn-0")[1] < y);
    assert!(rt.elements().iter().any(|e| e.text.as_deref()==Some("End of reply") && e.visible[3]>0.0));
    press(&mut rt, "chat-float");
    assert!(on_screen(&rt, "agent-bar-row"));
    assert!(rt.state.agent_bar.edit.focused);
    assert_eq!(rt.state.agent_bar.edit.text, draft);
    assert_eq!(rt.state.agent_bar.conversation.turns.len(), 6);
}

#[test]
fn chat_and_checks_share_the_right_dock_without_overwriting_its_width() {
    let (mut s, _dir) = with_bar("chat-checks");
    let original = super::super::super::dock::layout_of(&s).checks_w;
    chat::set(&mut s, true);
    chat::resize(&mut s, 615.0);
    assert_eq!(super::super::super::frame::Frame::of(&s, [1500.0, 900.0]).inspector, 615.0);
    assert_eq!(super::super::super::frame::Frame::of(&s, [800.0, 600.0]).inspector, 320.0);
    close(&mut s);
    assert!(!chat::shown(&s) && s.agent_bar.docked);
    toggle(&mut s);
    assert!(chat::shown(&s), "the chat reopens where it was closed");
    super::super::super::dock::open_checks(&mut s, super::super::super::dock::Via::Pointer);
    assert!(!chat::shown(&s));
    assert_eq!(super::super::super::dock::layout_of(&s).checks_w, original);
}

#[test]
fn a_docked_chat_is_there_with_its_width_after_a_restart() {
    let (mut s, dir) = with_bar("chat-restart");
    chat::set(&mut s, true);
    chat::resize(&mut s, 520.0);
    crate::update_notice::remember_in(&dir, "docks", "chat", chat::to_value(&s));
    let (mut next, _dir) = with_bar("chat-restarted");
    next.agent_bar.open = false;
    super::super::super::dock::load(&mut next, &dir);
    assert!(chat::shown(&next));
    assert_eq!(super::super::super::frame::Frame::of(&next, [1500.0, 900.0]).inspector, 520.0);
}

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

#[test]
fn another_project_or_layout_keeps_the_docked_chat_where_it_was() {
    let (mut s, _dir) = with_bar("chat-follows");
    chat::set(&mut s, true);
    chat::resize(&mut s, 520.0);
    s.switch_project(None);
    assert!(s.agent_bar.docked && s.agent_bar.open, "the chat stays open beside the next project");
    assert_eq!(chat::to_value(&s)["width"], 520.0);
}
