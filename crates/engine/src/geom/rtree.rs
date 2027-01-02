// Port of KiCad 10.0.8 thirdparty/rtree/geometry/rtree.h (Insert, Remove, RemoveAll, Search and Iterator; 8 and 4 nodes).

pub(crate) mod packed;

use std::num::Wrapping;
use std::ops::{Add, Neg, Sub};

const MAXNODES: usize = 8;
const MINNODES: usize = MAXNODES / 2;

pub trait RTreeElem: Copy + Ord + Default {
    type Real: Copy + PartialOrd + Add<Output = Self::Real> + Sub<Output = Self::Real> + Neg<Output = Self::Real>;

    fn real(v: i32) -> Self::Real;
    fn half_extent(min: Self, max: Self) -> Self::Real;
    fn mul(a: Self::Real, b: Self::Real) -> Self::Real;
    fn sphere_volume(sum_of_squares: Self::Real, dims: usize) -> Self::Real;
}

fn unit_sphere_volume(dims: usize) -> f32 {
    match dims {
        2 => 3.141593,
        3 => 4.188790,
        _ => unreachable!("an R-tree of {dims} dimensions"),
    }
}

impl RTreeElem for i64 {
    type Real = Wrapping<i64>;

    fn real(v: i32) -> Wrapping<i64> {
        Wrapping(i64::from(v))
    }

    fn half_extent(min: i64, max: i64) -> Wrapping<i64> {
        Wrapping((max.wrapping_sub(min) as f32 * 0.5f32) as i64)
    }

    fn mul(a: Wrapping<i64>, b: Wrapping<i64>) -> Wrapping<i64> {
        a * b
    }

    fn sphere_volume(sum_of_squares: Wrapping<i64>, dims: usize) -> Wrapping<i64> {
        assert_eq!(dims, 2, "an integer R-tree has two dimensions");
        sum_of_squares * Wrapping(unit_sphere_volume(2) as i64)
    }
}

impl RTreeElem for i32 {
    type Real = f64;

    fn real(v: i32) -> f64 {
        f64::from(v)
    }

    fn half_extent(min: i32, max: i32) -> f64 {
        (f64::from(max) - f64::from(min)) * f64::from(0.5f32)
    }

    fn mul(a: f64, b: f64) -> f64 {
        a * b
    }

