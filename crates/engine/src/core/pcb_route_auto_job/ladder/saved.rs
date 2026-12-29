use super::*;
use crate::core::pcb_route_repair::prepare;

pub(super) fn attempt(run: &chain::Run, source: &Board, current: &Routed) -> Option<Result<(usize, Routed), String>> {
    let chain::Run { plan, base, inputs, args, job, .. } = *run;
    if plan.prepared == 0 || !plan.whole {
        return None;
    }
    let mut options = request(args);
    options["retry"] = json!(false);
    let args = parse(&options).ok()?;
    let (start, mut again) = prepare(source, &plan.file, &args, inputs, plan.intent.clone(), job).ok()?;
    if start.zones.iter().map(|zone| &zone.fills).eq(base.zones.iter().map(|zone| &zone.fills)) {
        return None;
    }
    again.experiment = plan.experiment;
    Some(better(run, &start, &again, current))
}

fn better(run: &chain::Run, start: &Board, again: &Plan, current: &Routed) -> Result<(usize, Routed), String> {
    let chain::Run { plan, base, inputs, job, .. } = *run;
    let (found, _) = route(again, start, inputs, None, job).map_err(|error| error.to_string())?;
    if job.stop() != Stop::Run {
        return Err("the second attempt was stopped".to_string());
    }
    if disturbs(plan, base, &found.changes) {
        return Err("the attempt changes protected copper".to_string());
    }
    let mut kept = base.clone();
    apply_to_board(&mut kept, &current.changes);
    let mut tried = base.clone();
    apply_to_board(&mut tried, &found.changes);
    let gain = judge(plan, base, inputs, kept, tried, job).map_err(|refusal| refusal.words("fresh", "earlier result"))?;
    Ok((gain, found))
}
