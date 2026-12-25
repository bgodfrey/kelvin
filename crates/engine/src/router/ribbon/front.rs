use crate::geom::V2;

use super::super::pns_node::World;
use super::bank::Exit;
use super::frame::{Frame, Heading};
use super::loom::Loom;
use super::{RibbonPlacer, Way};

const CELLS_AWAY: i64 = 60;

impl RibbonPlacer {
    pub(super) fn slots(&self, world: &World<'_>, loom: &Loom, front: &Frame, (order, gaps): (&[usize], &[i32]), wanted: &[i64], within: impl Fn(usize) -> (i64, i64)) -> Option<Vec<i64>> {
        let pitch = i64::from(loom.grid.pitch());
        let free = |lane: usize, aside: i64| {
            let at = front.point(0, aside);
            loom.leads_to(order[lane], at) && self.is_free(world, order[lane], &[at, at + V2::new(1, 0)])
        };
        let cells = |gap: i32| (front.steps_for(f64::from(gap)) + pitch - 1).div_euclid(pitch) * pitch;
        let nearest = |lane: usize, from: i64, least: i64, most: i64| {
            let (first, last) = within(lane);
            let (least, most) = (least.max(first), most.min(last));
            let from = (from.clamp(first, last) as f64 / pitch as f64).round() as i64 * pitch;
            let away = (0..=CELLS_AWAY).flat_map(|count| [from + count * pitch, from - count * pitch]);
            away.into_iter().find(|aside| (least..=most).contains(aside) && free(lane, *aside))
        };
        let middle = order.len() / 2;
        let mut slots = wanted.to_vec();
        slots[middle] = nearest(middle, wanted[middle], i64::MIN, i64::MAX)?;
        for lane in middle + 1..order.len() {
            let least = slots[lane - 1] + cells(gaps[lane - 1]);
            slots[lane] = nearest(lane, wanted[lane].max(least), least, i64::MAX)?;
        }
        for lane in (0..middle).rev() {
            let most = slots[lane + 1] - cells(gaps[lane]);
            slots[lane] = nearest(lane, wanted[lane].min(most), i64::MIN, most)?;
        }
        Some(slots)
    }

    pub(super) fn split(&self, world: &World<'_>, loom: &Loom, way: &Way) -> Option<Way> {
        let Way { exit, guide, .. } = way;
        let Some(last) = guide.len().checked_sub(2) else {
            let front = Frame { origin: loom.grid.nearest(exit.mouth())?, heading: exit.frame.heading };
            let mouth = exit.frame.aside(front.origin);
            let wanted: Vec<i64> = exit.strands.iter().map(|strand| front.aside(strand[strand.len() - 1])).collect();
            let slots = self.slots(world, loom, &front, (&exit.order, &exit.spacing.gaps), &wanted, |lane| exit.reach(lane, mouth))?;
            let slots: Vec<i64> = slots.into_iter().map(|slot| slot + mouth).collect();
            return Some(Way { exit: exit.level_with(front.origin).reaching(&slots)?, ..way.clone() });
        };
        let heading = Heading::nearest(guide[last], guide[last + 1]);
        let front = Frame { origin: loom.grid.nearest(guide[last + 1])?, heading };
        let wanted: Vec<i64> = (0..exit.order.len()).map(|lane| exit.spacing.lanes.aside(lane, heading)).collect();
        let slots = self.slots(world, loom, &front, (&exit.order, &exit.spacing.gaps), &wanted, |_| (i64::MIN, i64::MAX))?;
        let ends: Vec<V2> = slots.iter().rev().map(|slot| front.point(0, *slot)).collect();
        let landing = Exit::landing(Frame { origin: front.origin, heading: heading.turned(4) }, &exit.order, &ends, &exit.spacing.gaps);
        let mut guide = guide.to_vec();
        guide[last + 1] = landing.mouth();
        (Heading::nearest(guide[last], guide[last + 1]) == heading).then(|| Way { landing: Some(landing), guide, ..way.clone() })
    }
}
