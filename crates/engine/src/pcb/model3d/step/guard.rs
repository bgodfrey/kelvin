use std::collections::{HashMap, HashSet};

use truck_stepio::r#in::ruststep::ast::{EntityInstance, Record};

use super::records::{arguments, entities, entity, number, simple_records};

const SMALLEST_AXIS: f64 = 1e-3;

pub struct Guard {
    dropped: HashSet<u64>,
}

fn degenerate_curve(records: &HashMap<u64, &Record>, curve: u64) -> bool {
    let Some(record) = records.get(&curve) else { return false };
    let axes: Vec<f64> = match record.name.as_str() {
        "HYPERBOLA" | "PARABOLA" => arguments(record).iter().skip(2).filter_map(number).collect(),
        _ => return false,
    };
    axes.iter().any(|axis| axis.abs() < SMALLEST_AXIS)
}

fn edge_is_degenerate(records: &HashMap<u64, &Record>, oriented_edge: u64) -> bool {
    let Some(record) = records.get(&oriented_edge) else { return false };
    let Some(edge) = arguments(record).get(3).and_then(entity).and_then(|id| records.get(&id)) else { return false };
    arguments(edge).get(3).and_then(entity).is_some_and(|curve| degenerate_curve(records, curve))
}

fn face_is_degenerate(records: &HashMap<u64, &Record>, face: &Record) -> bool {
    let Some(bounds) = arguments(face).get(1) else { return false };
    entities(bounds).into_iter().filter_map(|bound| records.get(&bound)).any(|bound| {
        let Some(edge_loop) = arguments(bound).get(1).and_then(entity).and_then(|id| records.get(&id)) else { return false };
        arguments(edge_loop).get(1).is_some_and(|edges| entities(edges).into_iter().any(|edge| edge_is_degenerate(records, edge)))
    })
}

impl Guard {
    pub fn read(instances: &[EntityInstance]) -> Guard {
        let records = simple_records(instances);
        let dropped = records.iter().filter(|(_, record)| record.name == "ADVANCED_FACE" && face_is_degenerate(&records, record)).map(|(id, _)| *id).collect();
        Guard { dropped }
    }

    pub fn drops(&self, face: u64) -> bool {
        self.dropped.contains(&face)
    }
}
