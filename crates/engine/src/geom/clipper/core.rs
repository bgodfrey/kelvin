// Port of KiCad 10.0.8 thirdparty/clipper2/Clipper2Lib/include/clipper2/clipper.core.h.
// Clipper2 is copyright Angus Johnson 2010-2025 and is under the Boost Software License 1.0 (https://www.boost.org/LICENSE_1_0.txt).

use std::fmt;

pub const PRECISION_ERROR_I: i32 = 1;
pub const SCALE_ERROR_I: i32 = 2;
pub const NON_PAIR_ERROR_I: i32 = 4;
pub const UNDEFINED_ERROR_I: i32 = 32;
pub const RANGE_ERROR_I: i32 = 64;

pub const PI: f64 = 3.141592653589793238;
pub const CLIPPER2_MAX_DEC_PRECISION: i32 = 8;

pub const MAX_COORD: i64 = i64::MAX >> 2;
pub const MIN_COORD: i64 = -MAX_COORD;
pub const INVALID: i64 = i64::MAX;
pub const MAX_COORD_F: f64 = MAX_COORD as f64;
pub const MIN_COORD_F: f64 = MIN_COORD as f64;
pub const MAX_DBL: f64 = f64::MAX;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipperError {
    Precision,
    Scale,
    NonPair,
    Undefined,
    Range,
}

impl ClipperError {
    pub fn from_code(error_code: i32) -> ClipperError {
        match error_code {
            PRECISION_ERROR_I => ClipperError::Precision,
            SCALE_ERROR_I => ClipperError::Scale,
            NON_PAIR_ERROR_I => ClipperError::NonPair,
            RANGE_ERROR_I => ClipperError::Range,
            _ => ClipperError::Undefined,
        }
    }

    pub fn code(self) -> i32 {
        match self {
            ClipperError::Precision => PRECISION_ERROR_I,
            ClipperError::Scale => SCALE_ERROR_I,
            ClipperError::NonPair => NON_PAIR_ERROR_I,
            ClipperError::Undefined => UNDEFINED_ERROR_I,
            ClipperError::Range => RANGE_ERROR_I,
        }
    }
}

impl fmt::Display for ClipperError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ClipperError::Precision => "Precision exceeds the permitted range",
            ClipperError::Range => "Values exceed permitted range",
            ClipperError::Scale => "Invalid scale (either 0 or too large)",
            ClipperError::NonPair => "There must be 2 values for each coordinate",
            ClipperError::Undefined => "There is an undefined error in Clipper2",
        })
    }
}

impl std::error::Error for ClipperError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FillRule {
    EvenOdd,
    NonZero,
    Positive,
    Negative,
}

#[inline]
pub fn trunc_i64(value: f64) -> i64 {
    if value >= -9_223_372_036_854_775_808.0 && value < 9_223_372_036_854_775_808.0 {
        value as i64
    } else {
        i64::MIN
    }
}

#[inline]
pub fn trunc_i32(value: f64) -> i32 {
    if value > -2_147_483_649.0 && value < 2_147_483_648.0 {
        value as i32
    } else {
        i32::MIN
    }
}

const TWO_POW_52: f64 = 4_503_599_627_370_496.0;

#[inline]
pub fn nearbyint_i64(value: f64) -> i64 {
    let magnitude = value.abs();
    if magnitude < TWO_POW_52 {
        let rounded = ((magnitude + TWO_POW_52) - TWO_POW_52) as i64;
        if value < 0.0 { -rounded } else { rounded }
    } else {
        trunc_i64(value.round_ties_even())
    }
}

