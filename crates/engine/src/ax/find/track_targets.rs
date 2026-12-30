use crate::geom::rtree::RTree;

use super::{Box2I, Filter, Target};

pub(super) struct Targets<'a> {
    target: &'a Target,
    radius: i64,
    tree: Option<RTree<Box2I, i32>>,
}

fn safe_for_cross_products(value: i32) -> bool {
    value.saturating_abs() <= i32::MAX / 2
}

fn box_safe(bbox: &Box2I) -> bool {
    let (left, top, right, bottom) = (bbox.left(), bbox.top(), bbox.right(), bbox.bottom());
    bbox.width() >= 0
        && bbox.height() >= 0
        && i64::from(left) + bbox.width() == i64::from(right)
        && i64::from(top) + bbox.height() == i64::from(bottom)
        && [left, top, right, bottom].into_iter().all(safe_for_cross_products)
}

fn build_tree(items: &[Box2I]) -> Option<RTree<Box2I, i32>> {
    let mut boxes = RTree::new();
    for &bbox in items {
        if !box_safe(&bbox) {
            return None;
        }
        boxes.insert([bbox.left(), bbox.top()], [bbox.right(), bbox.bottom()], bbox);
    }
    Some(boxes)
}

pub(super) fn targets<'a>(filter: &'a Filter<'_>) -> Option<Targets<'a>> {
    let (target, radius) = filter.near.as_ref()?;
    let tree = (*radius >= 0 && target.boxes.len() > 8).then(|| build_tree(&target.boxes)).flatten();
    Some(Targets { target, radius: *radius, tree })
}

impl Targets<'_> {
    pub(super) fn radius(&self) -> i64 {
        self.radius
    }

    pub(super) fn distance_within(&self, bounds: &Box2I, extra: i64, limit: i64, mut measure: impl FnMut(&Box2I) -> i64) -> Option<i64> {
        if limit < 0 {
            return None;
        }
        let mut nearest = i64::MAX;
        if let Some(tree) = &self.tree
            && box_safe(bounds)
        {
            let reach = limit.saturating_add(extra.max(0)).saturating_add(1);
            let low = |x: i32| (i64::from(x).saturating_sub(reach)).max(i64::from(i32::MIN)) as i32;
            let high = |x: i32| (i64::from(x).saturating_add(reach)).min(i64::from(i32::MAX)) as i32;
            let min = [low(bounds.left()), low(bounds.top())];
            let max = [high(bounds.right()), high(bounds.bottom())];
            tree.search(min, max, |target| {
                nearest = nearest.min(measure(&target));
                nearest != 0
            });
        } else {
            for target in &self.target.boxes {
                nearest = nearest.min(measure(target));
                if nearest == 0 {
                    break;
                }
            }
        }
        (nearest <= limit).then_some(nearest)
    }
}

pub(super) fn keep(filter: &Filter<'_>, targets: Option<&Targets<'_>>, bbox: &Box2I, bounds: &Box2I, extra: i64, measure: impl FnMut(&Box2I) -> i64) -> Option<Option<i64>> {
    if filter.area.is_some_and(|area| !area.intersects(bbox)) {
        return None;
    }
    match targets {
        Some(targets) => targets.distance_within(bounds, extra, targets.radius, measure).map(Some),
        None => Some(None),
    }
}

pub(super) fn keep_box(filter: &Filter<'_>, targets: Option<&Targets<'_>>, bbox: &Box2I) -> Option<Option<i64>> {
    keep(filter, targets, bbox, bbox, 0, |target| target.distance_box(bbox))
}
