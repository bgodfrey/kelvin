use serde::{Deserialize, Serialize};

use super::{Arrival, Group, PER_PS};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Compare {
    #[default]
    Part,
    All,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Met,
    Early,
    Late,
    NoLimit,
    Incomplete,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Judged {
    pub reference: Option<String>,
    pub skew: Option<i64>,
    pub least: Option<i64>,
    pub most: Option<i64>,
    pub margin: Option<i64>,
    pub verdict: Verdict,
    pub why: Option<String>,
}

fn ticks(ps: f64) -> i64 {
    (ps * PER_PS as f64).round() as i64
}

fn reference<'a>(group: &Group, arrivals: &'a [Arrival], of: &Arrival) -> Result<Option<(&'a Arrival, i64)>, String> {
    let peers = || arrivals.iter().filter(|other| group.compare == Compare::All || other.part == of.part);
    if let Some(name) = &group.reference {
        let mut own = peers().filter(|other| &other.driver == name);
        let Some(first) = own.next() else { return Err(format!("{name} does not reach {}", of.part)) };
        if own.next().is_some() {
            return Err(format!("{name} reaches more than one pad of {}. Name the receivers", of.part));
        }
        return first.delay().map(|delay| Some((first, delay))).ok_or_else(|| format!("The reference {} has no complete time", first.receiver));
    }
    if peers().count() < 2 {
        return Ok(None);
    }
    if let Some(open) = peers().find(|other| other.delay().is_none()) {
        return Err(format!("{} has no complete time, so the latest signal is not known", open.receiver));
    }
    Ok(peers().filter_map(|other| Some((other, other.delay()?))).reduce(|held, next| if next.1 > held.1 { next } else { held }))
}

fn tightest(a: Option<i64>, b: Option<i64>, pick: fn(i64, i64) -> i64) -> Option<i64> {
    match (a, b) {
        (Some(a), Some(b)) => Some(pick(a, b)),
        (one, other) => one.or(other),
    }
}

fn judge_one(group: &Group, arrivals: &[Arrival], of: &Arrival) -> Judged {
    let mut judged = Judged { reference: None, skew: None, least: None, most: None, margin: None, verdict: Verdict::Incomplete, why: None };
    let reference = reference(group, arrivals, of);
    let limit = group.max_skew_ps.map(ticks);
    let found = match reference {
        Ok(found) => found,
        Err(why) => {
            judged.why = Some(why);
            None
        }
    };
    let own = found.filter(|(other, _)| !std::ptr::eq(*other, of));
    judged.reference = found.map(|(other, _)| other.receiver.clone());
    judged.least = tightest(group.min_ps.map(ticks), limit.zip(own).map(|(limit, (_, at))| at - limit), i64::max);
    judged.most = tightest(group.max_ps.map(ticks), limit.zip(own).map(|(limit, (_, at))| at + limit), i64::min);
    let Some(delay) = of.delay() else {
        judged.why = None;
        return judged;
    };
    judged.skew = found.map(|(_, at)| delay - at);
    judged.margin = tightest(judged.least.map(|least| delay - least), judged.most.map(|most| most - delay), i64::min);
    if judged.why.is_some() && limit.is_some() {
        judged.margin = None;
        return judged;
    }
    judged.why = None;
    judged.verdict = match (judged.least, judged.most) {
        (Some(least), _) if delay < least => Verdict::Early,
        (_, Some(most)) if delay > most => Verdict::Late,
        (None, None) if limit.is_none() || found.is_none() => {
            judged.why = limit.map(|_| format!("No other signal arrives at {}", of.part));
            Verdict::NoLimit
        }
        _ => Verdict::Met,
    };
    judged
}

pub(super) fn judge(group: &Group, arrivals: &[Arrival]) -> Vec<Judged> {
    arrivals.iter().map(|arrival| judge_one(group, arrivals, arrival)).collect()
}
