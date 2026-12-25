// Port of KiCad 10.0.8 libs/kimath/include/geometry/direction45.h and src/geometry/direction_45.cpp.

use std::f64::consts::{FRAC_PI_4, PI};

use super::eda_angle::{ANGLE_45, ANGLE_90};
use super::seg::Seg;
use super::shape::MIN_PRECISION_IU;
use super::shape_arc::ShapeArc;
use super::shape_line_chain::ShapeLineChain;
use super::trigo::rotate_point_d;
use super::util::{ki_round, sign};
use super::vector2d::{V2, V2D};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Directions {
    N = 0,
    NE = 1,
    E = 2,
    SE = 3,
    S = 4,
    SW = 5,
    W = 6,
    NW = 7,
    Undefined = -1,
}

const LAST: i32 = 8;

impl Directions {
    fn from_index(i: i32) -> Directions {
        match i {
            0 => Directions::N,
            1 => Directions::NE,
            2 => Directions::E,
            3 => Directions::SE,
            4 => Directions::S,
            5 => Directions::SW,
            6 => Directions::W,
            7 => Directions::NW,
            _ => Directions::Undefined,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CornerMode {
    Mitered45,
    Rounded45,
    Mitered90,
    Rounded90,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AngleType {
    Obtuse = 0x01,
    Right = 0x02,
    Acute = 0x04,
    Straight = 0x08,
    HalfFull = 0x10,
    Undefined = 0x20,
}

#[derive(Clone, Copy, Debug)]
pub struct Direction45 {
    dir: Directions,
    deg90: bool,
}

impl PartialEq for Direction45 {
    fn eq(&self, other: &Direction45) -> bool {
        self.dir == other.dir
    }
}

impl Default for Direction45 {
    fn default() -> Direction45 {
        Direction45::new(Directions::Undefined)
    }
}

impl Direction45 {
    pub fn new(dir: Directions) -> Direction45 {
        Direction45 { dir, deg90: false }
    }

    pub fn from_vector(v: V2, a90: bool) -> Direction45 {
        let mut d = Direction45 { dir: Directions::Undefined, deg90: a90 };
        d.construct(V2::new(v.x, v.y.wrapping_neg()));
        d
    }

    pub fn from_seg(seg: &Seg, a90: bool) -> Direction45 {
        Direction45::from_vector(seg.b - seg.a, a90)
    }

    pub fn from_arc(arc: &ShapeArc, a90: bool) -> Direction45 {
        Direction45::from_vector(arc.p1() - arc.p0(), a90)
    }

    pub fn dir(&self) -> Directions {
        self.dir
    }

    pub fn format(&self) -> &'static str {
        match self.dir {
            Directions::N => "north",
            Directions::NE => "north-east",
            Directions::E => "east",
            Directions::SE => "south-east",
            Directions::S => "south",
            Directions::SW => "south-west",
            Directions::W => "west",
            Directions::NW => "north-west",
            Directions::Undefined => "undefined",
        }
    }

    pub fn opposite(&self) -> Direction45 {
        use Directions::*;
        let opposite_map = [S, SW, W, NW, N, NE, E, SE];
        match self.dir {
            Undefined => Direction45::new(Undefined),
            d => Direction45::new(opposite_map[d as usize]),
        }
    }

    pub fn angle(&self, other: &Direction45) -> AngleType {
        if self.dir == Directions::Undefined || other.dir == Directions::Undefined {
            return AngleType::Undefined;
        }
        match (self.dir as i32 - other.dir as i32).abs() {
            1 | 7 => AngleType::Obtuse,
            2 | 6 => AngleType::Right,
            3 | 5 => AngleType::Acute,
            4 => AngleType::HalfFull,
            _ => AngleType::Straight,
        }
    }

    pub fn is_obtuse(&self, other: &Direction45) -> bool {
        self.angle(other) == AngleType::Obtuse
    }

    pub fn is_diagonal(&self) -> bool {
        (self.dir as i32) % 2 == 1
    }

    pub fn right(&self) -> Direction45 {
        let mut r = Direction45::default();
        if self.dir != Directions::Undefined {
            let step = if self.deg90 { 2 } else { 1 };
            r.dir = Directions::from_index((self.dir as i32 + step) % LAST);
        }
        r
    }

    pub fn left(&self) -> Direction45 {
        let mut l = Direction45::default();
        if self.dir != Directions::Undefined {
            let step = if self.deg90 { 2 } else { 1 };
            l.dir = Directions::from_index((self.dir as i32 + LAST - step) % LAST);
        }
        l
    }

    pub fn to_vector(&self) -> V2 {
        match self.dir {
            Directions::N => V2::new(0, -1),
            Directions::S => V2::new(0, 1),
            Directions::E => V2::new(1, 0),
            Directions::W => V2::new(-1, 0),
            Directions::NE => V2::new(1, -1),
            Directions::NW => V2::new(-1, -1),
            Directions::SE => V2::new(1, 1),
            Directions::SW => V2::new(-1, 1),
            Directions::Undefined => V2::new(0, 0),
        }
    }

    pub fn mask(&self) -> i32 {
        1i32.wrapping_shl(self.dir as i32 as u32)
    }

    fn construct(&mut self, vec: V2) {
        self.dir = Directions::Undefined;
        if vec.x == 0 && vec.y == 0 {
            return;
        }
        let mut mag = 360.0 - (180.0 / PI * f64::from(vec.y).atan2(f64::from(vec.x))) + 90.0;
        if mag >= 360.0 {
            mag -= 360.0;
        }
        if mag < 0.0 {
            mag += 360.0;
        }
        let mut dir = ((mag + 22.5) / 45.0) as i32;
        if dir >= LAST {
            dir -= LAST;
        }
        if dir < 0 {
            dir += LAST;
        }
        self.dir = Directions::from_index(dir);
    }

    pub fn build_initial_trace(&self, p0: V2, p1: V2, start_diagonal_in: bool, mode: CornerMode) -> ShapeLineChain {
        let start_diagonal = if self.dir == Directions::Undefined { start_diagonal_in } else { self.is_diagonal() };
        let w = p1.x.wrapping_sub(p0.x).wrapping_abs();
        let h = p1.y.wrapping_sub(p0.y).wrapping_abs();
        let sw = sign(p1.x.wrapping_sub(p0.x));
        let sh = sign(p1.y.wrapping_sub(p0.y));
        let is90mode = mode == CornerMode::Rounded90 || mode == CornerMode::Mitered90;
        let mut pl = ShapeLineChain::new();
        if w == 0 || h == 0 || (!is90mode && h == w) {
            pl.append(p0, false);
            pl.append(p1, false);
            return pl;
        }
        let mp0;
        let mut mp1 = V2::ZERO;
        let mut tangent_length = 0;
        if is90mode {
            mp0 = if start_diagonal == (h >= w) { V2::new(w * sw, 0) } else { V2::new(0, sh * h) };
        } else if w > h {
            mp0 = V2::new((w - h) * sw, 0);
            mp1 = V2::new(h * sw, h * sh);
            tangent_length = (w - h) - mp1.euclidean_norm();
        } else {
            mp0 = V2::new(0, sh * (h - w));
            mp1 = V2::new(sw * w, sh * w);
            tangent_length = (h - w) - mp1.euclidean_norm();
        }
        let mut arc = ShapeArc::default();
        match mode {
            CornerMode::Mitered45 => {
                pl.append(p0, false);
                pl.append(if start_diagonal { p0 + mp1 } else { p0 + mp0 }, false);
                pl.append(p1, false);
            }
            CornerMode::Rounded45 => {
                if w == h {
                    pl.append(p0, false);
                    pl.append(p1, false);
                } else {
                    self.rounded45(&mut pl, p0, p1, w, h, sw, sh, mp0, mp1, tangent_length, start_diagonal);
                }
            }
            CornerMode::Mitered90 => {
                pl.append(p0, false);
                pl.append(p0 + mp0, false);
                pl.append(p1, false);
            }
            CornerMode::Rounded90 => {
                if w == h {
                    arc.construct_from_start_end_center(p0, p1, p1 - mp0, (sh == sw) != start_diagonal, 0.0);
                    pl.append_arc(&arc);
                    return pl;
                }
                if start_diagonal {
                    if h > w {
                        let y = p0.y + (w * sh);
                        arc.construct_from_start_end_center(p0, V2::new(p1.x, y), V2::new(p0.x, y), sh != sw, 0.0);
                        pl.append_arc(&arc);
                        pl.append(p1, false);
                    } else {
                        let x = p0.x + (h * sw);
                        arc.construct_from_start_end_center(p0, V2::new(x, p1.y), V2::new(x, p0.y), sh == sw, 0.0);
                        pl.append_arc(&arc);
                        pl.append(p1, false);
                    }
                } else if w > h {
                    let x = p1.x - (h * sw);
                    pl.append(p0, false);
                    arc.construct_from_start_end_center(V2::new(x, p0.y), p1, V2::new(x, p1.y), sh != sw, 0.0);
                    pl.append_arc(&arc);
                } else {
                    let y = p1.y - (w * sh);
                    pl.append(p0, false);
                    arc.construct_from_start_end_center(V2::new(p0.x, y), p1, V2::new(p1.x, y), sh == sw, 0.0);
                    pl.append_arc(&arc);
                }
            }
        }
        pl.simplify(0);
        pl
    }

    #[allow(clippy::too_many_arguments)]
    fn rounded45(
        &self,
        pl: &mut ShapeLineChain,
        p0: V2,
        p1: V2,
        w: i32,
        h: i32,
        sw: i32,
        sh: i32,
        mp0: V2,
        mp1: V2,
        tangent_length: i32,
        start_diagonal: bool,
    ) {
        let mut arc = ShapeArc::default();
        let diag2 = if tangent_length >= 0 { mp1.squared_euclidean_norm() } else { mp0.squared_euclidean_norm() } as f64;
        let diag_length = ((2.0 * diag2) - (2.0 * diag2 * (3.0 * FRAC_PI_4).cos())).sqrt();
        let arc_radius = ki_round(diag_length / (2.0 * (67.5 * PI / 180.0).cos()));
        let rotation_sign = f64::from(if w > h { sw * sh * -1 } else { sw * sh });
        if start_diagonal {
            if tangent_length >= 0 {
                let arc_endpoint = p1 - mp0.resize(tangent_length);
                arc.construct_from_start_end_angle(p0, arc_endpoint, ANGLE_45 * rotation_sign, 0.0);
                if arc.p0() == arc.p1() {
                    pl.append(p0, false);
                } else {
                    pl.append_arc(&arc);
                }
                pl.append(p1, false);
            } else {
                let arc_endpoint = p0 + mp1.resize(tangent_length.wrapping_abs());
                arc.construct_from_start_end_angle(arc_endpoint, p1, ANGLE_45 * rotation_sign, 0.0);
                pl.append(p0, false);
                if arc.p0() == arc.p1() {
                    pl.append(p1, false);
                } else {
                    pl.append_arc(&arc);
                }
            }
        } else {
            let mut center_dir = V2D::from(mp0);
            rotate_point_d(&mut center_dir, ANGLE_90 * rotation_sign);
            if tangent_length >= 0 {
                let arc_endpoint = p0 + mp0.resize(tangent_length);
                arc.construct_from_start_end_angle(arc_endpoint, p1, -ANGLE_45 * rotation_sign, 0.0);
                pl.append(p0, false);
                if arc.p0() == arc.p1() {
                    pl.append(p1, false);
                } else {
                    pl.append_arc(&arc);
                }
            } else {
                let arc_center = (V2D::from(p0) + center_dir.resize(f64::from(arc_radius))).to_v2();
                let mut ca = ShapeArc::from_center(arc_center, p0, -ANGLE_45 * rotation_sign, 0);
                let endpoint = ca.p1();
                if endpoint.y.wrapping_sub(p1.y).wrapping_abs() < MIN_PRECISION_IU {
                    let fixed_end = V2::new(endpoint.x, p1.y);
                    let start = ca.p0();
                    ca.construct_from_start_end_angle(start, fixed_end, ANGLE_45 * rotation_sign, 0.0);
                } else if endpoint.x.wrapping_sub(p1.x).wrapping_abs() < MIN_PRECISION_IU {
                    let fixed_end = V2::new(p1.x, endpoint.y);
                    let start = ca.p0();
                    ca.construct_from_start_end_angle(start, fixed_end, ANGLE_45 * rotation_sign, 0.0);
                }
                if ca.p0() == ca.p1() {
                    pl.append(p0, false);
                } else {
                    pl.append_arc(&ca);
                }
                pl.append(p1, false);
            }
        }
    }
}
