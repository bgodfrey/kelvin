// Port of KiCad 10.0.8 thirdparty/nanosvg/nanosvg.cpp (nsvg__pathMoveTo to nsvg__pathArcTo, nsvg__parsePath,
// nsvg__parseRect, nsvg__parseCircle, nsvg__parseEllipse, nsvg__parseLine, nsvg__parsePoly, nsvg__parseSVG).

use super::parser::Parser;
use super::scalar::*;
use super::xform::{Point, Xform};

const PI: f32 = 3.14159265358979323846264338327;
const KAPPA90: f32 = 0.5522847493;

type Attrs<'a> = [(&'a [u8], &'a [u8])];

fn args_per_element(cmd: u8) -> usize {
    match cmd {
        b'v' | b'V' | b'h' | b'H' => 1,
        b'm' | b'M' | b'l' | b'L' | b't' | b'T' => 2,
        b'q' | b'Q' | b's' | b'S' => 4,
        b'c' | b'C' => 6,
        b'a' | b'A' => 7,
        _ => 0,
    }
}

struct Current {
    at: Point,
    control: Point,
}

impl Current {
    fn target(&self, rel: bool, x: f32, y: f32) -> Point {
        if rel { Point::new(self.at.x + x, self.at.y + y) } else { Point::new(x, y) }
    }

    fn mirrored_control(&self) -> Point {
        Point::new(2.0 * self.at.x - self.control.x, 2.0 * self.at.y - self.control.y)
    }

    fn jump(&mut self, to: Point) {
        *self = Current { at: to, control: to };
    }

    fn path_line_to(&mut self, p: &mut Parser, to: Point) {
        self.jump(to);
        p.line_to(to);
    }

    fn path_cubic_bez_to(&mut self, p: &mut Parser, cp1: Point, cp2: Point, to: Point) {
        p.cubic_bez_to(cp1, cp2, to);
        *self = Current { at: to, control: cp2 };
    }

    fn path_quad_bez_to(&mut self, p: &mut Parser, cp: Point, to: Point) {
        let toward = |from: Point| Point::new(from.x + 2.0 / 3.0 * (cp.x - from.x), from.y + 2.0 / 3.0 * (cp.y - from.y));
        p.cubic_bez_to(toward(self.at), toward(to), to);
        *self = Current { at: to, control: cp };
    }
}

fn vec_rat(ux: f32, uy: f32, vx: f32, vy: f32) -> f32 {
    let mag = |x: f32, y: f32| (x * x + y * y).sqrt();
    (ux * vx + uy * vy) / (mag(ux, uy) * mag(vx, vy))
}

fn vec_ang(ux: f32, uy: f32, vx: f32, vy: f32) -> f32 {
    let r = vec_rat(ux, uy, vx, vy).clamp(-1.0, 1.0);
    (if ux * vy < uy * vx { -1.0 } else { 1.0 }) * r.acos()
}

