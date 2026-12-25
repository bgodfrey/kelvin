use crate::geom::rtree::RTree;

use super::{Box2I, Filter, V2};

pub(super) struct Index {
    boxes: RTree<Box2I, i32>,
    radius: i64,
}

fn safe_for_cross_products(value: i32) -> bool {
    value.saturating_abs() <= i32::MAX / 2
}

pub(super) fn index(filter: &Filter) -> Option<Index> {
    let (target, radius) = filter.near.as_ref()?;
    if target.boxes.len() < 32 || *radius < 0 {
        return None;
    }
    let mut boxes = RTree::new();
    for &bbox in &target.boxes {
        let (left, top, right, bottom) = (bbox.left(), bbox.top(), bbox.right(), bbox.bottom());
        if left > right || top > bottom || ![left, top, right, bottom].into_iter().all(safe_for_cross_products) {
            return None;
        }
        boxes.insert([left, top], [right, bottom], bbox);
    }
    Some(Index { boxes, radius: *radius })
}

impl Index {
    pub(super) fn keep(&self, filter: &Filter, bbox: &Box2I, points: &[V2], width: i32, measure: impl Fn(&Box2I) -> i64) -> Option<Option<i64>> {
        if filter.area.is_some_and(|area| !area.intersects(bbox)) {
            return None;
        }
        let Some(&first) = points.first() else { return filter.keep(bbox, measure) };
        let (mut lo, mut hi) = (first, first);
        for point in points {
            lo.x = lo.x.min(point.x);
            lo.y = lo.y.min(point.y);
            hi.x = hi.x.max(point.x);
            hi.y = hi.y.max(point.y);
        }
        if ![lo.x, lo.y, hi.x, hi.y].into_iter().all(safe_for_cross_products) {
            return filter.keep(bbox, measure);
        }
        let reach = self.radius + i64::from(width.max(0) / 2);
        let low = |x: i32| (i64::from(x) - reach).max(i64::from(i32::MIN)) as i32;
        let high = |x: i32| (i64::from(x) + reach).min(i64::from(i32::MAX)) as i32;
        let min = [low(lo.x), low(lo.y)];
        let max = [high(hi.x), high(hi.y)];
        let mut nearest = i64::MAX;
        self.boxes.search(min, max, |target| {
            nearest = nearest.min(measure(&target));
            nearest != 0
        });
        (nearest <= self.radius).then_some(Some(nearest))
    }
}
