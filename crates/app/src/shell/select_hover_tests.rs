use std::path::Path;

use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::track::BoardTrack;

use super::keymap::Action;
use super::tools::{screen, select};
use super::{State, View, open};

use crate::test_ref::pic_project as pic_path;

fn board() -> State {
    let path = Path::new(pic_path());
    let mut s = State::blank();
    s.install(open::open(path, s.look(), None).unwrap());
    s.set_view(View::Board);
    s
}

#[test]
fn delete_on_the_hovered_track_deletes_it_and_undo_restores_it() {
    let mut s = board();
    let tracks: Vec<(Kiid, V2)> = s
        .engine
        .as_ref()
        .unwrap()
        .design()
        .pcb()
        .tracks
        .iter()
        .filter_map(|track| match track {
            BoardTrack::Track(track) => Some((track.uuid, V2::new((track.start.x + track.end.x) / 2, (track.start.y + track.end.y) / 2))),
            _ => None,
        })
        .collect();
    let mut chosen = None;
    for (id, middle) in &tracks {
        s.set_selection(Default::default());
        let point = screen(&s, *middle);
        s.ui.pointer = Some(point);
        select::select_point(&mut s, point, select::Modifiers::default());
        if s.shown_selection().as_slice() == [*id] {
            chosen = Some(*id);
            break;
        }
    }
    let id = chosen.expect("a track whose midpoint picks the track");
    let present = |s: &State| s.engine.as_ref().unwrap().design().pcb().tracks.iter().any(|track| track.uuid() == id);
    s.set_selection(Default::default());
    assert!(s.shown_selection().is_empty());
    s.run(Action::Delete);
    assert!(!present(&s), "Delete on the hovered track deletes it");
    s.run(Action::Undo);
    assert!(present(&s), "undo restores the track");
}
