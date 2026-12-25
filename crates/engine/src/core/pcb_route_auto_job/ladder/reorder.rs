use super::*;
use crate::pcb::expr::item::find_by_uuid;

const ORDER_BOUND: [&str; 5] = ["plane_split", "starved_thermal", "blocked_channel", "via_too_large", "unknown"];
const FIRST_NAMED: usize = 8;

pub(super) struct Rung {
    pub(super) plan: Plan,
    first: Vec<i32>,
}

pub(super) struct Reordered {
    routed: Routed,
    pub(super) moved: usize,
    first: Vec<i32>,
}

pub(super) fn refused(current: &Routed, base: &Board) -> Vec<i32> {
    let mut waiting: HashMap<_, _> = current.open.retriable.iter().map(|want| (base.net_name(want.net), want.net)).collect();
    let mut nets = Vec::new();
    for row in rows_of(&current.output, "failed") {
        let Some(name) = row["net"].as_str().filter(|name| waiting.contains_key(name)) else { continue };
        let fixed = row["neck"]["blocker_uuid"].as_str().and_then(Kiid::parse).is_some_and(|id| find_by_uuid(base, &id).is_some());
        if !fixed && ORDER_BOUND.contains(&row["kind"].as_str().unwrap_or_default()) && let Some(net) = waiting.remove(name) {
            nets.push(net);
        }
    }
    nets
}

pub(super) fn rungs(plan: &Plan, base: &Board, current: &Routed, initial: &[i32]) -> Vec<(Strategy, Rung)> {
    let nets = refused(current, base);
    if nets.is_empty() {
        return Vec::new();
    }
    let mut found = Vec::new();
    let mut sizes = HashMap::new();
    if nets.len() == 1 && initial.len() > 1 {
        for connection in &plan.connections {
            *sizes.entry(connection.net).or_insert(0usize) += 1;
        }
    }
    for strategy in REFUSED_FIRST {
        let first: Vec<i32> = match strategy.refused {
            Refused::All => nets.clone(),
            Refused::Head if nets.len() > 1 => nets[..1].to_vec(),
            Refused::Head => initial.iter().copied().filter(|&net| net != nets[0])
                .min_by_key(|net| sizes.get(net))
                .into_iter().collect(),
            Refused::No => Vec::new(),
        };
        let set: BTreeSet<i32> = first.iter().copied().collect();
        if set.is_empty() || plan.connections.iter().all(|connection| set.contains(&connection.net)) {
            continue;
        }
        let mut again = plan.clone();
        again.first_nets = set;
        again.second_pass = true;
        again.prepared = 0;
        found.push((strategy, Rung { plan: again, first }));
    }
    if !sizes.is_empty() {
        found.sort_by_key(|(_, rung)| sizes[&rung.first[0]]);
    }
    found
}

pub(super) fn attempt(plan: &Plan, base: &Board, inputs: &RouterInputs, current: &Routed, rung: &Rung, job: &Job) -> Result<(usize, Reordered), String> {
    let (candidate, _) = route(&rung.plan, base, inputs, None, job).map_err(|error| error.to_string())?;
    if job.stop() != Stop::Run {
        return Err("the second attempt was stopped".to_string());
    }
    let count = |routed: &Routed| routed.output["routed"].as_u64().unwrap_or(0);
    if count(&candidate) <= count(current) {
        return Err("the reordered attempt routes no more connections".to_string());
    }
    if disturbs(plan, base, &candidate.changes) {
        return Err("the reordered attempt changes protected copper".to_string());
    }
    let mut kept = base.clone();
    apply_to_board(&mut kept, &current.changes);
    let mut tried = base.clone();
    apply_to_board(&mut tried, &candidate.changes);
    let gain = judge(plan, base, inputs, kept, tried, job).map_err(|refusal| refusal.words("reordered", "earlier result"))?;
    Ok((gain, Reordered { moved: moved(base, &candidate.changes), routed: candidate, first: rung.first.clone() }))
}

pub(super) fn evidence(plan: &Plan, found: &Reordered) -> Value {
    let named: Vec<&str> = found.first.iter().take(FIRST_NAMED).map(|&net| plan.net_names[net as usize].as_str()).collect();
    json!({"first": named, "nets": found.first.len(), "from": "the original board"})
}

pub(super) fn adopt(current: &Routed, found: Reordered) -> Routed {
    let mut out = found.routed;
    out.shoved |= found.moved > 0;
    let carried: Vec<Value> = rows_of(&current.output, "warnings").filter(|row| row["code"] == "zones_filled_before_search").cloned().collect();
    if let Some(warnings) = out.output["warnings"].as_array_mut() {
        warnings.extend(carried);
    }
    out
}
