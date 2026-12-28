const LANE: f32 = 5.0;
const LANES: usize = 8;
const BEND: f32 = 6.0;
const GAP: f32 = 10.0;
const DROP: f32 = 3.0;
pub(super) const PAD: f32 = 3.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum State {
    Ready,
    Busy,
    Working,
    Done,
    Stopped,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Tone {
    Faded,
    Copper,
    Error,
}

pub(super) struct Part {
    pub parent: Option<usize>,
    pub center: f32,
    pub size: f32,
    pub pad: f32,
    pub y: f32,
    pub state: State,
}

pub(super) struct Line {
    pub points: Vec<[f32; 2]>,
    pub tone: Tone,
    pub square: bool,
}

pub(super) struct Pad {
    pub at: [f32; 2],
    pub tone: Tone,
    pub filled: bool,
}

#[derive(Default)]
pub(super) struct Board {
    pub lines: Vec<Line>,
    pub pads: Vec<Pad>,
    pub live: Vec<Vec<[f32; 2]>>,
}

fn aligned(v: f32) -> f32 {
    v.floor() + 0.25
}

pub(super) fn route(parts: &[Part]) -> Board {
    let mut board = Board::default();
    for (starter, from) in parts.iter().enumerate() {
        let children: Vec<&Part> = parts.iter().filter(|part| part.parent == Some(starter)).collect();
        let lanes = children.len().min(LANES);
        if lanes == 0 { continue; }
        let right = aligned(from.center + LANE * (lanes.min(3) - 1) as f32 / 2.0);
        let top = aligned(from.y) + from.size / 2.0 + DROP;
        let quiet = from.state == State::Stopped;
        for (index, part) in children.into_iter().enumerate() {
            let x = right - LANE * index.min(lanes - 1) as f32;
            let y = aligned(part.y);
            let edge = part.pad - PAD;
            let trunk = vec![[x, top], [x, y - BEND], [x + BEND, y]];
            let base = if quiet || part.state == State::Ready { Tone::Faded } else { Tone::Copper };
            let end = match part.state {
                State::Failed => Tone::Error,
                State::Stopped => Tone::Faded,
                _ => base,
            };
            if matches!(part.state, State::Stopped | State::Failed) {
                let gap = GAP.min(edge - (x + BEND) - 4.0).max(4.0);
                let middle = ((x + BEND + edge) / 2.0).round();
                board.lines.push(Line { points: trunk, tone: base, square: false });
                board.lines.push(Line { points: vec![[x + BEND, y], [middle - gap / 2.0, y]], tone: base, square: true });
                board.lines.push(Line { points: vec![[middle + gap / 2.0, y], [edge, y]], tone: end, square: true });
            } else {
                let mut points = trunk;
                points.push([edge, y]);
                if part.state == State::Working && !quiet {
                    board.live.push(points.clone());
                }
                board.lines.push(Line { points, tone: base, square: false });
            }
            board.pads.push(Pad { at: [part.pad, y], tone: end, filled: part.state == State::Done });
        }
    }
    board.lines.sort_by_key(|line| line.tone);
    board
}
