use super::*;
use rune::{ClipboardContent, ClipboardImage};

fn screenshot() -> ClipboardContent {
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(16, 8).write_to(&mut bytes, image::ImageFormat::Png).unwrap();
    ClipboardContent::new("fallback").with_image(ClipboardImage::from_png(bytes.into_inner()).unwrap())
}

fn sidebar(test: &str) -> rune::Runtime<State> {
    let mut rt = runtime(1440.0, 900.0);
    rt.update(|s: &mut State, _| {
        let path = crate::test_ref::demo_for(test, "pic_programmer/pic_programmer.kicad_pro");
        s.install(open::open(Path::new(path), s.look(), None).unwrap());
        s.manager.shown = false;
        super::super::scenes::chat(s);
    });
    frames(&mut rt, 20);
    rt.update(|_, tx| tx.focus("agent-input", true));
    frames(&mut rt, 2);
    rt
}

fn prepared(rt: &mut rune::Runtime<State>) {
    frames(rt, 2);
    rt.update(|s, _| until(s, "image preparation", |s| s.agent_bar.pictures.pending.is_empty()));
    frames(rt, 3);
}

pub(super) fn paste_and_drop(rt: &mut rune::Runtime<State>) {
    let (send, recv) = std::sync::mpsc::channel();
    rt.update(|s, _| s.agent_bar.pictures.pending.push_back(images::Pending::Loading(recv)));
    rt.paste_content(screenshot());
    rt.paste("still typing");
    frames(rt, 6);
    assert!(on_screen(rt, "agent-image-0"));
    assert!(on_screen(rt, "agent-image-1"));
    assert_eq!(rt.state.agent_bar.pictures.pending.len(), 2);
    click(rt, "agent-send");
    rt.update(|_, tx| tx.focus("agent-input", true));
    frames(rt, 2);
    rt.key(rune::KeyEvent { key: rune::Key::Enter, mods: rune::Mods::default() });
    frames(rt, 2);
    assert_eq!(rt.state.agent_bar.edit.text, "still typing");
    assert!(rt.state.agent_bar.running.is_none());
    click(rt, "agent-image-0");
    assert!(send.send(Err("cancelled")).is_err());
    prepared(rt);
    assert_eq!(rt.state.agent_bar.pictures.ready.len(), 1);
    assert!(rt.state.agent_bar.problem.is_none());
    assert!(!on_screen(rt, "agent-image-1"));
    let (send, recv) = std::sync::mpsc::channel();
    rt.update(|s, _| {
        let original = s.agent_bar.history.active.id;
        s.agent_bar.pictures.pending.push_back(images::Pending::Loading(recv));
        new_conversation(s);
        assert!(s.agent_bar.pictures.is_empty());
        send.send(Err("late result")).unwrap();
        select_chat(s, Some(original));
        assert_eq!(s.agent_bar.edit.text, "still typing");
        assert_eq!(s.agent_bar.pictures.ready.len(), 1);
        assert_eq!(s.agent_bar.pictures.pending.len(), 1);
        poll(s);
        assert_eq!(s.agent_bar.problem.as_deref(), Some("late result"));
        new_conversation(s);
    });
    rt.update(|_, tx| tx.focus("agent-input", true));
    frames(rt, 2);
    rt.paste("question");
    frames(rt, 2);
    rt.paste_content(screenshot());
    prepared(rt);
    assert_eq!(rt.state.agent_bar.edit.text, "question");
    assert!(on_screen(rt, "agent-image-0"));
    let dir = crate::test_ref::scratch("image-drop");
    let file = dir.join("board view.JPG");
    image::DynamicImage::new_rgb8(8, 16).save(&file).unwrap();
    let [x, y, w, h] = rect_of(rt, "agent-chat");
    rt.drop_files(vec![file.clone()], Some((x + w / 2.0, y + h / 2.0)));
    prepared(rt);
    assert!(on_screen(rt, "agent-image-1"));
    rt.paste_content(ClipboardContent::new("").with_files([file.clone()]));
    prepared(rt);
    assert_eq!(rt.state.agent_bar.pictures.ready.len(), 3);
    rt.paste_content(ClipboardContent::new("").with_files([file.clone(), file.clone()]));
    prepared(rt);
    assert_eq!(rt.state.agent_bar.pictures.ready.len(), 3);
    assert!(rt.state.agent_bar.problem.as_deref().unwrap().contains("four"));
    let [x, y, w, h] = rect_of(rt, "agent-image-1");
    rt.pointer_move(x + w / 2.0, y + h / 2.0);
    rt.pointer_down(x + w / 2.0, y + h / 2.0);
    rt.pointer_up(x + w / 2.0, y + h / 2.0);
    frames(rt, 3);
    assert_eq!(rt.state.agent_bar.pictures.ready.len(), 2);
    std::fs::write(&file, "invalid").unwrap();
    rt.paste_content(ClipboardContent::new("").with_files([file]));
    prepared(rt);
    assert_eq!(rt.state.agent_bar.pictures.ready.len(), 2);
    assert!(rt.state.agent_bar.problem.is_some());
    rt.update(|s, _| new_conversation(s));
    assert!(rt.state.agent_bar.pictures.ready.is_empty());
    kelvin_engine::fs_retry::remove_dir_all(&dir).unwrap();
}

