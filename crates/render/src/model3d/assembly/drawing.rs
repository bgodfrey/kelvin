use super::super::{
    encode_png,
    fit::{cross, dot, sub},
};
use super::{Assembly, Place, Point, Scene, Shot, Triangle};

struct Frame {
    width: usize,
    height: usize,
    depth: Vec<f32>,
    rgba: Vec<u8>,
}

impl Frame {
    fn draw(&mut self, [a, b, c]: Triangle, color: [u8; 3]) {
        let e = sub(b, a);
        let f = sub(c, a);
        let n = cross(e, f);
        if n[2].abs() < 1e-10 {
            return;
        }
        let light = 0.71 + 0.39 * dot(n, [-0.38, -0.52, 0.76]) * n[2].signum() / dot(n, n).sqrt();
        let rgb = color.map(|v| (f64::from(v) * light) as u8);
        let span = |i: usize, limit: usize| {
            (a[i].min(b[i]).min(c[i]).ceil() as usize)
                ..((a[i].max(b[i]).max(c[i]) as usize)
                    .saturating_add(1)
                    .min(limit))
        };
        for y in span(1, self.height) {
            let dy = y as f64 - a[1];
            for x in span(0, self.width) {
                let dx = x as f64 - a[0];
                let u = (dx * f[1] - dy * f[0]) / n[2];
                let v = (dy * e[0] - dx * e[1]) / n[2];
                if u < -1e-8 || v < -1e-8 || u + v > 1.00000001 {
                    continue;
                }
                let z = (a[2] + u * e[2] + v * f[2]) as f32;
                let i = y * self.width + x;
                if z > self.depth[i] {
                    self.depth[i] = z;
                    self.rgba[4 * i..4 * i + 3].copy_from_slice(&rgb);
                }
            }
        }
    }

    fn shade(&mut self) {
        let w = self.width;
        let r = (w.min(self.height) / 160).max(1);
        for y in r..self.height.saturating_sub(r) {
            for x in r..w.saturating_sub(r) {
                let i = y * w + x;
                if !self.depth[i].is_finite() {
                    continue;
                }
                let mut shade = 0.;
                for d in [r, r * w, r * (w - 1), r * (w + 1)] {
                    for j in [i - d, i + d] {
                        let dz = self.depth[j] - self.depth[i];
                        if dz > r as f32 * 0.55 {
                            shade += 0.055;
                        }
                    }
                }
                for v in &mut self.rgba[4 * i..4 * i + 3] {
                    *v = (f32::from(*v) * (1. - shade)) as u8;
                }
            }
        }
    }
}

impl Scene {
    pub fn rgba(&self, assembly: &Assembly, shot: &Shot) -> Result<Vec<u8>, String> {
        self.rgba_projected(assembly, shot, &mut [])
    }

    pub fn rgba_projected(
        &self,
        assembly: &Assembly,
        shot: &Shot,
        points: &mut [Point],
    ) -> Result<Vec<u8>, String> {
        self.viewport(assembly, shot, points, 1., [0.; 2], None)
    }

