// Port of FreeType 2.13.3 src/base/ftoutln.c (FT_Outline_Decompose, FT_Outline_Get_Orientation, FT_Outline_EmboldenXY) and src/base/ftcalc.c (FT_MulDiv, FT_Vector_NormLen), the FreeType build that KiCad 10.0.8 ships. FT_Long is 32 bits wide there.
use super::outline::{ft_mul_fix, Orientation, Pt, RawContour, Segment};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tag {
    On,
    Conic,
    Cubic,
}

pub(super) struct Outline {
    contours: Vec<Vec<(Pt, Tag)>>,
}

fn middle(a: Pt, b: Pt) -> Pt {
    Pt { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 }
}

fn quad_control(segment: &Segment) -> Option<Pt> {
    match segment {
        Segment::Quad(control, _) => Some(*control),
        _ => None,
    }
}

fn glyf_points(contour: &RawContour, flags: &[bool]) -> Option<Vec<(Pt, Tag)>> {
    let mut points = Vec::with_capacity(flags.len());
    let mut rest = if *flags.first()? {
        points.push((contour.start, Tag::On));
        &flags[1..]
    } else if *flags.last()? {
        points.push((contour.start, Tag::On));
        &flags[..flags.len() - 1]
    } else {
        flags
    };
    for (index, segment) in contour.segments.iter().enumerate() {
        let closes = index + 1 == contour.segments.len();
        match *segment {
            Segment::Line(end) => {
                if closes && end == contour.start && rest.is_empty() {
                    break;
                }
                rest = rest.strip_prefix(&[true])?;
                points.push((end, Tag::On));
            }
            Segment::Quad(control, end) => {
                rest = rest.strip_prefix(&[false])?;
                points.push((control, Tag::Conic));
                if let Some(tail) = rest.strip_prefix(&[true]) {
                    points.push((end, Tag::On));
                    rest = tail;
                } else if closes {
                    if end != contour.start {
                        return None;
                    }
                } else if end != middle(control, quad_control(&contour.segments[index + 1])?) {
                    return None;
                }
            }
            Segment::Cubic(..) => return None,
        }
    }
    (rest.is_empty() && !points.is_empty()).then_some(points)
}

fn contour_points(contour: &RawContour) -> Vec<(Pt, Tag)> {
    let start = contour.start;
    let mut segments: &[Segment] = &contour.segments;
    if let Some(Segment::Line(end)) = segments.last() {
        if *end == start {
            segments = &segments[..segments.len() - 1];
        }
    }
    let start_is_implied = match (segments.first().and_then(quad_control), segments.last()) {
        (Some(first), Some(Segment::Quad(last, end))) => *end == start && start == middle(first, *last),
        _ => false,
    };
    let mut points = Vec::new();
    if !start_is_implied {
        points.push((start, Tag::On));
    }
    for (index, segment) in segments.iter().enumerate() {
        let closes = index + 1 == segments.len();
        match *segment {
            Segment::Line(end) => points.push((end, Tag::On)),
            Segment::Quad(control, end) => {
                points.push((control, Tag::Conic));
                let implied = segments.get(index + 1).and_then(quad_control).is_some_and(|next| end == middle(control, next));
                if !implied && !(closes && end == start) {
                    points.push((end, Tag::On));
                }
            }
            Segment::Cubic(c1, c2, end) => {
                points.push((c1, Tag::Cubic));
                points.push((c2, Tag::Cubic));
                if !(closes && end == start) {
                    points.push((end, Tag::On));
                }
            }
        }
    }
    points
}

fn decompose_contour(points: &[(Pt, Tag)]) -> RawContour {
    let (first, last) = (points[0], points[points.len() - 1]);
    let mut start = first.0;
    let mut limit = points.len();
    let mut index = 1;
    if first.1 == Tag::Conic {
        if last.1 == Tag::On {
            start = last.0;
            limit -= 1;
        } else {
            start = middle(first.0, last.0);
        }
        index = 0;
    }
    let mut segments = Vec::new();
    while index < limit {
        let (point, tag) = points[index];
        index += 1;
        match tag {
            Tag::On => segments.push(Segment::Line(point)),
            Tag::Conic => {
                let mut control = point;
                loop {
                    if index >= limit {
                        segments.push(Segment::Quad(control, start));
                        return RawContour { start, segments };
                    }
                    let (next, next_tag) = points[index];
                    index += 1;
                    if next_tag == Tag::On {
                        segments.push(Segment::Quad(control, next));
                        break;
                    }
                    segments.push(Segment::Quad(control, middle(control, next)));
                    control = next;
                }
            }
            Tag::Cubic => {
                let c2 = points[index].0;
                index += 1;
                if index >= limit {
                    segments.push(Segment::Cubic(point, c2, start));
                    return RawContour { start, segments };
                }
                segments.push(Segment::Cubic(point, c2, points[index].0));
                index += 1;
            }
        }
    }
    segments.push(Segment::Line(start));
    RawContour { start, segments }
}

