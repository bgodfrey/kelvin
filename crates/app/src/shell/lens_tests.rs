use std::collections::{BTreeSet, HashSet};
use std::path::Path;

use kelvin_engine::core::Call;
use serde_json::json;

use super::keymap::Action;
use super::lens::{Lens, missing_models};
use super::{BOARD, State, View, open};

fn opened(project: &str) -> State {
    let mut s = State::blank();
    s.install(open::open(Path::new(crate::test_ref::demo(project)), s.look(), None).unwrap());
    s.set_view(View::Board);
    connected(&mut s);
    s
}

fn connected(s: &mut State) {
    let started = std::time::Instant::now();
    while s.connecting.is_some() {
        assert!(started.elapsed().as_secs() < 120, "the connectivity was not built in time");
        s.take_connected();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    s.poll_lens();
}

fn lit_nets(s: &State) -> BTreeSet<String> {
    let board = s.engine.as_ref().unwrap().design().pcb();
    s.lens.lit().map(|set| set.nets.iter().map(|&net| board.nets[net as usize].clone()).collect()).unwrap_or_default()
}

fn dimmed(s: &State) -> bool {
    s.canvases[BOARD].scene.dim_normal
}

#[test]
fn unrouted_nets_are_the_nets_with_two_or_more_pads_once_every_track_and_zone_is_gone() {
    let mut s = opened("pic_programmer/pic_programmer.kicad_pro");
    s.set_lens(Lens::UnroutedNets);
    assert!(lit_nets(&s).is_empty(), "a fully routed board has no unrouted net");
    s.engine_call(Call { command: "board.delete_items".into(), args: json!({ "tracks": true, "zones": true }) });
    connected(&mut s);
    let board = s.engine.as_ref().unwrap().design().pcb();
    let mut pads_on = std::collections::HashMap::<i32, usize>::new();
    for pad in board.footprints.iter().flat_map(|footprint| &footprint.pads).filter(|pad| pad.net > 0) {
        *pads_on.entry(pad.net).or_default() += 1;
    }
    let expected: BTreeSet<String> = pads_on.iter().filter(|(_, count)| **count > 1).map(|(&net, _)| board.nets[net as usize].clone()).collect();
    assert!(expected.len() > 10);
    assert_eq!(lit_nets(&s), expected);
    assert!(dimmed(&s));
}

#[test]
fn missing_models_flags_a_missing_file_and_a_stand_in_but_not_a_found_file_or_bare_copper() {
    let dir = crate::test_ref::scratch("lens-models");
    std::fs::write(dir.join("found.step"), "ISO-10303-21;").unwrap();
    let model = |name: &str| format!(r#"(model "{}/{name}" (offset (xyz 0 0 0)) (scale (xyz 1 1 1)) (rotate (xyz 0 0 0)))"#, dir.to_string_lossy().replace('\\', "/"));
    let pad = |number: &str, x: &str, paste: bool| format!(r#"(pad "{number}" smd roundrect (at {x} 0) (size 0.8 0.95) (layers "F.Cu" "F.Mask"{}))"#, if paste { r#" "F.Paste""# } else { "" });
    let part = |index: usize, library: &str, reference: &str, body: &str| format!(r#"(footprint "{library}" (layer "F.Cu") (uuid "11111111-1111-4111-8111-{index:012}") (at {} 10) (property "Reference" "{reference}" (at 0 -1) (layer "F.SilkS")) {body})"#, index * 5);
    let text = format!(
        "(kicad_pcb (version 20241229) (generator \"pcbnew\") (general (thickness 1.6)) (paper \"A4\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (9 \"F.Adhes\" user) (13 \"F.Paste\" user) (1 \"F.Mask\" user) (5 \"F.SilkS\" user)) {} {} {} {})",
        part(1, "Resistor_SMD:R_0603_1608Metric", "R1", &format!("{} {} {}", pad("1", "-0.8", true), pad("2", "0.8", true), model("found.step"))),
        part(2, "Resistor_SMD:R_0603_1608Metric", "R2", &format!("{} {} {}", pad("1", "-0.8", true), pad("2", "0.8", true), model("gone.step"))),
        part(3, "Resistor_SMD:R_0603_1608Metric", "R3", &format!("{} {}", pad("1", "-0.8", true), pad("2", "0.8", true))),
        part(4, "TestPoint:TestPoint_Pad_D1.0mm", "TP1", &pad("1", "0", false)),
    );
    let board = kelvin_engine::pcb::parse_board(&text).unwrap();
    let found: HashSet<String> = missing_models(&board, &dir, None).iter().map(|id| board.footprints.iter().find(|footprint| footprint.uuid == *id).unwrap().reference().to_owned()).collect();
    assert_eq!(found, HashSet::from(["R2".to_owned(), "R3".to_owned()]));
}

#[test]
fn escape_peels_the_selection_then_the_lens_and_a_lens_never_changes_layers_or_the_saved_board() {
    let mut s = opened("stickhub/StickHub.kicad_pro");
    let appearance = s.appearance.clone();
    let stamp = s.engine.as_ref().unwrap().stamp();
    s.set_lens(Lens::PowerRails);
    let board = s.engine.as_ref().unwrap().design().pcb();
    let selected = board.footprints[0].uuid;
    s.set_selection(HashSet::from([selected]));
    assert!(s.pcb.as_ref().unwrap().highlighted_count() > 0 && dimmed(&s));
    s.run(Action::ClearSelection);
    assert!(s.selected.is_empty() && s.lens_active(), "the first Escape clears the selection");
    s.run(Action::ClearSelection);
    assert!(!s.lens_active() && !dimmed(&s) && s.pcb.as_ref().unwrap().highlighted_count() == 0, "the second Escape restores normal opacity");
    assert_eq!(s.appearance, appearance);
    assert!(s.engine.as_ref().unwrap().stamp() == stamp && s.engine.as_ref().unwrap().modified().is_empty());
}
