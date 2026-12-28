use std::rc::Rc;

use kelvin_ax::bots::Face;
use kelvin_engine::pcb::board_outline::board_polygon_outlines;
use rune::{El, Icon, Shape, canvas, el, icon};

use super::State;
use crate::theme::{marks, motion, radius};

macro_rules! board {
    ($name:literal, $body:literal) => {
        Icon { name: concat!("kelvin-face-", $name), view: 32.0, body: concat!(r#"<g fill="currentColor">"#, $body, "</g>") }
    };
}

macro_rules! silk {
    ($name:literal, $body:literal) => {
        Icon { name: concat!("kelvin-silk-", $name), view: 32.0, body: concat!(r#"<g fill="none" stroke="currentColor" stroke-width="2.15" stroke-linecap="round" stroke-linejoin="round">"#, $body, "</g>") }
    };
}

pub(super) const OUTLINES: usize = 8;
pub(super) const MARKS: usize = 12;
pub(super) const COLORS: usize = 7;

static OUTLINE: [Icon; OUTLINES] = [
    board!("projects", r#"<path d="M2 9Q2 3 8 3H19Q21 3 22.5 4.5L28.5 10.5Q30 12 30 14V23Q30 29 24 29H8Q2 29 2 23Z"/>"#),
    board!("schematic", r#"<circle cx="16" cy="16" r="14.5"/>"#),
    board!("parts", r#"<rect x="5" y="4.5" width="22" height="23" rx="4"/><path d="M3 9H29M3 16H29M3 23H29" stroke="currentColor" stroke-width="4" stroke-linecap="round"/>"#),
    board!("layout", r#"<path d="M1.5 15.5Q1.5 13 3 11.5L11.5 3Q13 1.5 15.5 1.5H24Q30.5 1.5 30.5 8V16.5Q30.5 19 29 20.5L20.5 29Q19 30.5 16.5 30.5H8Q1.5 30.5 1.5 24Z"/>"#),
    board!("reviewer", r#"<path d="M12.5 2H19.5Q22 2 23.5 3.5L28.5 8.5Q30 10 30 12.5V19.5Q30 22 28.5 23.5L23.5 28.5Q22 30 19.5 30H12.5Q10 30 8.5 28.5L3.5 23.5Q2 22 2 19.5V12.5Q2 10 3.5 8.5L8.5 3.5Q10 2 12.5 2Z"/>"#),
    board!("case", r#"<path d="M13.5 1.8Q16 .3 18.5 1.8L27 6.7Q29.5 8.1 29.5 11V21Q29.5 23.9 27 25.3L18.5 30.2Q16 31.7 13.5 30.2L5 25.3Q2.5 23.9 2.5 21V11Q2.5 8.1 5 6.7Z"/>"#),
    board!("firmware", r#"<rect x="1" y="4" width="30" height="24" rx="8"/>"#),
    board!("custom", r#"<path d="M10 2H22L30 10V22L22 30H10L2 22V10Z"/>"#),
];

static STOCK_SILK: [Icon; 7] = [
    silk!("stock-projects", r#"<circle cx="10" cy="11" r="2.1"/><circle cx="22" cy="21" r="2.1"/><path d="M12 11H14.5L18 14.5V18L20.5 20M8 19V22H11"/>"#),
    silk!("stock-schematic", r#"<path d="M6 16H13M19 16H26M13 10V22M19 10V22"/>"#),
    silk!("stock-parts", r#"<rect x="10.5" y="10" width="11" height="12" rx="1.8"/><path d="M14 13.6H14.1"/>"#),
    silk!("stock-layout", r#"<circle cx="9" cy="21.5" r="2.2"/><circle cx="23" cy="10.5" r="2.2"/><path d="M11.2 21.5H14L18 17.5V12.5L20 10.5H20.8M7 15H10L15 10V7"/>"#),
    silk!("stock-reviewer", r#"<path d="M6 17H10L13 10L17 22L20 15H26"/>"#),
    silk!("stock-case", r#"<path d="M7.5 11.5L16 16.5L24.5 11.5M16 16.5V25M12 9L20.5 14"/>"#),
    silk!("stock-firmware", r#"<path d="M8 11.5L13 16L8 20.5M17 20.5H23"/>"#),
];

static MARK: [Icon; MARKS] = [
    silk!("capacitor", r#"<path d="M7 16H13.5M18.5 16H25M13.5 9.5V22.5M18.5 9.5V22.5"/>"#),
    silk!("resistor", r#"<path d="M5 16H8L10.5 11L14 21L18 11L21.5 21L24 16H27"/>"#),
    silk!("opamp", r#"<path d="M11 8.5V23.5L23 16ZM6 12.5H11M6 19.5H11M23 16H27"/>"#),
    silk!("connector", r#"<g fill="currentColor" stroke="none"><circle cx="12.5" cy="9.5" r="2.1"/><circle cx="19.5" cy="9.5" r="2.1"/><circle cx="12.5" cy="16" r="2.1"/><circle cx="19.5" cy="16" r="2.1"/><circle cx="12.5" cy="22.5" r="2.1"/><circle cx="19.5" cy="22.5" r="2.1"/></g>"#),
    silk!("coil", r#"<path d="M5 19H7A3 4 0 0 1 13 19A3 4 0 0 1 19 19A3 4 0 0 1 25 19H27"/>"#),
    silk!("crystal", r#"<path d="M5 16H9M9 10V22M13.5 10H18.5V22H13.5ZM23 10V22M23 16H27"/>"#),
    silk!("antenna", r#"<path d="M9 9H23L16 17ZM16 9V25"/>"#),
    silk!("battery", r#"<path d="M5 16H9M9 8.5V23.5M13.5 13V19M18 8.5V23.5M22.5 13V19M22.5 16H27"/>"#),
    silk!("switch", r#"<circle cx="9" cy="20" r="1.7"/><circle cx="23" cy="20" r="1.7"/><path d="M10.5 19L22 10.5"/>"#),
    silk!("led", r#"<path d="M9 14V24L17 19ZM17 14V24M5 19H9M17 19H23M17.5 11L22 6.5M22 6.5H18.5M22 6.5V10M22.5 13.5L26 10"/>"#),
    silk!("thermometer", r#"<path d="M13.7 8.5a2.3 2.3 0 0 1 4.6 0v10a4.4 4.4 0 1 1-4.6 0ZM16 14V21.5"/>"#),
    silk!("wave", r#"<path d="M5 16C8 7 13 7 16 16S24 25 27 16"/>"#),
];

#[derive(Clone, Copy)]
enum Look {
    Stock(usize),
    Made(Face),
    Board(Face),
}

fn hash(id: &str) -> u64 {
    id.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3))
}

fn derived(id: &str) -> Face {
    let hash = hash(id);
    let pick = |shift: u32, of: usize| ((hash >> shift) % of as u64) as u8;
    Face { outline: pick(8, OUTLINES), mark: pick(24, MARKS), color: pick(40, COLORS) }
}

fn stock(id: &str) -> Option<usize> {
    kelvin_ax::bots::STOCK.iter().position(|stock| stock.0 == id)
}

fn look(s: &State, id: &str) -> Look {
    let bot = s.bots.bot(id);
    if let Some(face) = bot.and_then(|bot| bot.face) {
        return Look::Made(face);
    }
    if let Some(index) = stock(id) {
        return Look::Stock(index);
    }
    let face = derived(id);
    if bot.is_some_and(|bot| bot.project.is_some()) { Look::Board(face) } else { Look::Made(face) }
}

fn stock_like(index: usize) -> Face {
    const NEAREST: [u8; 7] = [3, 0, 5, 1, 11, 8, 9];
    Face { outline: index as u8, mark: NEAREST[index], color: index as u8 }
}

pub(super) fn copied(s: &State, id: &str) -> Option<Face> {
    match look(s, id) {
        Look::Stock(index) => Some(stock_like(index)),
        _ => s.bots.bot(id).and_then(|bot| bot.face),
    }
}

pub(super) fn chosen(s: &State, id: &str) -> Face {
    match look(s, id) {
        Look::Stock(index) => stock_like(index),
        Look::Made(face) | Look::Board(face) => face,
    }
}

pub(super) fn outline(s: &State, id: &str) -> Option<usize> {
    match look(s, id) {
        Look::Stock(index) => Some(index),
        Look::Made(face) => Some(usize::from(face.outline) % OUTLINES),
        Look::Board(_) => None,
    }
}

pub(super) fn color(s: &State, id: &str) -> rune::Color {
    match look(s, id) {
        Look::Stock(index) => marks::bot(index),
        Look::Made(face) | Look::Board(face) => marks::bot(usize::from(face.color) % COLORS),
    }
}

fn layers(size: f32, board: &'static Icon, ink: rune::Color, mark: &'static Icon) -> El {
    el().size(size, size).a11y_hidden()
        .child(icon(board, size).color(ink))
        .child(icon(mark, size).color(marks::silkscreen()).absolute(0.0, 0.0))
}

pub(super) fn made(face: Face, size: f32) -> El {
    layers(size, &OUTLINE[usize::from(face.outline) % OUTLINES], marks::bot(usize::from(face.color) % COLORS), &MARK[usize::from(face.mark) % MARKS])
}

pub(super) fn outline_only(outline: usize, size: f32, ink: rune::Color) -> El {
    el().size(size, size).a11y_hidden().child(icon(&OUTLINE[outline % OUTLINES], size).color(ink))
}

pub(super) fn mark_only(mark: usize, size: f32, ink: rune::Color) -> El {
    el().size(size, size).a11y_hidden().child(icon(&MARK[mark % MARKS], size).color(ink))
}

type Points = Rc<Vec<[f32; 2]>>;

fn outline_points(s: &State) -> Option<Points> {
    let engine = s.engine.as_ref()?;
    let stamp = (s.engine_nonce, engine.revision());
    if let Some((known, points)) = s.bots.page.board.borrow().as_ref() && *known == stamp {
        return points.clone();
    }
    let points = engine.design().board.as_ref().and_then(|(_, board)| {
        let (closed, set) = board_polygon_outlines(board, false);
        if !closed || set.outline_count() == 0 { return None; }
        let corners = set.coutline(0).cpoints();
        let (mut low, mut high) = ([f32::MAX; 2], [f32::MIN; 2]);
        let corners: Vec<[f32; 2]> = corners.iter().map(|point| [point.x as f32, point.y as f32]).collect();
        for corner in &corners {
            for axis in 0..2 {
                low[axis] = low[axis].min(corner[axis]);
                high[axis] = high[axis].max(corner[axis]);
            }
        }
        let long = (high[0] - low[0]).max(high[1] - low[1]);
        (corners.len() >= 3 && long > 0.0).then(|| Rc::new(corners.iter().map(|corner| {
            [0, 1].map(|axis| (corner[axis] - (low[axis] + high[axis]) / 2.0) / long)
        }).collect()))
    });
    *s.bots.page.board.borrow_mut() = Some((stamp, points.clone()));
    points
}

fn own_board(s: &State, id: &str) -> Option<Points> {
    let project = s.bots.bot(id)?.project.as_ref()?;
    let engine = s.engine.as_ref()?;
    (project.parent()? == engine.design().dir).then(|| outline_points(s))?
}

fn board(s: &State, id: &str, face: Face, size: f32) -> El {
    let ink = marks::bot(usize::from(face.color) % COLORS);
    let points = own_board(s, id);
    let unit = size / 32.0;
    let joint = 2.0 * unit;
    let span = 26.0 * unit;
    let (middle, short) = (size / 2.0, points.as_ref().map(|points| {
        let extent = |axis: usize| points.iter().map(|point| point[axis].abs()).fold(0.0_f32, f32::max) * 2.0;
        extent(0).min(extent(1))
    }));
    let shape = match &points {
        Some(points) => {
            let placed: Vec<[f32; 2]> = points.iter().map(|point| [middle + point[0] * span, middle + point[1] * span]).collect();
            Shape::new().fill(placed.clone(), ink).stroke_with(placed, true, joint, rune::LineCap::Round, ink)
        }
        None => Shape::new(),
    };
    let mark_size = short.map_or(size * 0.82, |short| (short * 32.0 / 20.0).clamp(0.55, 1.0) * size * 0.9);
    let inset = (size - mark_size) / 2.0;
    let base = el().size(size, size).a11y_hidden();
    let base = if points.is_some() {
        base.child(canvas(shape).size(size, size).absolute(0.0, 0.0))
    } else {
        base.child(el().absolute(unit, 6.0 * unit).size(30.0 * unit, 20.0 * unit).radius(radius::INSET * unit).fill(ink))
    };
    base.child(icon(&MARK[usize::from(face.mark) % MARKS], mark_size).color(marks::silkscreen()).absolute(inset, inset))
}

pub(super) fn face(s: &State, bot: &str, size: f32) -> El {
    match look(s, bot) {
        Look::Stock(index) => layers(size, &OUTLINE[index], marks::bot(index), &STOCK_SILK[index]),
        Look::Made(face) => made(face, size),
        Look::Board(face) => board(s, bot, face, size),
    }
}

pub(super) fn alive(s: &State, bot: &str, size: f32) -> El {
    let (width, gap) = if size < 20.0 { (1.25, 1.5) } else { (1.5, 2.0) };
    let out = gap + width;
    let across = size + 2.0 * out;
    let ink = color(s, bot);
    let ring = if motion::reduced() {
        el().size(across, across).radius(radius::FULL).border(width, ink.alpha(0.5))
    } else {
        let radius = (across - width) / 2.0;
        let arc: Vec<[f32; 2]> = (0..=24).map(|step| {
            let angle = std::f32::consts::FRAC_PI_2 * step as f32 / 24.0 - std::f32::consts::FRAC_PI_2;
            [across / 2.0 + radius * angle.cos(), across / 2.0 + radius * angle.sin()]
        }).collect();
        canvas(Shape::new().stroke(arc, width, ink)).size(across, across).looping(rune::LoopSpec::rotation(1.6))
    };
    el().size(size, size).a11y_hidden().child(face(s, bot, size)).child(ring.absolute(-out, -out).a11y_hidden())
}