    fn sphere_volume(sum_of_squares: f64, dims: usize) -> f64 {
        let unit = f64::from(unit_sphere_volume(dims));
        if dims == 2 {
            sum_of_squares * unit
        } else {
            let radius = sum_of_squares.sqrt();
            radius * radius * radius * unit
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Rect<E, const N: usize> {
    min: [E; N],
    max: [E; N],
}

#[derive(Debug, Clone, Copy)]
enum Link<D> {
    Child(u32),
    Data(D),
}

#[derive(Debug, Clone, Copy)]
struct Branch<E, D, const N: usize> {
    rect: Rect<E, N>,
    link: Link<D>,
}

#[derive(Debug, Clone)]
struct Node<E, D, const N: usize> {
    level: i32,
    count: u8,
    written: u8,
    branch: [Branch<E, D, N>; MAXNODES],
}

impl<E: RTreeElem, D: Copy, const N: usize> Node<E, D, N> {
    fn new(level: i32) -> Node<E, D, N> {
        let empty = Branch { rect: Rect { min: [E::default(); N], max: [E::default(); N] }, link: Link::Child(0) };
        Node { level, count: 0, written: 0, branch: [empty; MAXNODES] }
    }

    fn branches(&self) -> &[Branch<E, D, N>] {
        &self.branch[..self.count as usize]
    }

    fn push(&mut self, branch: Branch<E, D, N>) {
        self.branch[self.count as usize] = branch;
        self.count += 1;
        self.written = self.written.max(self.count);
    }

    fn disconnect(&mut self, index: usize) {
        self.count -= 1;
        self.branch[index] = self.branch[self.count as usize];
    }
}

struct PartitionVars<E: RTreeElem, D, const N: usize> {
    partition: [i32; MAXNODES + 1],
    total: usize,
    min_fill: usize,
    taken: [bool; MAXNODES + 1],
    count: [usize; 2],
    cover: [Rect<E, N>; 2],
    area: [E::Real; 2],
    branch_buf: [Branch<E, D, N>; MAXNODES + 1],
    cover_split_area: E::Real,
}

#[derive(Clone)]
pub struct RTree<D, E: RTreeElem, const N: usize = 2> {
    nodes: Vec<Node<E, D, N>>,
    root: usize,
}

impl<D, E: RTreeElem, const N: usize> RTree<D, E, N> {
    pub fn shrink_to_fit(&mut self) {
        self.nodes.shrink_to_fit();
    }

    pub fn heap_bytes(&self) -> usize {
        self.nodes.capacity() * std::mem::size_of::<Node<E, D, N>>()
    }
}

fn combine_rect<E: RTreeElem, const N: usize>(a: &Rect<E, N>, b: &Rect<E, N>) -> Rect<E, N> {
    Rect { min: std::array::from_fn(|i| a.min[i].min(b.min[i])), max: std::array::from_fn(|i| a.max[i].max(b.max[i])) }
}

fn calc_rect_volume<E: RTreeElem, const N: usize>(rect: &Rect<E, N>) -> E::Real {
    let mut sum_of_squares = E::real(0);
    for index in 0..N {
        let half_extent = E::half_extent(rect.min[index], rect.max[index]);
        sum_of_squares = sum_of_squares + E::mul(half_extent, half_extent);
    }
    E::sphere_volume(sum_of_squares, N)
}

fn overlap<E: RTreeElem, const N: usize>(a: &Rect<E, N>, b: &Rect<E, N>) -> bool {
    (0..N).all(|index| !(a.min[index] > b.max[index] || b.min[index] > a.max[index]))
}

impl<D: Copy, E: RTreeElem, const N: usize> Default for RTree<D, E, N> {
    fn default() -> RTree<D, E, N> {
        RTree::new()
    }
}

impl<D: Copy, E: RTreeElem, const N: usize> RTree<D, E, N> {
    pub fn new() -> RTree<D, E, N> {
        RTree { nodes: vec![Node::new(0)], root: 0 }
    }

    pub fn compacted(&self, data: impl Fn(D) -> D) -> RTree<D, E, N> {
        let mut tree = RTree { nodes: Vec::with_capacity(self.nodes.len()), root: 0 };
        tree.root = tree.copy_reachable(self, self.root, &data);
        tree
    }

    fn copy_reachable(&mut self, from: &RTree<D, E, N>, node: usize, data: &impl Fn(D) -> D) -> usize {
        let at = self.nodes.len();
        let mut copy = from.nodes[node].clone();
        copy.written = copy.count;
        self.nodes.push(copy);
        for index in 0..from.nodes[node].count as usize {
            let link = match from.nodes[node].branch[index].link {
                Link::Child(child) => Link::Child(self.copy_reachable(from, child as usize, data) as u32),
                Link::Data(id) => Link::Data(data(id)),
            };
            self.nodes[at].branch[index].link = link;
        }
        at
    }

    pub fn renumber(&mut self, data: impl Fn(D) -> D) {
        for node in &mut self.nodes {
            for branch in node.branch.iter_mut().take(node.count as usize) {
                if let Link::Data(id) = branch.link {
                    branch.link = Link::Data(data(id));
                }
            }
        }
    }

    fn alloc_node(&mut self) -> usize {
        self.nodes.push(Node::new(-1));
        self.nodes.len() - 1
    }

    pub fn insert(&mut self, min: [E; N], max: [E; N], data_id: D) {
        let rect = Rect { min, max };
        self.insert_rect(&Branch { rect, link: Link::Data(data_id) }, 0);
    }

    pub fn search(&self, min: [E; N], max: [E; N], mut visitor: impl FnMut(D) -> bool) -> i32 {
        self.search_boxes(min, max, |id, _, _| visitor(id))
    }

    pub fn search_boxes(&self, min: [E; N], max: [E; N], mut visitor: impl FnMut(D, &[E; N], &[E; N]) -> bool) -> i32 {
        let rect = Rect { min, max };
        let mut found_count = 0;
        self.search_rec(self.root, &rect, &mut found_count, &mut visitor);
        found_count
    }

    pub fn items(&self) -> Vec<D> {
        let mut out = Vec::new();
        self.collect(self.root, &mut out);
        out
    }

    fn collect(&self, node: usize, out: &mut Vec<D>) {
        for b in self.nodes[node].branches() {
            match b.link {
                Link::Child(child) => self.collect(child as usize, out),
                Link::Data(id) => out.push(id),
            }
        }
    }

    fn insert_rect_rec(&mut self, branch: &Branch<E, D, N>, node: usize, level: i32) -> Option<usize> {
        if self.nodes[node].level > level {
            let index = self.pick_branch(&branch.rect, node);
            let Link::Child(child) = self.nodes[node].branch[index].link else { unreachable!() };
            let child = child as usize;
            match self.insert_rect_rec(branch, child, level) {
                None => {
                    let b = &mut self.nodes[node].branch[index];
                    b.rect = combine_rect(&branch.rect, &b.rect);
                    None
                }
                Some(other_node) => {
                    self.nodes[node].branch[index].rect = self.node_cover(child);
                    let new_branch = Branch { rect: self.node_cover(other_node), link: Link::Child(other_node as u32) };
                    self.add_branch(&new_branch, node)
                }
            }
        } else if self.nodes[node].level == level {
            self.add_branch(branch, node)
        } else {
            unreachable!("RTree insertion below the leaf level")
        }
    }

    fn insert_rect(&mut self, branch: &Branch<E, D, N>, level: i32) -> bool {
        let root = self.root;
        match self.insert_rect_rec(branch, root, level) {
            Some(new_node) => {
                let new_root = self.alloc_node();
                self.nodes[new_root].level = self.nodes[root].level + 1;
                let branch = Branch { rect: self.node_cover(root), link: Link::Child(root as u32) };
                self.add_branch(&branch, new_root);
                let branch = Branch { rect: self.node_cover(new_node), link: Link::Child(new_node as u32) };
                self.add_branch(&branch, new_root);
                self.root = new_root;
                true
            }
            None => false,
        }
    }

    fn node_cover(&self, node: usize) -> Rect<E, N> {
        let branches = self.nodes[node].branches();
        let mut rect = branches[0].rect;
        for b in &branches[1..] {
            rect = combine_rect(&rect, &b.rect);
        }
        rect
    }

    fn add_branch(&mut self, branch: &Branch<E, D, N>, node: usize) -> Option<usize> {
        if (self.nodes[node].count as usize) < MAXNODES {
            self.nodes[node].push(*branch);
            None
        } else {
            Some(self.split_node(node, branch))
        }
    }

    fn pick_branch(&self, rect: &Rect<E, N>, node: usize) -> usize {
        let mut first_time = true;
        let mut best_incr = E::real(-1);
        let mut best_area = E::real(0);
        let mut best = 0;
        for (index, b) in self.nodes[node].branches().iter().enumerate() {
            let area = calc_rect_volume(&b.rect);
            let temp_rect = combine_rect(rect, &b.rect);
            let increase = calc_rect_volume(&temp_rect) - area;
            if increase < best_incr || first_time {
                best = index;
                best_area = area;
                best_incr = increase;
                first_time = false;
            } else if increase == best_incr && area < best_area {
                best = index;
                best_area = area;
                best_incr = increase;
            }
        }
        best
    }

    fn split_node(&mut self, node: usize, branch: &Branch<E, D, N>) -> usize {
        let level = self.nodes[node].level;
        let mut par_vars = self.get_branches(node, branch);
        choose_partition(&mut par_vars, MINNODES);
        let new_node = self.alloc_node();
        self.nodes[new_node].level = level;
        self.nodes[node].level = level;
        for index in 0..par_vars.total {
            let target = if par_vars.partition[index] == 0 { node } else { new_node };
            self.add_branch(&par_vars.branch_buf[index], target);
        }
        new_node
    }

    fn get_branches(&mut self, node: usize, branch: &Branch<E, D, N>) -> PartitionVars<E, D, N> {
        let full = &self.nodes[node].branch;
        let branch_buf: [Branch<E, D, N>; MAXNODES + 1] = std::array::from_fn(|i| if i < MAXNODES { full[i] } else { *branch });
        self.nodes[node].count = 0;
        self.nodes[node].level = -1;
        let mut cover_split = branch_buf[0].rect;
        for b in &branch_buf[1..] {
            cover_split = combine_rect(&cover_split, &b.rect);
        }
        PartitionVars {
            partition: [-1; MAXNODES + 1],
            total: MAXNODES + 1,
            min_fill: 0,
            taken: [false; MAXNODES + 1],
            count: [0; 2],
            cover: [cover_split; 2],
            area: [E::real(0); 2],
            branch_buf,
            cover_split_area: calc_rect_volume(&cover_split),
        }
    }

    fn search_rec(&self, node: usize, rect: &Rect<E, N>, found_count: &mut i32, visitor: &mut impl FnMut(D, &[E; N], &[E; N]) -> bool) -> bool {
        for b in self.nodes[node].branches() {
            if !overlap(rect, &b.rect) {
                continue;
            }
            match b.link {
                Link::Child(child) => {
                    if !self.search_rec(child as usize, rect, found_count, visitor) {
                        return false;
                    }
                }
                Link::Data(id) => {
                    *found_count += 1;
                    if !visitor(id, &b.rect.min, &b.rect.max) {
                        return false;
                    }
                }
            }
        }
        true
    }
}

impl<D: Copy + PartialEq, E: RTreeElem, const N: usize> RTree<D, E, N> {
    pub fn remove_all(&mut self) {
        *self = RTree::new();
    }

    pub fn remove(&mut self, min: [E; N], max: [E; N], data_id: D) -> bool {
        let rect = Rect { min, max };
        let mut reinsert = Vec::new();
        let root = self.root;
        if self.remove_rect_rec(&rect, data_id, root, &mut reinsert) {
            return true;
        }
        while let Some(node) = reinsert.pop() {
            let level = self.nodes[node].level;
            let branches = self.nodes[node].branches().to_vec();
            self.nodes[node].count = 0;
            for branch in &branches {
                self.insert_rect(branch, level);
            }
        }
        let root = self.root;
        if self.nodes[root].count == 1 && self.nodes[root].level > 0 {
            let Link::Child(child) = self.nodes[root].branch[0].link else { unreachable!() };
            self.root = child as usize;
        }
        false
    }

    fn remove_rect_rec(&mut self, rect: &Rect<E, N>, data_id: D, node: usize, reinsert: &mut Vec<usize>) -> bool {
        if self.nodes[node].level > 0 {
            for index in 0..self.nodes[node].count as usize {
                if !overlap(rect, &self.nodes[node].branch[index].rect) {
                    continue;
                }
                let Link::Child(child) = self.nodes[node].branch[index].link else { unreachable!() };
                let child = child as usize;
                if !self.remove_rect_rec(rect, data_id, child, reinsert) {
                    if self.nodes[child].count as usize >= MINNODES {
                        self.nodes[node].branch[index].rect = self.node_cover(child);
                    } else {
                        reinsert.push(child);
                        self.nodes[node].disconnect(index);
                    }
                    return false;
                }
            }
            true
        } else {
            match self.nodes[node].branches().iter().position(|b| matches!(b.link, Link::Data(id) if id == data_id)) {
                Some(index) => {
                    self.nodes[node].disconnect(index);
                    false
                }
                None => true,
            }
        }
    }
}

fn choose_partition<E: RTreeElem, D, const N: usize>(par_vars: &mut PartitionVars<E, D, N>, min_fill: usize) {
    par_vars.min_fill = min_fill;
    pick_seeds(par_vars);
    let mut chosen = 0;
    let mut better_group = 0;
    while par_vars.count[0] + par_vars.count[1] < par_vars.total
        && par_vars.count[0] < par_vars.total - par_vars.min_fill
        && par_vars.count[1] < par_vars.total - par_vars.min_fill
    {
        let mut biggest_diff = E::real(-1);
        for index in 0..par_vars.total {
            if par_vars.taken[index] {
                continue;
            }
            let cur_rect = &par_vars.branch_buf[index].rect;
            let rect0 = combine_rect(cur_rect, &par_vars.cover[0]);
            let rect1 = combine_rect(cur_rect, &par_vars.cover[1]);
            let growth0 = calc_rect_volume(&rect0) - par_vars.area[0];
            let growth1 = calc_rect_volume(&rect1) - par_vars.area[1];
            let mut diff = growth1 - growth0;
            let group;
            if diff >= E::real(0) {
                group = 0;
            } else {
                group = 1;
                diff = -diff;
            }
            if diff > biggest_diff {
                biggest_diff = diff;
                chosen = index;
                better_group = group;
            } else if diff == biggest_diff && par_vars.count[group] < par_vars.count[better_group] {
                chosen = index;
                better_group = group;
            }
        }
        classify(chosen, better_group, par_vars);
    }
    if par_vars.count[0] + par_vars.count[1] < par_vars.total {
        let group = if par_vars.count[0] >= par_vars.total - par_vars.min_fill { 1 } else { 0 };
        for index in 0..par_vars.total {
            if !par_vars.taken[index] {
                classify(index, group, par_vars);
            }
        }
    }
}

fn pick_seeds<E: RTreeElem, D, const N: usize>(par_vars: &mut PartitionVars<E, D, N>) {
    let mut seed0 = 0;
    let mut seed1 = 0;
    let area: [E::Real; MAXNODES + 1] = std::array::from_fn(|i| calc_rect_volume(&par_vars.branch_buf[i].rect));
    let mut worst = -par_vars.cover_split_area - E::real(1);
    for index_a in 0..par_vars.total - 1 {
        for index_b in index_a + 1..par_vars.total {
            let one_rect = combine_rect(&par_vars.branch_buf[index_a].rect, &par_vars.branch_buf[index_b].rect);
            let waste = calc_rect_volume(&one_rect) - area[index_a] - area[index_b];
            if waste >= worst {
                worst = waste;
                seed0 = index_a;
                seed1 = index_b;
            }
        }
    }
    classify(seed0, 0, par_vars);
    classify(seed1, 1, par_vars);
}

fn classify<E: RTreeElem, D, const N: usize>(index: usize, group: usize, par_vars: &mut PartitionVars<E, D, N>) {
    par_vars.partition[index] = group as i32;
    par_vars.taken[index] = true;
    let rect = par_vars.branch_buf[index].rect;
    par_vars.cover[group] = if par_vars.count[group] == 0 { rect } else { combine_rect(&rect, &par_vars.cover[group]) };
    par_vars.area[group] = calc_rect_volume(&par_vars.cover[group]);
    par_vars.count[group] += 1;
}

pub struct Cursor<E, const N: usize> {
    rect: Rect<E, N>,
    stack: Vec<(usize, usize)>,
}

impl<D: Copy, E: RTreeElem, const N: usize> RTree<D, E, N> {
    pub fn cursor(&self, min: [E; N], max: [E; N]) -> Cursor<E, N> {
        let mut cursor = Cursor { rect: Rect { min, max }, stack: Vec::new() };
        let root = &self.nodes[self.root];
        if root.count == 0 {
            return cursor;
        }
        cursor.stack.push((self.root, 0));
        if !(root.level == 0 && overlap(&cursor.rect, &root.branch[0].rect)) {
            self.find_next_data(&mut cursor);
        }
        cursor
    }

    pub fn current(&self, cursor: &Cursor<E, N>) -> Option<D> {
        let &(node, index) = cursor.stack.last()?;
        match self.slot(node, index).expect("a cursor points at a written slot").link {
            Link::Data(data) => Some(data),
            Link::Child(_) => unreachable!("an RTree cursor stops on a leaf"),
        }
    }

    pub fn advance(&self, cursor: &mut Cursor<E, N>) {
        self.find_next_data(cursor);
    }

    fn slot(&self, node: usize, index: usize) -> Option<&Branch<E, D, N>> {
        let node = &self.nodes[node];
        (index < node.written as usize).then(|| &node.branch[index])
    }

    fn find_next_data(&self, cursor: &mut Cursor<E, N>) {
        while let Some((node, branch_index)) = cursor.stack.pop() {
            let branches = self.nodes[node].branches();
            let overlapping = (branch_index + 1..branches.len()).find(|&i| overlap(&cursor.rect, &branches[i].rect));
            if self.nodes[node].level == 0 {
                if let Some(i) = overlapping {
                    cursor.stack.push((node, i));
                    return;
                }
                continue;
            }
            if let Some(i) = overlapping {
                cursor.stack.push((node, i));
            }
            let Some(Link::Child(child)) = self.slot(node, branch_index).map(|b| b.link) else { continue };
            let child = child as usize;
            cursor.stack.push((child, 0));
            let child_node = &self.nodes[child];
            if child_node.level == 0 && overlap(&cursor.rect, &child_node.branch[0].rect) {
                return;
            }
        }
    }
}
