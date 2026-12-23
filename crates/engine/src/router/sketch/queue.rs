// Port of Backplane KiCad bp.17.3 pcbnew/router/pns_sketch_router.cpp (OPEN_ENTRY, OPEN_CMP), with the heap of
// libstdc++'s std::priority_queue, whose order of equal entries decides between equally long routes.

pub(super) const GOAL: u32 = u32::MAX;

#[derive(Clone, Copy)]
pub(super) struct OpenEntry {
    pub f: f32,
    pub g: f32,
    pub rec: u32,
}

fn after(a: &OpenEntry, b: &OpenEntry) -> bool {
    if a.f != b.f { a.f > b.f } else { a.g < b.g }
}

#[derive(Default)]
pub(super) struct OpenQueue {
    heap: Vec<OpenEntry>,
}

impl OpenQueue {
    fn sift_up(&mut self, mut hole: usize, value: OpenEntry) {
        while hole > 0 {
            let parent = (hole - 1) / 2;
            if !after(&self.heap[parent], &value) {
                break;
            }
            self.heap[hole] = self.heap[parent];
            hole = parent;
        }
        self.heap[hole] = value;
    }

    pub fn push(&mut self, value: OpenEntry) {
        self.heap.push(value);
        self.sift_up(self.heap.len() - 1, value);
    }

    pub fn pop(&mut self) -> Option<OpenEntry> {
        let value = self.heap.pop()?;
        let Some(&top) = self.heap.first() else { return Some(value) };
        let len = self.heap.len();
        let mut hole = 0;
        let mut child = 0;
        while child < (len - 1) / 2 {
            child = 2 * (child + 1);
            if after(&self.heap[child], &self.heap[child - 1]) {
                child -= 1;
            }
            self.heap[hole] = self.heap[child];
            hole = child;
        }
        if len % 2 == 0 && child == (len - 2) / 2 {
            child = 2 * child + 1;
            self.heap[hole] = self.heap[child];
            hole = child;
        }
        self.sift_up(hole, value);
        Some(top)
    }
}
