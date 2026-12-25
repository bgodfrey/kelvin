use std::collections::HashMap;

use truck_stepio::r#in::ruststep::ast::{EntityInstance, Name, Parameter, Record};

pub(super) fn simple_records(instances: &[EntityInstance]) -> HashMap<u64, &Record> {
    instances
        .iter()
        .filter_map(|instance| match instance {
            EntityInstance::Simple { id, record } => Some((*id, record)),
            EntityInstance::Complex { .. } => None,
        })
        .collect()
}

pub(super) fn arguments(record: &Record) -> &[Parameter] {
    match &record.parameter {
        Parameter::List(items) => items,
        _ => &[],
    }
}

pub(super) fn entity(parameter: &Parameter) -> Option<u64> {
    match parameter {
        Parameter::Ref(Name::Entity(id)) => Some(*id),
        _ => None,
    }
}

pub(super) fn entities(parameter: &Parameter) -> Vec<u64> {
    match parameter {
        Parameter::List(items) => items.iter().filter_map(entity).collect(),
        _ => Vec::new(),
    }
}

pub(super) fn number(parameter: &Parameter) -> Option<f64> {
    match parameter {
        Parameter::Real(value) => Some(*value),
        Parameter::Integer(value) => Some(*value as f64),
        _ => None,
    }
}