fn path_arc_to(p: &mut Parser, from: Point, [rx, ry, rotation, large, sweep]: [f32; 5], to: Point) {
    let (mut rx, mut ry) = (rx.abs(), ry.abs());
    let rotx = rotation / 180.0 * PI;
    let fa = large.abs() > 1e-6;
    let fs = sweep.abs() > 1e-6;
    let Point { x: x1, y: y1 } = from;
    let Point { x: x2, y: y2 } = to;
    let (dx, dy) = (x1 - x2, y1 - y2);
    let mut d = (dx * dx + dy * dy).sqrt();
    if d < 1e-6 || rx < 1e-6 || ry < 1e-6 {
        p.line_to(to);
        return;
    }
    let (sinrx, cosrx) = (rotx.sin(), rotx.cos());
    let sqr = |x: f32| x * x;
    let x1p = cosrx * dx / 2.0 + sinrx * dy / 2.0;
    let y1p = -sinrx * dx / 2.0 + cosrx * dy / 2.0;
    d = sqr(x1p) / sqr(rx) + sqr(y1p) / sqr(ry);
    if d > 1.0 {
        d = d.sqrt();
        rx *= d;
        ry *= d;
    }
    let mut s = 0.0;
    let mut sa = sqr(rx) * sqr(ry) - sqr(rx) * sqr(y1p) - sqr(ry) * sqr(x1p);
    let sb = sqr(rx) * sqr(y1p) + sqr(ry) * sqr(x1p);
    if sa < 0.0 {
        sa = 0.0;
    }
    if sb > 0.0 {
        s = (sa / sb).sqrt();
    }
    if fa == fs {
        s = -s;
    }
    let cxp = s * rx * y1p / ry;
    let cyp = s * -ry * x1p / rx;
    let cx = (x1 + x2) / 2.0 + cosrx * cxp - sinrx * cyp;
    let cy = (y1 + y2) / 2.0 + sinrx * cxp + cosrx * cyp;
    let ux = (x1p - cxp) / rx;
    let uy = (y1p - cyp) / ry;
    let vx = (-x1p - cxp) / rx;
    let vy = (-y1p - cyp) / ry;
    let a1 = vec_ang(1.0, 0.0, ux, uy);
    let mut da = vec_ang(ux, uy, vx, vy);
    if !fs && da > 0.0 {
        da -= 2.0 * PI;
    } else if fs && da < 0.0 {
        da += 2.0 * PI;
    }
    let t = Xform { a: cosrx, b: sinrx, c: -sinrx, d: cosrx, e: cx, f: cy };
    let ndivs = (da.abs() / (PI * 0.5) + 1.0) as i32;
    let hda = (da / ndivs as f32) / 2.0;
    let mut kappa = (4.0 / 3.0 * (1.0 - hda.cos()) / hda.sin()).abs();
    if da < 0.0 {
        kappa = -kappa;
    }
    let mut before: Option<(Point, Point)> = None;
    for i in 0..=ndivs {
        let a = a1 + da * (i as f32 / ndivs as f32);
        let (dx, dy) = (a.cos(), a.sin());
        let at = t.point(dx * rx, dy * ry);
        let tan = t.vec(-dy * rx * kappa, dx * ry * kappa);
        if let Some((from, from_tan)) = before.replace((at, tan)) {
            p.cubic_bez_to(Point::new(from.x + from_tan.x, from.y + from_tan.y), Point::new(at.x - tan.x, at.y - tan.y), at);
        }
    }
}

fn parse_class_attribs(p: &mut Parser, attrs: &Attrs) {
    for &(name, value) in attrs {
        if name == b"class" {
            p.parse_attribs(&[(name, value)]);
        }
    }
}

pub(super) fn parse_path(p: &mut Parser, attrs: &Attrs) {
    parse_class_attribs(p, attrs);
    let mut data: Option<&[u8]> = None;
    for &(name, value) in attrs {
        if name == b"d" {
            data = Some(value);
        } else if name != b"class" {
            p.parse_attribs(&[(name, value)]);
        }
    }
    if let Some(mut s) = data {
        p.reset_path();
        let mut cur = Current { at: Point::default(), control: Point::default() };
        let mut cmd = 0u8;
        let mut closed = false;
        let mut args = [0.0f32; 10];
        let (mut nargs, mut rargs) = (0usize, 0usize);
        while !s.is_empty() {
            let (item, rest) = next_path_item(s);
            s = rest;
            let Some(&first) = item.first() else { break };
            if is_num(first) {
                if let Some(arg) = args.get_mut(nargs) {
                    *arg = atof(item) as f32;
                    nargs += 1;
                }
                if nargs >= rargs {
                    let rel = cmd.is_ascii_lowercase();
                    let [a, b, c, d, e, f, g, ..] = args;
                    match cmd.to_ascii_lowercase() {
                        b'm' => {
                            cur.jump(cur.target(rel, a, b));
                            p.move_to(cur.at);
                            cmd = if rel { b'l' } else { b'L' };
                            rargs = args_per_element(cmd);
                        }
                        b'l' => cur.path_line_to(p, cur.target(rel, a, b)),
                        b'h' => cur.path_line_to(p, Point::new(if rel { cur.at.x + a } else { a }, cur.at.y)),
                        b'v' => cur.path_line_to(p, Point::new(cur.at.x, if rel { cur.at.y + a } else { a })),
                        b'c' => cur.path_cubic_bez_to(p, cur.target(rel, a, b), cur.target(rel, c, d), cur.target(rel, e, f)),
                        b's' => cur.path_cubic_bez_to(p, cur.mirrored_control(), cur.target(rel, a, b), cur.target(rel, c, d)),
                        b'q' => cur.path_quad_bez_to(p, cur.target(rel, a, b), cur.target(rel, c, d)),
                        b't' => cur.path_quad_bez_to(p, cur.mirrored_control(), cur.target(rel, a, b)),
                        b'a' => {
                            let to = cur.target(rel, f, g);
                            path_arc_to(p, cur.at, [a, b, c, d, e], to);
                            cur.jump(to);
                        }
                        _ => {
                            if let [.., x, y] = args[..nargs] {
                                cur.jump(Point::new(x, y));
                            }
                        }
                    }
                    nargs = 0;
                }
            } else {
                cmd = first;
                rargs = args_per_element(cmd);
                if cmd == b'M' || cmd == b'm' {
                    if !p.pts.is_empty() {
                        p.add_path(closed);
                    }
                    p.reset_path();
                    closed = false;
                    nargs = 0;
                } else if cmd == b'Z' || cmd == b'z' {
                    if let Some(&start) = p.pts.first() {
                        cur.jump(start);
                        p.add_path(true);
                    }
                    p.reset_path();
                    p.move_to(cur.at);
                    closed = false;
                    nargs = 0;
                }
            }
        }
        if !p.pts.is_empty() {
            p.add_path(closed);
        }
    }
    p.add_shape();
}

