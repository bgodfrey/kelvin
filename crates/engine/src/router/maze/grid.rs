use std::collections::BTreeSet;

use crate::geom::box2::Box2I;
use crate::geom::seg::Seg;
use crate::geom::V2;

use super::super::pns_item::{ItemRef, NetHandle, ANY_T};
use super::super::pns_line::Line;
use super::super::pns_node::{CollisionSearchOptions, NodeId, World};
use super::super::pns_segment::Segment;

const MOST_CELLS: i64 = 4_000_000;

pub(in crate::router) const FREE: u8 = 0;
pub(in crate::router) const TAKEN: u8 = 1;

#[derive(Clone)]
pub(in crate::router) struct Grid {
    origin: V2,
    pitch: i32,
    pub(super) wide: i32,
    pub(super) high: i32,
}

impl Grid {
    pub(in crate::router) fn over(area: Box2I, pitch: i32, through: V2) -> Option<Grid> {
        let reach = |from: i32, to: i32| (i64::from(to) - i64::from(from)) / i64::from(pitch) + 1;
        let (left, above) = (reach(area.left(), through.x), reach(area.top(), through.y));
        let (wide, high) = (left + reach(through.x, area.right()) + 1, above + reach(through.y, area.bottom()) + 1);
        let origin = through - V2::new((left * i64::from(pitch)) as i32, (above * i64::from(pitch)) as i32);
        (wide * high <= MOST_CELLS).then_some(Grid { origin, pitch, wide: wide as i32, high: high as i32 })
    }

    pub(in crate::router) fn area(&self) -> Box2I {
        Box2I::from_size(self.origin, V2::new(self.wide * self.pitch, self.high * self.pitch))
    }

    pub(in crate::router) fn nearest(&self, at: V2) -> Option<V2> {
        self.cell(at).map(|cell| self.point(cell))
    }

    pub(in crate::router) fn pitch(&self) -> i32 {
        self.pitch
    }

    pub(in crate::router) fn across(&self) -> i64 {
        i64::from(self.wide.max(self.high)) * i64::from(self.pitch) * 2
    }

    pub(in crate::router) fn cells(&self) -> usize {
        self.wide as usize * self.high as usize
    }

    pub(in crate::router) fn cell(&self, at: V2) -> Option<usize> {
        let near = |v: i32, origin: i32| (f64::from(v) - f64::from(origin)) / f64::from(self.pitch);
        let (x, y) = (near(at.x, self.origin.x).round() as i32, near(at.y, self.origin.y).round() as i32);
        ((0..self.wide).contains(&x) && (0..self.high).contains(&y)).then(|| y as usize * self.wide as usize + x as usize)
    }

    pub(in crate::router) fn nearest_where(&self, to: V2, wanted: impl Fn(usize) -> bool) -> Option<V2> {
        let (x, y) = self.split(self.cell(to)?);
        let mut best: Option<(i32, usize)> = None;
        for away in 0..self.high {
            if best.is_some_and(|(nearest, _)| away * away >= nearest) {
                break;
            }
            for row in [y - away, y + away] {
                if !(0..self.high).contains(&row) {
                    continue;
                }
                let first = row as usize * self.wide as usize;
                let most = best.map_or(self.wide, |(nearest, _)| f64::from(nearest - away * away).sqrt() as i32);
                for aside in 0..=most {
                    let sides = [x - aside, x + aside].into_iter().filter(|x| (0..self.wide).contains(x));
                    let found = sides.map(|x| first + x as usize).find(|cell| wanted(*cell));
                    if let Some(cell) = found {
                        let nearest = away * away + aside * aside;
                        if best.is_none_or(|(before, _)| nearest < before) {
                            best = Some((nearest, cell));
                        }
                        break;
                    }
                }
            }
        }
        best.map(|(_, cell)| self.point(cell))
    }

    pub(in crate::router) fn at(&self, cell: usize) -> V2 {
        self.point(cell)
    }

    pub(super) fn split(&self, cell: usize) -> (i32, i32) {
        ((cell % self.wide as usize) as i32, (cell / self.wide as usize) as i32)
    }

    pub(super) fn point(&self, cell: usize) -> V2 {
        let (x, y) = self.split(cell);
        self.origin + V2::new(x * self.pitch, y * self.pitch)
    }

    pub(in crate::router) fn cover(&self, sheet: &mut [u8], outline: &[V2], value: u8) {
        self.inside(outline, |cells| {
            for cell in &mut sheet[cells] {
                *cell = if *cell == FREE || *cell == value { value } else { TAKEN };
            }
        });
    }

