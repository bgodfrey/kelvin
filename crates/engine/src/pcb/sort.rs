// Port of KiCad 10.0.8 common/string_utils.cpp (StrNumCmp), with the ordered-set behaviour of the writer's std::set.

pub fn stable_sort_by_less<T>(items: &mut Vec<T>, less: &impl Fn(&T, &T) -> bool) {
    if items.len() < 2 {
        return;
    }
    let right = items.split_off(items.len() / 2);
    let mut left = std::mem::take(items);
    let mut right = right;
    stable_sort_by_less(&mut left, less);
    stable_sort_by_less(&mut right, less);
    let mut left = left.into_iter().peekable();
    let mut right = right.into_iter().peekable();
    while let (Some(a), Some(b)) = (left.peek(), right.peek()) {
        if less(b, a) {
            items.push(right.next().expect("peeked"));
        } else {
            items.push(left.next().expect("peeked"));
        }
    }
    items.extend(left);
    items.extend(right);
}

pub fn ordered_set_by_less<T>(items: Vec<T>, less: impl Fn(&T, &T) -> bool) -> Vec<T> {
    let n = items.len();
    let mut tree = RbTree { root: NIL, parent: vec![NIL; n], left: vec![NIL; n], right: vec![NIL; n], red: vec![false; n] };
    let mut rightmost = NIL;
    for item in 0..n {
        let (parent, as_right) = if rightmost == NIL || less(&items[rightmost], &items[item]) {
            (rightmost, true)
        } else {
            let (mut node, mut bound, mut parent, mut as_right) = (tree.root, NIL, NIL, true);
            while node != NIL {
                parent = node;
                as_right = less(&items[node], &items[item]);
                if as_right {
                    node = tree.right[node];
                } else {
                    bound = node;
                    node = tree.left[node];
                }
            }
            if bound != NIL && !less(&items[item], &items[bound]) {
                continue;
            }
            (parent, as_right)
        };
        if parent == rightmost && as_right {
            rightmost = item;
        }
        tree.insert(item, parent, as_right);
    }
    let mut order = Vec::with_capacity(n);
    let (mut stack, mut node) = (Vec::new(), tree.root);
    while node != NIL || !stack.is_empty() {
        while node != NIL {
            stack.push(node);
            node = tree.left[node];
        }
        let top = stack.pop().expect("a node on the stack");
        order.push(top);
        node = tree.right[top];
    }
    let mut slots: Vec<Option<T>> = items.into_iter().map(Some).collect();
    order.into_iter().map(|index| slots[index].take().expect("each node once")).collect()
}

const NIL: usize = usize::MAX;

struct RbTree {
    root: usize,
    parent: Vec<usize>,
    left: Vec<usize>,
    right: Vec<usize>,
    red: Vec<bool>,
}

impl RbTree {
    fn is_red(&self, node: usize) -> bool {
        node != NIL && self.red[node]
    }

    fn put_in_place_of(&mut self, old: usize, new: usize) {
        let parent = self.parent[old];
        self.parent[new] = parent;
        if parent == NIL {
            self.root = new;
        } else if self.left[parent] == old {
            self.left[parent] = new;
        } else {
            self.right[parent] = new;
        }
        self.parent[old] = new;
    }

    fn rotate_left(&mut self, node: usize) {
        let pivot = self.right[node];
        self.right[node] = self.left[pivot];
        if self.left[pivot] != NIL {
            self.parent[self.left[pivot]] = node;
        }
        self.put_in_place_of(node, pivot);
        self.left[pivot] = node;
    }

    fn rotate_right(&mut self, node: usize) {
        let pivot = self.left[node];
        self.left[node] = self.right[pivot];
        if self.right[pivot] != NIL {
            self.parent[self.right[pivot]] = node;
        }
        self.put_in_place_of(node, pivot);
        self.right[pivot] = node;
    }

    fn insert(&mut self, node: usize, parent: usize, as_right: bool) {
        self.parent[node] = parent;
        self.red[node] = true;
        if parent == NIL {
            self.root = node;
        } else if as_right {
            self.right[parent] = node;
        } else {
            self.left[parent] = node;
        }
        let mut node = node;
        while self.is_red(self.parent[node]) {
            let parent = self.parent[node];
            let grandparent = self.parent[parent];
            let parent_is_left = self.left[grandparent] == parent;
            let uncle = if parent_is_left { self.right[grandparent] } else { self.left[grandparent] };
            if self.is_red(uncle) {
                self.red[parent] = false;
                self.red[uncle] = false;
                self.red[grandparent] = true;
                node = grandparent;
                continue;
            }
            if parent_is_left && node == self.right[parent] {
                node = parent;
                self.rotate_left(node);
            } else if !parent_is_left && node == self.left[parent] {
                node = parent;
                self.rotate_right(node);
            }
            let parent = self.parent[node];
            let grandparent = self.parent[parent];
            self.red[parent] = false;
            self.red[grandparent] = true;
            if parent_is_left {
                self.rotate_right(grandparent);
            } else {
                self.rotate_left(grandparent);
            }
        }
        let root = self.root;
        self.red[root] = false;
    }
}

pub fn str_num_cmp(a: &str, b: &str) -> i32 {
    let s1: Vec<char> = a.chars().collect();
    let s2: Vec<char> = b.chars().collect();
    let (mut i, mut j) = (0, 0);
    while i < s1.len() && j < s2.len() {
        let mut c1 = s1[i];
        let mut c2 = s2[j];
        if c1.is_ascii_digit() && c2.is_ascii_digit() {
            let mut nb1: i32 = 0;
            let mut nb2: i32 = 0;
            loop {
                nb1 = nb1.wrapping_mul(10).wrapping_add(s1[i] as i32 - '0' as i32);
                i += 1;
                if !(i < s1.len() && s1[i].is_ascii_digit()) {
                    break;
                }
            }
            loop {
                nb2 = nb2.wrapping_mul(10).wrapping_add(s2[j] as i32 - '0' as i32);
                j += 1;
                if !(j < s2.len() && s2[j].is_ascii_digit()) {
                    break;
                }
            }
            if nb1 < nb2 {
                return -1;
            }
            if nb1 > nb2 {
                return 1;
            }
            c1 = s1.get(i).copied().unwrap_or('\0');
            c2 = s2.get(j).copied().unwrap_or('\0');
        }
        if c1 < c2 {
            return -1;
        }
        if c1 > c2 {
            return 1;
        }
        if i < s1.len() {
            i += 1;
        }
        if j < s2.len() {
            j += 1;
        }
    }
    if i == s1.len() && j != s2.len() {
        -1
    } else if i != s1.len() && j == s2.len() {
        1
    } else {
        0
    }
}
