use kelvin_engine::geom::V2;
use kelvin_engine::gerber::NM_PER_IU;
use kelvin_engine::pcb::pad::PadAttrib;

use super::{Board, BoardTrack, Findings, Hole, HoleShape, ReadFile, is_npth};

const TOLERANCE_NM: i64 = 5_000;
type Point = (i64, i64);

struct Drill {
    start: Point,
    end: Point,
    width: i64,
    plated: Option<bool>,
}

impl Drill {
    fn board(a: V2, b: V2, width: i32, plated: bool) -> Self {
        let point = |p: V2| (i64::from(p.x), i64::from(p.y));
        Self { start: point(a), end: point(b), width: i64::from(width), plated: Some(plated) }
    }

    fn file(hole: Hole) -> Option<Self> {
        let (a, b, width) = match hole.shape {
            HoleShape::Round { center, diameter } => (center, center, diameter),
            HoleShape::Slot { start, end, width } => (start, end, width),
            HoleShape::Arc { .. } => return None,
        };
        let point = |p: V2| (i64::from(p.x) * NM_PER_IU, -i64::from(p.y) * NM_PER_IU);
        Some(Self { start: point(a), end: point(b), width: i64::from(width) * NM_PER_IU, plated: hole.plated })
    }

    fn left(&self) -> i64 {
        self.start.0.min(self.end.0)
    }

    fn matches(&self, file: &Self) -> bool {
        let close = |a: Point, b: Point| (a.0 - b.0).abs() <= TOLERANCE_NM && (a.1 - b.1).abs() <= TOLERANCE_NM;
        (self.width - file.width).abs() <= TOLERANCE_NM
            && (self.start == self.end) == (file.start == file.end)
            && (file.plated.is_none() || self.plated == file.plated)
            && ((close(self.start, file.start) && close(self.end, file.end)) || (close(self.start, file.end) && close(self.end, file.start)))
    }

    fn describe(&self) -> String {
        let point = |p: Point| format!("({}, {})", mm(p.0), mm(p.1));
        let kind = if self.plated == Some(true) { "plated" } else { "non-plated" };
        if self.start == self.end {
            format!("{kind} {} mm hole at {} mm", mm(self.width), point(self.start))
        } else {
            format!("{kind} {} mm slot from {} to {} mm", mm(self.width), point(self.start), point(self.end))
        }
    }
}

fn mm(nm: i64) -> f64 {
    nm as f64 / 1e6
}

fn difference(mut board: Vec<Drill>, mut files: Vec<Drill>, what: &str) -> Option<(&'static str, String)> {
    if board.len() != files.len() {
        return Some(("drill_count_differs", format!("the drill files hold {} {what}, the board has {}", files.len(), board.len())));
    }
    board.sort_by_key(|hole| hole.width);
    files.sort_by_key(|hole| hole.width);
    if let Some((b, f)) = board.iter().zip(&files).find(|(b, f)| (b.width - f.width).abs() > TOLERANCE_NM) {
        return Some(("drill_size_differs", format!("the drill files hold a {} mm hole where the board has {} mm, among the {what}", mm(f.width), mm(b.width))));
    }
    board.sort_by_key(Drill::left);
    files.sort_by_key(Drill::left);
    let mut used = vec![false; files.len()];
    for hole in board {
        let first = files.partition_point(|f| f.left() < hole.left() - TOLERANCE_NM);
        let last = files.partition_point(|f| f.left() <= hole.left() + TOLERANCE_NM);
        let Some(index) = (first..last).find(|&i| !used[i] && hole.matches(&files[i])) else {
            return Some(("drill_geometry_differs", format!("no matching {} in the drill files. Check the drill origin, plating and tool assignment", hole.describe())));
        };
        used[index] = true;
    }
    None
}

pub(super) fn check(board: &Board, reads: &[ReadFile], findings: &mut Findings) {
    let drills: Vec<_> = reads.iter().filter(|read| read.kind == "excellon" && !read.skipped).collect();
    let separate = drills.iter().any(|read| is_npth(read));
    let mut groups = [(Vec::new(), Vec::new()), (Vec::new(), Vec::new())];
    for pad in board.footprints.iter().flat_map(|fp| &fp.pads).filter(|pad| pad.padstack.drill.size.x > 0) {
        let segment = pad.effective_hole_shape();
        let npth = pad.attribute == PadAttrib::Npth;
        groups[usize::from(npth && separate)].0.push(Drill::board(segment.get_start(), segment.get_end(), segment.width(), !npth));
    }
    for track in &board.tracks {
        if let BoardTrack::Via(via) = track && via.padstack.drill.size.x > 0 {
            groups[0].0.push(Drill::board(via.pos, via.pos, via.padstack.drill.size.x, true));
        }
    }
    for read in &drills {
        let Some(image) = &read.image else { continue };
        let group = usize::from(is_npth(read));
        for hole in image.holes() {
            let Some(file) = Drill::file(hole) else {
                findings.add("drill_geometry_unchecked", &format!("{} contains a curved drill path that cannot be matched to a board pad or via", read.name), [read.name.as_str()]);
                return;
            };
            groups[group].1.push(file);
        }
    }
    for (i, (expected, actual)) in groups.into_iter().enumerate() {
        let what = if !separate { "holes" } else if i == 0 { "plated holes" } else { "non-plated holes" };
        if let Some((kind, detail)) = difference(expected, actual, what) {
            findings.add(kind, &detail, drills.iter().filter(|file| usize::from(is_npth(file)) == i).map(|read| read.name.as_str()));
        }
    }
}