fn msb(value: u32) -> i32 {
    31 - value.leading_zeros() as i32
}

fn mul_div(a: i64, b: i64, c: i64) -> i64 {
    let negative = (a < 0) ^ (b < 0) ^ (c < 0);
    let (a, b, c) = (a.unsigned_abs(), b.unsigned_abs(), c.unsigned_abs());
    let d = i64::from(if c > 0 { (a * b + (c >> 1)) / c } else { 0x7FFF_FFFF } as i32);
    if negative { d.wrapping_neg() } else { d }
}

fn vector_norm_len(vector: &mut Pt) -> i64 {
    let (x_, y_) = (vector.x as i32, vector.y as i32);
    let (sx, sy) = (if x_ < 0 { -1 } else { 1 }, if y_ < 0 { -1 } else { 1 });
    let (mut x, mut y) = (x_.unsigned_abs(), y_.unsigned_abs());
    if x == 0 {
        if y > 0 {
            vector.y = sy * 0x10000;
        }
        return i64::from(y);
    } else if y == 0 {
        if x > 0 {
            vector.x = sx * 0x10000;
        }
        return i64::from(x);
    }
    let estimate = |x: u32, y: u32| if x > y { x + (y >> 1) } else { y + (x >> 1) };
    let mut l = estimate(x, y);
    let mut shift = 31 - msb(l);
    shift -= 15 + i32::from(l >= (0xAAAA_AAAAu32 >> shift));
    if shift > 0 {
        x <<= shift;
        y <<= shift;
        l = estimate(x, y);
    } else {
        x >>= -shift;
        y >>= -shift;
        l >>= -shift;
    }
    let mut b = 0x10000 - l as i32;
    let (x_, y_) = (x as i32, y as i32);
    let (mut u, mut v);
    loop {
        u = x_.wrapping_add(x_.wrapping_mul(b) >> 16) as u32;
        v = y_.wrapping_add(y_.wrapping_mul(b) >> 16) as u32;
        let mut z = (u.wrapping_mul(u).wrapping_add(v.wrapping_mul(v)) as i32).wrapping_neg() / 0x200;
        z = z * ((0x10000 + b) >> 8) / 0x10000;
        b += z;
        if z <= 0 {
            break;
        }
    }
    vector.x = if sx < 0 { -i64::from(u) } else { i64::from(u) };
    vector.y = if sy < 0 { -i64::from(v) } else { i64::from(v) };
    let mut l = (0x10000i32.wrapping_add((u.wrapping_mul(x).wrapping_add(v.wrapping_mul(y)) as i32) / 0x10000)) as u32;
    if shift > 0 {
        l = (l + (1 << (shift - 1))) >> shift;
    } else {
        l <<= -shift;
    }
    i64::from(l)
}

impl Outline {
    pub(super) fn from_path(contours: &[RawContour]) -> Outline {
        Outline { contours: contours.iter().map(contour_points).collect() }
    }

    pub(super) fn from_glyf(contours: &[RawContour], flags: &[bool], ends: &[u16]) -> Option<Outline> {
        if contours.len() != ends.len() {
            return None;
        }
        let mut start = 0;
        let mut result = Vec::with_capacity(contours.len());
        for (contour, &end) in contours.iter().zip(ends) {
            let end = usize::from(end) + 1;
            result.push(glyf_points(contour, flags.get(start..end)?)?);
            start = end;
        }
        Some(Outline { contours: result })
    }

    pub(super) fn to_path(&self) -> Vec<RawContour> {
        self.contours.iter().filter(|points| !points.is_empty()).map(|points| decompose_contour(points)).collect()
    }

    pub(super) fn shear(&mut self, xx: i64, xy: i64) {
        for (point, _) in self.contours.iter_mut().flatten() {
            point.x = ft_mul_fix(point.x, xx) + ft_mul_fix(point.y, xy);
        }
    }

