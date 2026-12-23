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
