use std::ops::{Index, IndexMut};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(in crate::xray) struct Unknown(u32);

impl Unknown {
    pub(super) fn nth(number: usize) -> Unknown {
        Unknown(u32::try_from(number).expect("a board has fewer than 2^32 unknowns"))
    }

    fn slot(self) -> usize {
        self.0 as usize
    }
}

#[derive(Debug, Clone)]
pub(in crate::xray) struct PerUnknown<T>(Vec<T>);

impl<T> PerUnknown<T> {
    pub(super) fn of(count: usize, value: impl FnMut(Unknown) -> T) -> PerUnknown<T> {
        PerUnknown((0..count).map(Unknown::nth).map(value).collect())
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = (Unknown, &T)> {
        self.0.iter().enumerate().map(|(number, value)| (Unknown::nth(number), value))
    }
}

impl<T: Clone> PerUnknown<T> {
    pub(super) fn filled(count: usize, value: T) -> PerUnknown<T> {
        PerUnknown(vec![value; count])
    }
}

impl<T> Index<Unknown> for PerUnknown<T> {
    type Output = T;

    fn index(&self, at: Unknown) -> &T {
        &self.0[at.slot()]
    }
}

impl<T> IndexMut<Unknown> for PerUnknown<T> {
    fn index_mut(&mut self, at: Unknown) -> &mut T {
        &mut self.0[at.slot()]
    }
}

pub(super) struct Joined(Vec<usize>);

impl Joined {
    pub(super) fn new(count: usize) -> Joined {
        Joined((0..count).collect())
    }

    pub(super) fn find(&mut self, mut item: usize) -> usize {
        while self.0[item] != item {
            self.0[item] = self.0[self.0[item]];
            item = self.0[item];
        }
        item
    }

    pub(super) fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.find(a), self.find(b));
        self.0[a.max(b)] = a.min(b);
    }

    pub(super) fn join_unknowns(&mut self, a: Unknown, b: Unknown) {
        self.join(a.slot(), b.slot());
    }

    pub(super) fn root(&mut self, unknown: Unknown) -> Unknown {
        Unknown::nth(self.find(unknown.slot()))
    }
}
