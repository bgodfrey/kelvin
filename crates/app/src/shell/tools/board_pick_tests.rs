use std::path::Path;

use kelvin_engine::geom::V2;
use kelvin_engine::libeval::units::EdaUnits;
use kelvin_engine::pcb::drc::describe::item_description;
use kelvin_engine::pcb::expr::item::ItemId;
use kelvin_engine::pcb::track::BoardTrack;
use serde_json::json;

use super::super::model::LayerId;
use super::super::{BOARD, State, View};
use super::select::{ACCURACY_PIXELS, Modifiers};
use super::{board, per_point};

use crate::test_ref::pic_project as pic_path;

fn board_state() -> State {
    let path = Path::new(pic_path());
    let mut s = crate::shell::test_support::opened(path);
    s.set_view(View::Board);
    s.doc.active_layer = LayerId::F_CU;
    s
}

fn clicks(s: &State) -> Vec<V2> {
    let board = s.engine.as_ref().unwrap().design().pcb();
    let mut at: Vec<V2> = board
        .tracks
        .iter()
        .step_by(9)
        .map(|track| match track {
            BoardTrack::Track(track) => V2::new((track.start.x + track.end.x) / 2, (track.start.y + track.end.y) / 2),
            BoardTrack::Via(via) => via.pos,
        })
        .collect();
    at.extend(board.footprints.iter().flat_map(|footprint| footprint.pads.iter().step_by(3).map(|pad| pad.pos)));
    at.extend(board.footprints.iter().map(|footprint| V2::new(footprint.pos.x + 400_000, footprint.pos.y + 300_000)));
    at
}

fn engine_pick(s: &State, at: V2, extra: serde_json::Value) -> Vec<String> {
    let layer = if s.doc.active_layer == LayerId::F_CU { "F.Cu" } else { "B.Cu" };
    let canvas = &s.canvases[BOARD];
    let half = [canvas.viewport()[0] * per_point(s) / 2.0, canvas.viewport()[1] * per_point(s) / 2.0];
    let view = [canvas.center[0] - half[0], canvas.center[1] - half[1], canvas.center[0] + half[0], canvas.center[1] + half[1]].map(|v| v as i64);
    let mut args = json!({ "point": [at.x, at.y], "pixel": per_point(s), "layer": layer, "viewport": view });
    args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    let found = s.engine.as_ref().unwrap().query("board.select_point", &args).unwrap();
    found["ids"].as_array().unwrap().iter().map(|id| id.as_str().unwrap().to_string()).collect()
}

fn app_pick(s: &State, at: V2) -> Vec<String> {
    board::point(s, at, ACCURACY_PIXELS * per_point(s), Modifiers::default()).kept.iter().map(|c| c.id.to_string()).collect()
}

fn describe(s: &State, ids: &[String]) -> Vec<String> {
    let board = s.engine.as_ref().unwrap().design().pcb();
    let n = |i: usize| i as u32;
    let mut all: Vec<ItemId> = Vec::new();
    for (f, footprint) in board.footprints.iter().enumerate() {
        all.push(ItemId::Footprint(n(f)));
        all.extend((0..footprint.pads.len()).map(|pad| ItemId::Pad { footprint: n(f), pad: n(pad) }));
        all.extend((0..footprint.fields.len()).map(|field| ItemId::Field { footprint: n(f), field: n(field) }));
        all.extend((0..footprint.drawings.len()).map(|drawing| ItemId::FpDrawing { footprint: n(f), drawing: n(drawing) }));
    }
    all.extend((0..board.drawings.len()).map(|i| ItemId::Drawing(n(i))));
    all.extend((0..board.tracks.len()).map(|i| ItemId::Track(n(i))));
    all.extend((0..board.zones.len()).map(|i| ItemId::Zone(n(i))));
    ids.iter()
        .map(|id| all.iter().find(|item| item.uuid(board).to_string() == *id).map_or(id.clone(), |item| item_description(board, *item, EdaUnits::Mm)))
        .collect()
}

fn differing_clicks(s: &State, extra: serde_json::Value) -> (usize, Vec<(V2, Vec<String>, Vec<String>)>) {
    let at = clicks(s);
    let differing = at
        .iter()
        .filter_map(|&point| {
            let (app, engine) = (app_pick(s, point), engine_pick(s, point, extra.clone()));
            (app != engine).then(|| (point, describe(s, &app), describe(s, &engine)))
        })
        .collect();
    (at.len(), differing)
}

fn assert_same(s: &State, extra: serde_json::Value, what: &str) {
    let (count, differing) = differing_clicks(s, extra);
    assert!(count > 100, "the sample has many clicks: {count}");
    assert!(differing.is_empty(), "{} of {count} clicks differ {what}: {:?}", differing.len(), &differing[..differing.len().min(4)]);
}

#[test]
#[ignore = "release: 32 s: release run; same assert_same comparison over active layer, hidden layer and high-contrast variants; one table test keeps the cases"]
fn the_engine_query_and_the_app_scene_pick_the_same_items_on_the_same_click() {
    let mut s = board_state();
    assert_same(&s, json!({}), "with F.Cu active");
    s.doc.active_layer = LayerId::B_CU;
    assert_same(&s, json!({}), "with B.Cu active");
}

#[test]
fn select_all_takes_every_part_and_track_of_a_board_and_every_pad_in_the_footprint_editor() {
    let mut s = board_state();
    s.run(crate::shell::keymap::Action::SelectAll);
    let board = s.engine.as_ref().unwrap().design().pcb();
    let wanted = board.footprints.iter().map(|footprint| footprint.uuid).chain(board.tracks.iter().map(BoardTrack::uuid));
    assert_eq!(wanted.filter(|id| !s.selected.contains(id)).count(), 0);
    s.show_footprint_editor();
    s.open_library_footprint("Package_SO:SOIC-8_3.9x4.9mm_P1.27mm".into(), true);
    s.run(crate::shell::keymap::Action::SelectAll);
    let pads = &s.footprint_editor.board.as_ref().unwrap().footprints[0].pads;
    assert_eq!(pads.iter().filter(|pad| s.selected.contains(&pad.uuid)).count(), 8);
}
