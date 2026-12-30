
use kelvin_ax::ax::{MarkDraw, MarkKind, Out, Reply, Syntax, format_of, show_in_window, syntax_of};
use kelvin_engine::geom::V2;
use kelvin_engine::geom::box2::Box2I;
use rune::{El, Key, KeyEvent, LineCap, Shape, Tx, canvas, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize};
use serde_json::{Value, json};

use super::owner::Answer;
use super::{State, View, reply_value};
use crate::shell::chrome::{caps, lifted};
use crate::shell::ghost_diff::to_screen;
use crate::shell::tools::{board as board_tool, screen};
use crate::shell::modal_open;
use crate::theme::{kit, marks, motion, radius, step, text as ty};

const FRAMING: [&str; 5] = ["focus", "view", "sheet", "box", "violation"];
const HALO: f32 = 2.5;
const LINE: f32 = 2.5;
const RING: f32 = 14.0;
const RING_STEPS: usize = 24;
const BOX_GAP: f32 = 6.0;
const TAG_GAP: f32 = 2.0;
const TAG_EDGE: f32 = 8.0;
const TAG_HEIGHT: f32 = 20.0;
const TAG_CHAR: f32 = 7.0;

pub(in crate::shell) struct Pointing {
    sheet: Option<usize>,
    marks: Vec<MarkDraw>,
}

fn out_of(args: &mut Value) -> Result<Out, String> {
    let syntax = syntax_of(args, Syntax::Mcp);
    format_of(args).map(|format| Out { format, syntax }).map_err(|error| Out { format: Default::default(), syntax }.error(&error))
}

fn only_clears(args: &Value) -> bool {
    args.get("marks").and_then(Value::as_array).is_some_and(Vec::is_empty) && FRAMING.iter().all(|name| args.get(*name).is_none_or(Value::is_null))
}

impl State {
    pub(super) fn show_in_window(&mut self, mut args: Value, reply: Answer) {
        if only_clears(&args) {
            let answer = out_of(&mut args).map(|out| {
                let cleared = self.agents.pointing.take().map_or(0, |held| held.marks.len());
                reply_value(Reply { text: out.text(&json!({ "cleared": cleared }), &[]), images: Vec::new() })
            });
            let _ = reply.send(answer);
            return;
        }
        let Some(engine) = self.engine.as_ref() else {
            let _ = reply.send(Err("the app has no project open".into()));
            return;
        };
        let answer = show_in_window(engine, &mut self.agents.views, args).map(|(framed, out)| {
            self.point(framed.index, framed.frame, framed.drawn.clone());
            reply_value(Reply { text: out.text(&framed, &[]), images: Vec::new() })
        });
        let _ = reply.send(answer);
    }

    pub(in crate::shell) fn point(&mut self, sheet: Option<usize>, frame: Box2I, marks: Vec<MarkDraw>) {
        if sheet.is_some() {
            self.set_view(View::Schematic);
        } else {
            self.set_view(View::Board);
        }
        if let Some(sheet) = sheet.filter(|&sheet| self.sheets.as_ref().is_some_and(|sheets| sheets.current != sheet)) {
            self.go_to_sheet(sheet);
        }
        let (lo, hi) = self.frame_in_canvas(frame);
        self.zoom_to_area(lo, hi);
        self.agents.pointing = Some(Pointing { sheet, marks });
    }

    pub(super) fn frame_in_canvas(&self, frame: Box2I) -> (V2, V2) {
        let (lo, hi) = (V2::new(frame.left(), frame.top()), V2::new(frame.right(), frame.bottom()));
        if self.ui.view != View::Board {
            return (lo, hi);
        }
        let (a, b) = (board_tool::mirror(self, lo), board_tool::mirror(self, hi));
        (V2::new(a.x.min(b.x), lo.y), V2::new(a.x.max(b.x), hi.y))
    }

    fn pointing_here(&self) -> Option<&Pointing> {
        let held = self.agents.pointing.as_ref()?;
        match (held.sheet, self.ui.view) {
            (None, View::Board) => Some(held),
            (Some(sheet), View::Schematic) if self.sheets.as_ref().is_some_and(|sheets| sheets.current == sheet) => Some(held),
            _ => None,
        }
    }

    fn clear_marks(&mut self) {
        self.agents.pointing = None;
    }
}

pub(in crate::shell) fn on_key(s: &mut State, ev: &KeyEvent, tx: &Tx) -> bool {
    let free = ev.key == Key::Escape && !modal_open(s) && !s.ui.palette_open && s.tools.active.is_none() && tx.focused().is_none_or(|key| key.starts_with("canvas"));
    if !free || s.pointing_here().is_none() {
        return false;
    }
    s.clear_marks();
    true
}

pub(super) fn stroke(shape: Shape, points: &[[f32; 2]], closed: bool, color: rune::Color) -> Shape {
    let halo = marks::agent_mark_halo();
    shape.stroke_with(points.to_vec(), closed, LINE + 2.0 * HALO, LineCap::Round, halo).stroke_with(points.to_vec(), closed, LINE, LineCap::Round, color)
}

pub(in crate::shell) fn ring(shape: Shape, at: [f32; 2], color: rune::Color) -> Shape {
    let points: Vec<_> = (0..RING_STEPS)
        .map(|k| {
            let t = std::f32::consts::TAU * k as f32 / RING_STEPS as f32;
            [at[0] + RING * t.cos(), at[1] + RING * t.sin()]
        })
        .collect();
    stroke(shape, &points, true, color)
}

pub(super) struct Placed {
    rect: [f32; 4],
}

