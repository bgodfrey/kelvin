use serde_json::{Value, json};

use crate::geom::V2;
use crate::pcb::track::BoardTrack;

use super::pcb_item::BoardItem;
use super::pcb_tests::{FOOTPRINT, board, call, footprint};
use super::*;

fn via_x(engine: &Engine) -> i32 {
    engine
        .design()
        .pcb()
        .tracks
        .iter()
        .find_map(|track| match track {
            BoardTrack::Via(via) => Some(via.pos.x),
            BoardTrack::Track(_) => None,
        })
        .unwrap()
}

#[test]
fn a_move_past_the_board_range_is_refused() {
    const VIA: &str = "eeeeeeee-0000-4000-8000-0000000000a1";
    let via = format!("(via (at 1500 0) (size 0.8) (drill 0.4) (layers \"F.Cu\" \"B.Cu\") (uuid \"{VIA}\"))");
    let mut engine = board("move-past-range", &format!("{}{via}", footprint("")));
    assert_eq!(via_x(&engine), 1_500_000_000);
    for command in ["board_item.move_exact", "item.move", "board_item.duplicate"] {
        let depth = engine.undo_depth();
        let tracks = engine.design().pcb().tracks.len();
        let error = engine.apply_batch(&[call(command, json!({ "ids": [VIA], "dx": 1_000_000_000, "dy": 0 }))]).unwrap_err();
        assert!(matches!(error.error, CommandError::Argument { ref name, .. } if name == "dx"), "{command}: {error:?}");
        assert_eq!(via_x(&engine), 1_500_000_000, "{command}");
        assert_eq!(engine.design().pcb().tracks.len(), tracks, "{command}");
        assert_eq!(engine.undo_depth(), depth, "{command}");
    }
}

#[test]
fn an_array_of_two_billion_places_is_refused_at_once() {
    let scenarios: [Value; 3] = [
        json!({ "ids": [FOOTPRINT], "kind": "circular", "centre": [0, 0], "count": 2_000_000_000 }),
        json!({ "ids": [FOOTPRINT], "kind": "grid", "nx": 40_000, "ny": 40_000 }),
        json!({ "ids": [FOOTPRINT], "kind": "grid", "nx": 10_000, "ny": 1, "dx": 1_000_000_000 }),
    ];
    for (index, args) in scenarios.into_iter().enumerate() {
        let mut engine = board(&format!("array-huge-{index}"), &footprint(""));
        let depth_before = engine.undo_depth();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let started = std::time::Instant::now();
            let refusal = match engine.apply_batch(&[call("board_item.create_array", args)]) {
                Ok(_) => None,
                Err(error) => Some(error.error),
            };
            let sent = tx.send((started.elapsed(), refusal, depth_before, engine.undo_depth(), engine.design().pcb().footprints.len()));
            drop(sent);
        });
        let (elapsed, refusal, depth_before, depth_after, footprints) =
            rx.recv_timeout(std::time::Duration::from_secs(10)).expect("the array call answers within ten seconds");
        assert!(elapsed < std::time::Duration::from_secs(1), "scenario {index}: {elapsed:?}");
        assert!(matches!(refusal, Some(CommandError::Argument { .. })), "scenario {index}: {refusal:?}");
        assert_eq!(depth_after, depth_before, "scenario {index}");
        assert_eq!(footprints, 1, "scenario {index}");
    }
}

#[test]
fn a_typed_batch_beyond_the_range_is_refused() {
    use crate::pcb::layer::F_CU;
    use crate::pcb::track::Track;
    use super::typed_items::{ADD_TYPED, REPLACE_TYPED, Typed};
    fn track(until_x: i32, width: i32, uuid: &str) -> BoardItem {
        BoardItem::Track(BoardTrack::Track(Track {
            start: V2::new(0, 0),
            mid: None,
            end: V2::new(until_x, 0),
            width,
            layer: F_CU,
            has_solder_mask: false,
            local_solder_mask_margin: None,
            net: 0,
            locked: false,
            uuid: crate::kiid::Kiid::parse(uuid).unwrap(),
        }))
    }
    let mut engine = board("typed-range", &footprint(""));
    let depth = engine.undo_depth();
    let refused = engine.apply_typed(
        Transaction { label: "typed".to_string(), author: Author::Human, calls: vec![call(ADD_TYPED, json!({ "index": 0 }))] },
        Typed { items: vec![track(1_073_741_824, 250_000, "eeeeeeee-0000-4000-8000-0000000000a2")], ..Typed::default() },
    );
    assert!(matches!(refused, Err(BatchError { error: CommandError::Argument { .. }, .. })), "{refused:?}");
    assert_eq!(engine.undo_depth(), depth);
    const OLD: &str = "eeeeeeee-0000-4000-8000-0000000000a3";
    let segment = format!("(segment (start 2000 0) (end 2001 0) (width 0.25) (layer \"F.Cu\") (uuid \"{OLD}\"))");
    let mut engine = board("typed-range-old", &format!("{}{segment}", footprint("")));
    engine
        .apply_typed(
            Transaction { label: "typed".to_string(), author: Author::Human, calls: vec![call(REPLACE_TYPED, json!({ "index": 0 }))] },
            Typed { items: vec![track(2_001_000_000, 500_000, OLD)], ..Typed::default() },
        )
        .unwrap();
}

#[test]
fn translate_is_ok_exactly_when_the_box_stays_inside() {
    use super::commit::{Extremes, check_extremes};
    const LIMIT: i64 = 1_073_741_823;
    let refusal = |lo: i64, hi: i64, delta: i64| {
        let moved_lo = lo + delta;
        let moved_hi = hi + delta;
        (moved_lo < -LIMIT && (lo >= -LIMIT || moved_lo < lo)) || (moved_hi > LIMIT && (hi <= LIMIT || moved_hi > hi))
    };
    let edges = [-2_147_483_648i64, -1_073_741_824, -1_073_741_823, -1, 0, 1, 1_073_741_823, 1_073_741_824, 2_147_483_647];
    let deltas = [-2_147_483_648i32, -1_073_741_824, -1, 0, 1, 1_073_741_824, 2_147_483_647];
    for &lo in &edges {
        for &hi in &edges {
            if hi < lo {
                continue;
            }
            for &dx in &deltas {
                for &dy in &deltas {
                    let extremes = Extremes { min_x: lo, min_y: lo, max_x: hi, max_y: hi };
                    let want = match (refusal(lo, hi, i64::from(dx)), refusal(lo, hi, i64::from(dy))) {
                        (true, _) => Some("dx"),
                        (false, true) => Some("dy"),
                        (false, false) => None,
                    };
                    let got = match check_extremes(&extremes, V2::new(dx, dy), "dx", "dy") {
                        Ok(()) => None,
                        Err(CommandError::Argument { name, .. }) => Some(name),
                        Err(other) => panic!("{other:?}"),
                    };
                    assert_eq!(got.as_deref(), want, "box [{lo}, {hi}] delta ({dx}, {dy})");
                }
            }
        }
    }
}

