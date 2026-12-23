use crate::geom::shape_poly_set::ShapePolySet;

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
    let count = edges.len();
    if count > 2 && edges[count - 1] - edges[count - 2] < fine / 2.0 {
        edges.remove(count - 2);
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

    pub fn cell_at(&self, x: f64, y: f64) -> usize {
        find(&self.ys, y) * self.columns() + find(&self.xs, x)
    }

    pub fn size(&self, index: usize) -> (f64, f64) {
        let (column, row) = (index % self.columns(), index / self.columns());
        (self.xs[column + 1] - self.xs[column], self.ys[row + 1] - self.ys[row])
    }

    pub fn centre(&self, index: usize) -> (f64, f64) {
        let (column, row) = (index % self.columns(), index / self.columns());
        ((self.xs[column] + self.xs[column + 1]) / 2.0, (self.ys[row] + self.ys[row + 1]) / 2.0)
    }

    pub fn coverage(&self, polygons: &ShapePolySet) -> Vec<f64> {
        let columns = self.columns();
        let mut crossings: Vec<Vec<f64>> = vec![Vec::new(); self.rows() * LINES];
        let heights: Vec<f64> = (0..self.rows())
            .flat_map(|row| {
                let (top, height) = (self.ys[row], self.ys[row + 1] - self.ys[row]);
                (0..LINES).map(move |line| top + (line as f64 + 0.5) * height / LINES as f64)
            })
            .collect();
        for outline in 0..polygons.outline_count() {
            let holes = (0..polygons.hole_count(outline)).map(|hole| polygons.chole(outline, hole));
            for chain in std::iter::once(polygons.coutline(outline)).chain(holes) {
                let points = chain.cpoints();
                for (index, &from) in points.iter().enumerate() {
                    let to = points[(index + 1) % points.len()];
                    let (x0, y0, x1, y1) = (f64::from(from.x), f64::from(from.y), f64::from(to.x), f64::from(to.y));
                    if y0 == y1 {
                        continue;
                    }
                    let first = heights.partition_point(|&y| y < y0.min(y1));
                    for (at, &y) in heights.iter().enumerate().skip(first).take_while(|(_, y)| **y < y0.max(y1)) {
                        crossings[at].push(x0 + (x1 - x0) * (y - y0) / (y1 - y0));
                    }
                }
            }
        }
        let mut covered = vec![0.0; self.cells()];
        for (line, found) in crossings.iter_mut().enumerate() {
            found.sort_by(f64::total_cmp);
            let row = (line / LINES) * columns;
            for span in found.chunks_exact(2) {
                for column in find(&self.xs, span[0])..=find(&self.xs, span[1]) {
                    let (left, right) = (self.xs[column], self.xs[column + 1]);
                    let inside = (span[1].min(right) - span[0].max(left)).max(0.0);
                    covered[row + column] += inside / (right - left) / LINES as f64;
                }
            }
        }
        covered
    }
}
