use super::super::fit::{cross, dot, leaves, sub};
use super::{Point, Pose, Solid, Tree, Triangle};

fn add(a: Point, b: Point, k: f64) -> Point {
    std::array::from_fn(|i| a[i] + b[i] * k)
}

#[derive(Clone, Copy)]
pub(super) struct Transform {
    at: Point,
    axes: [Point; 3],
}

impl Transform {
    pub fn new(pose: Pose) -> Self {
        Self {
            at: pose.at,
            axes: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]].map(|p| pose.turn_only(p)),
        }
    }
    pub fn model(m: &kelvin_engine::pcb::model3d::placement::ModelInstance) -> Self {
        let axis = m.rotation_axis;
        let (s, c) = m.rotation_angle.sin_cos();
        let axes = std::array::from_fn(|i| {
            let mut p = [0.; 3];
            p[i] = m.scale[i];
            let normal = cross(axis, p);
            let axial = dot(axis, p) * (1. - c);
            std::array::from_fn(|j| p[j] * c + normal[j] * s + axis[j] * axial)
        });
        Self {
            at: m.translation,
            axes,
        }
    }
    pub fn placed(self, pose: Pose) -> Self {
        Self {
            at: pose.place(self.at),
            axes: self.axes.map(|a| pose.turn_only(a)),
        }
    }
    pub fn world(self, p: Point) -> Point {
        let [a, b, c] = self.axes;
        add(add(add(self.at, a, p[0]), b, p[1]), c, p[2])
    }
    fn local(self, p: Point) -> Point {
        self.axes.map(|a| dot(a, sub(p, self.at)) / dot(a, a))
    }
}

#[derive(Clone, Copy)]
pub(super) struct Node<'a> {
    tree: &'a Tree,
    tris: &'a [Triangle],
    map: Transform,
    pub low: Point,
    pub high: Point,
}

impl<'a> Node<'a> {
    pub fn new(mesh: &'a Solid, map: Transform) -> Self {
        Self::of(&mesh.tree, &mesh.tris, map)
    }
    fn of(tree: &'a Tree, tris: &'a [Triangle], map: Transform) -> Self {
        let size = sub(tree.high, tree.low);
        let center = map.world(add(tree.low, size, 0.5));
        let r = std::array::from_fn(|i| (0..3).map(|j| map.axes[j][i].abs() * size[j] * 0.5).sum());
        Self {
            tree,
            tris,
            map,
            low: sub(center, r),
            high: add(center, r, 1.),
        }
    }
    fn children(self) -> Option<[Self; 2]> {
        let branches = self.tree.children.as_ref()?;
        let (a, b) = self.tris.split_at(self.tris.len() / 2);
        Some([
            Self::of(&branches[0], a, self.map),
            Self::of(&branches[1], b, self.map),
        ])
    }
    pub fn vertices(self) -> impl Iterator<Item = Point> + 'a {
        self.tris.iter().flatten().map(move |&p| self.map.world(p))
    }
    pub fn gap2(self, b: Self) -> f64 {
        let v = std::array::from_fn(|i| {
            (self.low[i] - b.high[i])
                .max(b.low[i] - self.high[i])
                .max(0.)
        });
        dot(v, v)
    }
    fn inside(self, b: Self, other: &Solid) -> Option<Point> {
        self.tris.iter().map(|t| self.map.world(t[0])).find(|&p| {
            if !(0..3).all(|i| p[i] > b.low[i] && p[i] < b.high[i]) {
                return false;
            }
            let q = b.map.local(p);
            [(0, 1.), (0, -1.), (1, 1.), (2, 1.)]
                .into_iter()
                .all(|(i, s)| leaves(other, q, i, s))
        })
    }
    pub fn measure(self, b: Self, a_mesh: &Solid, b_mesh: &Solid, limit: f64) -> Nearest {
        let mut best = Nearest {
            squared: limit,
            points: [[0.; 3]; 2],
        };
        search(self, b, &mut best);
        if best.squared > 1e-16
            && self.gap2(b) < 1e-16
            && let Some(p) = self.inside(b, b_mesh).or_else(|| b.inside(self, a_mesh))
        {
            return Nearest {
                squared: 0.,
                points: [p, p],
            };
        }
        best
    }
}

pub(super) struct Nearest {
    pub squared: f64,
    pub points: [Point; 2],
}

fn search(a: Node, b: Node, best: &mut Nearest) {
    if best.squared <= 1e-16 || a.gap2(b) >= best.squared {
        return;
    }
    let mut pairs = if a.tris.len() >= b.tris.len()
        && let Some(c) = a.children()
    {
        c.map(|n| (n, b))
    } else if let Some(c) = b.children() {
        c.map(|n| (a, n))
    } else {
        for t in a.tris {
            let p = t.map(|v| a.map.world(v));
            for u in b.tris {
                let q = u.map(|v| b.map.world(v));
                best.triangles(p, q);
                if best.squared <= 1e-16 {
                    return;
                }
            }
        }
        return;
    };
    if pairs[0].0.gap2(pairs[0].1) > pairs[1].0.gap2(pairs[1].1) {
        pairs.swap(0, 1);
    }
    for (l, r) in pairs {
        search(l, r, best);
    }
}

fn edges([a, b, c]: Triangle) -> [(Point, Point); 3] {
    [(a, b), (b, c), (c, a)]
}

impl Nearest {
    fn update(&mut self, a: Point, b: Point) {
        let v = sub(a, b);
        let d = dot(v, v);
        if d < self.squared {
            self.squared = d;
            self.points = [a, b];
        }
    }
    fn triangles(&mut self, a: Triangle, b: Triangle) {
        for (p, q, swap) in [(a, b, false), (b, a, true)] {
            let n = cross(sub(q[1], q[0]), sub(q[2], q[0]));
            let n2 = dot(n, n);
            if n2 < 1e-30 {
                continue;
            }
            let inside = |x| {
                edges(q)
                    .into_iter()
                    .all(|(u, v)| dot(n, cross(sub(v, u), sub(x, u))) >= -1e-12 * n2)
            };
            for (x, y) in edges(p) {
                let h = dot(n, sub(x, q[0]));
                let k = dot(n, sub(y, q[0]));
                if h * k <= 0. && h != k {
                    let hit = add(x, sub(y, x), h / (h - k));
                    if inside(hit) {
                        self.update(hit, hit);
                        return;
                    }
                }
                if h * h < self.squared * n2 && inside(x) {
                    let foot = add(x, n, -h / n2);
                    if swap {
                        self.update(foot, x);
                    } else {
                        self.update(x, foot);
                    }
                }
            }
        }
        for (x, y) in edges(a) {
            let u = sub(y, x);
            let uu = dot(u, u);
            for (p, q) in edges(b) {
                let v = sub(q, p);
                let w = sub(x, p);
                let (vv, uv, uw, vw) = (dot(v, v), dot(u, v), dot(u, w), dot(v, w));
                let det = uu * vv - uv * uv;
                let mut s = if det > 0. {
                    ((uv * vw - vv * uw) / det).clamp(0., 1.)
                } else {
                    0.
                };
                let t = ((uv * s + vw) / vv).clamp(0., 1.);
                s = ((uv * t - uw) / uu).clamp(0., 1.);
                self.update(add(x, u, s), add(p, v, t));
            }
        }
    }
}
