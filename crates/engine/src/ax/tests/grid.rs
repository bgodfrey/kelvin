use super::copied;
use crate::ax::SpatialArgs;
use crate::core::Engine;

#[test]
fn the_grid_of_a_sixty_part_board_stays_under_six_hundred_bytes() {
    let engine = Engine::open(&copied("pic_programmer", "pic_programmer")).unwrap();
    assert!(engine.ax().board().unwrap().footprints.len() >= 60);
    let grid = engine.ax().grid(&SpatialArgs::default()).unwrap();
    let text = grid.text();
    assert!(text.len() < 600, "{} bytes:\n{text}", text.len());
    assert!(grid.rows.iter().any(|row| row.contains('#')) && !grid.open_mm.is_empty(), "{text}");
}
