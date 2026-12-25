// Port of KiCad 10.0.8 thirdparty/potrace/src/potracelib.cpp, curve.cpp and include/potracelib.h, curve.h, bitmap.h (the types, the bitmap and potrace_trace).

mod curve_fit;
mod decompose;
mod trace;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DPoint {
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Segment {
    Curveto { control1: DPoint, control2: DPoint, end: DPoint },
    Corner { vertex: DPoint, end: DPoint },
}

impl Segment {
    pub fn end(&self) -> DPoint {
        match *self {
            Segment::Curveto { end, .. } | Segment::Corner { end, .. } => end,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    Plus,
    Minus,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurnPolicy {
    Black,
    White,
    Left,
    Right,
    Minority,
    Majority,
    Random,
}

#[derive(Clone, Debug)]
pub struct Params {
    pub turdsize: i32,
    pub turnpolicy: TurnPolicy,
    pub alphamax: f64,
    pub opticurve: bool,
    pub opttolerance: f64,
}

impl Default for Params {
    fn default() -> Params {
        Params { turdsize: 2, turnpolicy: TurnPolicy::Minority, alphamax: 1.0, opticurve: true, opttolerance: 0.2 }
    }
}

#[derive(Clone, Debug)]
pub struct Bitmap {
    pub w: i32,
    pub h: i32,
    bits: Vec<bool>,
}

impl Bitmap {
    pub fn new(w: i32, h: i32) -> Bitmap {
        Bitmap { w, h, bits: vec![false; (w.max(0) as usize) * (h.max(0) as usize)] }
    }

    fn position(&self, x: i32, y: i32) -> Option<usize> {
        ((0..self.w).contains(&x) && (0..self.h).contains(&y)).then(|| (y as usize) * (self.w as usize) + x as usize)
    }

    pub fn get(&self, x: i32, y: i32) -> bool {
        self.position(x, y).is_some_and(|at| self.bits[at])
    }

    pub fn set(&mut self, x: i32, y: i32, value: bool) {
        if let Some(at) = self.position(x, y) {
            self.bits[at] = value;
        }
    }

    pub(crate) fn clear(&mut self) {
        self.bits.fill(false);
    }
}

#[derive(Clone, Debug)]
pub(crate) struct PrivPath {
    pub(crate) pt: Vec<(i32, i32)>,
    pub(crate) area: i32,
    pub(crate) sign: Sign,
}

#[derive(Clone, Debug)]
pub struct TracedPath {
    pub area: i32,
    pub sign: Sign,
    pub curve: Vec<Segment>,
}

pub fn trace(params: &Params, bm: &Bitmap) -> Vec<TracedPath> {
    decompose::bm_to_pathlist(bm, params).iter().map(|path| TracedPath { area: path.area, sign: path.sign, curve: trace::process_path(path, params) }).collect()
}
