use super::*;
use crate::core::pcb_route_auto::planes;
use crate::core::pcb_route_repair::prepare;

pub(super) fn with_clock_room(run: &chain::Run, room: ClockRoom) -> Option<(Board, Plan)> {
    let plan = run.plan;
    let shared = plan.whole && plan.clock_room != room && plan.connections.iter().any(|connection| planes::returns(plan, connection.net));
    shared.then(|| {
        let mut again = plan.clone();
        again.clock_room = room;
        (run.base.clone(), again)
    })
}

pub(super) fn from_saved(run: &chain::Run, source: &Board) -> Option<(Board, Plan)> {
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
    Some((start, again))
}

pub(super) fn better(run: &chain::Run, start: &Board, again: &Plan, current: &Routed) -> Result<(usize, Routed), String> {
    let chain::Run { plan, base, inputs, args, job, .. } = *run;
    let from = job.elapsed();
    let (mut found, _) = route(again, start, inputs, None, job).map_err(|error| error.to_string())?;
    if !found.open.retriable.is_empty() && found.output["stopped"].is_null() && let Some((.., second)) = strategies(again, start, inputs, &found, args, job, from).best {
        found = both(again, start, &found, second);
    }
    let run = chain::Run { clock_room: again.clock_room, ..*run };
    let open: BTreeSet<i32> = found.open.retriable.iter().map(|want| want.net).collect();
    for net in open.into_iter().take(chain::MOST_NETS) {
        if job.stop() == Stop::Run && !job.cancelled() && let (Some(turn), _) = run.from(&found.changes, net) {
            found = chain::adopt(plan, base, &found, &turn);
        }
    }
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