    pub(super) fn orientation(&self) -> Option<Orientation> {
        let mut points = self.contours.iter().flatten().map(|(point, _)| *point).peekable();
        let first = *points.peek()?;
        let (mut x_min, mut x_max, mut y_min, mut y_max) = (first.x, first.x, first.y, first.y);
        for point in points {
            (x_min, x_max, y_min, y_max) = (x_min.min(point.x), x_max.max(point.x), y_min.min(point.y), y_max.max(point.y));
        }
        if x_min == x_max || y_min == y_max {
            return None;
        }
        if x_min < -0x100_0000 || y_min < -0x100_0000 || x_max > 0x100_0000 || y_max > 0x100_0000 {
            return None;
        }
        let x_shift = (msb((x_max.abs() | x_min.abs()) as u32) - 14).max(0);
        let y_shift = (msb((y_max - y_min) as u32) - 14).max(0);
        let mut area: i32 = 0;
        for contour in &self.contours {
            let Some(&(last, _)) = contour.last() else { continue };
            let mut previous = (last.x >> x_shift, last.y >> y_shift);
            for &(point, _) in contour {
                let current = (point.x >> x_shift, point.y >> y_shift);
                area = area.wrapping_add(((current.1 - previous.1) as i32).wrapping_mul((current.0 + previous.0) as i32));
                previous = current;
            }
        }
        match area {
            a if a > 0 => Some(Orientation::PostScript),
            a if a < 0 => Some(Orientation::TrueType),
            _ => None,
        }
    }

    pub(super) fn embolden(&mut self, strength: i64) {
        let (x_strength, y_strength) = (strength / 2, strength / 2);
        if x_strength == 0 && y_strength == 0 {
            return;
        }
        let Some(orientation) = self.orientation() else { return };
        for points in &mut self.contours {
            if points.is_empty() {
                continue;
            }
            let (first, last) = (0, points.len() - 1);
            let next = |index: usize| if index < last { index + 1 } else { first };
            let (mut l_in, mut l_anchor) = (0, 0);
            let (mut incoming, mut anchor) = (Pt { x: 0, y: 0 }, Pt { x: 0, y: 0 });
            let (mut i, mut j) = (last, first);
            let mut k: Option<usize> = None;
            while j != i && Some(i) != k {
                let (outgoing, l_out) = if Some(j) != k {
                    let mut outgoing = Pt { x: points[j].0.x - points[i].0.x, y: points[j].0.y - points[i].0.y };
                    let l_out = vector_norm_len(&mut outgoing);
                    (outgoing, l_out)
                } else {
                    (anchor, l_anchor)
                };
                if l_out != 0 {
                    if l_in != 0 {
                        if k.is_none() {
                            k = Some(i);
                            anchor = incoming;
                            l_anchor = l_in;
                        }
                        let mut d = ft_mul_fix(incoming.x, outgoing.x) + ft_mul_fix(incoming.y, outgoing.y);
                        let mut shift = Pt { x: 0, y: 0 };
                        if d > -0xF000 {
                            d += 0x10000;
                            shift = Pt { x: incoming.y + outgoing.y, y: incoming.x + outgoing.x };
                            if orientation == Orientation::TrueType {
                                shift.x = -shift.x;
                            } else {
                                shift.y = -shift.y;
                            }
                            let mut q = ft_mul_fix(outgoing.x, incoming.y) - ft_mul_fix(outgoing.y, incoming.x);
                            if orientation == Orientation::TrueType {
                                q = -q;
                            }
                            let l = l_in.min(l_out);
                            shift.x = if ft_mul_fix(x_strength, q) <= ft_mul_fix(l, d) { mul_div(shift.x, x_strength, d) } else { mul_div(shift.x, l, q) };
                            shift.y = if ft_mul_fix(y_strength, q) <= ft_mul_fix(l, d) { mul_div(shift.y, y_strength, d) } else { mul_div(shift.y, l, q) };
                        }
                        while i != j {
                            points[i].0.x += x_strength + shift.x;
                            points[i].0.y += y_strength + shift.y;
                            i = next(i);
                        }
                    } else {
                        i = j;
                    }
                    incoming = outgoing;
                    l_in = l_out;
                }
                j = next(j);
            }
        }
    }
}

#[test]
fn ide_flex_shears_the_explicit_hyphen_point_before_averaging_implied_points() {
    let point = |y| Pt { x: 2450, y };
    let start = Pt { x: 3065, y: 5048 };
    let contour = [RawContour {
        start,
        segments: vec![Segment::Quad(point(5428), point(6074)), Segment::Quad(point(6721), start)],
    }];
    for (flags, expected) in [(&[true, false, true, false][..], 3659), (&[true, false, false][..], 3658)] {
        let mut outline = Outline::from_glyf(&contour, flags, &[flags.len() as u16 - 1]).unwrap();
        outline.shear(64103, 13625);
        let Segment::Quad(_, end) = outline.to_path()[0].segments[0] else { panic!("expected a quadratic segment") };
        assert_eq!(end, Pt { x: expected, y: 6074 });
    }
}
