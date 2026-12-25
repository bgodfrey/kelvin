// Port of SGI libtess (Mesa GLU 9.0.3 src/libtess/priorityq.c and priorityq-heap.c), the GLU tessellator that
// KiCad 10.0.8 utils/idftools/vrml_layer.cpp calls.
// SGI FREE SOFTWARE LICENSE B (Version 2.0, Sept. 18, 2008). Copyright (C) 1991-2000 Silicon Graphics, Inc. All Rights
// Reserved. See the notice in mod.rs and http://oss.sgi.com/projects/FreeB/.

use super::geom::{St, vert_leq};
use super::mesh::{NONE, VId, Vertex};

const INIT_SIZE: usize = 32;

fn leq(v: &[Vertex], x: VId, y: VId) -> bool {
    let (x, y) = (&v[x as usize], &v[y as usize]);
    vert_leq(St { s: x.s, t: x.t }, St { s: y.s, t: y.t })
}

#[derive(Debug, Clone, Copy)]
struct HandleElem {
    key: VId,
    node: usize,
}

#[derive(Debug, Clone)]
struct Heap {
    nodes: Vec<usize>,
    handles: Vec<HandleElem>,
    size: usize,
    max: usize,
    initialized: bool,
    free_list: usize,
}

impl Heap {
    fn new() -> Heap {
        let mut nodes = vec![0; INIT_SIZE + 1];
        let mut handles = vec![HandleElem { key: NONE, node: 0 }; INIT_SIZE + 1];
        nodes[1] = 1;
        handles[1].key = NONE;
        Heap { nodes, handles, size: 0, max: INIT_SIZE, initialized: false, free_list: 0 }
    }

    fn float_down(&mut self, v: &[Vertex], mut curr: usize) {
        let h_curr = self.nodes[curr];
        loop {
            let mut child = curr << 1;
            if child < self.size
                && leq(v, self.handles[self.nodes[child + 1]].key, self.handles[self.nodes[child]].key)
            {
                child += 1;
            }
            let h_child = self.nodes[child];
            if child > self.size || leq(v, self.handles[h_curr].key, self.handles[h_child].key) {
                self.nodes[curr] = h_curr;
                self.handles[h_curr].node = curr;
                break;
            }
            self.nodes[curr] = h_child;
            self.handles[h_child].node = curr;
            curr = child;
        }
    }

    fn float_up(&mut self, v: &[Vertex], mut curr: usize) {
        let h_curr = self.nodes[curr];
        loop {
            let parent = curr >> 1;
            let h_parent = self.nodes[parent];
            if parent == 0 || leq(v, self.handles[h_parent].key, self.handles[h_curr].key) {
                self.nodes[curr] = h_curr;
                self.handles[h_curr].node = curr;
                break;
            }
            self.nodes[curr] = h_parent;
            self.handles[h_parent].node = curr;
            curr = parent;
        }
    }

    fn init(&mut self, v: &[Vertex]) {
        let mut i = self.size;
        while i >= 1 {
            self.float_down(v, i);
            i -= 1;
        }
        self.initialized = true;
    }

    fn insert(&mut self, v: &[Vertex], key_new: VId) -> usize {
        self.size += 1;
        let curr = self.size;
        if curr * 2 > self.max {
            self.max <<= 1;
            self.nodes.resize(self.max + 1, 0);
            self.handles.resize(self.max + 1, HandleElem { key: NONE, node: 0 });
        }
        let free_handle = if self.free_list == 0 {
            curr
        } else {
            let handle = self.free_list;
            self.free_list = self.handles[handle].node;
            handle
        };
        self.nodes[curr] = free_handle;
        self.handles[free_handle].node = curr;
        self.handles[free_handle].key = key_new;
        if self.initialized {
            self.float_up(v, curr);
        }
        free_handle
    }

    fn minimum(&self) -> VId {
        self.handles[self.nodes[1]].key
    }

    fn is_empty(&self) -> bool {
        self.size == 0
    }

    fn extract_min(&mut self, v: &[Vertex]) -> VId {
        let h_min = self.nodes[1];
        let min = self.handles[h_min].key;
        if self.size > 0 {
            self.nodes[1] = self.nodes[self.size];
            let first = self.nodes[1];
            self.handles[first].node = 1;
            self.handles[h_min].key = NONE;
            self.handles[h_min].node = self.free_list;
            self.free_list = h_min;
            self.size -= 1;
            if self.size > 0 {
                self.float_down(v, 1);
            }
        }
        min
    }

