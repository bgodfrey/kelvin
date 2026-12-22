use super::{State, board, fill, select_footprints};
use super::super::focus_tests::frames;
use super::super::palette::form;
use super::super::right_drag_tests::board as running_board;
use crate::shell::feedback::Kind;

fn primary(s: &State, risky: bool) -> String {
    use super::super::dialog_shell::Primary;
    match super::super::palette::form_footer::primary_of(s.palette.form.as_ref().expect("a form is open"), false, risky) {
        Primary::Ready { label, .. } => format!("ready {label}"),
        Primary::Risky { label, .. } => format!("risky {label}"),
        Primary::Blocked { label, reason, .. } => format!("blocked {label}: {reason}"),
        Primary::Built(_) => "built".to_owned(),
        Primary::None => "none".to_owned(),
    }
}

#[test]
fn the_primary_button_of_a_form_follows_what_the_dry_run_found() {
    let mut s = board();
    crate::dialogs::open(&mut s, &crate::dialogs::pcb::CLEANUP_GRAPHICS);
    assert_eq!(primary(&s, false), "blocked Update PCB: Nothing would change.");
    form::close(&mut s);
    select_footprints(&mut s, &["U1"]);
    crate::dialogs::open(&mut s, &crate::dialogs::pcb::BOARD_FOOTPRINT_PROPERTIES);
    assert_eq!(primary(&s, false), "ready Save footprint changes", "KiCad's OK closes an unchanged properties dialog, whatever its words");
    assert_eq!(primary(&s, true), "risky Save footprint changes Anyway");
    fill(&mut s, "x", "abc");
    assert_eq!(primary(&s, false), "blocked Save footprint changes: Enter a length such as 2.54, 100mil or 1.5in.");
}

#[test]
fn a_properties_dialog_names_the_footprint_that_it_edits() {
    let mut s = board();
    select_footprints(&mut s, &["C1"]);
    crate::dialogs::open(&mut s, &crate::dialogs::pcb::BOARD_FOOTPRINT_PROPERTIES);
    assert_eq!(s.palette.form.as_ref().expect("a form is open").subject, "C1 \u{b7} 100\u{b5}F \u{b7} F.Cu");
}

fn dialog_node<'a>(node: &'a serde_json::Value, title: &str) -> Option<&'a serde_json::Value> {
    if node["role"] == "dialog" && node["name"] == title {
        return Some(node);
    }
    node["children"].as_array().into_iter().flatten().find_map(|child| dialog_node(child, title))
}

#[test]
fn a_notice_raised_while_a_dialog_is_open_is_shown_inside_the_dialog() {
    let (mut rt, _) = running_board();
    rt.update(|s: &mut State, _| crate::dialogs::open(s, &crate::dialogs::pcb::CLEANUP_GRAPHICS));
    rt.update(|s: &mut State, _| s.say(Kind::Refusal { near: None }, "Python interpreter not changed", "The file is not a program."));
    frames(&mut rt, 10);
    let tree = rt.accessibility_json();
    let dialog = dialog_node(&tree, "Cleanup Graphics").expect("the dialog is in the tree");
    assert!(dialog.to_string().contains("Python interpreter not changed. The file is not a program."));
}

#[test]
fn a_preview_of_a_cleanup_does_not_say_that_nothing_changed() {
    let mut s = board();
    s.engine_call(kelvin_engine::core::Call { command: "board.add_track".into(), args: serde_json::json!({ "layer": "F.Cu", "start": [100_000_000, 90_000_000], "end": [105_000_000, 90_000_000], "width": 250_000 }) });
    crate::dialogs::open(&mut s, &crate::dialogs::pcb::CLEANUP_TRACKS_AND_VIAS);
    (crate::dialogs::pcb::CLEANUP_TRACKS_AND_VIAS.buttons[0].press)(&mut s);
    assert!(s.palette.form.as_ref().is_some_and(|form| !form.messages.is_empty()), "the preview lists changes");
    assert!(s.ui.toasts.iter().all(|toast| toast.detail != super::super::words::NOTHING_CHANGED), "a preview that lists changes does not say that nothing changed");
}

#[test]
fn footprint_associations_closes_by_click_and_enter_without_an_edit() {
    use crate::shell::dialog_shell::Primary;
    use crate::shell::palette::form_footer::primary_of;

    let mut s = board();
    select_footprints(&mut s, &["U1"]);
    let depth = s.engine.as_ref().unwrap().undo_depth();
    for click in [true, false] {
        s.run(super::Action::FootprintAssociations);
        let report = s.palette.form.as_ref().unwrap();
        assert!(!report.effect);
        let Primary::Ready { label, press, .. } = primary_of(report, false, false) else { panic!("Close is disabled") };
        assert_eq!(label, "Close");
        if click {
            press(&mut s);
        } else {
            form::enter(&mut s);
        }
        assert!(s.palette.form.is_none() && !s.ui.palette_open);
        assert_eq!(s.engine.as_ref().unwrap().undo_depth(), depth);
    }
}

#[test]
fn bus_migration_targets_the_other_bus_then_closes_without_a_third_edit() {
    use crate::dialogs::sch::bus_migration;

    let project = bus_migration::sample_project("two", &[("ADR[0..7]", "dddddddd-0000-4000-8000-000000000001"), ("DATA[0..7]", "dddddddd-0000-4000-8000-000000000002")]);
    let sheet = project.with_extension("kicad_sch");
    let second = r#"(bus (pts (xy 25.4 50.8) (xy 76.2 50.8)) (stroke (width 0) (type default)) (uuid "dddddddd-0000-4000-8000-000000000008"))
        (label "CTL[0..3]" (at 30.48 50.8 0) (effects (font (size 1.27 1.27))) (uuid "dddddddd-0000-4000-8000-000000000003"))
        (label "AUX[0..3]" (at 60.96 50.8 0) (effects (font (size 1.27 1.27))) (uuid "dddddddd-0000-4000-8000-000000000004"))"#;
    std::fs::write(&sheet, std::fs::read_to_string(&sheet).unwrap().replace("(embedded_fonts no)", second)).unwrap();
    let mut s = State::blank();
    s.open_for_test(&project);
    bus_migration::open(&mut s);
    let depth = s.engine.as_ref().unwrap().undo_depth();
    let first = super::args(&s);
    form::enter(&mut s);
    let second = super::args(&s);
    assert_eq!(primary(&s, false), "ready Migrate 1 bus");
    assert_ne!(first["text"], second["text"]);
    let mut ids: Vec<_> = [&first, &second].into_iter().flat_map(|call| call["ids"].as_array().unwrap()).map(|id| id.as_str().unwrap().chars().last().unwrap()).collect();
    ids.sort();
    assert_eq!(ids, ['1', '2', '3', '4']);
    form::enter(&mut s);
    assert_eq!(primary(&s, false), "ready Close");
    form::enter(&mut s);
    assert!(s.palette.form.is_none());
    assert_eq!(s.engine.as_ref().unwrap().undo_depth(), depth + 2);
    assert_eq!(s.engine.as_ref().unwrap().query("schematic.bus_migrations", &serde_json::json!({})).unwrap()["migrations"], serde_json::json!([]));
    let _ = std::fs::remove_dir_all(project.parent().unwrap());
}
