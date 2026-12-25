use std::collections::BTreeSet;

use super::{Connection, DesignIntent, Spec};

pub(super) fn promote(first: &BTreeSet<i32>, spec: &Spec, intent: Option<&DesignIntent>, connections: &[Connection], mut order: Vec<usize>) -> Vec<usize> {
    if first.is_empty() {
        return order;
    }
    let free = |net: i32| spec.net(net).is_none_or(|spec| spec.partner.is_none() && spec.length.is_empty() && spec.skew.is_none());
    order.sort_by_key(|&index| {
        let connection = &connections[index];
        let (tier, distance, net) = intent.map_or((0, 0, 0), |intent| intent.tier(connection));
        (tier, !(first.contains(&connection.net) && free(connection.net)), distance, net)
    });
    order
}

