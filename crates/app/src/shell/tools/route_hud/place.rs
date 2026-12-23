pub type Rect = [f32; 4];
pub type Track = (Vec<[f32; 2]>, f32);

pub const EDGE: f32 = 8.0;
const GAPS: [f32; 6] = [18.0, 34.0, 56.0, 86.0, 124.0, 172.0];
const SIDES: [[f32; 2]; 8] = [[-1.0, 1.0], [1.0, 1.0], [-1.0, -1.0], [1.0, -1.0], [-1.0, 0.0], [1.0, 0.0], [0.0, -1.0], [0.0, 1.0]];
pub const CURSOR_CLEAR: f32 = 16.0;
pub const TRACK_CLEAR: f32 = 5.0;
pub const PANEL_CLEAR: f32 = 8.0;
const TARGET_CLEAR: f32 = 3.0;
const GRID_STEP: f32 = 24.0;
const OFF_THE_CURSOR_COST: f32 = 40.0;
const TARGET_COST: f32 = 2000.0;
const PAD_COST_PER_AREA: f32 = 0.08;
const PAD_COST_CAP: f32 = 110.0;
const AHEAD_COST: f32 = 110.0;
const AHEAD_REACH: f32 = 240.0;
const AHEAD_HALF_WIDTH: f32 = 32.0;
const HOLD: f32 = 45.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Spot {
    Beside { gap: usize, side: usize },
    Fixed([f32; 2]),
}

#[derive(Default)]
pub struct Around {
    pub cursor: [f32; 2],
    pub viewport: [f32; 2],
    pub reserved_bottom: f32,
    pub heading: [f32; 2],
    pub panels: Vec<Rect>,
    pub track: Vec<Track>,
    pub vias: Vec<Rect>,
    pub targets: Vec<Rect>,
    pub pads: Vec<Rect>,
}

pub fn grown(r: Rect, by: f32) -> Rect {
    [r[0] - by, r[1] - by, r[2] + by, r[3] + by]
}

pub fn overlaps(a: Rect, b: Rect) -> bool {
    a[0] < b[2] && a[2] > b[0] && a[1] < b[3] && a[3] > b[1]
}

fn shared(a: Rect, b: Rect) -> f32 {
    (a[2].min(b[2]) - a[0].max(b[0])).max(0.0) * (a[3].min(b[3]) - a[1].max(b[1])).max(0.0)
}

pub fn segment_meets(a: [f32; 2], b: [f32; 2], r: Rect) -> bool {
    let (mut enter, mut leave) = (0.0f32, 1.0f32);
    for axis in 0..2 {
        let step = b[axis] - a[axis];
        let (lo, hi) = (r[axis], r[axis + 2]);
        if step == 0.0 {
            if a[axis] <= lo || a[axis] >= hi {
                return false;
            }
            continue;
        }
        let (first, second) = ((lo - a[axis]) / step, (hi - a[axis]) / step);
        enter = enter.max(first.min(second));
        leave = leave.min(first.max(second));
    }
    enter < leave
}

fn rect_at(around: &Around, spot: Spot, size: [f32; 2]) -> Rect {
    let at = match spot {
        Spot::Fixed(at) => at,
        Spot::Beside { gap, side } => [0, 1].map(|axis| {
            let toward = SIDES[side][axis];
            let from = around.cursor[axis];
            let at = if toward < 0.0 {
                from - GAPS[gap] - size[axis]
            } else if toward > 0.0 {
                from + GAPS[gap]
            } else {
                from - size[axis] / 2.0
            };
            at.round()
        }),
    };
    [at[0], at[1], at[0] + size[0], at[1] + size[1]]
}

fn floor_y(around: &Around) -> f32 {
    around.viewport[1] - around.reserved_bottom - EDGE
}

fn allowed(around: &Around, r: Rect) -> bool {
    let inside = r[0] >= EDGE && r[1] >= EDGE && r[2] <= around.viewport[0] - EDGE && r[3] <= floor_y(around);
    let cursor = grown([around.cursor[0], around.cursor[1], around.cursor[0], around.cursor[1]], CURSOR_CLEAR);
    inside
        && !overlaps(r, cursor)
        && !around.panels.iter().any(|&panel| overlaps(r, grown(panel, PANEL_CLEAR)))
        && !around.vias.iter().any(|&via| overlaps(r, grown(via, TRACK_CLEAR)))
        && !around.track.iter().any(|(points, half)| {
            let room = grown(r, half + TRACK_CLEAR);
            points.windows(2).any(|s| segment_meets(s[0], s[1], room))
        })
}