    pub fn viewport(
        &self,
        assembly: &Assembly,
        shot: &Shot,
        points: &mut [Point],
        zoom: f64,
        pan: [f64; 2],
        fixed: Option<[Point; 4]>,
    ) -> Result<Vec<u8>, String> {
        let (w, h) = shot.size;
        if w == 0 || h == 0 || u64::from(w) * u64::from(h) > 40_000_000 {
            return Err("Choose a picture size between 1 and 40 million pixels.".into());
        }
        let (s, c) = f64::from(shot.turn_degrees).to_radians().sin_cos();
        let (t, d) = f64::from(shot.tilt_degrees).to_radians().sin_cos();
        let view = move |[x, y, z]: Point| {
            let v = s * x + c * y;
            [c * x - s * y, -d * v - t * z, -t * v + d * z]
        };
        let mut low = [f64::INFINITY; 2];
        let mut high = [f64::NEG_INFINITY; 2];
        let mut draws = Vec::new();
        let mut stack = Vec::new();
        for body in &self.bodies {
            let Some(mut pose) = body.pose(assembly) else {
                continue;
            };
            let matches = |ids: &[String]| {
                ids.iter().any(|id| {
                    id == body.id() || matches!(&body.place, Place::Part(p) if id == &p.to_string())
                })
            };
            if matches(&shot.hidden) {
                continue;
            }
            let level = stack
                .iter()
                .position(|id| *id == body.id())
                .unwrap_or_else(|| {
                    stack.push(body.id());
                    stack.len() - 1
                });
            pose.at[2] += shot.apart * level as f64;
            let map = body.transform(pose);
            let project = move |p: Point| view(map.world(p));
            let tree = &body.mesh.tree;
            for bits in 0..8 {
                let p = project(std::array::from_fn(|i| {
                    if bits & (1 << i) == 0 {
                        tree.low[i]
                    } else {
                        tree.high[i]
                    }
                }));
                for i in 0..2 {
                    low[i] = low[i].min(p[i]);
                    high[i] = high[i].max(p[i]);
                }
            }
            let color = if shot.marked.is_empty() {
                body.color
            } else if matches(&shot.marked) {
                [246, 147, 44]
            } else {
                body.color.map(|v| 128 + v / 3)
            };
            draws.push((body, project, color));
        }
        if draws.is_empty() {
            return Err("Show a board or a case piece to draw the assembly.".into());
        }
        let width = w as usize;
        let height = h as usize;
        let mut frame = Frame {
            width,
            height,
            depth: vec![f32::NEG_INFINITY; width * height],
            rgba: [247, 248, 250, 255].repeat(width * height),
        };
        let scale =
            zoom * 0.9 * (f64::from(w) / (high[0] - low[0])).min(f64::from(h) / (high[1] - low[1]));
        let (scale, offset) = if let Some([o, x, y, _]) = fixed {
            ((x[0] - o[0]).hypot(y[0] - o[0]), [o[0], o[1]])
        } else {
            let offset = std::array::from_fn(|i| {
                [f64::from(w), f64::from(h)][i] * (0.5 + pan[i]) - (low[i] + high[i]) * scale / 2.
            });
            (scale, offset)
        };
        let screen = |[x, y, z]: Point| [x * scale + offset[0], y * scale + offset[1], z * scale];
        for p in points {
            *p = screen(view(*p));
        }
        for (body, project, color) in draws {
            if let Place::Board(id) = &body.place
                && let Some(tris) = self.surfaces.get(id)
            {
                for (tri, rgb) in tris {
                    frame.draw(tri.map(|p| screen(project(p))), *rgb);
                }
            }
            for tri in &body.mesh.tris {
                frame.draw(tri.map(|p| screen(project(p))), color);
            }
        }
        if fixed.is_none() {
            frame.shade();
        }
        Ok(frame.rgba)
    }

    pub fn picture(&self, assembly: &Assembly, shot: &Shot) -> Result<Vec<u8>, String> {
        let mut large = shot.clone();
        if u64::from(shot.size.0) * u64::from(shot.size.1) <= 10_000_000
            && shot.size.0 != 0
            && shot.size.1 != 0
        {
            large.size = (shot.size.0 * 2, shot.size.1 * 2);
        }
        let rgba = self.rgba(assembly, &large)?;
        if large.size == shot.size {
            return Ok(encode_png(&rgba, shot.size));
        }
        let image = image::RgbaImage::from_raw(large.size.0, large.size.1, rgba)
            .expect("four bytes per pixel");
        let small = image::imageops::resize(
            &image,
            shot.size.0,
            shot.size.1,
            image::imageops::FilterType::Triangle,
        );
        Ok(encode_png(&small, shot.size))
    }
}

impl Scene {
    pub fn with_layers(mut self, loaded: &super::Loaded) -> Self {
        use crate::export::board3d;
        use kelvin_engine::pcb::export::Reporter;
        for (id, one) in &loaded.boards {
            let mut status = Reporter::default();
            let Ok(adapter) =
                board3d::adapter(&one.board, one.project.as_deref(), true, &mut status)
            else {
                continue;
            };
            let Ok(shape) = board3d::shape(&adapter, &mut status) else {
                continue;
            };
            let tris = self.surfaces.entry(id.clone()).or_default();
            let half = f64::from(one.board.design.board_thickness) / 2e6;
            for (face, sign) in [(shape.front, 1.), (shape.back, -1.)] {
                let rgb = |v: [f32; 3]| v.map(|c| (c * 255.) as u8);
                let mut metal = face.copper.clone();
                metal.boolean_intersection(&face.openings);
                metal.boolean_add(&face.exposed);
                for (mut poly, level, color) in [
                    (face.copper, 1., [56, 151, 122]),
                    (metal, 2., rgb(shape.finish_colour)),
                    (face.silk, 3., rgb(face.silk_colour)),
                ] {
                    poly.boolean_intersection(&shape.substrate);
                    poly.boolean_subtract(&shape.holes);
                    poly.cache_triangulation(false, false);
                    for index in 0..poly.triangulated_poly_count() {
                        let flat = poly.triangulated_polygon(index as i32);
                        for i in 0..flat.get_triangle_count() {
                            let (a, b, c) = flat.get_triangle(i);
                            tris.push((
                                [a, b, c].map(|p| {
                                    [
                                        f64::from(p.x) / 1e6,
                                        -f64::from(p.y) / 1e6,
                                        sign * (half + level * 0.005),
                                    ]
                                }),
                                color,
                            ));
                        }
                    }
                }
            }
        }
        self
    }
}
