use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::vector2d::V2D;

const LINES: usize = 4;
const GROWTH: f64 = 1.25;

#[derive(Debug, Clone)]
pub struct Grid {
    pub xs: Vec<f64>,
    pub ys: Vec<f64>,
}

pub fn graded_edges(from: f64, to: f64, fine: f64, coarse: f64, hot: &[(f64, f64)]) -> Vec<f64> {
    let size_at = |at: f64| {
        let away = hot.iter().map(|&(start, end)| (start - at).max(at - end).max(0.0)).fold(f64::INFINITY, f64::min);
        (fine + away * (GROWTH - 1.0)).min(coarse)
    };
    let mut edges = vec![from];
    let mut at = from;
    while at < to {
        let step = size_at(at);
        at += step.min(size_at(at + step));
        edges.push(at.min(to));
    }
    if let [_, .., before, last] = edges[..]
        && last - before < fine / 2.0
    {
        edges.pop();
        edges.pop();
        edges.push(last);
    }
    edges
}

fn find(edges: &[f64], value: f64) -> usize {
    edges.partition_point(|&edge| edge <= value).saturating_sub(1).min(edges.len() - 2)
}

impl Grid {
    pub fn columns(&self) -> usize {
        self.xs.len() - 1
    }

    pub fn rows(&self) -> usize {
        self.ys.len() - 1
    }

    pub fn cells(&self) -> usize {
        self.columns() * self.rows()
    }

    pub fn cell_at(&self, at: V2D) -> usize {
        find(&self.ys, at.y) * self.columns() + find(&self.xs, at.x)
    }

    fn corners(&self, cell: usize) -> (V2D, V2D) {
        let (column, row) = (cell % self.columns(), cell / self.columns());
        (V2D::new(self.xs[column], self.ys[row]), V2D::new(self.xs[column + 1], self.ys[row + 1]))
    }

    pub fn size(&self, cell: usize) -> V2D {
        let (low, high) = self.corners(cell);
        high - low
    }

    pub fn centre(&self, cell: usize) -> V2D {
        let (low, high) = self.corners(cell);
        (low + high) / 2.0
    }

    pub fn coverage(&self, polygons: &ShapePolySet) -> Vec<f64> {
        let heights: Vec<f64> = self
            .ys
            .array_windows()
            .flat_map(|&[top, bottom]| (0..LINES).map(move |line| top + (line as f64 + 0.5) * (bottom - top) / LINES as f64))
            .collect();
        let mut crossings: Vec<Vec<f64>> = vec![Vec::new(); heights.len()];
        for outline in 0..polygons.outline_count() {
            let holes = (0..polygons.hole_count(outline)).map(|hole| polygons.chole(outline, hole));
            for chain in std::iter::once(polygons.coutline(outline)).chain(holes) {
                let points = chain.cpoints();
                for (from, to) in points.iter().zip(points.iter().cycle().skip(1)) {
                    let (from, to) = (from.to_v2d(), to.to_v2d());
                    if from.y == to.y {
                        continue;
                    }
                    let first = heights.partition_point(|&y| y < from.y.min(to.y));
                    for (&y, found) in heights[first..].iter().zip(&mut crossings[first..]).take_while(|(y, _)| **y < from.y.max(to.y)) {
                        found.push(from.x + (to.x - from.x) * (y - from.y) / (to.y - from.y));
                    }
                }
            }
        }
        let mut covered = vec![0.0; self.cells()];
        for (lines, covered) in crossings.chunks_exact_mut(LINES).zip(covered.chunks_exact_mut(self.columns())) {
            for found in lines {
                found.sort_by(f64::total_cmp);
                for &[from, to] in found.as_chunks().0 {
                    let columns = find(&self.xs, from)..=find(&self.xs, to);
                    for (&[left, right], covered) in self.xs[*columns.start()..].array_windows().zip(&mut covered[columns]) {
                        let inside = (to.min(right) - from.max(left)).max(0.0);
                        *covered += inside / (right - left) / LINES as f64;
                    }
                }
            }
        }
        covered
    }
}
