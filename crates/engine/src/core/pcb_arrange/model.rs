const CELL: f64 = 0.25;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Rect {
    pub x1: f64,
    pub y1: f64,
    pub x2: f64,
    pub y2: f64,
}

impl Rect {
    pub fn turned(self, turns: u8) -> Rect {
        let (a, b) = (turn([self.x1, self.y1], turns), turn([self.x2, self.y2], turns));
        Rect { x1: a[0].min(b[0]), y1: a[1].min(b[1]), x2: a[0].max(b[0]), y2: a[1].max(b[1]) }
    }

    pub fn at(self, [x, y]: [f64; 2]) -> Rect {
        Rect { x1: self.x1 + x, y1: self.y1 + y, x2: self.x2 + x, y2: self.y2 + y }
    }

    pub fn overlap(&self, other: &Rect, gap: f64) -> f64 {
        let x = self.x2.min(other.x2) - self.x1.max(other.x1) + gap;
        let y = self.y2.min(other.y2) - self.y1.max(other.y1) + gap;
        if x > 0.0 && y > 0.0 { x.min(y) } else { 0.0 }
    }

    pub fn side(&self, side: u8) -> f64 {
        [self.y1, self.x1, self.y2, self.x2][usize::from(side)]
    }
}

pub fn turn([x, y]: [f64; 2], turns: u8) -> [f64; 2] {
    match turns {
        0 => [x, y],
        1 => [y, -x],
        2 => [-x, -y],
        _ => [-y, x],
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Edge {
    None,
    Any,
    Faces(u8),
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Block {
    pub rects: Vec<Rect>,
    pub body: Rect,
    pub sides: [bool; 2],
    pub edge: Edge,
    pub pads: Vec<(usize, [f64; 2])>,
    pub busy: bool,
    pub copper: Vec<Rect>,
    pub printed: bool,
    pub movable: bool,
    pub at: [f64; 2],
    pub area: Option<Rect>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Near {
    pub block: usize,
    pub pad: usize,
    pub host: usize,
    pub host_pad: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Problem {
    pub blocks: Vec<Block>,
    pub weights: Vec<f64>,
    pub connections: usize,
    pub near: Vec<Near>,
    pub outline: Vec<Vec<[f64; 2]>>,
    pub margin: f64,
    pub gap: f64,
    pub copper: Option<Copper>,
    pub thorough: bool,
    pub batch: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Copper {
    origin: [f64; 2],
    size: [usize; 2],
    cells: [Vec<u32>; 3],
}

impl Copper {
    pub fn new(outline: &[Vec<[f64; 2]>], strips: &[([bool; 3], [[f64; 2]; 2], f64)]) -> Copper {
        let points = || outline.iter().flatten();
        let origin = [0, 1].map(|axis| points().map(|point| point[axis]).fold(f64::MAX, f64::min));
        let size = [0, 1].map(|axis| ((points().map(|point| point[axis]).fold(f64::MIN, f64::max) - origin[axis]) / CELL).ceil().max(1.0) as usize + 1);
        let mut cells = [(); 3].map(|()| vec![0; size[0] * size[1]]);
        for (levels, [from, to], width) in strips {
            let steps = ((to[0] - from[0]).hypot(to[1] - from[1]) / CELL).ceil().max(1.0) as usize;
            for step in 0..=steps {
                let part = step as f64 / steps as f64;
                let span = [0, 1].map(|axis| {
                    let at = (from[axis] + (to[axis] - from[axis]) * part - origin[axis]) / CELL;
                    let reach = width / 2.0 / CELL;
                    ((at - reach).ceil().max(1.0) as usize, (at + reach).ceil().max(0.0) as usize)
                });
                for y in span[1].0..=span[1].1.min(size[1] - 1) {
                    for x in span[0].0..=span[0].1.min(size[0] - 1) {
                        for level in (0..3).filter(|&level| levels[level]) {
                            cells[level][y * size[0] + x] = 1;
                        }
                    }
                }
            }
        }
        for level in &mut cells {
            for y in 1..size[1] {
                let mut row = 0;
                for x in 0..size[0] {
                    row += level[y * size[0] + x];
                    level[y * size[0] + x] = row + level[(y - 1) * size[0] + x];
                }
            }
        }
        Copper { origin, size, cells }
    }

    pub fn under(&self, rect: &Rect, sides: [bool; 2]) -> f64 {
        let at = |value: f64, axis: usize| (((value - self.origin[axis]) / CELL).round().max(0.0) as usize).min(self.size[axis] - 1);
        let (x1, y1, x2, y2) = (at(rect.x1, 0), at(rect.y1, 1), at(rect.x2, 0), at(rect.y2, 1));
        let count = |cells: &[u32]| {
            let sum = |x: usize, y: usize| cells[y * self.size[0] + x];
            sum(x2, y2) + sum(x1, y1) - sum(x1, y2) - sum(x2, y1)
        };
        let levels = [sides[0], sides[1], sides[0] && sides[1]];
        f64::from(self.cells.iter().zip(levels).filter(|(_, wanted)| *wanted).map(|(cells, _)| count(cells)).sum::<u32>()) * CELL * CELL
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Seat {
    pub at: [f64; 2],
    pub turns: u8,
}

#[derive(Debug, Clone)]
pub(super) struct Solved {
    pub seats: Vec<Seat>,
    pub left: Vec<usize>,
    pub wire: [f64; 2],
    pub crossings: [usize; 2],
}
