use super::cost::length;

#[derive(Debug, Clone, Default)]
pub(super) struct Spanning {
    points: Vec<[f64; 2]>,
    edges: Vec<(usize, usize)>,
}

#[derive(Default)]
pub(super) struct Room {
    group: Vec<usize>,
    sizes: Vec<usize>,
    stay: Vec<usize>,
    starts: Vec<usize>,
    next: Vec<usize>,
    stack: Vec<(usize, usize, usize)>,
    carried: Vec<(f64, usize, usize)>,
    moved: Vec<usize>,
}

fn root(group: &mut [usize], mut at: usize) -> usize {
    while group[at] != at {
        group[at] = group[group[at]];
        at = group[at];
    }
    at
}

impl Spanning {
    pub fn clear(&mut self) {
        self.edges.clear();
    }

    pub fn join(&mut self, a: usize, b: usize) {
        self.edges.push((a, b));
    }

    pub fn place(&mut self, points: &[[f64; 2]]) {
        self.points.clear();
        self.points.extend_from_slice(points);
    }

    pub fn points(&self) -> &[[f64; 2]] {
        &self.points
    }

    pub fn length(&self) -> f64 {
        self.edges.iter().map(|&(a, b)| length([self.points[a], self.points[b]])).sum()
    }

    pub fn moved_from(&mut self, held: &Spanning, points: &[[f64; 2]], room: &mut Room) {
        room.moved.clear();
        room.moved.extend((0..points.len()).filter(|&at| points[at] != held.points[at]));
        if room.moved.len() * 4 >= points.len() {
            self.place(points);
            self.edges.clear();
            self.rebuild(room);
            return;
        }
        self.detach(held, room);
        self.place(points);
        self.restore(room);
    }

    pub fn without(&mut self, held: &Spanning, gone: impl Iterator<Item = usize>, room: &mut Room) {
        room.moved.clear();
        room.moved.extend(gone);
        self.place(&held.points);
        self.detach(held, room);
    }

    pub fn with(&mut self, rest: &Spanning, points: &[[f64; 2]], back: impl Iterator<Item = usize>, room: &mut Room) {
        room.moved.clear();
        room.moved.extend(back);
        self.place(points);
        self.edges.clear();
        self.edges.extend_from_slice(&rest.edges);
        self.restore(room);
    }

    fn detach(&mut self, held: &Spanning, room: &mut Room) {
        self.points.clear();
        self.points.extend_from_slice(&held.points);
        let stays = |at: usize| room.moved.binary_search(&at).is_err();
        self.edges.clear();
        self.edges.extend(held.edges.iter().copied().filter(|&(a, b)| stays(a) && stays(b)));
        self.rejoin(room);
    }

    fn restore(&mut self, room: &mut Room) {
        for at in 0..room.moved.len() {
            self.insert(at, room);
        }
    }

    fn rebuild(&mut self, room: &mut Room) {
        room.moved.clear();
        room.moved.extend(1..self.points.len());
        self.restore(room);
    }

    fn rejoin(&mut self, room: &mut Room) {
        let count = self.points.len();
        let Room { group, sizes, stay, moved, carried, .. } = room;
        group.clear();
        group.extend(0..count);
        for &(a, b) in &self.edges {
            let (a, b) = (root(group, a), root(group, b));
            group[a] = b;
        }
        stay.clear();
        stay.extend((0..count).filter(|at| moved.binary_search(at).is_err()));
        sizes.clear();
        sizes.resize(count, 0);
        for &at in stay.iter() {
            group[at] = root(group, at);
            sizes[group[at]] += 1;
        }
        let Some(largest) = stay.iter().map(|&at| group[at]).max_by_key(|&top| sizes[top]) else { return };
        let mut parts = stay.iter().filter(|&&at| group[at] == at).count();
        while parts > 1 {
            carried.clear();
            carried.resize(count, (f64::INFINITY, 0, 0));
            for &a in stay.iter().filter(|&&a| group[a] != largest) {
                let mine = group[a];
                for &b in stay.iter().filter(|&&b| group[b] != mine) {
                    let reach = length([self.points[a], self.points[b]]);
                    if reach < carried[mine].0 {
                        carried[mine] = (reach, a, b);
                    }
                }
            }
            for &(_, a, b) in carried.iter().filter(|(reach, ..)| reach.is_finite()) {
                let (top_a, top_b) = (root(group, a), root(group, b));
                if top_a != top_b {
                    if top_a == largest {
                        group[top_b] = top_a;
                    } else {
                        group[top_a] = top_b;
                    }
                    self.edges.push((a, b));
                    parts -= 1;
                }
            }
            for &at in stay.iter() {
                group[at] = root(group, at);
            }
        }
    }

    fn insert(&mut self, at: usize, room: &mut Room) {
        let Room { starts, next, stack, carried, moved, .. } = room;
        let (new, count) = (moved[at], self.points.len());
        starts.clear();
        starts.resize(count + 1, 0);
        for &(a, b) in &self.edges {
            starts[a] += 1;
            starts[b] += 1;
        }
        let mut sum = 0;
        for start in starts.iter_mut() {
            sum += *start;
            *start = sum;
        }
        next.clear();
        next.resize(sum, 0);
        for &(a, b) in &self.edges {
            starts[a] -= 1;
            next[starts[a]] = b;
            starts[b] -= 1;
            next[starts[b]] = a;
        }
        let top = self.edges.first().map_or(0, |edge| edge.0);
        let reach = |a: usize| (length([self.points[new], self.points[a]]), new, a);
        carried.clear();
        carried.resize(count, (f64::INFINITY, 0, 0));
        carried[top] = reach(top);
        stack.clear();
        stack.push((top, top, starts[top]));
        self.edges.clear();
        while let Some(&mut (node, parent, ref mut cursor)) = stack.last_mut() {
            if *cursor < starts[node + 1] {
                let child = next[*cursor];
                *cursor += 1;
                if child != parent {
                    carried[child] = reach(child);
                    stack.push((child, node, starts[child]));
                }
                continue;
            }
            stack.pop();
            let (weight, a, b) = carried[node];
            if node == top {
                self.edges.push((a, b));
                break;
            }
            let link = (length([self.points[parent], self.points[node]]), parent, node);
            let (kept, dearest) = if weight < link.0 { ((weight, a, b), link) } else { (link, (weight, a, b)) };
            self.edges.push((kept.1, kept.2));
            if dearest.0 < carried[parent].0 {
                carried[parent] = dearest;
            }
        }
    }
}