fn coordinate_x(p: &mut Parser, value: &[u8]) -> f32 {
    let (orig, length) = (p.view_minx, p.actual_width());
    p.parse_coordinate(value, orig, length)
}

fn coordinate_y(p: &mut Parser, value: &[u8]) -> f32 {
    let (orig, length) = (p.view_miny, p.actual_height());
    p.parse_coordinate(value, orig, length)
}

fn length_x(p: &mut Parser, value: &[u8]) -> f32 {
    let length = p.actual_width();
    p.parse_coordinate(value, 0.0, length)
}

fn length_y(p: &mut Parser, value: &[u8]) -> f32 {
    let length = p.actual_height();
    p.parse_coordinate(value, 0.0, length)
}

pub(super) fn parse_rect(p: &mut Parser, attrs: &Attrs) {
    let (mut x, mut y, mut w, mut h, mut rx, mut ry) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, -1.0f32, -1.0f32);
    for &(name, value) in attrs {
        if p.parse_attr(name, value) {
            continue;
        }
        match name {
            b"x" => x = coordinate_x(p, value),
            b"y" => y = coordinate_y(p, value),
            b"width" => w = length_x(p, value),
            b"height" => h = length_y(p, value),
            b"rx" => rx = length_x(p, value).abs(),
            b"ry" => ry = length_y(p, value).abs(),
            _ => {}
        }
    }
    if rx < 0.0 && ry > 0.0 {
        rx = ry;
    }
    if ry < 0.0 && rx > 0.0 {
        ry = rx;
    }
    rx = rx.max(0.0).min(w / 2.0);
    ry = ry.max(0.0).min(h / 2.0);
    if w != 0.0 && h != 0.0 {
        p.reset_path();
        let (right, bottom) = (x + w, y + h);
        if rx < 0.00001 || ry < 0.0001 {
            p.move_to(Point::new(x, y));
            p.line_to(Point::new(right, y));
            p.line_to(Point::new(right, bottom));
            p.line_to(Point::new(x, bottom));
        } else {
            let k = 1.0 - KAPPA90;
            p.move_to(Point::new(x + rx, y));
            p.line_to(Point::new(right - rx, y));
            p.cubic_bez_to(Point::new(right - rx * k, y), Point::new(right, y + ry * k), Point::new(right, y + ry));
            p.line_to(Point::new(right, bottom - ry));
            p.cubic_bez_to(Point::new(right, bottom - ry * k), Point::new(right - rx * k, bottom), Point::new(right - rx, bottom));
            p.line_to(Point::new(x + rx, bottom));
            p.cubic_bez_to(Point::new(x + rx * k, bottom), Point::new(x, bottom - ry * k), Point::new(x, bottom - ry));
            p.line_to(Point::new(x, y + ry));
            p.cubic_bez_to(Point::new(x, y + ry * k), Point::new(x + rx * k, y), Point::new(x + rx, y));
        }
        p.add_path(true);
        p.add_shape();
    }
}

fn ellipse_path(p: &mut Parser, cx: f32, cy: f32, rx: f32, ry: f32) {
    let (kx, ky) = (rx * KAPPA90, ry * KAPPA90);
    p.reset_path();
    p.move_to(Point::new(cx + rx, cy));
    p.cubic_bez_to(Point::new(cx + rx, cy + ky), Point::new(cx + kx, cy + ry), Point::new(cx, cy + ry));
    p.cubic_bez_to(Point::new(cx - kx, cy + ry), Point::new(cx - rx, cy + ky), Point::new(cx - rx, cy));
    p.cubic_bez_to(Point::new(cx - rx, cy - ky), Point::new(cx - kx, cy - ry), Point::new(cx, cy - ry));
    p.cubic_bez_to(Point::new(cx + kx, cy - ry), Point::new(cx + rx, cy - ky), Point::new(cx + rx, cy));
    p.add_path(true);
    p.add_shape();
}

