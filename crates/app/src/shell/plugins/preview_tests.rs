use std::sync::Arc;
use std::time::{Duration, Instant};

use kelvin_engine::core::Call;
use serde_json::json;

use super::super::Panel;
use super::super::tests::opened;
use super::*;
use crate::shell::open;

const SAYS: &str = "for (let i = 0; i < 200000; i++) {} return {facts: [`${kelvin.footprint('R1').x} ${params.grid_mm}`]};";

fn previewing(name: &str, script: &str) -> State {
    let (mut s, plugin) = opened(name, "return 1");
    std::fs::write(plugin.join("preview.js"), script).unwrap();
    let manifest = std::fs::read_to_string(plugin.join("kelvin-plugin.toml")).unwrap();
    std::fs::write(plugin.join("kelvin-plugin.toml"), format!("{}\n[[params]]\nname = \"grid_mm\"\nkind = \"length_mm\"\ndefault = 1.27\nmin = 0.01\nmax = 25.4\n", manifest.replace("entry = \"index.js\"", "entry = \"index.js\"\npreview = \"preview.js\""))).unwrap();
    let registry = kelvin_plugins::Registry::new(Some(plugin.parent().unwrap().parent().unwrap().parent().unwrap()));
    s.native.adopt(super::super::watch::Found::of(&registry, vec!["mover".into()], Vec::new()));
    let mut panel = Panel::of(&s.native, "mover", None);
    panel.fields[0].text = rune::TextEdit::new("R1");
    panel.started = true;
    s.native.panel = Some(panel);
    s
}

fn at(s: &mut State, now: f64) -> bool {
    s.ui.now = now;
    s.step_preview()
}

fn looking(s: &State) -> &Looking {
    &s.native.panel.as_ref().expect("the panel is open").looking
}

