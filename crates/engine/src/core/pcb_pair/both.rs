use super::far::Far;
use super::gate::{Gate, arrivals};
use super::grid::Window;
use super::seek::{Field, Route, Seeker, Shunned};
use super::seen::Scratch;

const RUNGS: [usize; 4] = [20_000, 80_000, 320_000, 1_000_000];
const EFFORT: usize = 3_000_000;

pub(super) type Ways = [[Vec<Gate>; 2]; 2];

pub(super) fn ways(from: Vec<Gate>, to: Vec<Gate>) -> Ways {
    let onward = [from.clone(), arrivals(to.clone())];
    [onward, [to, arrivals(from)]]
}

pub(super) struct Both<'a> {
    field: Field<'a>,
    nets: [i32; 2],
    window: Window,
    ways: &'a Ways,
    fars: [Option<Far>; 2],
    rung: usize,
    effort: usize,
}

impl<'a> Both<'a> {
    pub(super) fn new(field: Field<'a>, nets: [i32; 2], window: Window, ways: &'a Ways, share: usize) -> Both<'a> {
        Both { field, nets, window, ways, fars: [None, None], rung: 0, effort: EFFORT / share }
    }

    pub(super) fn find(&mut self, tolls: &[Vec<u64>; 2], avoid: &[Shunned], scratch: &mut Scratch) -> Option<Route> {
        let turned = [tolls[1].clone(), tolls[0].clone()];
        while let Some(&rung) = RUNGS.get(self.rung / 2) {
            let back = self.rung % 2;
            let [from, to] = &self.ways[back];
            let tolls = [tolls, &turned][back];
            let far = self.fars[back].get_or_insert_with(|| Far::to(&self.field, self.window, from, to, tolls));
            if self.field.pace.is_over() {
                return None;
            }
            let given = self.effort.min(rung);
            let mut left = given;
            let found = Seeker::new(self.field, self.nets, (self.window, avoid), scratch).find(from, to, tolls, far, &mut left);
            self.effort -= given - left;
            if let Some(route) = found {
                return Some(if back == 1 { route.turned() } else { route });
            }
            if left > 0 || self.effort == 0 {
                return None;
            }
            self.rung += 1;
        }
        None
    }
}