#[inline]
pub fn round_i64(value: f64) -> i64 {
    if value.abs() < TWO_POW_52 {
        let whole = value as i64;
        let fraction = value - whole as f64;
        if fraction >= 0.5 {
            whole + 1
        } else if fraction <= -0.5 {
            whole - 1
        } else {
            whole
        }
    } else {
        trunc_i64(value.round())
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Point64 {
    pub x: i64,
    pub y: i64,
    pub z: i64,
}

impl PartialEq for Point64 {
    #[inline]
    fn eq(&self, other: &Point64) -> bool {
        self.x == other.x && self.y == other.y
    }
}

impl Eq for Point64 {}

impl Point64 {
    #[inline]
    pub const fn new(x: i64, y: i64) -> Point64 {
        Point64 { x, y, z: 0 }
    }

    #[inline]
    pub const fn new_z(x: i64, y: i64, z: i64) -> Point64 {
        Point64 { x, y, z }
    }

    #[inline]
    pub fn from_f64(x: f64, y: f64, z: i64) -> Point64 {
        Point64 { x: round_i64(x), y: round_i64(y), z }
    }

    #[inline]
    pub fn from_point_d(p: PointD) -> Point64 {
        Point64::from_f64(p.x, p.y, p.z)
    }

    #[inline]
    pub fn negate(&mut self) {
        self.x = -self.x;
        self.y = -self.y;
    }
}

impl std::ops::Add for Point64 {
    type Output = Point64;
    #[inline]
    fn add(self, b: Point64) -> Point64 {
        Point64::new(self.x + b.x, self.y + b.y)
    }
}

impl std::ops::Sub for Point64 {
    type Output = Point64;
    #[inline]
    fn sub(self, b: Point64) -> Point64 {
        Point64::new(self.x - b.x, self.y - b.y)
    }
}

impl std::ops::Neg for Point64 {
    type Output = Point64;
    #[inline]
    fn neg(self) -> Point64 {
        Point64::new(-self.x, -self.y)
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct PointD {
    pub x: f64,
    pub y: f64,
    pub z: i64,
}

impl PartialEq for PointD {
    #[inline]
    fn eq(&self, other: &PointD) -> bool {
        self.x == other.x && self.y == other.y
    }
}

impl PointD {
    #[inline]
    pub const fn new(x: f64, y: f64) -> PointD {
        PointD { x, y, z: 0 }
    }

    #[inline]
    pub const fn new_z(x: f64, y: f64, z: i64) -> PointD {
        PointD { x, y, z }
    }

    #[inline]
    pub fn from_point64(p: Point64) -> PointD {
        PointD { x: p.x as f64, y: p.y as f64, z: p.z }
    }

    #[inline]
    pub fn scaled(self, scale: f64) -> PointD {
        PointD { x: self.x * scale, y: self.y * scale, z: self.z }
    }

    #[inline]
    pub fn negate(&mut self) {
        self.x = -self.x;
        self.y = -self.y;
    }
}

pub type Path64 = Vec<Point64>;
pub type PathD = Vec<PointD>;
pub type Paths64 = Vec<Path64>;
pub type PathsD = Vec<PathD>;

#[inline]
pub fn mid_point(p1: Point64, p2: Point64) -> Point64 {
    Point64::new((p1.x + p2.x) / 2, (p1.y + p2.y) / 2)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rect64 {
    pub left: i64,
    pub top: i64,
    pub right: i64,
    pub bottom: i64,
}

impl Rect64 {
    pub const fn new(left: i64, top: i64, right: i64, bottom: i64) -> Rect64 {
        Rect64 { left, top, right, bottom }
    }

    pub const fn invalid_rect() -> Rect64 {
        Rect64 { left: i64::MAX, top: i64::MAX, right: i64::MIN, bottom: i64::MIN }
    }

    pub fn is_valid(&self) -> bool {
        self.left != i64::MAX
    }

    pub fn width(&self) -> i64 {
        self.right - self.left
    }

    pub fn height(&self) -> i64 {
        self.bottom - self.top
    }

    pub fn mid_point(&self) -> Point64 {
        Point64::new((self.left + self.right) / 2, (self.top + self.bottom) / 2)
    }

    pub fn as_path(&self) -> Path64 {
        vec![
            Point64::new(self.left, self.top),
            Point64::new(self.right, self.top),
            Point64::new(self.right, self.bottom),
            Point64::new(self.left, self.bottom),
        ]
    }

    pub fn contains_point(&self, pt: Point64) -> bool {
        pt.x > self.left && pt.x < self.right && pt.y > self.top && pt.y < self.bottom
    }

    pub fn contains(&self, rec: &Rect64) -> bool {
        rec.left >= self.left && rec.right <= self.right && rec.top >= self.top && rec.bottom <= self.bottom
    }

    pub fn is_empty(&self) -> bool {
        self.bottom <= self.top || self.right <= self.left
    }

    pub fn intersects(&self, rec: &Rect64) -> bool {
        self.left.max(rec.left) <= self.right.min(rec.right) && self.top.max(rec.top) <= self.bottom.min(rec.bottom)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RectD {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

impl RectD {
    pub const fn new(left: f64, top: f64, right: f64, bottom: f64) -> RectD {
        RectD { left, top, right, bottom }
    }

    pub fn is_empty(&self) -> bool {
        self.bottom <= self.top || self.right <= self.left
    }
}

pub fn get_bounds(path: &[Point64]) -> Rect64 {
    let mut r = Rect64::invalid_rect();
    for p in path {
        if p.x < r.left {
            r.left = p.x;
        }
        if p.x > r.right {
            r.right = p.x;
        }
        if p.y < r.top {
            r.top = p.y;
        }
        if p.y > r.bottom {
            r.bottom = p.y;
        }
    }
    r
}

pub fn get_bounds_paths(paths: &[Path64]) -> Rect64 {
    let mut r = Rect64::invalid_rect();
    for p in paths.iter().flatten() {
        if p.x < r.left {
            r.left = p.x;
        }
        if p.x > r.right {
            r.right = p.x;
        }
        if p.y < r.top {
            r.top = p.y;
        }
        if p.y > r.bottom {
            r.bottom = p.y;
        }
    }
    r
}

fn get_bounds_d(paths: &[PathD]) -> RectD {
    let mut r = RectD::new(f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for p in paths.iter().flatten() {
        if p.x < r.left {
            r.left = p.x;
        }
        if p.x > r.right {
            r.right = p.x;
        }
        if p.y < r.top {
            r.top = p.y;
        }
        if p.y > r.bottom {
            r.bottom = p.y;
        }
    }
    r
}

fn check_scale(scale_x: f64, scale_y: f64) -> Result<(), ClipperError> {
    if scale_x == 0.0 || scale_y == 0.0 {
        return Err(ClipperError::Scale);
    }
    Ok(())
}

pub fn scale_path_64_from_d(path: &[PointD], scale_x: f64, scale_y: f64) -> Result<Path64, ClipperError> {
    check_scale(scale_x, scale_y)?;
    Ok(path.iter().map(|pt| Point64::from_f64(pt.x * scale_x, pt.y * scale_y, pt.z)).collect())
}

pub fn scale_path_d_from_64(path: &[Point64], scale_x: f64, scale_y: f64) -> Result<PathD, ClipperError> {
    check_scale(scale_x, scale_y)?;
    Ok(path.iter().map(|pt| PointD::new_z(pt.x as f64 * scale_x, pt.y as f64 * scale_y, pt.z)).collect())
}

pub fn scale_paths_64_from_d(paths: &[PathD], scale_x: f64, scale_y: f64) -> Result<Paths64, ClipperError> {
    let r = get_bounds_d(paths);
    if (r.left * scale_x) < MIN_COORD_F
        || (r.right * scale_x) > MAX_COORD_F
        || (r.top * scale_y) < MIN_COORD_F
        || (r.bottom * scale_y) > MAX_COORD_F
    {
        return Err(ClipperError::Range);
    }
    paths.iter().map(|path| scale_path_64_from_d(path, scale_x, scale_y)).collect()
}

pub fn scale_paths_d_from_64(paths: &[Path64], scale_x: f64, scale_y: f64) -> Result<PathsD, ClipperError> {
    paths.iter().map(|path| scale_path_d_from_64(path, scale_x, scale_y)).collect()
}

#[inline]
pub fn sqr(val: f64) -> f64 {
    val * val
}

pub fn strip_duplicates(path: &mut Path64, is_closed_path: bool) {
    path.dedup_by(|b, a| a == b);
    if is_closed_path {
        while path.len() > 1 && path.last() == path.first() {
            path.pop();
        }
    }
}

pub fn check_precision_range(precision: i32) -> Result<i32, ClipperError> {
    if (-CLIPPER2_MAX_DEC_PRECISION..=CLIPPER2_MAX_DEC_PRECISION).contains(&precision) {
        Ok(precision)
    } else {
        Err(ClipperError::Precision)
    }
}

#[inline]
pub fn tri_sign(x: i64) -> i32 {
    i32::from(x > 0) - i32::from(x < 0)
}

#[inline]
pub fn products_are_equal(a: i64, b: i64, c: i64, d: i64) -> bool {
    i128::from(a) * i128::from(b) == i128::from(c) * i128::from(d)
}

#[inline]
pub fn cross_product_sign(pt1: Point64, pt2: Point64, pt3: Point64) -> i32 {
    let a = pt2.x - pt1.x;
    let b = pt3.y - pt2.y;
    let c = pt2.y - pt1.y;
    let d = pt3.x - pt2.x;
    let ab = i128::from(a) * i128::from(b);
    let cd = i128::from(c) * i128::from(d);
    if ab > cd {
        1
    } else if ab < cd {
        -1
    } else {
        0
    }
}

#[inline]
pub fn is_collinear(pt1: Point64, shared_pt: Point64, pt2: Point64) -> bool {
    let a = shared_pt.x - pt1.x;
    let b = pt2.y - shared_pt.y;
    let c = shared_pt.y - pt1.y;
    let d = pt2.x - shared_pt.x;
    products_are_equal(a, b, c, d)
}

#[inline]
pub fn cross_product(pt1: Point64, pt2: Point64, pt3: Point64) -> f64 {
    (pt2.x - pt1.x) as f64 * (pt3.y - pt2.y) as f64 - (pt2.y - pt1.y) as f64 * (pt3.x - pt2.x) as f64
}

#[inline]
pub fn cross_product_vec_d(vec1: PointD, vec2: PointD) -> f64 {
    vec1.y * vec2.x - vec2.y * vec1.x
}

#[inline]
pub fn dot_product(pt1: Point64, pt2: Point64, pt3: Point64) -> f64 {
    (pt2.x - pt1.x) as f64 * (pt3.x - pt2.x) as f64 + (pt2.y - pt1.y) as f64 * (pt3.y - pt2.y) as f64
}

#[inline]
pub fn dot_product_vec_d(vec1: PointD, vec2: PointD) -> f64 {
    vec1.x * vec2.x + vec1.y * vec2.y
}

#[inline]
pub fn distance_sqr(pt1: Point64, pt2: Point64) -> f64 {
    sqr((pt1.x - pt2.x) as f64) + sqr((pt1.y - pt2.y) as f64)
}

#[inline]
pub fn perpendic_dist_from_line_sqrd(pt: Point64, line1: Point64, line2: Point64) -> f64 {
    let a = (pt.x - line1.x) as f64;
    let b = (pt.y - line1.y) as f64;
    let c = (line2.x - line1.x) as f64;
    let d = (line2.y - line1.y) as f64;
    if c == 0.0 && d == 0.0 {
        return 0.0;
    }
    sqr(a * d - c * b) / (c * c + d * d)
}

pub fn area(path: &[Point64]) -> f64 {
    let cnt = path.len();
    if cnt < 3 {
        return 0.0;
    }
    let mut a = 0.0;
    let mut it2 = cnt - 1;
    let mut stop = it2;
    if cnt & 1 == 0 {
        stop += 1;
    }
    let mut it1 = 0;
    while it1 != stop {
        a += (path[it2].y + path[it1].y) as f64 * (path[it2].x - path[it1].x) as f64;
        it2 = it1 + 1;
        a += (path[it1].y + path[it2].y) as f64 * (path[it1].x - path[it2].x) as f64;
        it1 += 2;
    }
    if cnt & 1 == 1 {
        a += (path[it2].y + path[it1].y) as f64 * (path[it2].x - path[it1].x) as f64;
    }
    a * 0.5
}

pub fn area_paths(paths: &[Path64]) -> f64 {
    let mut a = 0.0;
    for path in paths {
        a += area(path);
    }
    a
}

pub fn area_d(path: &[PointD]) -> f64 {
    let cnt = path.len();
    if cnt < 3 {
        return 0.0;
    }
    let mut a = 0.0;
    let mut it2 = cnt - 1;
    let mut stop = it2;
    if cnt & 1 == 0 {
        stop += 1;
    }
    let mut it1 = 0;
    while it1 != stop {
        a += (path[it2].y + path[it1].y) * (path[it2].x - path[it1].x);
        it2 = it1 + 1;
        a += (path[it1].y + path[it2].y) * (path[it1].x - path[it2].x);
        it1 += 2;
    }
    if cnt & 1 == 1 {
        a += (path[it2].y + path[it1].y) * (path[it2].x - path[it1].x);
    }
    a * 0.5
}

#[inline]
pub fn is_positive(poly: &[Point64]) -> bool {
    area(poly) >= 0.0
}

pub fn get_line_intersect_pt(ln1a: Point64, ln1b: Point64, ln2a: Point64, ln2b: Point64, ip: &mut Point64) -> bool {
    let dx1 = (ln1b.x - ln1a.x) as f64;
    let dy1 = (ln1b.y - ln1a.y) as f64;
    let dx2 = (ln2b.x - ln2a.x) as f64;
    let dy2 = (ln2b.y - ln2a.y) as f64;
    let det = dy1 * dx2 - dy2 * dx1;
    if det == 0.0 {
        return false;
    }
    let t = ((ln1a.x - ln2a.x) as f64 * dy2 - (ln1a.y - ln2a.y) as f64 * dx2) / det;
    if t <= 0.0 {
        *ip = ln1a;
    } else if t >= 1.0 {
        *ip = ln1b;
    } else {
        ip.x = trunc_i64(ln1a.x as f64 + t * dx1);
        ip.y = trunc_i64(ln1a.y as f64 + t * dy1);
        ip.z = 0;
    }
    true
}

pub fn get_line_intersect_pt_d(ln1a: PointD, ln1b: PointD, ln2a: PointD, ln2b: PointD, ip: &mut PointD) -> bool {
    let dx1 = ln1b.x - ln1a.x;
    let dy1 = ln1b.y - ln1a.y;
    let dx2 = ln2b.x - ln2a.x;
    let dy2 = ln2b.y - ln2a.y;
    let det = dy1 * dx2 - dy2 * dx1;
    if det == 0.0 {
        return false;
    }
    let t = ((ln1a.x - ln2a.x) * dy2 - (ln1a.y - ln2a.y) * dx2) / det;
    if t <= 0.0 {
        *ip = ln1a;
    } else if t >= 1.0 {
        *ip = ln1b;
    } else {
        ip.x = ln1a.x + t * dx1;
        ip.y = ln1a.y + t * dy1;
        ip.z = 0;
    }
    true
}

#[inline]
pub fn translate_point_d(pt: PointD, dx: f64, dy: f64) -> PointD {
    PointD::new_z(pt.x + dx, pt.y + dy, pt.z)
}

#[inline]
pub fn reflect_point_d(pt: PointD, pivot: PointD) -> PointD {
    PointD::new_z(pivot.x + (pivot.x - pt.x), pivot.y + (pivot.y - pt.y), pt.z)
}

pub fn segments_intersect(seg1a: Point64, seg1b: Point64, seg2a: Point64, seg2b: Point64) -> bool {
    let dy1 = (seg1b.y - seg1a.y) as f64;
    let dx1 = (seg1b.x - seg1a.x) as f64;
    let dy2 = (seg2b.y - seg2a.y) as f64;
    let dx2 = (seg2b.x - seg2a.x) as f64;
    let cp = dy1 * dx2 - dy2 * dx1;
    if cp == 0.0 {
        return false;
    }
    let mut t = (seg1a.x - seg2a.x) as f64 * dy2 - (seg1a.y - seg2a.y) as f64 * dx2;
    if t == 0.0 {
        return false;
    }
    if t > 0.0 {
        if cp < 0.0 || t >= cp {
            return false;
        }
    } else if cp > 0.0 || t <= cp {
        return false;
    }
    t = (seg1a.x - seg2a.x) as f64 * dy1 - (seg1a.y - seg2a.y) as f64 * dx1;
    if t == 0.0 {
        return false;
    }
    if t > 0.0 { cp > 0.0 && t < cp } else { cp < 0.0 && t > cp }
}

pub fn get_closest_point_on_segment(off_pt: Point64, seg1: Point64, seg2: Point64) -> Point64 {
    if seg1.x == seg2.x && seg1.y == seg2.y {
        return seg1;
    }
    let dx = (seg2.x - seg1.x) as f64;
    let dy = (seg2.y - seg1.y) as f64;
    let mut q = ((off_pt.x - seg1.x) as f64 * dx + (off_pt.y - seg1.y) as f64 * dy) / (sqr(dx) + sqr(dy));
    if q < 0.0 {
        q = 0.0;
    } else if q > 1.0 {
        q = 1.0;
    }
    Point64::new(seg1.x + nearbyint_i64(q * dx), seg1.y + nearbyint_i64(q * dy))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointInPolygonResult {
    IsOn,
    IsInside,
    IsOutside,
}

pub fn point_in_polygon(pt: Point64, polygon: &[Point64]) -> PointInPolygonResult {
    let len = polygon.len();
    if len < 3 {
        return PointInPolygonResult::IsOutside;
    }
    let mut val = 0;
    let cbegin = 0;
    let mut first = 0;
    let mut cend = len;

    while first != cend && polygon[first].y == pt.y {
        first += 1;
    }
    if first == cend {
        return PointInPolygonResult::IsOutside;
    }

    let mut is_above = polygon[first].y < pt.y;
    let starting_above = is_above;
    let mut curr = first + 1;
    let mut prev;
    loop {
        if curr == cend {
            if cend == first || first == cbegin {
                break;
            }
            cend = first;
            curr = cbegin;
        }

        if is_above {
            while curr != cend && polygon[curr].y < pt.y {
                curr += 1;
            }
            if curr == cend {
                continue;
            }
        } else {
            while curr != cend && polygon[curr].y > pt.y {
                curr += 1;
            }
            if curr == cend {
                continue;
            }
        }

        prev = if curr == cbegin { len - 1 } else { curr - 1 };
        let c = polygon[curr];
        let p = polygon[prev];

        if c.y == pt.y {
            if c.x == pt.x || (c.y == p.y && ((pt.x < p.x) != (pt.x < c.x))) {
                return PointInPolygonResult::IsOn;
            }
            curr += 1;
            if curr == first {
                break;
            }
            continue;
        }

        if pt.x < c.x && pt.x < p.x {
        } else if pt.x > p.x && pt.x > c.x {
            val = 1 - val;
        } else {
            let d = cross_product_sign(p, c, pt);
            if d == 0 {
                return PointInPolygonResult::IsOn;
            }
            if (d < 0) == is_above {
                val = 1 - val;
            }
        }
        is_above = !is_above;
        curr += 1;
    }

    if is_above != starting_above {
        cend = len;
        if curr == cend {
            curr = cbegin;
        }
        prev = if curr == cbegin { cend - 1 } else { curr - 1 };
        let d = cross_product_sign(polygon[prev], polygon[curr], pt);
        if d == 0 {
            return PointInPolygonResult::IsOn;
        }
        if (d < 0) == is_above {
            val = 1 - val;
        }
    }

    if val == 0 { PointInPolygonResult::IsOutside } else { PointInPolygonResult::IsInside }
}
