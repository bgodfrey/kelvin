// Port of KiCad 10.0.8 pcbnew/zone_manager/dialog_zone_manager.cpp (OnAutoAssignClick, applied as OnOk applies it).

use crate::core::ReadScope;
use serde_json::json;

use crate::kiid::Kiid;
use crate::pcb::zone::Zone;
use crate::pcb::zone_utils::auto_assign_zone_priorities;

use super::args::Args;
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{DocId, Item};
use super::pcb_item::BoardItem;
use super::queries::QueryDef;
use super::{CommandError, Engine};

pub(super) const AUTO_ASSIGN_PRIORITIES: CommandDef = CommandDef {
    name: "zone.auto_assign_priorities",
    effects: &[],
    title: "Auto-assign zone priorities",
    description: "Sets the priorities of the board's copper zones as the Auto-Assign button of KiCad's zone manager \
                  does. Of two zones that overlap on a shared copper layer, the one whose net has clearly more pads \
                  and vias inside the overlap (by 20 % or more) wins; otherwise the smaller zone wins, and equal \
                  areas give no order. Rule areas and teardrops keep their priorities. The output says whether a \
                  priority changed.",
    args: &[],
    kicad_actions: &[],
    run: auto_assign_priorities,
};

pub(super) const AUTO_ASSIGNED_PRIORITIES: QueryDef = QueryDef {
    name: "zone.auto_assigned_priorities",
    effects: &[],
    scope: ReadScope::Board,
    title: "Auto-assigned zone priorities",
    description: "Returns the priority of each board zone as the Auto-Assign button of KiCad's zone manager would set it,                   without changing the board: the zone manager shows the result and applies it at OK.",
    args: &[],
    run: auto_assigned_priorities,
};

fn auto_assigned_priorities(engine: &Engine, _args: &Args) -> Result<serde_json::Value, CommandError> {
    let Some((_, board)) = &engine.design().board else {
        return Err(CommandError::Refused("the project has no board".to_string()));
    };
    let mut assigned = crate::pcb::board::Board::clone(board);
    let changed = auto_assign_zone_priorities(&mut assigned);
    let priorities: serde_json::Map<String, serde_json::Value> = assigned.zones.iter().map(|zone| (zone.uuid.to_string(), json!(zone.priority))).collect();
    Ok(json!({ "changed": changed, "priorities": priorities }))
}

