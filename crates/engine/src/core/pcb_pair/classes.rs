use std::collections::BTreeMap;

use crate::pcb::layer::PcbLayerId;

use super::super::pcb_route_spec::{Beside, NOWHERE, Spec};

pub(super) struct Classes {
    index: BTreeMap<String, usize>,
    apart: Vec<Vec<i32>>,
}

impl Classes {
    pub(super) fn of(spec: &mut Spec, layers: &[PcbLayerId], couples: &[[i32; 2]]) -> Classes {
        let mut named: BTreeMap<String, Vec<i32>> = BTreeMap::new();
        for [net, _] in couples {
            named.entry(spec.class_name(*net)).or_default().push(*net);
        }
        let mut between = |a: i32, b: i32| layers.iter().map(|&layer| spec.clearance_to(a, layer, NOWHERE, (b, Beside::Track)).max(spec.clearance_to(b, layer, NOWHERE, (a, Beside::Track)))).max().unwrap_or_default();
        let members: Vec<&Vec<i32>> = named.values().collect();
        let apart: Vec<Vec<i32>> = members.iter().map(|one| members.iter().map(|other| between(one[0], other[other.len() - 1])).collect()).collect();
        let first_like = |row: &Vec<i32>| apart.iter().position(|known| known == row).expect("the row is there");
        Classes { index: named.into_keys().zip(apart.iter().map(first_like)).collect(), apart }
    }

    pub(super) fn row(&self, spec: &Spec, net: i32) -> (usize, Vec<i32>) {
        let class = self.index[&spec.class_name(net)];
        (class, self.apart[class].clone())
    }
}