    pub(in crate::router) fn inside(&self, outline: &[V2], mut row_of_cells: impl FnMut(std::ops::RangeInclusive<usize>)) {
        let Some((top, bottom)) = outline.iter().map(|p| p.y).min().zip(outline.iter().map(|p| p.y).max()) else { return };
        let row = |y: i32| (f64::from(y) - f64::from(self.origin.y)) / f64::from(self.pitch);
        let mut crossings: Vec<f64> = Vec::new();
        for y in (row(top).ceil().max(0.0) as i32)..=(row(bottom).floor().min(f64::from(self.high - 1)) as i32) {
            let at = f64::from(self.origin.y) + f64::from(y) * f64::from(self.pitch);
            crossings.clear();
            for index in 0..outline.len() {
                let (a, b) = (outline[index], outline[(index + 1) % outline.len()]);
                if (f64::from(a.y) <= at) != (f64::from(b.y) <= at) {
                    crossings.push(f64::from(a.x) + (at - f64::from(a.y)) * (f64::from(b.x) - f64::from(a.x)) / (f64::from(b.y) - f64::from(a.y)));
                }
            }
            crossings.sort_by(f64::total_cmp);
            let column = |x: f64| (x - f64::from(self.origin.x)) / f64::from(self.pitch);
            for pair in crossings.chunks_exact(2) {
                let (from, to) = (column(pair[0]).ceil().max(0.0) as usize, column(pair[1]).floor().min(f64::from(self.wide - 1)));
                if to < from as f64 {
                    continue;
                }
                let start = y as usize * self.wide as usize;
                row_of_cells(start + from..=start + to as usize);
            }
        }
    }

    pub(in crate::router) fn rooms(&self, sheet: &[u8], owners: usize, owner: impl Fn(usize) -> u8) -> (Vec<u16>, Vec<Vec<u16>>) {
        const UNNAMED: u16 = u16::MAX;
        let mut rooms = vec![UNNAMED; sheet.len()];
        let (wide, count) = (self.wide as usize, sheet.len());
        let beside = |cell: usize| [(cell % wide > 0).then(|| cell - 1), (cell % wide + 1 < wide).then_some(cell + 1), cell.checked_sub(wide), Some(cell + wide).filter(|next| *next < count)].into_iter().flatten();
        let mut names = 0;
        let mut waiting = Vec::new();
        for first in 0..count {
            if sheet[first] != FREE || rooms[first] != UNNAMED {
                continue;
            }
            waiting.push(first);
            rooms[first] = names;
            while let Some(cell) = waiting.pop() {
                for next in beside(cell) {
                    if sheet[next] == FREE && rooms[next] == UNNAMED {
                        rooms[next] = names;
                        waiting.push(next);
                    }
                }
            }
            names = (names + 1).min(UNNAMED - 1);
        }
        let mut doors = vec![Vec::new(); owners];
        for cell in (0..count).filter(|cell| sheet[*cell] > TAKEN) {
            let doors = &mut doors[usize::from(sheet[cell] - owner(0))];
            for room in beside(cell).map(|next| rooms[next]).filter(|room| *room != UNNAMED) {
                if !doors.contains(&room) {
                    doors.push(room);
                }
            }
        }
        (rooms, doors)
    }

    pub(in crate::router) fn sheet(&self, world: &World<'_>, node: NodeId, probe: &Line, owner: impl Fn(NetHandle) -> u8) -> Vec<u8> {
        let mut sheet = vec![FREE; self.cells()];
        self.each_hull(world, node, probe, |obstacle, hull| self.cover(&mut sheet, hull, owner(obstacle.net())));
        sheet
    }

    pub(in crate::router) fn each_hull(&self, world: &World<'_>, node: NodeId, probe: &Line, mut seen: impl FnMut(ItemRef<'_>, &[V2])) {
        let layer = probe.base.layers.start();
        for obstacle in self.obstacles(world, node, layer) {
            let clearance = world.get_clearance(obstacle, ItemRef::from(probe), false);
            if clearance >= 0 {
                seen(obstacle, obstacle.hull(clearance, probe.width() - 2, layer, world.iface()).cpoints());
            }
        }
    }

    fn obstacles<'w>(&self, world: &'w World<'_>, node: NodeId, layer: i32) -> Vec<ItemRef<'w>> {
        let area = self.area();
        let middle = (area.top() / 2) + (area.bottom() / 2);
        let mut everything = Segment::new(Seg::new(V2::new(area.left(), middle), V2::new(area.right(), middle)), NetHandle::default());
        everything.base.set_layer(layer);
        everything.set_width(area.bottom() - area.top());
        let mut found = BTreeSet::new();
        let options = CollisionSearchOptions { override_clearance: 0, limit_count: -1, kind_mask: ANY_T, ..CollisionSearchOptions::default() };
        world.query_colliding(node, ItemRef::from(&everything), &mut found, &options);
        found.iter().filter_map(|obstacle| obstacle.item.stored()).map(|id| world.item(id)).collect()
    }
}