pub(super) fn send_and_retry_images() {
    let mut rt = sidebar("image-send");
    let dir = crate::test_ref::scratch("image-agent");
    let script = dir.join("images.py");
    std::fs::write(&script, r#"import json, sys, base64
for line in sys.stdin:
    content = json.loads(line)["message"]["content"]
    if isinstance(content, list):
        source = content[0]["source"]
        assert source["media_type"] == "image/png"
        assert base64.b64decode(source["data"]).startswith(b"\x89PNG")
        answer = "image only" if len(content) == 1 else "image " + content[1]["text"]
    else:
        answer = "plain " + content
    print(json.dumps({"type":"result","subtype":"success","is_error":False,"result":answer,"session_id":"demo"}), flush=True)
"#).unwrap();
    let body = if cfg!(windows) { format!("@python \"{}\"\r\n", script.display()) } else { format!("#!/bin/sh\nexec python3 '{}'\n", script.display()) };
    let agent = program(&dir, "claude", &body);
    rt.update(|s, _| {
        s.agents.listening(crate::shell::attach::listen(0, None, std::sync::Arc::new(|| {})).unwrap());
        s.agent_bar.home = Some(Home::in_folder(&dir, vec![dir.clone()], Some(dir.join("kelvin"))));
        s.agent_bar.agents[0].program = agent;
        s.agent_bar.agents[0].like = Like::Droid;
    });
    rt.paste_content(screenshot());
    prepared(&mut rt);
    let [x, y, w, h] = rect_of(&rt, "agent-send");
    rt.pointer_move(x + w / 2.0, y + h / 2.0);
    rt.pointer_down(x + w / 2.0, y + h / 2.0);
    rt.pointer_up(x + w / 2.0, y + h / 2.0);
    frames(&mut rt, 3);
    assert!(rt.state.agent_bar.problem.as_deref().is_some_and(|why| why.contains("Droid")));
    assert_eq!(rt.state.agent_bar.pictures.ready.len(), 1);
    assert!(rt.state.agent_bar.running.is_none());
    rt.update(|s, _| s.agent_bar.agents[0].like = Like::Claude);
    let mut pid = None;
    for (prompt, image) in [("", true), ("compare", true), ("thanks", false)] {
        if image && !prompt.is_empty() {
            rt.update(|_, tx| tx.focus("agent-input", true));
            frames(&mut rt, 2);
            rt.paste_content(screenshot());
            prepared(&mut rt);
        }
        rt.update(|s, _| {
            ask(s, prompt);
            assert!(s.agent_bar.pictures.ready.is_empty());
            until(s, "the image reply", |s| s.agent_bar.running.is_none());
            let turn = s.agent_bar.history.active.turns.last().unwrap();
            assert_eq!(turn.outcome, Outcome::Answered, "{turn:?}");
            assert!(s.agent_bar.last_images.is_empty());
            let expected = if prompt.is_empty() { "image only".to_owned() } else if image { format!("image {prompt}") } else { format!("plain {prompt}") };
            assert_eq!(turn.reply, expected);
            assert_eq!(turn.image_count, usize::from(image));
            assert_eq!(turn.attachments.len(), usize::from(image));
            assert_eq!(turn.shown(), prompt);
            if image {
                let path = dir.join("store/images").join(format!("{}.png", turn.attachments[0]));
                assert_eq!(image::image_dimensions(path).unwrap(), (16, 8));
            }
            assert!(!serde_json::to_string(&s.agent_bar.history).unwrap().contains("iVBOR"));
            let current = s.agent_bar.warm.as_ref().unwrap().process.id();
            assert_eq!(*pid.get_or_insert(current), current);
        });
    }
    rt.update(|_, tx| tx.focus("agent-input", true));
    frames(&mut rt, 2);
    rt.paste_content(screenshot());
    prepared(&mut rt);
    rt.update(|s, _| {
        ask(s, "retry me");
        stop(s);
        s.agent_bar.last_images.clear();
        s.agent_bar.edit = rune::TextEdit::new("next draft");
        retry(s);
        until(s, "the retried turn", |s| s.agent_bar.running.is_none());
        assert_eq!(last_reply(s), "image retry me");
        assert_eq!(s.agent_bar.edit.text, "next draft");
        assert!(s.agent_bar.pictures.ready.is_empty());
        end_warm(s);
    });
    drop(rt);
    kelvin_engine::fs_retry::remove_dir_all(&dir).unwrap();
}

fn click(rt: &mut rune::Runtime<State>, key: &str) {
    let [x, y, w, h] = rect_of(rt, key);
    rt.pointer_move(x + w / 2.0, y + h / 2.0);
    rt.pointer_down(x + w / 2.0, y + h / 2.0);
    rt.pointer_up(x + w / 2.0, y + h / 2.0);
    frames(rt, 4);
}

pub(super) fn reopen_and_import_images() {
    let mut rt = sidebar("image-history");
    let dir = crate::test_ref::scratch("image-history");
    let source = dir.join("sample.png");
    image::DynamicImage::new_rgb8(240, 90).save(&source).unwrap();
    rt.paste_content(ClipboardContent::new("").with_files([source.clone()]));
    prepared(&mut rt);
    rt.paste_content(screenshot());
    prepared(&mut rt);
    std::fs::remove_file(&source).unwrap();
    rt.update(|s, _| {
        let bar = &mut s.agent_bar;
        bar.home = Some(Home::in_folder(&dir, vec![], None));
        let file = bar.file().unwrap();
        let (ids, problem) = bar.gallery.record(&dir.join("store"), &bar.pictures.ready);
        assert!(problem.is_none());
        assert_eq!(ids.len(), 2);
        let first = &mut bar.history.active.turns[0];
        first.prompt.clear();
        first.reply.clear();
        first.attachments = vec![ids[1].clone()];
        first.image_count = 1;
        let turn = bar.history.active.turns.last_mut().unwrap();
        turn.attachments = ids;
        turn.image_count = 2;
        bar.save();
        let (history, problem) = History::load(&file, bar.project.as_deref().unwrap());
        assert!(problem.is_none());
        bar.history = history;
        let original = std::mem::take(&mut bar.pictures);
        restore_chat(s);
        assert_eq!(images::payload(&s.agent_bar.pictures.ready), images::payload(&original.ready));
        let mut other = runtime(1440.0, 900.0);
        crate::shell::bots::recover_images(&mut other.state, &dir.join("bots"), original, &s.agent_bar.history.active.turns[1].attachments);
    });
    let start = Instant::now();
    loop {
        rt.update(|s, _| { poll(s); });
        frames(&mut rt, 2);
        if rt.elements().iter().any(|e| e.key.as_deref() == Some("chat-image-1-1") && e.focusable) { break; }
        assert!(start.elapsed() < Duration::from_secs(10), "missing restored thumbnails");
        std::thread::sleep(Duration::from_millis(10));
    }
    frames(&mut rt, 12);
    click(&mut rt, "chat-image-1-0");
    assert!(on_screen(&rt, "chat-image-viewer"));
    assert!(rt.elements().iter().any(|e| e.text.as_deref().is_some_and(|t| t.contains("240 × 90"))));
    click(&mut rt, "chat-image-scale");
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("Fit to window")));
    rt.key(rune::KeyEvent { key: rune::Key::Escape, mods: rune::Mods::default() });
    frames(&mut rt, 6);
    assert!(!on_screen(&rt, "chat-image-viewer"));
    click(&mut rt, "chat-image-1-1");
    assert!(rt.elements().iter().any(|e| e.text.as_deref().is_some_and(|t| t.contains("16 × 8"))));
    click(&mut rt, "chat-image-in");
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("Fit to window")));
    click(&mut rt, "chat-image-scale");
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("Actual size")));
    let [x, y, w, h] = rect_of(&rt, "chat-image-viewer");
    assert!(x > 0.0 && y > 0.0 && x + w < 1440.0 && y + h < 900.0);
    click(&mut rt, "chat-image-viewer");
    assert!(on_screen(&rt, "chat-image-viewer"));
    rt.pointer_move(x / 2.0, y + h / 2.0);
    rt.pointer_down(x / 2.0, y + h / 2.0);
    rt.pointer_up(x / 2.0, y + h / 2.0);
    frames(&mut rt, 6);
    assert!(!on_screen(&rt, "chat-image-viewer"));
    click(&mut rt, "chat-image-1-1");
    click(&mut rt, "chat-image-close");
    assert!(!on_screen(&rt, "chat-image-viewer"));
    let bar = &rt.state.agent_bar;
    let crew = crate::shell::bots::scenes::imported_chat(bar.home.as_ref().unwrap());
    let [first, second, reply] = crew.messages() else { panic!("expected two user messages and one reply") };
    let turn = &bar.history.active.turns[1];
    assert_eq!(first.from, kelvin_ax::crew::Party::Person);
    assert!(first.text.is_empty());
    assert_eq!(first.images, bar.history.active.turns[0].attachments);
    assert_eq!(second.text, turn.prompt);
    assert_eq!(second.images, turn.attachments);
    assert_eq!(reply.text, turn.reply);
    assert!(reply.images.is_empty());
    let store = dir.join("store");
    let saved = store.join("images").join(format!("{}.png", turn.attachments[0]));
    std::fs::write(&saved, b"damaged").unwrap();
    assert!(gallery::for_retry(&store, turn).is_none());
    let mut legacy = serde_json::to_value(turn).unwrap();
    legacy.as_object_mut().unwrap().remove("attachments");
    let legacy: Turn = serde_json::from_value(legacy).unwrap();
    assert!(legacy.shown().ends_with("[2 images]"));
    let expected = turn.attachments[1].clone();
    rt.state.agent_bar.pictures = Default::default();
    restore_chat(&mut rt.state);
    rt.state.agent_bar.save();
    let bar = &rt.state.agent_bar;
    let (saved, problem) = History::load(&bar.file().unwrap(), bar.project.as_deref().unwrap());
    assert!(problem.is_none());
    assert_eq!(saved.active.draft_images, [expected]);
    drop(rt);
    kelvin_engine::fs_retry::remove_dir_all(&dir).unwrap();
}
