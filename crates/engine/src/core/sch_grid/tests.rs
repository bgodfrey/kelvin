use std::path::PathBuf;

use serde_json::{Value, json};

use super::super::sheet_fixture_tests::open_sheet;
use super::super::Engine;

const WIRE: &str = "cccccccc-0000-4000-8000-000000000001";

fn engine(name: &str) -> Engine {
    let dir = crate::test_ref::scratch(&format!("sch-grid-{name}"));
    let file: PathBuf = dir.join("t.kicad_sch");
    open_sheet(
        &file,
        "cccccccc-0000-4000-8000-0000000000ff",
        "",
        &format!("(wire (pts (xy 0 0) (xy 12.7 0)) (stroke (width 0) (type default)) (uuid \"{WIRE}\"))"),
    )
}

fn snap(engine: &Engine, at: [i64; 2], grid: &str, snap_to_grid: bool) -> Value {
    engine.query("grid.snap", &json!({ "document": "t.kicad_sch", "at": at, "grid": grid, "snap_to_grid": snap_to_grid })).unwrap()
}

#[test]
fn grid_snap_cases() {
    let cases: [(&str, fn()); 5] = [("grid_point_wins_with_grid_snapping", || {
                let engine = engine("grid");
                let snapped = snap(&engine, [100_000, 30_000], "connectable", true);
                assert_eq!(snapped, json!({ "at": [0, 0], "grid": 1_270_000, "snapped_to": "grid", "item": null }));
                let snapped = snap(&engine, [100_000, 30_000], "text", true);
                assert_eq!(snapped["at"], json!([0, 0]));
                assert_eq!(snapped["grid"], json!(254_000));
                        }),
        ("wire_anchor_wins_without_grid_snapping", || {
                let engine = engine("anchor");
                let snapped = snap(&engine, [100_000, 30_000], "wires", false);
                assert_eq!(snapped, json!({ "at": [100_000, 0], "grid": 1_270_000, "snapped_to": "anchor", "item": WIRE }));
                let past_the_end = snap(&engine, [12_730_000, 20_000], "connectable", false);
                assert_eq!(past_the_end["at"], json!([12_700_000, 0]));
                        }),
        ("graphics_and_far_points_keep_the_point", || {
                let engine = engine("none");
                let graphics = snap(&engine, [100_000, 30_000], "graphics", false);
                assert_eq!(graphics, json!({ "at": [100_000, 30_000], "grid": 1_270_000, "snapped_to": "none", "item": null }));
                let far = snap(&engine, [5_000_000, 5_000_000], "connectable", false);
                assert_eq!(far["snapped_to"], json!("none"));
                        }),
        ("the_items_that_move_do_not_attract_the_cursor", || {
                let engine = engine("skip");
                let at = json!([100_000, 30_000]);
                let kept = engine.query("grid.snap", &json!({ "document": "t.kicad_sch", "at": at, "snap_to_grid": false })).unwrap();
                assert_eq!(kept["snapped_to"], json!("anchor"));
                let skipped = engine.query("grid.snap", &json!({ "document": "t.kicad_sch", "at": at, "snap_to_grid": false, "skip": [WIRE] })).unwrap();
                assert_eq!(skipped["snapped_to"], json!("none"));
                assert_eq!(skipped["at"], at);
                        }),
        ("the_sizes_of_the_grids_come_from_the_arguments", || {
                let engine = engine("sizes");
                let at = [700_000, 1_900_000];
                let ask = |extra: Value| {
                    let mut args = json!({ "document": "t.kicad_sch", "at": at, "grid": "graphics", "snap_to_grid": true });
                    args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
                    engine.query("grid.snap", &args).unwrap()
                };
                assert_eq!(ask(json!({}))["at"], json!([1_270_000, 1_270_000]), "the stock current grid is 50 mils");
                let fine = ask(json!({ "grid_current": 254_000 }));
                assert_eq!((fine["at"].clone(), fine["grid"].clone()), (json!([762_000, 1_778_000]), json!(254_000)), "graphics follow the current grid");
                let connectable = engine.query("grid.snap", &json!({ "document": "t.kicad_sch", "at": at, "grid": "connectable", "grid_current": 254_000, "grid_connectable": 2_540_000 })).unwrap();
                assert_eq!(connectable["grid"], json!(2_540_000), "an item grid is its own size and not the current one");
                        }),
    ];
    crate::test_ref::run_cases(&cases);
}