pub(super) fn tag(s: &State, [width, height]: [f32; 2], placed: &mut Vec<Placed>, key: String, [anchor_x, anchor_y]: [f32; 2], [away_x, away_y]: [f32; 2], label: &str, color: rune::Color) -> El {
    let c = &s.theme.c;
    let [_, _, w, h] = rune::memo::layout(&key).unwrap_or([0.0, 0.0, TAG_CHAR * label.chars().count() as f32 + 12.0, TAG_HEIGHT]);
    let (w, h) = (w.max(1.0), h.max(1.0));
    let x = (anchor_x + away_x - if away_x < 0.0 { w } else { 0.0 }).clamp(TAG_EDGE, (width - w - TAG_EDGE).max(TAG_EDGE));
    let mut y = (anchor_y + away_y - if away_y < 0.0 { h } else { 0.0 }).clamp(TAG_EDGE, (height - h - TAG_EDGE).max(TAG_EDGE));
    for _ in 0..placed.len() {
        let hit = placed.iter().find(|other| x < other.rect[0] + other.rect[2] && x + w > other.rect[0] && y < other.rect[1] + other.rect[3] && y + h > other.rect[1]);
        let Some(hit) = hit else { break };
        y = hit.rect[1] + hit.rect[3] + TAG_GAP;
    }
    placed.push(Placed { rect: [x, y, w, h] });
    el().key(key)
        .pin(Some(x.round()), Some(y.round()), None, None)
        .px(step::S1H)
        .radius(radius::KEYCAP)
        .fill(c.raised)
        .border(1.0, color)
        .transition(motion::at_once())
        .child(text(label).font(ty::LABEL).color(c.ink))
}

pub(in crate::shell) fn overlay(s: &State) -> Vec<El> {
    let Some(held) = s.pointing_here() else { return Vec::new() };
    if held.marks.is_empty() {
        return Vec::new();
    }
    let board = held.sheet.is_none();
    let viewport = s.canvases[s.ui.view.canvas()].viewport().map(|part| part as f32);
    let mut out = drawn(s, &held.marks, |at| if board { to_screen(s, at) } else { screen(s, at) }, viewport);
    out.push(closer(s, held.marks.len()));
    out
}

fn edges(area: &Box2I, to: &impl Fn(V2) -> [f32; 2]) -> [f32; 4] {
    let [left, top, right, bottom] = [area.left(), area.top(), area.right(), area.bottom()];
    let corners = [V2::new(left, top), V2::new(right, top), V2::new(right, bottom), V2::new(left, bottom)].map(to);
    let lo = corners.into_iter().fold([f32::INFINITY; 2], |a, b| [a[0].min(b[0]), a[1].min(b[1])]);
    let hi = corners.into_iter().fold([f32::NEG_INFINITY; 2], |a, b| [a[0].max(b[0]), a[1].max(b[1])]);
    [lo[0], lo[1], hi[0], hi[1]]
}

pub(in crate::shell) fn drawn(s: &State, held: &[MarkDraw], to: impl Fn(V2) -> [f32; 2], room: [f32; 2]) -> Vec<El> {
    let mut shape = Shape::new();
    let mut placed = Vec::new();
    let mut tags = Vec::new();
    let boxes: Vec<[f32; 4]> = held.iter().filter_map(|mark| match &mark.kind {
        MarkKind::Box(area) => Some(edges(area, &to)),
        _ => None,
    }).collect();
    for (k, mark) in held.iter().enumerate() {
        let color = marks::agent_mark(mark.color);
        let key = format!("agent-mark-{k}");
        match &mark.kind {
            MarkKind::At(at) => {
                let at = to(*at);
                shape = ring(shape, at, color);
                tags.push(tag(s, room, &mut placed, key, at, [RING + 6.0, -(RING + 6.0)], &mark.label, color));
            }
            MarkKind::Line(a, b) => {
                let (a, b) = (to(*a), to(*b));
                shape = stroke(shape, &[a, b], false, color);
                tags.push(tag(s, room, &mut placed, key, [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0], [8.0, -8.0], &mark.label, color));
            }
            MarkKind::Box(area) => {
                let [left, top, right, bottom] = edges(area, &to);
                shape = stroke(shape, &[[left, top], [right, top], [right, bottom], [left, bottom]], true, color);
                let near = |y: f32| boxes.iter().any(|&[l, t, r, b]| l < right && r > left && y > t && y < b);
                let (at, away) = if !near(top - TAG_HEIGHT / 2.0) { ([left, top], [0.0, -BOX_GAP]) } else if !near(bottom + TAG_HEIGHT / 2.0) { ([left, bottom], [0.0, BOX_GAP]) } else { ([left, top], [-BOX_GAP, 0.0]) };
                tags.push(tag(s, room, &mut placed, key, at, away, &mark.label, color));
            }
        }
    }
    let mut out = vec![canvas(shape).key("agent-marks").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).transition(motion::at_once())];
    out.extend(tags);
    out
}

fn closer(s: &State, count: usize) -> El {
    let c = &s.theme.c;
    let [_, top, right, _] = s.panel_insets(s.ui.view);
    let clear = Button::new("Clear").variant(ButtonVariant::Ghost).control_size(ControlSize::Regular).on_press(|s: &mut State| s.clear_marks()).build(&kit(c)).key("agent-marks-clear");
    lifted(row().fill(c.panel).radius(radius::PANEL).border(0.5, c.edge), c)
        .key("agent-marks-bar")
        .pin(None, Some(top as f32 + TAG_EDGE), Some(right as f32 + TAG_EDGE), None)
        .px(12.0)
        .py(4.0)
        .items_center()
        .gap(8.0)
        .child(text(if count == 1 { "1 mark from the agent".to_owned() } else { format!("{count} marks from the agent") }).font(ty::LABEL).color(c.ink_muted))
        .child(clear)
        .child(caps(c, &["Esc".to_owned()]))
}
