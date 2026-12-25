use kelvin_engine::geom::shape_poly_set::ShapePolySet;
use kelvin_engine::geom::V2;
use rayon::prelude::*;

const BAND_ROWS: usize = 32;

#[derive(Clone, Copy, Debug)]
pub struct Grid {
    pub width: usize,
    pub height: usize,
    pub origin: [f64; 2],
    pub extent: [f64; 2],
}

impl Grid {
    pub fn new(min: [f64; 2], [max_x, max_y]: [f64; 2], pixels_per_mm: f64, longest: usize) -> Grid {
        let extent = [(max_x - min[0]).max(1.0), (max_y - min[1]).max(1.0)];
        let scale = (pixels_per_mm / 1e6).min(longest as f64 / extent[0].max(extent[1]));
        let [size_w, size_h] = extent.map(|length| ((length * scale).round() as usize).clamp(4, longest));
        Grid { width: size_w, height: size_h, origin: min, extent }
    }

    pub fn pixel(&self, point: V2) -> [f32; 2] {
        [((f64::from(point.x) - self.origin[0]) / self.extent[0] * self.width as f64) as f32, ((f64::from(point.y) - self.origin[1]) / self.extent[1] * self.height as f64) as f32]
    }

    pub fn uv(&self, point: V2) -> [f32; 2] {
        [((f64::from(point.x) - self.origin[0]) / self.extent[0]) as f32, ((f64::from(point.y) - self.origin[1]) / self.extent[1]) as f32]
    }

    pub fn pixel_size_um(&self) -> f32 {
        (self.extent[0] / self.width as f64 / 1e3) as f32
    }
}

#[derive(Clone, Copy)]
struct Edge {
    top: [f32; 2],
    bottom: [f32; 2],
    winding: f32,
}

fn edges(set: &ShapePolySet, grid: &Grid) -> Vec<Edge> {
    let mut edges = Vec::new();
    for polygon in set.cpolygons() {
        for (ring_index, ring) in polygon.iter().enumerate() {
            let points: Vec<[f32; 2]> = ring.cpoints().iter().map(|p| grid.pixel(*p)).collect();
            if points.len() < 3 {
                continue;
            }
            let area: f64 = points.iter().zip(points.iter().cycle().skip(1)).map(|(a, b)| f64::from(a[0]) * f64::from(b[1]) - f64::from(b[0]) * f64::from(a[1])).sum();
            let wanted = if ring_index == 0 { 1.0 } else { -1.0 };
            let flip = if area.signum() == wanted { 1.0 } else { -1.0 };
            for (a, b) in points.iter().zip(points.iter().cycle().skip(1)) {
                if a[1] == b[1] {
                    continue;
                }
                let (top, bottom, direction) = if a[1] < b[1] { (*a, *b, 1.0) } else { (*b, *a, -1.0) };
                edges.push(Edge { top, bottom, winding: direction * flip });
            }
        }
    }
    edges
}

fn deposit(row: &mut [f32], x0: f32, x1: f32, area: f32) {
    let width = row.len() - 1;
    let (low, high) = (x0.min(x1), x0.max(x1));
    let span = high - low;
    let mut start = low;
    loop {
        let end = if span > 0.0 { (start.floor() + 1.0).min(high) } else { high };
        let share = if span > 0.0 { area * (end - start) / span } else { area };
        let middle = (start + end) / 2.0;
        if middle <= 0.0 {
            row[0] += share;
        } else if middle < width as f32 {
            let cell = middle as usize;
            let offset = middle - cell as f32;
            row[cell] += share * (1.0 - offset);
            row[cell + 1] += share * offset;
        }
        if end >= high {
            break;
        }
        start = end;
    }
}

pub fn coverage(set: &ShapePolySet, grid: &Grid) -> Vec<u8> {
    let edges = edges(set, grid);
    let bands = grid.height.div_ceil(BAND_ROWS);
    let mut in_band: Vec<Vec<Edge>> = vec![Vec::new(); bands];
    for edge in edges {
        if edge.bottom[1] <= 0.0 || edge.top[1] >= grid.height as f32 {
            continue;
        }
        let first = edge.top[1].max(0.0) as usize / BAND_ROWS;
        let last = (edge.bottom[1] as usize).min(grid.height - 1) / BAND_ROWS;
        for band in &mut in_band[first..=last] {
            band.push(edge);
        }
    }
    let mut out = vec![0u8; grid.width * grid.height];
    out.par_chunks_mut(grid.width * BAND_ROWS).zip(in_band).enumerate().for_each(|(band, (pixels, edges))| {
        let rows = pixels.len() / grid.width;
        let mut accumulated = vec![0.0f32; (grid.width + 1) * rows];
        let first_row = band * BAND_ROWS;
        for edge in edges {
            let slope = (edge.bottom[0] - edge.top[0]) / (edge.bottom[1] - edge.top[1]);
            let from = (edge.top[1].max(first_row as f32) as usize).max(first_row);
            let to = (edge.bottom[1].ceil().max(0.0) as usize).min(first_row + rows);
            for row in from..to {
                let y0 = edge.top[1].max(row as f32);
                let y1 = edge.bottom[1].min(row as f32 + 1.0);
                if y1 <= y0 {
                    continue;
                }
                let x0 = edge.top[0] + slope * (y0 - edge.top[1]);
                let x1 = edge.top[0] + slope * (y1 - edge.top[1]);
                let start = (row - first_row) * (grid.width + 1);
                deposit(&mut accumulated[start..start + grid.width + 1], x0, x1, (y1 - y0) * edge.winding);
            }
        }
        for (row, line) in pixels.chunks_mut(grid.width).enumerate() {
            let mut sum = 0.0;
            for (pixel, value) in line.iter_mut().zip(&accumulated[row * (grid.width + 1)..]) {
                sum += value;
                *pixel = (sum.abs().min(1.0) * 255.0 + 0.5) as u8;
            }
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use kelvin_engine::geom::shape_line_chain::ShapeLineChain;

    fn area(pixels: &[u8]) -> f32 {
        pixels.iter().map(|&value| f32::from(value) / 255.0).sum()
    }

    fn ring(points: &[(i32, i32)]) -> ShapeLineChain {
        let mut chain = ShapeLineChain::new();
        for &(x, y) in points {
            chain.append(V2::new(x * 1_000, y * 1_000), false);
        }
        chain.set_closed(true);
        chain
    }

    #[test]
    fn the_coverage_of_a_square_with_a_hole_equals_its_area_in_pixels() {
        let grid = Grid::new([0.0, 0.0], [100_000.0, 80_000.0], 1_000.0, 4096);
        assert_eq!((grid.width, grid.height), (100, 80));
        let mut set = ShapePolySet::new();
        set.add_outline(&ring(&[(10, 10), (10, 70), (90, 70), (90, 10)]));
        set.add_hole(&ring(&[(20, 20), (30, 20), (30, 30), (20, 30)]), 0);
        let total = area(&coverage(&set, &grid));
        assert!((total - 4_700.0).abs() < 0.5, "{total}");
    }

    #[test]
    fn a_slanted_edge_gives_partial_pixels_and_a_shape_past_the_border_is_clipped() {
        let grid = Grid::new([0.0, 0.0], [10_000.0, 10_000.0], 1_000.0, 4096);
        let mut set = ShapePolySet::new();
        set.add_outline(&ring(&[(-5, -5), (15, -5), (-5, 15)]));
        let pixels = coverage(&set, &grid);
        let total = area(&pixels);
        assert!((total - 50.0).abs() < 0.5, "{total}");
        assert!(pixels[9].abs_diff(128) <= 1);
    }
}
