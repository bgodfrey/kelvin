use super::super::job::Job;
use super::host::{Bump, Host, TALLEST};
use super::room::Room;

const GROWTH: f64 = 1.25;
const CORNERS: f64 = 8.0 - 4.0 * std::f64::consts::SQRT_2;

type Choice = Vec<Vec<Bump>>;

fn gain(host: &Host, high: f64) -> f64 {
    2.0 * high - CORNERS * host.cut().min(high / 2.0)
}

fn height(host: &Host, gain: f64) -> f64 {
    let whole = (gain + CORNERS * host.cut()) / 2.0;
    if whole >= 2.0 * host.cut() { whole } else { gain / (2.0 - CORNERS / 2.0) }
}

fn total(hosts: &[Host], choice: &Choice) -> f64 {
    hosts.iter().zip(choice).flat_map(|(host, bumps)| bumps.iter().map(|bump| gain(host, bump.high))).sum()
}

pub(super) fn choose(hosts: &[Host], room: &Room, missing: f64, tallest: Option<f64>, job: &Job) -> Choice {
    let none = vec![Vec::new(); hosts.len()];
    let tallest = tallest.map_or(TALLEST, |widths| widths * hosts.iter().map(Host::width).fold(0.0, f64::max));
    let Some(low) = hosts.iter().map(Host::cut).reduce(f64::max).filter(|_| missing > 0.0) else { return none };
    let heights: Vec<f64> = std::iter::successors(Some(low), |high| Some(high * GROWTH)).take_while(|&high| high <= tallest).collect();
    let mut best = (0.0, none);
    for (index, &high) in heights.iter().enumerate().take_while(|_| !job.cancelled()) {
        for heights in [&[high][..], &heights[..=index]] {
            let choice: Choice = hosts.iter().map(|host| host.bumps(room, heights)).collect();
            let most = total(hosts, &choice);
            if most >= missing {
                return trimmed(hosts, room, choice, missing);
            }
            if most > best.0 {
                best = (most, choice);
            }
        }
    }
    best.1
}

fn trimmed(hosts: &[Host], room: &Room, mut choice: Choice, missing: f64) -> Choice {
    let mut spare = total(hosts, &choice) - missing;
    for (host, bumps) in hosts.iter().zip(&mut choice).rev() {
        while let Some(last) = bumps.pop() {
            let own = gain(host, last.high);
            if own > spare {
                let lower = Bump { high: height(host, own - spare), ..last };
                bumps.push(if host.fits(room, lower) { lower } else { last });
                return choice;
            }
            spare -= own;
        }
    }
    choice
}