fn auto_assign_priorities(commit: &mut Commit, _args: &Args) -> Result<(), CommandError> {
    let Some((_, board)) = &commit.design().board else {
        return Err(CommandError::Refused("the project has no board".to_string()));
    };
    let mut assigned = crate::pcb::board::Board::clone(board);
    let changed = auto_assign_zone_priorities(&mut assigned);
    let changes: Vec<(Kiid, Zone)> = board
        .zones
        .iter()
        .zip(&assigned.zones)
        .filter(|(old, new)| old.priority != new.priority)
        .map(|(_, new)| (new.uuid, crate::pcb::zone::Zone::clone(new)))
        .collect();
    for (id, zone) in changes {
        commit.modify(DocId::Board, id, |slot| *slot = Item::Board(BoardItem::Zone(zone)))?;
    }
    commit.output(json!({ "changed": changed }));
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::Engine;
    use super::super::pcb_tests::{board, call};

    const ZONE_A: &str = "eeeeeeee-0000-4000-8000-0000000000a1";
    const ZONE_B: &str = "eeeeeeee-0000-4000-8000-0000000000b1";
    const F_CU: &str = "(layer \"F.Cu\")";

    fn square(uuid: &str, net: &str, layers: &str, origin: i32, size: i32, priority: u32) -> String {
        let (a, b) = (origin, origin + size);
        format!(
            "(zone (net \"{net}\") {layers} (uuid \"{uuid}\") (hatch edge 0.5) (priority {priority}) \
             (connect_pads (clearance 0.5)) (min_thickness 0.25) (fill (thermal_gap 0.5) (thermal_bridge_width 0.5)) \
             (polygon (pts (xy {a} {a}) (xy {b} {a}) (xy {b} {b}) (xy {a} {b}))))"
        )
    }

    fn via(index: usize, (x, y, net): (i32, i32, &str)) -> String {
        format!(
            "(via (at {x} {y}) (size 0.6) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (net \"{net}\") \
             (uuid \"eeeeeeee-0000-4000-8000-{:012}\"))",
            0x100 + index
        )
    }

    fn nested(name: &str, size_a: i32, nets: (&str, &str), layers: &str, vias: &[(i32, i32, &str)]) -> Engine {
        let mut items = vec![square(ZONE_A, nets.0, layers, 0, size_a, 0), square(ZONE_B, nets.1, layers, 5, 10, 0)];
        items.extend(vias.iter().enumerate().map(|(index, &point)| via(index, point)));
        board(name, &items.join("\n"))
    }

    fn assign(engine: &mut Engine) -> bool {
        let applied = engine.apply_batch(&[call("zone.auto_assign_priorities", json!({}))]).unwrap();
        applied.output[0]["changed"].as_bool().unwrap()
    }

    fn priority(engine: &Engine, uuid: &str) -> u32 {
        engine.design().pcb().zones.iter().find(|zone| zone.uuid.to_string() == uuid).unwrap().priority
    }

    #[test]
    fn the_auto_assigned_priorities_query_returns_the_result_and_changes_nothing() {
        let mut vias: Vec<(i32, i32, &str)> = (0..5).map(|i| (7 + i, 10, "NetA")).collect();
        vias.push((10, 7, "NetB"));
        let engine = nested("auto-priority-query", 20, ("NetA", "NetB"), F_CU, &vias);
        let revision = engine.revision();
        let answer = engine.query("zone.auto_assigned_priorities", &json!({})).unwrap();
        assert_eq!(answer["changed"], true);
        assert!(answer["priorities"][ZONE_A].as_u64() > answer["priorities"][ZONE_B].as_u64());
        assert_eq!((priority(&engine, ZONE_A), priority(&engine, ZONE_B)), (0, 0));
        assert_eq!(engine.revision(), revision);
    }

    #[test]
    fn auto_priority_cases() {
        let cases: [(&str, fn()); 6] = [("auto_priority_non_overlapping", || {
                    let text = format!("{}\n{}", square(ZONE_A, "NetA", F_CU, 0, 10, 5), square(ZONE_B, "NetB", F_CU, 20, 10, 10));
                    let mut engine = board("auto-priority-apart", &text);
                    assert!(!assign(&mut engine));
                    assert_eq!((priority(&engine, ZONE_A), priority(&engine, ZONE_B)), (5, 10));
                                        }),
            ("auto_priority_item_count_wins", || {
                    let mut vias: Vec<(i32, i32, &str)> = (0..5).map(|i| (7 + i, 10, "NetA")).collect();
                    vias.push((10, 7, "NetB"));
                    let mut engine = nested("auto-priority-count", 20, ("NetA", "NetB"), F_CU, &vias);
                    assert!(assign(&mut engine));
                    assert!(priority(&engine, ZONE_A) > priority(&engine, ZONE_B));
                                        }),
            ("auto_priority_similar_counts_smaller_wins", || {
                    let vias = [(8, 8, "NetA"), (12, 8, "NetA"), (8, 12, "NetB"), (12, 12, "NetB")];
                    let mut engine = nested("auto-priority-similar", 30, ("NetA", "NetB"), F_CU, &vias);
                    assign(&mut engine);
                    assert!(priority(&engine, ZONE_B) > priority(&engine, ZONE_A));
                                        }),
            ("auto_priority_multi_layer_aggregate", || {
                    let vias = [(8, 8, "NetA"), (12, 8, "NetA"), (8, 12, "NetB"), (10, 10, "NetB"), (12, 12, "NetB")];
                    let mut engine = nested("auto-priority-layers", 20, ("NetA", "NetB"), "(layers \"F.Cu\" \"B.Cu\")", &vias);
                    assign(&mut engine);
                    assert!(priority(&engine, ZONE_B) > priority(&engine, ZONE_A));
                                        }),
            ("auto_priority_same_net_smaller_wins", || {
                    let vias = [(8, 8, "SharedNet"), (12, 12, "SharedNet")];
                    let mut engine = nested("auto-priority-same-net", 30, ("SharedNet", "SharedNet"), F_CU, &vias);
                    assign(&mut engine);
                    assert!(priority(&engine, ZONE_B) > priority(&engine, ZONE_A));
                                        }),
            ("auto_priority_equal_area_no_change", || {
                    let text = format!("{}\n{}", square(ZONE_A, "NetA", F_CU, 0, 20, 50), square(ZONE_B, "NetB", F_CU, 0, 20, 50));
                    let mut engine = board("auto-priority-equal", &text);
                    assert!(!assign(&mut engine));
                    assert_eq!((priority(&engine, ZONE_A), priority(&engine, ZONE_B)), (50, 50));
                                        }),
        ];
        for (label, case) in cases {
            if let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(case)) {
                panic!("case {label}: {}", payload.downcast_ref::<String>().map_or_else(|| payload.downcast_ref::<&str>().map_or("panic".to_owned(), |m| (*m).to_owned()), Clone::clone));
            }
        }
    }





}