pub(super) fn parse_circle(p: &mut Parser, attrs: &Attrs) {
    let (mut cx, mut cy, mut r) = (0.0f32, 0.0f32, 0.0f32);
    for &(name, value) in attrs {
        if p.parse_attr(name, value) {
            continue;
        }
        match name {
            b"cx" => cx = coordinate_x(p, value),
            b"cy" => cy = coordinate_y(p, value),
            b"r" => {
                let length = p.actual_length();
                r = p.parse_coordinate(value, 0.0, length).abs();
            }
            _ => {}
        }
    }
    if r > 0.0 {
        ellipse_path(p, cx, cy, r, r);
    }
}

pub(super) fn parse_ellipse(p: &mut Parser, attrs: &Attrs) {
    let (mut cx, mut cy, mut rx, mut ry) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for &(name, value) in attrs {
        if p.parse_attr(name, value) {
            continue;
        }
        match name {
            b"cx" => cx = coordinate_x(p, value),
            b"cy" => cy = coordinate_y(p, value),
            b"rx" => rx = length_x(p, value).abs(),
            b"ry" => ry = length_y(p, value).abs(),
            _ => {}
        }
    }
    if rx > 0.0 && ry > 0.0 {
        ellipse_path(p, cx, cy, rx, ry);
    }
}

pub(super) fn parse_line(p: &mut Parser, attrs: &Attrs) {
    let (mut x1, mut y1, mut x2, mut y2) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for &(name, value) in attrs {
        if p.parse_attr(name, value) {
            continue;
        }
        match name {
            b"x1" => x1 = coordinate_x(p, value),
            b"y1" => y1 = coordinate_y(p, value),
            b"x2" => x2 = coordinate_x(p, value),
            b"y2" => y2 = coordinate_y(p, value),
            _ => {}
        }
    }
    p.reset_path();
    p.move_to(Point::new(x1, y1));
    p.line_to(Point::new(x2, y2));
    p.add_path(false);
    p.add_shape();
}

pub(super) fn parse_poly(p: &mut Parser, attrs: &Attrs, close: bool) {
    p.reset_path();
    let mut started = false;
    for &(name, value) in attrs {
        if p.parse_attr(name, value) || name != b"points" {
            continue;
        }
        let mut s = value;
        let mut coordinate = || {
            (!s.is_empty()).then(|| {
                let (item, rest) = next_path_item(s);
                s = rest;
                atof(item) as f32
            })
        };
        while let (Some(x), Some(y)) = (coordinate(), coordinate()) {
            if started {
                p.line_to(Point::new(x, y));
            } else {
                p.move_to(Point::new(x, y));
                started = true;
            }
        }
    }
    p.add_path(close);
    p.add_shape();
}

pub(super) fn parse_svg(p: &mut Parser, attrs: &Attrs) {
    for &(name, value) in attrs {
        if p.parse_attr(name, value) {
            continue;
        }
        match name {
            b"width" => p.width = p.parse_coordinate(value, 0.0, 0.0),
            b"height" => p.height = p.parse_coordinate(value, 0.0, 0.0),
            b"viewBox" => {
                let values = scan_view_box(value);
                let slots = [&mut p.view_minx, &mut p.view_miny, &mut p.view_width, &mut p.view_height];
                for (slot, value) in slots.into_iter().zip(values) {
                    *slot = value;
                }
            }
            b"preserveAspectRatio" => {
                let has = |needle: &[u8]| value.windows(needle.len()).any(|window| window == needle);
                if has(b"none") {
                    p.align_type = super::ALIGN_NONE;
                } else {
                    if has(b"xMin") {
                        p.align_x = super::ALIGN_MIN;
                    } else if has(b"xMid") {
                        p.align_x = super::ALIGN_MID;
                    } else if has(b"xMax") {
                        p.align_x = super::ALIGN_MAX;
                    }
                    if has(b"yMin") {
                        p.align_y = super::ALIGN_MIN;
                    } else if has(b"yMid") {
                        p.align_y = super::ALIGN_MID;
                    } else if has(b"yMax") {
                        p.align_y = super::ALIGN_MAX;
                    }
                    p.align_type = if has(b"slice") { super::ALIGN_SLICE } else { super::ALIGN_MEET };
                }
            }
            _ => {}
        }
    }
}
