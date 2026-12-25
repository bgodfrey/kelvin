// Port of KiCad 10.0.8 thirdparty/rectpack2d (rect_structs.h, insert_and_split.h, empty_space_allocators.h,
// empty_spaces.h, best_bin_finder.h, finders_interface.h): `find_best_packing` over `empty_spaces<true,
// default_empty_spaces>` with flipping disabled, as pcbnew/autorouter/spread_footprints.cpp calls it.
// rectpack2D: MIT License, Copyright (c) 2022 Patryk Czachurski.

use std::cmp::Ordering;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RectWh {
    pub w: i32,
    pub h: i32,
}

impl RectWh {
    fn max_side(self) -> i32 {
        if self.h > self.w { self.h } else { self.w }
    }

    fn min_side(self) -> i32 {
        if self.h < self.w { self.h } else { self.w }
    }

    fn area(self) -> i32 {
        self.w.wrapping_mul(self.h)
    }

    fn pathological_mult(self) -> f32 {
        self.max_side() as f32 / self.min_side() as f32 * self.area() as f32
    }

    fn expand_with(&mut self, r: &RectXywhf) {
        self.w = self.w.max(r.x + r.w);
        self.h = self.h.max(r.y + r.h);
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct SpaceRect {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RectXywhf {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub flipped: bool,
}

impl RectXywhf {
    pub fn new(x: i32, y: i32, w: i32, h: i32, flipped: bool) -> RectXywhf {
        RectXywhf { x, y, w: if flipped { h } else { w }, h: if flipped { w } else { h }, flipped }
    }

    fn area(&self) -> i32 {
        self.w.wrapping_mul(self.h)
    }

    fn perimeter(&self) -> i32 {
        2 * self.w + 2 * self.h
    }

    fn get_wh(&self) -> RectWh {
        RectWh { w: self.w, h: self.h }
    }
}

fn insert_and_split(im: RectWh, sp: SpaceRect) -> Option<Vec<SpaceRect>> {
    let free_w = sp.w - im.w;
    let free_h = sp.h - im.h;
    if free_w < 0 || free_h < 0 {
        return None;
    }
    if free_w == 0 && free_h == 0 {
        return Some(Vec::new());
    }
    if free_w > 0 && free_h == 0 {
        return Some(vec![SpaceRect { x: sp.x + im.w, w: sp.w - im.w, ..sp }]);
    }
    if free_w == 0 && free_h > 0 {
        return Some(vec![SpaceRect { y: sp.y + im.h, h: sp.h - im.h, ..sp }]);
    }
    if free_w > free_h {
        let bigger_split = SpaceRect { x: sp.x + im.w, y: sp.y, w: free_w, h: sp.h };
        let lesser_split = SpaceRect { x: sp.x, y: sp.y + im.h, w: im.w, h: free_h };
        return Some(vec![bigger_split, lesser_split]);
    }
    let bigger_split = SpaceRect { x: sp.x, y: sp.y + im.h, w: sp.w, h: free_h };
    let lesser_split = SpaceRect { x: sp.x + im.w, y: sp.y, w: free_w, h: im.h };
    Some(vec![bigger_split, lesser_split])
}

#[derive(Default)]
struct EmptySpaces {
    current_aabb: RectWh,
    spaces: Vec<SpaceRect>,
}

impl EmptySpaces {
    fn reset(&mut self, r: RectWh) {
        self.current_aabb = RectWh::default();
        self.spaces.clear();
        self.spaces.push(SpaceRect { x: 0, y: 0, w: r.w, h: r.h });
    }

    fn insert(&mut self, image_rectangle: RectWh) -> Option<RectXywhf> {
        for i in (0..self.spaces.len()).rev() {
            let candidate_space = self.spaces[i];
            if let Some(splits) = insert_and_split(image_rectangle, candidate_space) {
                self.spaces.swap_remove(i);
                self.spaces.extend(splits);
                let result = RectXywhf::new(candidate_space.x, candidate_space.y, image_rectangle.w, image_rectangle.h, false);
                self.current_aabb.expand_with(&result);
                return Some(result);
            }
        }
        None
    }
}

#[derive(Clone, Copy, PartialEq)]
enum BinDimension {
    Both,
    Width,
    Height,
}

enum Packing {
    Failed(i32),
    Bin(RectWh),
}

fn best_packing_for_ordering_impl(
    root: &mut EmptySpaces,
    subjects: &[RectXywhf],
    ordering: &[usize],
    starting_bin: RectWh,
    mut discard_step: i32,
    tried_dimension: BinDimension,
) -> Packing {
    let mut candidate_bin = starting_bin;
    let mut tries_before_discarding = 0;
    if discard_step <= 0 {
        tries_before_discarding = -discard_step;
        discard_step = 1;
    }
    let starting_step = match tried_dimension {
        BinDimension::Both => {
            candidate_bin.w /= 2;
            candidate_bin.h /= 2;
            candidate_bin.w / 2
        }
        BinDimension::Width => {
            candidate_bin.w /= 2;
            candidate_bin.w / 2
        }
        BinDimension::Height => {
            candidate_bin.h /= 2;
            candidate_bin.h / 2
        }
    };
    let mut step = starting_step;
    loop {
        root.reset(candidate_bin);
        let mut total_inserted_area = 0i32;
        let mut all_inserted = true;
        for &index in ordering {
            let rect = &subjects[index];
            if root.insert(rect.get_wh()).is_some() {
                total_inserted_area = total_inserted_area.wrapping_add(rect.area());
            } else {
                all_inserted = false;
                break;
            }
        }
        if all_inserted {
            if step <= discard_step {
                if tries_before_discarding > 0 {
                    tries_before_discarding -= 1;
                } else {
                    return Packing::Bin(candidate_bin);
                }
            }
            match tried_dimension {
                BinDimension::Both => {
                    candidate_bin.w -= step;
                    candidate_bin.h -= step;
                }
                BinDimension::Width => candidate_bin.w -= step,
                BinDimension::Height => candidate_bin.h -= step,
            }
            root.reset(candidate_bin);
        } else {
            match tried_dimension {
                BinDimension::Both => {
                    candidate_bin.w += step;
                    candidate_bin.h += step;
                    if candidate_bin.area() > starting_bin.area() {
                        return Packing::Failed(total_inserted_area);
                    }
                }
                BinDimension::Width => {
                    candidate_bin.w += step;
                    if candidate_bin.w > starting_bin.w {
                        return Packing::Failed(total_inserted_area);
                    }
                }
                BinDimension::Height => {
                    candidate_bin.h += step;
                    if candidate_bin.h > starting_bin.h {
                        return Packing::Failed(total_inserted_area);
                    }
                }
            }
        }
        step = (step / 2).max(1);
    }
}

fn best_packing_for_ordering(root: &mut EmptySpaces, subjects: &[RectXywhf], ordering: &[usize], starting_bin: RectWh, discard_step: i32) -> Packing {
    let mut best_bin = match best_packing_for_ordering_impl(root, subjects, ordering, starting_bin, discard_step, BinDimension::Both) {
        Packing::Failed(total) => return Packing::Failed(total),
        Packing::Bin(bin) => bin,
    };
    for tried_dimension in [BinDimension::Width, BinDimension::Height] {
        if let Packing::Bin(better) = best_packing_for_ordering_impl(root, subjects, ordering, best_bin, discard_step, tried_dimension) {
            best_bin = better;
        }
    }
    Packing::Bin(best_bin)
}

pub fn find_best_packing(subjects: &mut [RectXywhf], max_bin_side: i32, discard_step: i32) -> (Option<RectWh>, bool) {
    let initial: Vec<usize> = (0..subjects.len()).filter(|&index| subjects[index].area() > 0).collect();
    let greater: [fn(&RectXywhf, &RectXywhf) -> bool; 6] = [
        |a, b| a.area() > b.area(),
        |a, b| a.perimeter() > b.perimeter(),
        |a, b| a.w.max(a.h) > b.w.max(b.h),
        |a, b| a.w > b.w,
        |a, b| a.h > b.h,
        |a, b| a.get_wh().pathological_mult() > b.get_wh().pathological_mult(),
    ];
    let orders: Vec<Vec<usize>> = greater
        .iter()
        .map(|predicate| {
            let mut order = initial.clone();
            order.sort_by(|&a, &b| {
                if predicate(&subjects[a], &subjects[b]) {
                    Ordering::Less
                } else if predicate(&subjects[b], &subjects[a]) {
                    Ordering::Greater
                } else {
                    Ordering::Equal
                }
            });
            order
        })
        .collect();
    let max_bin = RectWh { w: max_bin_side, h: max_bin_side };
    let mut best_order: Option<usize> = None;
    let mut best_total_inserted = -1;
    let mut best_bin = max_bin;
    let mut root = EmptySpaces::default();
    for (index, order) in orders.iter().enumerate() {
        match best_packing_for_ordering(&mut root, subjects, order, max_bin, discard_step) {
            Packing::Failed(total_inserted) => {
                if best_order.is_none() && total_inserted > best_total_inserted {
                    best_order = Some(index);
                    best_total_inserted = total_inserted;
                }
            }
            Packing::Bin(result_bin) => {
                if result_bin.area() <= best_bin.area() {
                    best_order = Some(index);
                    best_bin = result_bin;
                }
            }
        }
    }
    let Some(best_order) = best_order else { return (None, false) };
    root.reset(best_bin);
    let mut unsuccessful = false;
    for &index in &orders[best_order] {
        match root.insert(subjects[index].get_wh()) {
            Some(placed) => subjects[index] = placed,
            None => {
                unsuccessful = true;
                break;
            }
        }
    }
    (Some(root.current_aabb), unsuccessful)
}
