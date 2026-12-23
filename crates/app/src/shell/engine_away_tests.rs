use std::collections::HashSet;

use kelvin_engine::core::DocId;

use super::State;
use super::edit_tail_tests::key_of;
use super::right_drag_tests::board;

#[derive(Clone, Copy, Debug)]
enum Input {
    Key(&'static str),
    Click(f32, f32),
}

const INPUTS: [Input; 9] = [
    Input::Key("pcbnew.InteractiveEdit.rotateCcw"),
    Input::Key("pcbnew.InteractiveEdit.flip"),
    Input::Key("pcbnew.EditorControl.toggleLock"),
    Input::Key("common.Interactive.undo"),
    Input::Click(0.0, 0.0),
    Input::Key("common.Interactive.delete"),
    Input::Key("common.Interactive.undo"),
    Input::Key("common.Interactive.undo"),
    Input::Key("common.Interactive.redo"),
];

fn send(rt: &mut rune::Runtime<State>, input: Input, at: (f32, f32)) {
    match input {
        Input::Key(id) => {
            let event = key_of(&rt.state, id);
            rt.key(event);
        }
        Input::Click(dx, dy) => {
            let (x, y) = (at.0 + dx, at.1 + dy);
            rt.pointer_move(x, y);
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
        }
    }
}

fn wait_frame(rt: &mut rune::Runtime<State>) {
    rt.frame(if rt.state.away.is_some() { 1.0e-6 } else { 1.0 / 120.0 });
}

fn settle(rt: &mut rune::Runtime<State>) {
    let mut quiet = 0;
    for _ in 0..20_000 {
        wait_frame(rt);
        if rt.state.away.is_some() {
            quiet = 0;
            std::thread::sleep(std::time::Duration::from_millis(1));
            continue;
        }
        quiet += 1;
        if quiet == 10 {
            rt.state.finish_board_rebuild();
            return;
        }
    }
    panic!("the engine came back");
}

fn editing(rt: &mut rune::Runtime<State>) {
    rt.state.first_frame = true;
    let footprint = rt.state.engine.as_ref().unwrap().design().pcb().footprints.iter().max_by_key(|f| f.pads.len()).unwrap().uuid;
    rt.state.set_selection(HashSet::from([footprint]));
    rt.frame(1.0 / 120.0);
}

fn board_text(rt: &rune::Runtime<State>) -> String {
    rt.state.engine.as_ref().unwrap().design().render(DocId::Board)
}

#[test]
fn away_queue_equivalence_cases() {
    let cases: &[(&str, fn())] = &[
        ("keys_and_clicks_sent_while_the_engine_is_away_wait_and_end_as_inputs_sent_one_at_a_time", || {
    let ((mut burst, at), (mut one, _)) = (board(), board());
    editing(&mut burst);
    editing(&mut one);
    for input in INPUTS {
        send(&mut burst, input, at);
    }
    burst.frame(1.0 / 120.0);
    assert!(burst.state.away.is_some(), "the first key took the engine to its thread");
    settle(&mut burst);
    for input in INPUTS {
        send(&mut one, input, at);
        settle(&mut one);
    }
    assert_eq!(board_text(&burst), board_text(&one), "the board");
    assert_eq!(burst.state.selected, one.state.selected, "the selection");
    assert_eq!(burst.state.doc.components, one.state.doc.components, "the components");
    assert_eq!(burst.state.doc.nets, one.state.doc.nets, "the nets");
    let depth = |rt: &rune::Runtime<State>| rt.state.engine.as_ref().unwrap().undo_depth();
    assert_eq!(depth(&burst), depth(&one), "the undo depth");
    let toasts = |rt: &rune::Runtime<State>| rt.state.ui.toasts.iter().map(|t| (t.title.clone(), t.detail.clone())).collect::<Vec<_>>();
    assert_eq!(toasts(&burst), toasts(&one), "the toasts");
}),
        ("drops_palette_picks_keys_and_clicks_sent_while_the_engine_is_away_end_as_inputs_sent_one_at_a_time", || {
    let ((mut burst, at), (mut one, _)) = (board(), board());
    for rt in [&mut burst, &mut one] {
        editing(rt);
        rt.state.ui.common.input_mouse_left = -1;
    }
    for entry in ENTRIES {
        enter(&mut burst, entry, at);
    }
    let mut away = 0;
    for _ in 0..20_000 {
        wait_frame(&mut burst);
        if burst.state.away.is_some() {
            away += 1;
            std::thread::sleep(std::time::Duration::from_millis(1));
        } else if burst.state.next_step.is_none() && !burst.state.edit_tail_pending() {
            settle(&mut burst);
            break;
        }
    }
    assert!(away > 0, "the drop took the engine to its thread");
    for entry in ENTRIES {
        enter(&mut one, entry, at);
        settle(&mut one);
        settle(&mut one);
    }
    assert_eq!(board_text(&burst), board_text(&one), "the board");
    assert_eq!(burst.state.selected, one.state.selected, "the selection");
    assert_eq!(burst.state.doc.components, one.state.doc.components, "the components");
    let depth = |rt: &rune::Runtime<State>| rt.state.engine.as_ref().unwrap().undo_depth();
    assert_eq!(depth(&burst), depth(&one), "the undo depth");
    let toasts = |rt: &rune::Runtime<State>| rt.state.ui.toasts.iter().map(|t| (t.title.clone(), t.detail.clone())).collect::<Vec<_>>();
    assert!(depth(&one) == 1 && toasts(&one).iter().any(|(title, _)| title.starts_with("Delete")), "the drop and the delete ran: depth {}, {:?}", depth(&one), toasts(&one));
    assert_eq!(toasts(&burst), toasts(&one), "the toasts");
}),
        ("schematic_keys_and_clicks_sent_while_the_engine_is_away_end_as_inputs_sent_one_at_a_time", || {
    let ((mut burst, _), (mut one, _)) = (board(), board());
    let at = sheet_editing(&mut burst);
    sheet_editing(&mut one);
    for input in SHEET_INPUTS {
        enter(&mut burst, input, at);
    }
    burst.frame(1.0 / 120.0);
    assert!(burst.state.away.is_some(), "the rotate key took the engine to its thread on the schematic");
    settle(&mut burst);
    for input in SHEET_INPUTS {
        enter(&mut one, input, at);
        settle(&mut one);
    }
    let text = |rt: &rune::Runtime<State>| rt.state.engine.as_ref().unwrap().design().render(DocId::Screen(0));
    assert_eq!(text(&burst), text(&one), "the schematic");
    assert_eq!(burst.state.selected, one.state.selected, "the selection");
    assert_eq!(burst.state.doc.components, one.state.doc.components, "the components");
    let depth = |rt: &rune::Runtime<State>| rt.state.engine.as_ref().unwrap().undo_depth();
    assert_eq!(depth(&burst), depth(&one), "the undo depth");
    let toasts = |rt: &rune::Runtime<State>| rt.state.ui.toasts.iter().map(|t| (t.title.clone(), t.detail.clone())).collect::<Vec<_>>();
    assert_eq!(toasts(&burst), toasts(&one), "the toasts");
}),
    ];
    for (label, case) in cases {
        if let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(*case)) {
            let message = if let Some(text) = payload.downcast_ref::<String>() {
                text.clone()
            } else if let Some(text) = payload.downcast_ref::<&str>() {
                (*text).to_owned()
            } else {
                String::new()
            };
            panic!("{label}: {message}");
        }
    }
}
#[derive(Clone, Copy, Debug)]
enum Entry {
    Move(f32, f32),
    Key(&'static str),
    Palette(&'static str),
    Click(f32, f32),
    Text(&'static str),
}

const ENTRIES: [Entry; 6] = [
    Entry::Move(40.0, 25.0),
    Entry::Key("pcbnew.InteractiveEdit.rotateCcw"),
    Entry::Palette("undo"),
    Entry::Key("common.Interactive.delete"),
    Entry::Click(-300.0, -200.0),
    Entry::Palette("undo"),
];

fn enter(rt: &mut rune::Runtime<State>, entry: Entry, at: (f32, f32)) {
    match entry {
        Entry::Move(dx, dy) => {
            rt.pointer_move(at.0, at.1);
            rt.frame(1.0 / 120.0);
            let event = key_of(&rt.state, "pcbnew.InteractiveMove.move");
            rt.key(event);
            for step in 1..=6 {
                let f = step as f32 / 6.0;
                rt.pointer_move(at.0 + dx * f, at.1 + dy * f);
                rt.frame(1.0 / 120.0);
            }
            rt.pointer_down(at.0 + dx, at.1 + dy);
            rt.pointer_up(at.0 + dx, at.1 + dy);
        }
        Entry::Key(id) => send(rt, Input::Key(id), at),
        Entry::Click(dx, dy) => send(rt, Input::Click(dx, dy), at),
        Entry::Text(text) => rt.key(rune::KeyEvent { key: rune::Key::Text(text.to_owned()), mods: rune::Mods::default() }),
        Entry::Palette(text) => {
            let open = key_of(&rt.state, "kelvin.Shell.palette");
            rt.key(open);
            for c in text.chars() {
                rt.key(rune::KeyEvent { key: rune::Key::Text(c.to_string()), mods: rune::Mods::default() });
            }
            rt.key(rune::KeyEvent { key: rune::Key::Enter, mods: rune::Mods::default() });
        }
    }
}

const SHEET_INPUTS: [Entry; 7] = [
    Entry::Text("r"),
    Entry::Text("x"),
    Entry::Key("common.Interactive.undo"),
    Entry::Click(0.0, 0.0),
    Entry::Key("common.Interactive.delete"),
    Entry::Key("common.Interactive.undo"),
    Entry::Key("common.Interactive.redo"),
];

fn sheet_editing(rt: &mut rune::Runtime<State>) -> (f32, f32) {
    rt.update(|s: &mut State, _| s.set_view(super::View::Schematic));
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
    }
    rt.state.first_frame = true;
    let symbol = rt.state.doc.components.iter().find_map(|c| c.symbols.first().map(|r| r.id)).unwrap();
    rt.state.set_selection(HashSet::from([symbol]));
    rt.frame(1.0 / 120.0);
    let canvas = super::layout_tests::rect_of(rt, &format!("canvas{}", super::SHEET));
    (canvas[0] + canvas[2] / 2.0, canvas[1] + canvas[3] / 2.0)
}

fn sheet_projects_path() -> [&'static str; 3] {
    [
        crate::test_ref::demo("jetson-agx-thor-baseboard/jetson-agx-thor-baseboard.kicad_pro"),
        crate::test_ref::demo("pic_programmer/pic_programmer.kicad_pro"),
        crate::test_ref::demo("complex_hierarchy/complex_hierarchy.kicad_pro"),
    ]
}

type SheetDrawn = (Vec<u64>, Vec<(kelvin_engine::kiid::Kiid, Vec<kelvin_render::Handle>)>);

fn sheet_drawn(s: &State) -> SheetDrawn {
    let items = s.sheets.as_ref().map_or_else(Vec::new, |sheets| sheets.items.iter().map(|item| (item.uuid, item.handles.clone())).collect());
    (s.canvases[super::SHEET].scene.digest_drawn(), items)
}

#[test]
#[ignore = "release: Thread edits must equal full-rebuild sheet scene across corpus projects"]
fn schematic_edits_on_the_command_thread_leave_the_sheet_scene_of_a_full_rebuild() {
    let mut ran = 0;
    for project in sheet_projects_path() {
        if !std::path::Path::new(project).is_file() {
            continue;
        }
        ran += 1;
        let mut rt = super::layout_tests::runtime(1440.0, 900.0);
        rt.update(|s: &mut State, _| {
            s.install(super::open::open(std::path::Path::new(project), s.look(), None).unwrap());
            s.manager.shown = false;
            s.set_view(super::View::Board);
        });
        for _ in 0..60 {
            rt.frame(1.0 / 60.0);
        }
        let at = sheet_editing(&mut rt);
        let middle = rt.state.sheets.as_ref().and_then(|sheets| sheets.items.get(sheets.items.len() / 2)).map(|item| item.uuid).unwrap();
        rt.state.set_selection(HashSet::from([middle]));
        rt.frame(1.0 / 120.0);
        let mut away = 0;
        for input in SHEET_INPUTS {
            enter(&mut rt, input, at);
            rt.frame(1.0 / 120.0);
            away += usize::from(rt.state.away.is_some());
            settle(&mut rt);
            let edited = sheet_drawn(&rt.state);
            rt.state.rebuild_sheet();
            assert_eq!(edited, sheet_drawn(&rt.state), "{project}: the sheet after {input:?}");
        }
        assert!(away > 0, "{project}: the edits went to the command thread");
    }
    assert!(ran > 0, "a corpus project ran");
}

fn move_call(rt: &rune::Runtime<State>) -> kelvin_engine::core::Call {
    let footprint = rt.state.engine.as_ref().unwrap().design().pcb().footprints.iter().max_by_key(|f| f.pads.len()).unwrap().uuid;
    kelvin_engine::core::Call { command: "item.move".into(), args: serde_json::json!({ "ids": [footprint.to_string()], "dx": 1_000_000, "dy": 0 }) }
}

#[test]
#[cfg(debug_assertions)]
fn a_command_that_panics_is_undone_and_reported_and_the_document_stays() {
    let label = "a_command_that_panics_is_undone_and_reported_and_the_document_stays";
    let (mut rt, _) = board();
    editing(&mut rt);
    let (revision, undo_depth, text) = (rt.state.engine.as_ref().unwrap().revision(), rt.state.engine.as_ref().unwrap().undo_depth(), board_text(&rt));
    rt.state.engine_send(kelvin_engine::core::Call { command: "test.panic".into(), args: serde_json::json!({}) }, super::engine_away::Preview::None, |_| {});
    assert!(rt.state.away.is_some(), "{label}: the call went to the command thread");
    settle(&mut rt);
    let engine = rt.state.engine.as_ref().expect(label);
    assert_eq!(engine.revision(), revision, "{label}");
    assert_eq!(engine.undo_depth(), undo_depth, "{label}");
    assert!(engine.poisoned().is_none(), "{label}");
    assert!(!rt.state.confirm.is_open(), "{label}");
    assert!(rt.state.ui.toasts.iter().any(|toast| toast.title == "Not done" && toast.detail.contains("test.panic") && toast.detail.contains("Nothing changed")), "{label}: {:?}", rt.state.ui.toasts.iter().map(|t| (t.title.clone(), t.detail.clone())).collect::<Vec<_>>());
    rt.state.engine_send(move_call(&rt), super::engine_away::Preview::None, |_| {});
    settle(&mut rt);
    assert_ne!(rt.state.engine.as_ref().unwrap().revision(), revision, "{label}: the next command works");
    assert_ne!(board_text(&rt), text, "{label}");
}

#[test]
#[cfg(debug_assertions)]
fn a_panic_in_history_poisons_the_engine_and_blocks_saves_to_the_original() {
    let label = "a_panic_in_history_poisons_the_engine_and_blocks_saves_to_the_original";
    let (mut rt, _) = board();
    editing(&mut rt);
    rt.state.engine_send(move_call(&rt), super::engine_away::Preview::None, |_| {});
    settle(&mut rt);
    assert_eq!(rt.state.engine.as_ref().unwrap().undo_depth(), 1, "{label}");
    rt.state.engine.as_mut().unwrap().set_panic_in_undo_for_test(true);
    rt.state.defer_refresh = true;
    assert!(rt.state.send_history_away(false), "{label}");
    settle(&mut rt);
    assert!(rt.state.engine.as_ref().unwrap().poisoned().is_some(), "{label}");
    assert!(rt.state.confirm.is_open(), "{label}");
    let shown = super::confirm::shown_texts(&rt.state).unwrap();
    assert_eq!(shown.title, "Kelvin hit an internal error", "{label}");
    assert!(shown.message.contains("may be damaged") && shown.message.contains("files on disk are untouched"), "{label}: {}", shown.message);
    assert!(shown.message.contains("test: undo panics"), "{label}: the dialog names the cause: {}", shown.message);
    assert_eq!(shown.buttons, ["Save a Copy\u{2026}", "Reload from Disk", "Keep Working"], "{label}");
    assert_eq!(shown.default, Some(super::confirm::Reply::Ok), "{label}");
    let refused = rt.state.engine.as_mut().unwrap().save();
    assert!(refused.as_ref().is_err_and(|error| error.to_string().contains("Save a copy under another name")), "{label}: {refused:?}");
    let dir = crate::test_ref::scratch("panic-copy");
    let written = rt.state.engine.as_ref().unwrap().save_board_copy(&dir.join("copy.kicad_pcb"), true).unwrap();
    assert!(kelvin_engine::core::Engine::open(&written[0]).is_ok(), "{label}");
    let waker = rt.state.waker.take();
    super::confirm::answer(&mut rt.state, super::confirm::Reply::Yes);
    rt.state.waker = waker;
    assert!(rt.state.engine.as_ref().is_some_and(|engine| engine.poisoned().is_none()), "{label}: reload from disk restores a healthy engine");
    editing(&mut rt);
    rt.state.engine_send(move_call(&rt), super::engine_away::Preview::None, |_| {});
    settle(&mut rt);
    rt.state.engine.as_mut().unwrap().set_panic_in_undo_for_test(true);
    rt.state.defer_refresh = true;
    assert!(rt.state.send_history_away(false), "{label}");
    settle(&mut rt);
    assert!(rt.state.confirm.is_open(), "{label}: a fresh failure is reported again");
    super::confirm::answer(&mut rt.state, super::confirm::Reply::Cancel);
    rt.state.defer_refresh = true;
    assert!(rt.state.send_history_away(false), "{label}");
    settle(&mut rt);
    assert!(!rt.state.confirm.is_open(), "{label}: the same failure is reported once");
    rt.state.engine.as_mut().unwrap().set_panic_in_undo_for_test(false);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[cfg(debug_assertions)]
fn a_panic_in_scene_preparation_poisons_the_engine_and_the_board_is_shown_again() {
    let label = "a_panic_in_scene_preparation_poisons_the_engine_and_the_board_is_shown_again";
    let (mut rt, _) = board();
    editing(&mut rt);
    let text = board_text(&rt);
    super::engine_away::set_prepare_panic_for_test(true);
    rt.state.engine_send(move_call(&rt), super::engine_away::Preview::None, |_| {});
    settle(&mut rt);
    super::engine_away::set_prepare_panic_for_test(false);
    assert_ne!(board_text(&rt), text, "{label}: the command ran");
    assert!(rt.state.engine.as_ref().unwrap().poisoned().is_some(), "{label}");
    assert!(rt.state.confirm.is_open(), "{label}");
    assert!(rt.state.pcb.is_some(), "{label}: the board is shown again");
}

#[test]
fn a_failed_command_thread_runs_the_command_inline_and_keeps_the_engine() {
    let label = "a_failed_command_thread_runs_the_command_inline_and_keeps_the_engine";
    let (mut rt, _) = board();
    editing(&mut rt);
    let (revision, text) = (rt.state.engine.as_ref().unwrap().revision(), board_text(&rt));
    super::engine_away::set_spawn_failure_for_test(true);
    rt.state.engine_send(move_call(&rt), super::engine_away::Preview::None, |_| {});
    let away = rt.state.away.is_some();
    settle(&mut rt);
    super::engine_away::set_spawn_failure_for_test(false);
    assert!(away, "{label}");
    assert!(rt.state.engine.is_some(), "{label}");
    assert_ne!(rt.state.engine.as_ref().unwrap().revision(), revision, "{label}: the command ran");
    assert_ne!(board_text(&rt), text, "{label}");
    assert_eq!(rt.state.engine.as_ref().unwrap().undo_depth(), 1, "{label}");
    assert!(!rt.state.confirm.is_open(), "{label}");
}
