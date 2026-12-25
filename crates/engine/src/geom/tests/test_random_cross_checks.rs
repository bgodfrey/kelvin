use crate::geom::V2;
use crate::geom::shape::ShapeRef;
use crate::geom::shape_circle::ShapeCircle;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_rect::ShapeRect;
use crate::geom::shape_segment::ShapeSegment;

const ITERATIONS: usize = 4000;
const RANGE: i64 = 1_000_000;
const TOLERANCE: f64 = 2.0;

struct SplitMix64(u64);

impl SplitMix64 {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }

    fn range(&mut self, lo: i64, hi: i64) -> i32 {
        (lo + (self.next() % (hi - lo + 1) as u64) as i64) as i32
    }

    fn point(&mut self) -> V2 {
        V2::new(self.range(-RANGE, RANGE), self.range(-RANGE, RANGE))
    }
}

enum Owned {
    Segment(ShapeSegment),
    Circle(ShapeCircle),
    Chain(ShapeLineChain),
    Rect(ShapeRect),
}

struct Reference {
    skeleton: Vec<(V2, V2)>,
    radius: f64,
    solid: Option<(V2, V2)>,
}

fn random_shape(rng: &mut SplitMix64) -> (Owned, Reference) {
    match rng.next() % 4 {
        0 => {
            let (a, b) = (rng.point(), rng.point());
            let width = 2 * rng.range(0, 50_000);
            (Owned::Segment(ShapeSegment::new(a, b, width)), Reference { skeleton: vec![(a, b)], radius: (width / 2) as f64, solid: None })
        }
        1 => {
            let c = rng.point();
            let r = rng.range(1, 200_000);
            (Owned::Circle(ShapeCircle::new(c, r)), Reference { skeleton: vec![(c, c)], radius: r as f64, solid: None })
        }
        2 => {
            let n = rng.range(2, 5);
            let pts: Vec<V2> = (0..n).map(|_| rng.point()).collect();
            let skeleton = pts.windows(2).map(|w| (w[0], w[1])).collect();
            (Owned::Chain(ShapeLineChain::from_points(&pts, false)), Reference { skeleton, radius: 0.0, solid: None })
        }
        _ => {
            let p0 = rng.point();
            let (w, h) = (rng.range(1, 400_000), rng.range(1, 400_000));
            let p1 = V2::new(p0.x + w, p0.y + h);
            let corners = [p0, V2::new(p1.x, p0.y), p1, V2::new(p0.x, p1.y)];
            let skeleton = (0..4).map(|i| (corners[i], corners[(i + 1) % 4])).collect();
            (Owned::Rect(ShapeRect::from_pos_size(p0, w, h)), Reference { skeleton, radius: 0.0, solid: Some((p0, p1)) })
        }
    }
}

fn as_ref(shape: &Owned) -> ShapeRef<'_> {
    match shape {
        Owned::Segment(s) => ShapeRef::Segment(s),
        Owned::Circle(c) => ShapeRef::Circle(c),
        Owned::Chain(c) => ShapeRef::LineChain(c),
        Owned::Rect(r) => ShapeRef::Rect(r),
    }
}

fn point_seg_distance(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len_sq = dx * dx + dy * dy;
    let t = if len_sq == 0.0 { 0.0 } else { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len_sq).clamp(0.0, 1.0) };
    ((a.0 + t * dx - p.0).powi(2) + (a.1 + t * dy - p.1).powi(2)).sqrt()
}

fn f(p: V2) -> (f64, f64) {
    (p.x as f64, p.y as f64)
}

fn orient(a: V2, b: V2, c: V2) -> i128 {
    let v = (b.x as i128 - a.x as i128) * (c.y as i128 - a.y as i128) - (b.y as i128 - a.y as i128) * (c.x as i128 - a.x as i128);
    v.signum()
}

fn segments_cross(a: (V2, V2), b: (V2, V2)) -> bool {
    let (o1, o2) = (orient(a.0, a.1, b.0), orient(a.0, a.1, b.1));
    let (o3, o4) = (orient(b.0, b.1, a.0), orient(b.0, b.1, a.1));
    o1 * o2 < 0 && o3 * o4 < 0
}

fn seg_seg_distance(a: (V2, V2), b: (V2, V2)) -> f64 {
    if segments_cross(a, b) {
        return 0.0;
    }
    point_seg_distance(f(a.0), f(b.0), f(b.1))
        .min(point_seg_distance(f(a.1), f(b.0), f(b.1)))
        .min(point_seg_distance(f(b.0), f(a.0), f(a.1)))
        .min(point_seg_distance(f(b.1), f(a.0), f(a.1)))
}

fn inside_box(p: V2, solid: (V2, V2)) -> bool {
    p.x >= solid.0.x && p.x <= solid.1.x && p.y >= solid.0.y && p.y <= solid.1.y
}

fn contained(a: &Reference, b: &Reference) -> bool {
    let inside = |outer: &Reference, inner: &Reference| outer.solid.is_some_and(|s| inside_box(inner.skeleton[0].0, s));
    inside(a, b) || inside(b, a)
}

fn edge_distance(a: &Reference, b: &Reference) -> f64 {
    let mut d = f64::MAX;
    for &sa in &a.skeleton {
        for &sb in &b.skeleton {
            d = d.min(seg_seg_distance(sa, sb));
        }
    }
    (d - a.radius - b.radius).max(0.0)
}

#[test]
fn random_collision_matches_reference_distance() {
    let mut rng = SplitMix64(0x4b454c56494e);
    let mut collided = 0;
    for iteration in 0..ITERATIONS {
        let (sa, ra) = random_shape(&mut rng);
        let (sb, rb) = random_shape(&mut rng);
        let (a, b) = (as_ref(&sa), as_ref(&sb));
        let edge = edge_distance(&ra, &rb);
        let is_contained = contained(&ra, &rb);
        let expected = if is_contained { 0.0 } else { edge };
        let clearance = rng.range(0, 600_000);
        for (x, y) in [(&a, &b), (&b, &a)] {
            let hit = x.collide(y, clearance, None, None);
            if is_contained {
                let mut actual = -1;
                assert!(hit && x.collide(y, clearance, Some(&mut actual), None), "iteration {iteration}: contained shape, no collision");
                assert!(
                    (actual as f64).abs() <= TOLERANCE || (actual as f64 - edge).abs() <= TOLERANCE,
                    "iteration {iteration}: contained shape, actual {actual}, edge distance {edge}"
                );
                collided += 1;
                continue;
            }
            if expected < clearance as f64 - TOLERANCE {
                assert!(hit, "iteration {iteration}: distance {expected} clearance {clearance}, no collision");
            } else if expected > clearance as f64 + TOLERANCE {
                assert!(!hit, "iteration {iteration}: distance {expected} clearance {clearance}, collision");
            }
            let mut actual = -1;
            assert!(x.collide(y, 10_000_000, Some(&mut actual), None), "iteration {iteration}: no collision at large clearance");
            assert!(
                (actual as f64 - expected).abs() <= TOLERANCE,
                "iteration {iteration}: actual {actual}, expected {expected}, {:?} vs {:?}",
                ra.skeleton,
                rb.skeleton
            );
            collided += hit as usize;
        }
    }
    assert!(collided > ITERATIONS / 10 && collided < 2 * ITERATIONS - ITERATIONS / 10, "collided {collided}");
}