fn cost(around: &Around, r: Rect, spot: Spot, held: bool) -> f32 {
    let cursor = around.cursor;
    let away = (r[0] - cursor[0]).max(cursor[0] - r[2]).max(0.0).hypot((r[1] - cursor[1]).max(cursor[1] - r[3]).max(0.0));
    let targets = around.targets.iter().filter(|&&pad| overlaps(r, grown(pad, TARGET_CLEAR))).count() as f32;
    let pads: f32 = if held { 0.0 } else { around.pads.iter().map(|&pad| (shared(r, pad) * PAD_COST_PER_AREA).min(PAD_COST_CAP)).sum() };
    let length = around.heading[0].hypot(around.heading[1]);
    let ahead = if length <= f32::EPSILON {
        0.0
    } else {
        let unit = [around.heading[0] / length, around.heading[1] / length];
        let to = [(r[0] + r[2]) / 2.0 - cursor[0], (r[1] + r[3]) / 2.0 - cursor[1]];
        let facing = (to[0] * unit[0] + to[1] * unit[1]) / to[0].hypot(to[1]).max(1.0);
        let reach = [cursor[0] + unit[0] * AHEAD_REACH, cursor[1] + unit[1] * AHEAD_REACH];
        let blocks = segment_meets(cursor, reach, grown(r, AHEAD_HALF_WIDTH));
        AHEAD_COST * ((facing - 0.2) / 0.8).max(0.0) + if blocks { AHEAD_COST } else { 0.0 }
    };
    let loose = if matches!(spot, Spot::Fixed(_)) { OFF_THE_CURSOR_COST } else { 0.0 };
    away + targets * TARGET_COST + pads + ahead + loose - if held { HOLD } else { 0.0 }
}

fn floor(around: &Around, r: Rect, spot: Spot, held: bool) -> f32 {
    let cursor = around.cursor;
    let away = (r[0] - cursor[0]).max(cursor[0] - r[2]).max(0.0).hypot((r[1] - cursor[1]).max(cursor[1] - r[3]).max(0.0));
    let loose = if matches!(spot, Spot::Fixed(_)) { OFF_THE_CURSOR_COST } else { 0.0 };
    away + loose - if held { HOLD } else { 0.0 }
}

type Best = Option<(f32, usize, Spot, Rect)>;

fn consider(best: &mut Best, around: &Around, held: Option<Spot>, order: usize, spot: Spot, r: Rect) {
    if allowed(around, r) {
        let price = cost(around, r, spot, held == Some(spot));
        if best.is_none_or(|(least, first, ..)| price < least || (price == least && order < first)) {
            *best = Some((price, order, spot, r));
        }
    }
}

pub fn place(around: &Around, size: [f32; 2], held: Option<Spot>) -> Option<(Spot, Rect)> {
    let mut best: Best = None;
    let beside = (0..GAPS.len()).flat_map(|gap| (0..SIDES.len()).map(move |side| Spot::Beside { gap, side }));
    for spot in held.into_iter().chain(beside) {
        consider(&mut best, around, held, 0, spot, rect_at(around, spot, size));
    }
    if best.is_none_or(|(price, ..)| price >= TARGET_COST - HOLD) {
        let columns = ((around.viewport[0] - size[0] - 2.0 * EDGE) / GRID_STEP).max(0.0) as usize;
        let rows = ((floor_y(around) - size[1] - EDGE) / GRID_STEP).max(0.0) as usize;
        let mut grid: Vec<(f32, usize, Spot, Rect)> = (0..=rows)
            .flat_map(|row| (0..=columns).map(move |column| Spot::Fixed([EDGE + column as f32 * GRID_STEP, EDGE + row as f32 * GRID_STEP])))
            .enumerate()
            .map(|(order, spot)| {
                let r = rect_at(around, spot, size);
                (floor(around, r, spot, held == Some(spot)), order + 1, spot, r)
            })
            .collect();
        grid.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        for (floor, order, spot, r) in grid {
            if best.is_some_and(|(least, ..)| floor > least) {
                break;
            }
            consider(&mut best, around, held, order, spot, r);
        }
    }
    best.map(|(_, _, spot, r)| (spot, r))
}
