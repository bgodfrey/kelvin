use std::collections::BTreeSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;

use crate::shell::keymap::Action;
use crate::shell::palette::{Target, disabled, menubar};
use crate::shell::{State, View, layout_tests, open, workspace::split};

const NO_SCHEMATIC: &str = "The project has no schematic.";

const VIEWS: [View; 6] = [View::Board, View::Schematic, View::Symbol, View::Footprint, View::Gerber, View::Board3d];

const MINIMAL_BOARD: &str = r#"(kicad_pcb (version 20241229) (generator "pcbnew") (generator_version "9.0")
  (general (thickness 1.6)) (paper "A4")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
  (setup (pad_to_mask_clearance 0)) (net 0 "")
  (gr_rect (start 100 100) (end 120 110) (stroke (width 0.1) (type default)) (fill no)
    (layer "Edge.Cuts") (uuid "6c1f3f0e-6b0d-4c9a-9d55-1d2f1f2a0001")))
"#;

fn fixtures() -> Vec<(&'static str, PathBuf)> {
    let minimal = crate::test_ref::scratch("board-only-app-minimal");
    std::fs::write(minimal.join("boardonly.kicad_pcb"), MINIMAL_BOARD).unwrap();
    std::fs::write(minimal.join("boardonly.kicad_pro"), r#"{"meta":{"filename":"boardonly.kicad_pro","version":3}}"#).unwrap();
    let real = crate::test_ref::scratch("board-only-app-real");
    std::fs::copy(crate::test_ref::reference("kicad/demos/ecc83/ecc83-pp.kicad_pcb"), real.join("ecc83-pp.kicad_pcb")).unwrap();
    vec![("issue 9 project", minimal.join("boardonly.kicad_pro")), ("ecc83 board alone", real.join("ecc83-pp.kicad_pcb"))]
}

fn describe(panic: &(dyn std::any::Any + Send)) -> String {
    let text = panic.downcast_ref::<&str>().map(|text| (*text).to_owned()).or_else(|| panic.downcast_ref::<String>().cloned()).unwrap_or_else(|| "a panic".to_owned());
    text.lines().next().unwrap_or_default().chars().take(120).collect()
}

fn fresh(file: &std::path::Path) -> rune::Runtime<State> {
    let mut rt = layout_tests::runtime(1440.0, 900.0);
    rt.update(|s: &mut State, _| {
        s.install(open::open(file, s.look(), None).unwrap());
        s.manager.shown = false;
    });
    rt.frame(1.0 / 60.0);
    rt
}

fn attempt(what: &str, found: &mut BTreeSet<String>, step: impl FnOnce()) {
    if let Err(panic) = catch_unwind(AssertUnwindSafe(step)) {
        found.insert(format!("{what}: {}", describe(panic.as_ref())));
    }
}

fn frames(rt: &mut rune::Runtime<State>, count: usize) {
    for _ in 0..count {
        rt.frame(1.0 / 60.0);
    }
}

fn actions_of(s: &State) -> Vec<Action> {
    let mut seen = BTreeSet::new();
    let mut list = Vec::new();
    for bind in &s.keymap.binds {
        if seen.insert(bind.id) {
            list.push(bind.action);
        }
    }
    list
}

#[test]
fn no_view_split_search_or_action_panics_on_a_project_without_a_schematic_issue_9() {
    let mut found = BTreeSet::new();
    let fixtures = fixtures();
    for (name, file) in &fixtures {
        for view in VIEWS {
            let mut rt = fresh(file);
            attempt(&format!("{name}: show {view:?}"), &mut found, || {
                rt.update(move |s: &mut State, _| s.set_view(view));
                frames(&mut rt, 2);
            });
        }
        for view in [View::Board, View::Schematic] {
            let mut rt = fresh(file);
            for query in ["", ">", "/", "@", "#", "!", "u1", "net", "annotate", "erc", "bom", "netlist", "sheet", "symbol", "update"] {
                attempt(&format!("{name}: {view:?} palette search {query:?}"), &mut found, || {
                    rt.update(move |s: &mut State, _| {
                        s.set_view(view);
                        s.ui.palette_open = true;
                        s.ui.query.text = query.to_owned();
                        let _ = crate::shell::palette::hits(s);
                    });
                    frames(&mut rt, 2);
                });
            }
        }
        for partner in [View::Schematic, View::Board3d, View::Board] {
            let mut rt = fresh(file);
            attempt(&format!("{name}: split with {partner:?}"), &mut found, || {
                rt.update(move |s: &mut State, _| split::split_with(s, partner));
                frames(&mut rt, 2);
            });
        }
    }
    let (name, file) = &fixtures[0];
    for view in [View::Board, View::Schematic] {
        let mut rt = fresh(file);
        let mut listed = Vec::new();
        rt.update(move |s: &mut State, _| s.set_view(view));
        frames(&mut rt, 3);
        rt.update(|s: &mut State, _| {
            for action in actions_of(s) {
                if disabled(s, &Target::Command(action)).is_none_or(|reason| reason == NO_SCHEMATIC) {
                    listed.push(action);
                }
            }
            for group in menubar::groups(s, "") {
                for hit in group.hits {
                    if let (Target::Command(action), None) = (&hit.target, hit.disabled) {
                        listed.push(*action);
                    }
                }
            }
        });
        let mut done = BTreeSet::new();
        let mut rt = fresh(file);
        for action in listed {
            if !done.insert(format!("{action:?}")) {
                continue;
            }
            let outcome = catch_unwind(AssertUnwindSafe(|| {
                rt.update(move |s: &mut State, _| {
                    s.set_view(view);
                    crate::shell::dock::run_by_key(s, false, action);
                });
                frames(&mut rt, 2);
            }));
            if let Err(panic) = outcome {
                found.insert(format!("{name}: {view:?}: {action:?}: {}", describe(panic.as_ref())));
                rt = fresh(file);
            }
        }
    }
    assert!(found.is_empty(), "{} panics:\n{}", found.len(), found.into_iter().collect::<Vec<_>>().join("\n"));
}
