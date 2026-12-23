use kelvin_engine::geom::V2;

use super::*;

fn crowded() -> kelvin_engine::core::Engine {
    let dir = crate::test_ref::scratch("hud-index");
    let footprints: String = (0..500)
        .map(|f| {
            let pads: String = (0..20).map(|p| format!("(pad \"{}\" smd rect (at {} {}) (size 0.6 0.9) (layers \"F.Cu\") (uuid \"{f:08x}-0000-4000-8000-{:012x}\"))", p + 1, f64::from(p % 10) * 0.8, f64::from(p / 10) * 2.0, p + 1)).collect();
            format!("(footprint \"U\" (layer \"F.Cu\") (uuid \"{f:08x}-1111-4000-8000-000000000000\") (at {} {}) {pads})", 20.0 + f64::from(f % 25) * 9.0, 20.0 + f64::from(f / 25) * 6.0)
        })
        .collect();
    let file = dir.join("t.kicad_pcb");
    std::fs::write(&file, format!("(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (general (thickness 1.6)) (paper \"A4\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user)) (net 0 \"\") {footprints})")).unwrap();
    kelvin_engine::core::Engine::open(&file).unwrap()
}

fn scanned_by_hand(board: &Board, around: Neighbourhood) -> Vec<(usize, (V2, V2), i32)> {
    let (lo, hi) = ((around.cell.0 - 1) * around.size, (around.cell.0 + 2) * around.size);
    let (top, bottom) = ((around.cell.1 - 1) * around.size, (around.cell.1 + 2) * around.size);
    let side = |p: V2| if around.flipped { V2::new(-p.x, p.y) } else { p };
    let mut found = Vec::new();
    for (f, footprint) in board.footprints.iter().enumerate() {
        for pad in &footprint.pads {
            let b = pad_bbox(pad, board.design.max_error);
            let (a, c) = (side(V2::new(b.left(), b.top())), side(V2::new(b.right(), b.bottom())));
            let (from, to) = (V2::new(a.x.min(c.x), a.y.min(c.y)), V2::new(a.x.max(c.x), a.y.max(c.y)));
            if i64::from(from.x) < hi && i64::from(to.x) >= lo && i64::from(from.y) < bottom && i64::from(to.y) >= top {
                found.push((f, (from, to), pad.net));
            }
        }
    }
    found
}

#[test]
#[ignore = "release: 35 s: release run; indexed pads equal hand scan of 10k pads across cells and flips with looked_at bound"]
fn the_indexed_pads_near_the_head_are_those_of_a_scan_of_every_pad() {
    let engine = crowded();
    let board = engine.design().pcb();
    assert_eq!(board.footprints.iter().map(|footprint| footprint.pads.len()).sum::<usize>(), 10_000);
    for (flipped, size) in [(false, 4_000_000), (true, 4_000_000), (false, 70_000_000)] {
        let mut near = NearPads::default();
        let mut found = 0;
        let across = if flipped { -120_000_000 } else { 120_000_000 };
        let middle = (i64::div_euclid(across, size), 80_000_000 / size);
        for dx in -1..=1 {
            for dy in -1..=1 {
                let around = Neighbourhood { board: 1, revision: 1, flipped, size, cell: (middle.0 + dx, middle.1 + dy) };
                near.refresh(board, around);
                assert_eq!(near.pads, scanned_by_hand(board, around), "flipped {flipped}, cell {dx} {dy}");
                found += near.pads.len();
            }
        }
        assert!(found > 0, "flipped {flipped}: the cells hold pads");
        if size == 4_000_000 {
            assert!(near.looked_at < 9 * 1_000, "9 cells looked at {} pads, a scan of each would look at 90000", near.looked_at);
        }
    }
}