    fn delete(&mut self, v: &[Vertex], h_curr: usize) {
        let curr = self.handles[h_curr].node;
        self.nodes[curr] = self.nodes[self.size];
        let moved = self.nodes[curr];
        self.handles[moved].node = curr;
        self.size -= 1;
        if curr <= self.size {
            if curr <= 1
                || leq(v, self.handles[self.nodes[curr >> 1]].key, self.handles[self.nodes[curr]].key)
            {
                self.float_down(v, curr);
            } else {
                self.float_up(v, curr);
            }
        }
        self.handles[h_curr].key = NONE;
        self.handles[h_curr].node = self.free_list;
        self.free_list = h_curr;
    }
}

#[derive(Debug, Clone, Copy)]
pub enum Handle {
    Sorted(usize),
    Heap(usize),
}

#[derive(Debug, Clone)]
pub struct PriorityQ {
    heap: Heap,
    keys: Vec<VId>,
    order: Vec<usize>,
    size: usize,
    max: usize,
    initialized: bool,
}

impl PriorityQ {
    pub fn new() -> PriorityQ {
        PriorityQ { heap: Heap::new(), keys: vec![NONE; INIT_SIZE], order: Vec::new(), size: 0, max: INIT_SIZE, initialized: false }
    }

    fn key(&self, index: isize) -> VId {
        self.keys[self.order[index as usize]]
    }

    fn last_key(&self) -> Option<VId> {
        self.order[..self.size].last().map(|&at| self.keys[at])
    }

    pub fn init(&mut self, v: &[Vertex]) {
        let mut seed: u32 = 2016473283;
        self.order = (0..self.size).collect();
        let gt = |pq: &PriorityQ, x: isize, piv: usize| !leq(v, pq.key(x), pq.keys[piv]);
        let lt = |pq: &PriorityQ, x: isize, piv: usize| !leq(v, pq.keys[piv], pq.key(x));
        let mut stack: Vec<(isize, isize)> = vec![(0, self.size as isize - 1)];
        while let Some((mut p, mut r)) = stack.pop() {
            while r > p + 10 {
                seed = seed.wrapping_mul(1539415821).wrapping_add(1);
                let i = p + (i64::from(seed) % (r - p + 1) as i64) as isize;
                let piv = self.order[i as usize];
                self.order[i as usize] = self.order[p as usize];
                self.order[p as usize] = piv;
                let mut i = p - 1;
                let mut j = r + 1;
                loop {
                    loop {
                        i += 1;
                        if !gt(self, i, piv) {
                            break;
                        }
                    }
                    loop {
                        j -= 1;
                        if !lt(self, j, piv) {
                            break;
                        }
                    }
                    self.order.swap(i as usize, j as usize);
                    if i >= j {
                        break;
                    }
                }
                self.order.swap(i as usize, j as usize);
                if i - p < r - j {
                    stack.push((j + 1, r));
                    r = i - 1;
                } else {
                    stack.push((p, i - 1));
                    p = j + 1;
                }
            }
            let mut i = p + 1;
            while i <= r {
                let piv = self.order[i as usize];
                let mut j = i;
                while j > p && lt(self, j - 1, piv) {
                    self.order[j as usize] = self.order[(j - 1) as usize];
                    j -= 1;
                }
                self.order[j as usize] = piv;
                i += 1;
            }
        }
        self.max = self.size;
        self.initialized = true;
        self.heap.init(v);
    }

    pub fn insert(&mut self, v: &[Vertex], key_new: VId) -> Handle {
        if self.initialized {
            return Handle::Heap(self.heap.insert(v, key_new));
        }
        let curr = self.size;
        self.size += 1;
        if self.size >= self.max {
            self.max <<= 1;
            self.keys.resize(self.max, NONE);
        }
        self.keys[curr] = key_new;
        Handle::Sorted(curr)
    }

    pub fn extract_min(&mut self, v: &[Vertex]) -> VId {
        let Some(sort_min) = self.last_key() else { return self.heap.extract_min(v) };
        if !self.heap.is_empty() {
            let heap_min = self.heap.minimum();
            if leq(v, heap_min, sort_min) {
                return self.heap.extract_min(v);
            }
        }
        loop {
            self.size -= 1;
            if self.last_key() != Some(NONE) {
                break;
            }
        }
        sort_min
    }

    pub fn minimum(&self, v: &[Vertex]) -> VId {
        let Some(sort_min) = self.last_key() else { return self.heap.minimum() };
        if !self.heap.is_empty() {
            let heap_min = self.heap.minimum();
            if leq(v, heap_min, sort_min) {
                return heap_min;
            }
        }
        sort_min
    }

    pub fn delete(&mut self, v: &[Vertex], handle: Handle) {
        match handle {
            Handle::Heap(curr) => self.heap.delete(v, curr),
            Handle::Sorted(curr) => {
                self.keys[curr] = NONE;
                while self.last_key() == Some(NONE) {
                    self.size -= 1;
                }
            }
        }
    }
}
