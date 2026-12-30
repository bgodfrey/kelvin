use kelvin_engine::geom::V2;
use rune::Mods;

use super::super::{board, reference, start_move};
use super::*;

pub fn tracks_stay_scene(s: &mut State) {
    s.set_view(View::Board);
    let found = s.board().and_then(|board| {
        board.footprints.iter().filter(|f| has_tracks(board, &[f.uuid].into_iter().collect())).max_by_key(|f| f.pads.len()).map(|f| (f.uuid, f.pos))
    });
    let Some((footprint, at)) = found else { return };
    let viewport = s.canvases[crate::shell::BOARD].viewport();
    let zoom = if viewport[0] > 0.0 { viewport[0] / 30_000_000.0 } else { 5e-5 };
    s.canvases[crate::shell::BOARD].jump_to(([f64::from(at.x), f64::from(at.y)], zoom));
    s.set_selection([footprint].into_iter().collect());
    s.ui.pointer = Some(screen(s, at));
    s.run(crate::shell::keymap::Action::Move);
    let to = screen(s, at + V2::new(635_000, 0));
    s.ui.pointer = Some(to);
    moved(s, to, Mods::default());
}

pub fn reference_scene(s: &mut State) {
    s.set_view(View::Board);
    let Some(footprint) = s.board().and_then(|b| b.footprints.iter().max_by_key(|f| f.pads.len()).map(|f| (f.uuid, f.pos))) else { return };
    s.set_selection(std::iter::once(footprint.0).collect());
    s.ui.pointer = Some(screen(s, footprint.1));
    reference::start(s, reference::Then::Move);
    let at = screen(s, footprint.1 + V2::new(3_000_000, 2_000_000));
    s.ui.pointer = Some(at);
    reference::moved(s, at, Mods::default());
}

pub fn bench_drag_scene(s: &mut State) {
    s.set_view(View::Board);
    let movable = |b: &kelvin_engine::pcb::board::Board, index: usize| !board::locked(b, kelvin_engine::pcb::expr::item::ItemId::Footprint(index as u32));
    let Some((id, at)) = s.board().and_then(|b| b.footprints.iter().enumerate().filter(|&(index, _)| movable(b, index)).max_by_key(|(_, f)| f.pads.len()).map(|(_, f)| (f.uuid, f.pos))) else { return };
    s.set_selection(std::iter::once(id).collect());
    s.ui.pointer = Some(screen(s, at));
    start_move(s);
}
