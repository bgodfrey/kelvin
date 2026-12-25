use std::collections::VecDeque;

const NONE: u32 = u32::MAX;

struct Arc {
    to: u32,
    next: u32,
    room: u32,
}

pub(crate) struct Flow {
    first: Vec<u32>,
    arcs: Vec<Arc>,
}

impl Flow {
    pub(crate) fn new(nodes: usize, arcs: usize) -> Flow {
        Flow { first: vec![NONE; nodes], arcs: Vec::with_capacity(2 * arcs) }
    }

    pub(crate) fn join(&mut self, from: usize, to: usize, room: u32) -> usize {
        let index = self.arcs.len();
        for (from, to, room) in [(from, to, room), (to, from, 0)] {
            self.arcs.push(Arc { to: to as u32, next: self.first[from], room });
            self.first[from] = self.arcs.len() as u32 - 1;
        }
        index
    }

    pub(crate) fn used(&self, arc: usize) -> bool {
        self.arcs[arc ^ 1].room > 0
    }

    pub(crate) fn push(&mut self, arc: usize) {
        self.arcs[arc].room -= 1;
        self.arcs[arc ^ 1].room += 1;
    }

    pub(crate) fn arc(&self, from: usize, to: usize) -> usize {
        self.around(from).find(|&arc| arc % 2 == 0 && self.arcs[arc].to as usize == to).expect("the arc was joined")
    }

    pub(crate) fn next_used(&self, node: usize) -> Option<usize> {
        self.around(node).find(|&arc| arc % 2 == 0 && self.used(arc)).map(|arc| self.arcs[arc].to as usize)
    }

    fn around(&self, node: usize) -> impl Iterator<Item = usize> + '_ {
        let mut arc = self.first[node];
        std::iter::from_fn(move || {
            let here = arc;
            (here != NONE).then(|| {
                arc = self.arcs[here as usize].next;
                here as usize
            })
        })
    }

    fn levels(&self, source: usize) -> Vec<u32> {
        let mut level = vec![NONE; self.first.len()];
        level[source] = 0;
        let mut waiting = VecDeque::from([source]);
        while let Some(node) = waiting.pop_front() {
            for arc in self.around(node) {
                let Arc { to, room, .. } = self.arcs[arc];
                if room > 0 && level[to as usize] == NONE {
                    level[to as usize] = level[node] + 1;
                    waiting.push_back(to as usize);
                }
            }
        }
        level
    }

    fn advance(&mut self, source: usize, sink: usize, level: &[u32], turn: &mut [u32]) -> bool {
        let mut path: Vec<usize> = Vec::new();
        let mut node = source;
        while node != sink {
            let arc = turn[node];
            if arc == NONE {
                let Some(back) = path.pop() else { return false };
                node = self.arcs[back ^ 1].to as usize;
                turn[node] = self.arcs[turn[node] as usize].next;
                continue;
            }
            let Arc { to, room, next } = self.arcs[arc as usize];
            if room > 0 && level[to as usize] == level[node] + 1 {
                path.push(arc as usize);
                node = to as usize;
            } else {
                turn[node] = next;
            }
        }
        for arc in path {
            self.push(arc);
        }
        true
    }

    pub(crate) fn fill(&mut self, source: usize, sink: usize) -> usize {
        let mut units = 0;
        loop {
            let level = self.levels(source);
            if level[sink] == NONE {
                return units;
            }
            let mut turn = self.first.clone();
            while self.advance(source, sink, &level, &mut turn) {
                units += 1;
            }
        }
    }

    pub(crate) fn reached(&self, source: usize) -> Vec<bool> {
        self.levels(source).into_iter().map(|level| level != NONE).collect()
    }
}
