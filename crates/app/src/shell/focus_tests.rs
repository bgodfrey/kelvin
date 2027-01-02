use std::collections::HashSet;

use rune::{Key, KeyEvent, Mods};

use super::State;
use super::edit_tail_tests::key_of;
use super::right_drag_tests::board;

pub(super) fn focused(rt: &rune::Runtime<State>) -> Option<String> {
    rt.elements().into_iter().find(|e| e.focused).map(|e| e.path)
}

pub(super) fn frames(rt: &mut rune::Runtime<State>, count: usize) {
    for _ in 0..count {
        rt.frame(1.0 / 60.0);
    }
}

fn press(rt: &mut rune::Runtime<State>, key: Key, shift: bool) {
    rt.key(KeyEvent { key, mods: Mods { shift, ..Mods::default() } });
    frames(rt, 2);
}

fn tab_to(rt: &mut rune::Runtime<State>, needle: &str) -> bool {
    for _ in 0..240 {
        if focused(rt).is_some_and(|path| path.contains(needle)) {
            return true;
        }
        press(rt, Key::Tab, false);
    }
    focused(rt).is_some_and(|path| path.contains(needle))
}

fn await_depth(rt: &mut rune::Runtime<State>, want: usize) -> bool {
    for _ in 0..240 {
        if rt.state.engine.as_ref().is_some_and(|engine| engine.undo_depth() == want) {
            return true;
        }
        rt.frame(1.0 / 60.0);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    false
}

#[test]
fn a_tool_key_reaches_the_canvas_while_a_modeless_dialog_is_open() {
    let (mut rt, _) = board();
    let footprint = rt.state.engine.as_ref().unwrap().design().pcb().footprints[0].uuid;
    rt.state.set_selection(HashSet::from([footprint]));
    rt.update(|s: &mut State, _| crate::dialogs::open(s, &crate::dialogs::pcb::UPDATE_PCB));
    frames(&mut rt, 3);
    assert!(rt.state.palette.form.is_some(), "the modeless dialog is open");
    let canvas = super::layout_tests::rect_of(&rt, &format!("canvas{}", super::BOARD));
    let dialog = super::layout_tests::rect_of(&rt, "palette");
    let (x, y) = (canvas[0] + 24.0, canvas[1] + 24.0);
    assert!(x < dialog[0] || x > dialog[0] + dialog[2] || y < dialog[1] || y > dialog[1] + dialog[3], "the press point {x},{y} is beside the dialog rect {dialog:?}");
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    frames(&mut rt, 3);
    assert!(rt.state.palette.form.is_some(), "a click beside the modeless dialog leaves it open");
    let scale = |rt: &mut rune::Runtime<State>| {
        let mut value = 0.0;
        rt.update(|s: &mut State, _| value = s.canvases[super::BOARD].points_per_nm);
        value
    };
    rt.update(|s, _| {
        s.ui.habits.two_finger_pans = false;
        s.canvases[super::BOARD].set_viewport([f64::from(canvas[2]), f64::from(canvas[3])]);
    });
    let before = scale(&mut rt);
    let pointer = [f64::from(x - canvas[0]), f64::from(y - canvas[1])];
    let fixed = rt.state.canvases[super::BOARD].world_at(pointer);
    let scroll = rune::WheelEvent::new(0.0, 10.0).at(x, y).precise(true);
    rt.wheel_event(scroll.phase(rune::GesturePhase::Began));
    frames(&mut rt, 2);
    assert_ne!(scale(&mut rt), before, "the wheel beside the dialog zooms the canvas");
    let after = rt.state.canvases[super::BOARD].screen_at(fixed);
    let zoomed = scale(&mut rt);
    rt.wheel_event(rune::WheelEvent::new(0.0, 0.0).at(x, y).precise(true).phase(rune::GesturePhase::Ended));
    rt.wheel_event(scroll.phase(rune::GesturePhase::Began));
    frames(&mut rt, 2);
    assert!(scale(&mut rt) > zoomed, "the trackpad keeps coasting before another action");
    assert!(rt.state.palette.form.is_some(), "the wheel beside the dialog leaves it open");
    rt.state.set_selection(HashSet::from([footprint]));
    let rotate = key_of(&rt.state, "pcbnew.InteractiveEdit.rotateCcw");
    rt.key(rotate.clone());
    assert!(await_depth(&mut rt, 1), "the rotate key reaches the canvas tool while the dialog is open");
    assert!(rt.state.palette.form.is_some(), "the dialog is still open after the rotate");
    let stopped = scale(&mut rt);
    rt.wheel_event(scroll);
    frames(&mut rt, 2);
    let coasted = scale(&mut rt);
    assert!((after[0] - pointer[0]).hypot(after[1] - pointer[1]) < 0.5, "wheel anchor {pointer:?} moved to {after:?}");
    assert_eq!(coasted, stopped, "a tool key must stop trackpad momentum");
    rt.key(key_of(&rt.state, "common.Interactive.undo"));
    assert!(await_depth(&mut rt, 0), "the rotation undoes again");
    assert!(tab_to(&mut rt, "arg-"), "Tab reaches a dialog field: {:?}", focused(&rt));
    rt.key(rotate);
    frames(&mut rt, 10);
    assert_eq!(rt.state.engine.as_ref().unwrap().undo_depth(), 0, "with focus in the dialog the key does not rotate");
    assert!(rt.state.palette.form.is_some(), "the dialog is still open");

    let (mut rt, _) = board();
    let id = rt.state.engine.as_ref().unwrap().design().pcb().footprints[0].uuid;
    rt.update(|s, _| {
        s.set_selection(HashSet::from([id]));
        crate::dialogs::open(s, &crate::dialogs::pcb::BOARD_FOOTPRINT_PROPERTIES);
    });
    frames(&mut rt, 3);
    let start = rt.state.palette.form.as_ref().unwrap().saved();
    rt.update(|s, _| {
        s.palette.form.as_mut().unwrap().fill("x", "-");
        s.run(super::Action::Nudge(1, 0, false));
    });
    assert!(await_depth(&mut rt, 1));
    frames(&mut rt, 3);
    let form = rt.state.palette.form.as_ref().unwrap();
    let field = form.fields.iter().find(|f| f.def.name == "x").unwrap();
    let super::palette::form::Input::Text(edit) = &field.input else { panic!() };
    assert_eq!(edit.text, "-", "a board edit must keep an unfinished coordinate");
    let actual = rt.state.engine.as_ref().unwrap().design().pcb().footprints[0].pos.x;
    assert_ne!(start["x"].as_i64(), Some(i64::from(actual)));
    let shown = super::model::field_length(i64::from(actual), form.units);
    assert_eq!(field.now.as_deref(), Some(format!("Now {shown} mm on the board").as_str()));
    rt.update(|s, _| s.run(super::Action::Palette));
    assert!(rt.state.palette.form.as_ref().is_some_and(|form| form.ids == [id.to_string()]), "the command palette must preserve the draft");
    rt.update(|s, _| s.run(super::Action::Delete));
    assert!(await_depth(&mut rt, 2));
    frames(&mut rt, 3);
    assert!(rt.state.palette.form.as_ref().unwrap().gone);
    rt.update(|s, _| s.run(super::Action::Undo));
    assert!(await_depth(&mut rt, 1));
    frames(&mut rt, 3);
    assert!(!rt.state.palette.form.as_ref().unwrap().gone);
}

const DIALOG_SCENES: &[&str] = &[
    "annotate", "footprint-assignment", "update-pcb", "update-schematic-from-pcb", "schematic-setup", "bom-dialog", "plot-schematic", "print-schematic",
    "export-netlist", "update-symbols", "change-symbols", "page-settings-schematic", "assign-netclass", "sim-model-editor", "board-footprint-properties",
    "pad-properties", "track-properties", "via-properties", "zone-properties", "zone-manager", "board-setup", "rule-editor", "teardrops", "cleanup-tracks",
    "edit-tracks-vias", "delete-items", "swap-layers", "change-footprints", "update-footprints", "import-netlist", "reannotate", "board-statistics", "page-settings-board", "plot-board",
    "drill-files", "placement-files", "export-ipc2581", "export-odb", "export-vrml", "produce-pcb", "print-board", "preferences", "symbol-libraries", "footprint-libraries",
    "configure-paths", "edit-advanced-config", "pcm", "confirm-unsaved", "confirm-error", "confirm-is-ok", "confirm-revert", "confirm-text-entry", "image-converter",
    "embedded-files", "palette", "sheet-chooser", "move-exact", "create-array",
];

fn destructive(label: &str) -> bool {
    ["delete", "remove", "discard", "clear", "erase", "revert", "overwrite"].iter().any(|word| label.to_lowercase().contains(word))
}

fn project_copy() -> std::path::PathBuf {
    let source = std::path::Path::new(crate::test_ref::demo("pic_programmer"));
    let directory = crate::test_ref::scratch("focus-test");
    crate::shell::scene_dir::copy_files(source, &directory).unwrap();
    directory
}

fn open_scene(project: &std::path::Path, name: &str) -> Option<rune::Runtime<State>> {
    let (_, scene) = super::SCENES.iter().find(|(scene, _)| *scene == name)?;
    let project = project.join("pic_programmer.kicad_pro");
    let mut rt = super::layout_tests::runtime(1440.0, 900.0);
    rt.update(|s: &mut State, _| {
        s.install(super::open::open(&project, s.look(), None).unwrap());
        s.manager.shown = false;
        scene(s);
    });
    frames(&mut rt, 40);
    Some(rt)
}

fn dialog_root(path: &str) -> String {
    path.split('/').take(2).collect::<Vec<_>>().join("/")
}

#[test]
#[ignore = "release: 228 s: release run"]
fn every_dialog_opens_on_a_field_or_its_main_action_and_escape_closes_it() {
    let mut faults = Vec::new();
    let mut enter_idle = Vec::new();
    let project = project_copy();
    for &name in DIALOG_SCENES {
        let Some(mut rt) = open_scene(&project, name) else {
            faults.push(format!("{name}: no such scene"));
            continue;
        };
        let Some(info) = rt.elements().into_iter().find(|e| e.focused) else {
            faults.push(format!("{name}: nothing has the focus"));
            continue;
        };
        if destructive(info.label.as_deref().unwrap_or_default()) {
            faults.push(format!("{name}: opens with the focus on {:?}", info.label));
        }
        let root = dialog_root(&info.path);
        if info.path.contains("canvas") {
            faults.push(format!("{name}: the canvas has the focus"));
            continue;
        }
        let shown = |rt: &rune::Runtime<State>| rt.elements().into_iter().any(|e| !e.exiting && e.path.starts_with(&root));
        press(&mut rt, Key::Escape, false);
        frames(&mut rt, 20);
        if shown(&rt) {
            faults.push(format!("{name}: Escape leaves {root} open"));
        }
        let Some(mut rt) = open_scene(&project, name) else { continue };
        let before = rt.elements().into_iter().filter(|e| e.path.starts_with(&root)).map(|e| (e.path, e.text)).collect::<Vec<_>>();
        press(&mut rt, Key::Enter, false);
        frames(&mut rt, 20);
        let after = rt.elements().into_iter().filter(|e| !e.exiting && e.path.starts_with(&root)).map(|e| (e.path, e.text)).collect::<Vec<_>>();
        if before == after {
            enter_idle.push(name);
        }
    }
    let _ = std::fs::remove_dir_all(&project);
    assert!(faults.is_empty(), "{faults:#?}");
}

#[test]
fn agent_drafts_keep_images_across_switches_and_save_text_before_quit_without_blocking_typing() {
    let folder = crate::test_ref::scratch("typed-draft");
    let mut rt = super::layout_tests::runtime(1440.0, 900.0);
    rt.update(|s: &mut State, _| {
        s.manager.shown = false;
        super::bots::scenes::saved_chat(s, &folder);
    });
    frames(&mut rt, 10);
    let kept = || super::bots::scenes::draft_on_disk(&folder);
    rt.update(|_, tx| tx.focus("bots-input", false));
    frames(&mut rt, 60);
    for letter in ["h", "e", "l", "l"] {
        rt.key(KeyEvent { key: Key::Text(letter.into()), mods: Mods::default() });
        frames(&mut rt, 1);
        assert_eq!(kept(), "", "no write on the key press");
    }
    for _ in 0..200 {
        if kept() == "hell" { break; }
        frames(&mut rt, 1);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert_eq!(kept(), "hell", "written after a short rest");
    use super::bots::{Here, scenes::switch_draft};
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(16, 8).write_to(&mut png, image::ImageFormat::Png).unwrap();
    let image = rune::ClipboardImage::from_png(png.into_inner()).unwrap();
    rt.paste_content(rune::ClipboardContent::new("").with_image(image));
    for _ in 0..200 {
        frames(&mut rt, 1);
        if !rt.state.bots.pictures.ready.is_empty() { break; }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert_eq!(rt.state.bots.pictures.ready.len(), 1);
    rt.update(|s, tx| {
        let member = s.bots.here.clone();
        let lead = Here::Chat { chat: "now".into(), member: "lead".into() };
        switch_draft(s, lead);
        assert_eq!(s.bots.edit.text, "hell");
        assert_eq!(s.bots.pictures.ready.len(), 1);
        let (send, recv) = std::sync::mpsc::channel();
        s.bots.pictures.pending.push_back(super::agentbar::images::Pending::Loading(recv));
        switch_draft(s, Here::Chat { chat: "a".into(), member: "lead".into() });
        assert!(s.bots.pictures.is_empty());
        assert!(s.bots.edit.text.is_empty());
        send.send(Err("late result")).unwrap();
        switch_draft(s, Here::default());
        assert!(s.bots.pictures.is_empty());
        switch_draft(s, member);
        assert_eq!(s.bots.pictures.ready.len(), 1);
        assert_eq!(s.bots.pictures.pending.len(), 1);
        assert_eq!(s.bots.edit.text, "hell");
        tx.focus("bots-input", false);
    });
    frames(&mut rt, 3);
    let [x, y, w, h] = super::layout_tests::rect_of(&rt, "agent-image-0");
    rt.pointer_move(x + w / 2.0, y + h / 2.0);
    rt.pointer_down(x + w / 2.0, y + h / 2.0);
    rt.pointer_up(x + w / 2.0, y + h / 2.0);
    frames(&mut rt, 3);
    assert!(rt.state.bots.pictures.is_empty());
    assert_eq!(rt.state.bots.edit.text, "hell");
    rt.key(KeyEvent { key: Key::Text("o".into()), mods: Mods::default() });
    frames(&mut rt, 1);
    rt.update(super::leaving::left);
    assert_eq!(kept(), "hello");
}