fn finish(s: &State) {
    let job = looking(s).job.as_ref().expect("a preview is out");
    let started = Instant::now();
    while !job.run.is_finished() {
        assert!(started.elapsed() < Duration::from_secs(30), "the preview did not end");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn said(s: &State) -> Option<String> {
    looking(s).shown.as_ref().map(|shown| shown.as_ref().expect("a preview").facts.join(" "))
}

fn move_r1(s: &mut State) {
    let call = Call { command: "item.move".into(), args: json!({ "ids": ["22222222-2222-2222-2222-222222222222"], "dx": 1_000_000 }) };
    s.engine.as_mut().unwrap().apply_batch(&[call]).unwrap();
}

fn stopped(job: std::sync::Weak<std::sync::atomic::AtomicBool>) {
    let started = Instant::now();
    while job.upgrade().is_some() {
        assert!(started.elapsed() < Duration::from_millis(2500), "the preview thread outlived its panel");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn the_preview_of_a_project_plugin_waits_for_its_first_run() {
    let mut s = previewing("preview-waits", SAYS);
    s.native.panel.as_mut().unwrap().started = false;
    s.ui.now = 10.0;
    assert!(!at(&mut s, 11.0) && looking(&s).job.is_none());
    s.run_panel_plugin();
    while s.native.running() {
        s.step_plugin();
    }
    s.settle_proposal(false);
    at(&mut s, 12.0);
    at(&mut s, 13.0);
    assert!(looking(&s).job.is_some() || said(&s).is_some());
}

#[test]
fn the_preview_runs_beside_the_frame_and_a_closed_panel_stops_it() {
    let mut s = previewing("preview-loop", "for (;;) {}");
    at(&mut s, 0.0);
    assert!(looking(&s).job.is_none(), "the preview waits for the values to settle");
    at(&mut s, 1.0);
    let job = looking(&s).job.as_ref().expect("the preview is out");
    assert!(looking(&s).shown.is_none() && !job.run.is_finished(), "the frame did not wait for a script that never ends");
    let alive = Arc::downgrade(&job.stop.0);
    assert!(!at(&mut s, 1.1), "no frames are asked for while the first preview is out");
    s.native.panel = None;
    stopped(alive);
}

#[test]
fn another_project_stops_the_preview() {
    let mut s = previewing("preview-leave", "for (;;) {}");
    at(&mut s, 0.0);
    at(&mut s, 1.0);
    let alive = Arc::downgrade(&looking(&s).job.as_ref().expect("the preview is out").stop.0);
    let (_, other) = opened("preview-leave-other", "return 1");
    let board = other.parent().unwrap().parent().unwrap().parent().unwrap().join("t.kicad_pcb");
    s.install(open::open(&board, s.look(), None).unwrap());
    assert!(s.native.panel.is_none());
    stopped(alive);
}

#[test]
fn a_preview_of_older_parameters_or_an_older_design_is_dropped() {
    let mut s = previewing("preview-stale", SAYS);
    at(&mut s, 0.0);
    at(&mut s, 1.0);
    finish(&s);
    s.native.panel.as_mut().unwrap().fields[1].text = rune::TextEdit::new("2.5");
    at(&mut s, 1.1);
    assert!(looking(&s).shown.is_none() && looking(&s).job.is_none(), "the answer for 1.27 is not shown beside 2.5");
    at(&mut s, 2.0);
    finish(&s);
    at(&mut s, 2.0);
    assert_eq!(said(&s).as_deref(), Some("110130000 2.5"));
    move_r1(&mut s);
    at(&mut s, 3.0);
    at(&mut s, 3.5);
    finish(&s);
    move_r1(&mut s);
    at(&mut s, 3.6);
    assert_eq!(said(&s).as_deref(), Some("110130000 2.5"), "the answer for the middle revision is not shown");
    assert!(looking(&s).job.is_none());
    at(&mut s, 5.0);
    finish(&s);
    at(&mut s, 5.0);
    assert_eq!(said(&s).as_deref(), Some("112130000 2.5"));
}

#[test]
fn an_outdated_preview_is_taken_down_when_the_new_one_is_late() {
    let mut s = previewing("preview-late", "for (let i = 0; i < 200000; i++) {} if (kelvin.footprint('R1').x != 110130000) for (;;) {} return {facts: ['first']};");
    at(&mut s, 0.0);
    at(&mut s, 1.0);
    finish(&s);
    at(&mut s, 1.0);
    assert_eq!(said(&s).as_deref(), Some("first"));
    move_r1(&mut s);
    at(&mut s, 2.0);
    assert!(at(&mut s, 3.0), "frames run until the old preview leaves");
    assert_eq!(said(&s).as_deref(), Some("first"), "a quick successor replaces it without a blank frame");
    assert!(at(&mut s, 3.0 + GRACE));
    assert!(said(&s).is_none());
    assert!(!at(&mut s, 4.0), "and then no frames are asked for");
}

#[test]
fn unchanged_frames_ask_nothing_again() {
    let mut s = previewing("preview-still", SAYS);
    at(&mut s, 0.0);
    at(&mut s, 1.0);
    finish(&s);
    at(&mut s, 1.0);
    for frame in 0..50 {
        assert!(!at(&mut s, 2.0 + f64::from(frame)));
    }
    assert!(looking(&s).asks == 1 && looking(&s).job.is_none());
}

#[test]
fn a_built_in_preview_on_a_snapshot_says_what_it_says_on_the_engine() {
    let source = crate::test_ref::reference("kicad/demos/pic_programmer");
    let copy = crate::test_ref::scratch("preview-snapshot");
    for entry in std::fs::read_dir(&source).unwrap().flatten().filter(|entry| entry.path().is_file()) {
        std::fs::copy(entry.path(), copy.join(entry.file_name())).unwrap();
    }
    let mut s = State::blank();
    s.install(open::open(&copy.join("pic_programmer.kicad_pro"), s.look(), None).unwrap());
    let mut drawn = 0;
    for (id, name, value) in [("panelizer", "rows", "3"), ("via-stitch", "net", "GND")] {
        let mut panel = Panel::of(&s.native, id, None);
        panel.fields.iter_mut().find(|field| field.param.name == name).expect("the parameter").text = rune::TextEdit::new(value);
        let values = s.plugin_values(&panel);
        let plugin = s.native.plugin(id).cloned().expect("a built-in");
        s.native.panel = Some(panel);
        let on_engine = Runner::new(kelvin_plugins::Caller::User).preview(s.engine.as_mut().unwrap(), &plugin, &values, &[]);
        s.preview_now();
        let on_snapshot = looking(&s).shown.clone().expect("an answer");
        assert_eq!(format!("{on_snapshot:?}"), format!("{on_engine:?}"), "{id}");
        drawn += on_snapshot.map_or(0, |preview| preview.shapes.len());
    }
    assert!(drawn > 0, "at least one built-in draws");
}
