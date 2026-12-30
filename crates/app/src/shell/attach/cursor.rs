use std::collections::HashSet;

use kelvin_engine::core::{Diff, DocId, ItemChange};
use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use rune::{El, LineCap, Shape, Tx, canvas, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize};

use super::State;
use super::show::{stroke, tag};
use crate::shell::chrome::lifted;
use crate::shell::agent::CARD_W;
use crate::shell::ghost_diff::to_screen;
use crate::shell::keymap::Action;
use crate::shell::sheets::join;
use crate::shell::tools::screen;
use crate::shell::{BOARD, SHEET, View, modal_open};
use crate::theme::{kit, marks, motion, radius, space, text as ty};

pub(in crate::shell) const HIGHLIGHT_SECONDS: f64 = 2.5;
const BOXES: usize = 48;
const PAD: f32 = 4.0;
const COLORS: [usize; 4] = [4, 3, 5, 1];
const ARROW: [[f32; 2]; 4] = [[0.0, 0.0], [0.0, 17.0], [4.5, 12.5], [12.0, 12.0]];

type Area = (V2, V2);

pub(in crate::shell) struct AgentCursor {
    sheet: Option<usize>,
    ids: Vec<Kiid>,
    before: Vec<Area>,
    until: f64,
    lit: bool,
}

#[derive(Default)]
pub(in crate::shell) struct Follow {
    session: Option<u64>,
    due: bool,
    framed: Option<(View, ([f64; 2], f64))>,
    flew: bool,
}

impl State {
    pub(in crate::shell) fn agent_touched(&mut self, session: u64, diff: &Diff) {
        let Some((sheet, ids)) = self.touched_items(diff) else { return };
        let before = self.areas(sheet, &ids);
        let until = self.ui.now + HIGHLIGHT_SECONDS;
        let held = self.agents.cursors.remove(&session);
        let before = if before.is_empty() { held.filter(|held| held.sheet == sheet).map_or_else(Vec::new, |held| held.before) } else { before };
        self.agents.cursors.insert(session, AgentCursor { sheet, ids, before, until, lit: true });
        if self.agents.follow.session == Some(session) {
            self.agents.follow.due = true;
        }
    }

    fn touched_items(&self, diff: &Diff) -> Option<(Option<usize>, Vec<Kiid>)> {
        let design = self.engine.as_ref()?.design();
        let changes = || diff.added.iter().chain(&diff.modified).chain(&diff.removed);
        let ids_in = |document: &str| changes().filter(|change| change.document == document).filter_map(|change| Kiid::parse(&change.id)).collect::<Vec<_>>();
        if let Some((_, board)) = &design.board {
            let mut ids = ids_in(&design.name(DocId::Board));
            let zones: HashSet<Kiid> = board.zones.iter().map(|zone| zone.uuid).collect();
            if ids.iter().any(|id| !zones.contains(id)) {
                ids.retain(|id| !zones.contains(id));
            }
            if !ids.is_empty() {
                return Some((None, ids));
            }
        }
        let (schematic, sheets) = (design.schematic.as_ref()?, self.sheets.as_ref()?);
        let on_screen = |change: &ItemChange| (0..schematic.screens.len()).find(|&screen| design.name(DocId::Screen(screen)) == change.document);
        let (first, screen) = changes().find_map(|change| Some((change, on_screen(change)?)))?;
        let ids = ids_in(&first.document);
        let held: HashSet<Kiid> = ids.iter().copied().collect();
        let sheet = sheets.holding(schematic, &held).or_else(|| (0..schematic.hierarchy.len()).find(|&k| schematic.hierarchy[k].screen == screen))?;
        (!ids.is_empty()).then_some((Some(sheet), ids))
    }

    fn areas(&self, sheet: Option<usize>, ids: &[Kiid]) -> Vec<Area> {
        let one = |id: &Kiid| {
            let id = HashSet::from([*id]);
            match (sheet, &self.pcb, &self.sheets) {
                (None, Some(pcb), _) => pcb.bounds(&self.canvases[BOARD].scene, &id),
                (Some(sheet), _, Some(sheets)) if sheets.current == sheet => sheets.bounds(&self.canvases[SHEET].scene, &id),
                _ => None,
            }
        };
        ids.iter().filter_map(one).take(BOXES).collect()
    }

    pub(super) fn areas_of(&self, cursor: &AgentCursor) -> Vec<Area> {
        let now = self.areas(cursor.sheet, &cursor.ids);
        if now.is_empty() { cursor.before.clone() } else { now }
    }

    pub(in crate::shell) fn follow_room(&self) -> f64 {
        let card = f64::from(CARD_W + 2.0 * space::EDGE);
        let [width, _] = self.canvases[self.ui.view.canvas()].viewport();
        let covered = self.agents.follow.session.is_some() && self.agents.run_card.is_some();
        if covered && width > 2.0 * card { card } else { 0.0 }
    }

    pub(in crate::shell) fn followed_agent(&self) -> Option<u64> {
        self.agents.follow.session
    }

    pub(in crate::shell) fn follow_agent(&mut self, session: u64) {
        let view = self.ui.view;
        let framed = Some((view, self.canvases[view.canvas()].destination()));
        self.agents.follow = Follow { session: Some(session), due: true, framed, flew: false };
    }

    pub(in crate::shell) fn toggle_follow(&mut self) {
        if self.agents.follow.session.is_some() {
            self.agents.follow = Follow::default();
        } else if let Some(session) = self.newest_cursor() {
            self.follow_agent(session);
        }
    }

    pub(in crate::shell) fn newest_cursor(&self) -> Option<u64> {
        self.agents.cursors.iter().max_by(|a, b| a.1.until.total_cmp(&b.1.until)).map(|(&session, _)| session)
    }

    pub(in crate::shell) fn forget_cursor(&mut self, session: u64) {
        self.agents.cursors.remove(&session);
        if self.agents.follow.session == Some(session) {
            self.agents.follow = Follow::default();
        }
    }

    pub(in crate::shell) fn tick_agent_cursor(&mut self, now: f64, tx: &mut Tx) -> bool {
        let mut changed = false;
        for cursor in self.agents.cursors.values_mut().filter(|cursor| cursor.lit) {
            if now >= cursor.until {
                cursor.lit = false;
                changed = true;
            } else {
                tx.animated();
            }
        }
        let flying = !self.agents.cursors.is_empty() && self.canvases[self.ui.view.canvas()].flying();
        if flying {
            tx.animated();
        }
        let flew = std::mem::replace(&mut self.agents.follow.flew, flying);
        changed | flying | flew | self.follow_tick()
    }

    pub(in crate::shell) fn follow_tick(&mut self) -> bool {
        let Some(session) = self.agents.follow.session else { return false };
        if self.agents.follow.framed.is_some_and(|(view, to)| self.ui.view != view || self.canvases[view.canvas()].destination() != to) {
            self.agents.follow = Follow::default();
            return true;
        }
        if !self.agents.follow.due || self.rebuilding.is_some() || modal_open(self) || crate::shell::tools::gesture_active(self) {
            return false;
        }
        let Some(sheet) = self.agents.cursors.get(&session).map(|cursor| cursor.sheet) else { return false };
        match sheet {
            None if self.ui.view != View::Board => self.set_view(View::Board),
            Some(sheet) => {
                if self.ui.view != View::Schematic {
                    self.set_view(View::Schematic);
                }
                if self.sheets.as_ref().is_some_and(|sheets| sheets.current != sheet) {
                    self.go_to_sheet(sheet);
                }
            }
            None => {}
        }
        let area = self.agents.cursors.get(&session).and_then(|cursor| self.areas_of(cursor).into_iter().reduce(join));
        self.agents.follow.due = false;
        if let Some((lo, hi)) = area {
            let (lo, hi) = self.frame_in_canvas(kelvin_engine::geom::box2::Box2I::by_corners(lo, hi));
            self.go_to(lo, hi, true);
        }
        let view = self.ui.view;
        self.agents.follow.framed = Some((view, self.canvases[view.canvas()].destination()));
        true
    }
}

fn shows(s: &State, cursor: &AgentCursor) -> bool {
    match (cursor.sheet, s.ui.view) {
        (None, View::Board) => true,
        (Some(sheet), View::Schematic) => s.sheets.as_ref().is_some_and(|sheets| sheets.current == sheet),
        _ => false,
    }
}

pub(in crate::shell) fn overlay(s: &State) -> Vec<El> {
    if !crate::ai_switch::on(s) || !matches!(s.ui.view, View::Board | View::Schematic) {
        return Vec::new();
    }
    let mut shape = Shape::new();
    let mut tags = Vec::new();
    let mut placed = Vec::new();
    for (&session, cursor) in &s.agents.cursors {
        if !shows(s, cursor) {
            continue;
        }
        let board = cursor.sheet.is_none();
        let to = |at: V2| if board { to_screen(s, at) } else { screen(s, at) };
        let color = marks::agent_mark(COLORS[session as usize % COLORS.len()]);
        let boxes: Vec<[f32; 4]> = s.areas_of(cursor).into_iter().map(|(lo, hi)| {
            let corners = [lo, V2::new(hi.x, lo.y), hi, V2::new(lo.x, hi.y)].map(to);
            let least = corners.into_iter().fold([f32::INFINITY; 2], |a, b| [a[0].min(b[0]), a[1].min(b[1])]);
            let most = corners.into_iter().fold([f32::NEG_INFINITY; 2], |a, b| [a[0].max(b[0]), a[1].max(b[1])]);
            [least[0] - PAD, least[1] - PAD, most[0] + PAD, most[1] + PAD]
        }).collect();
        let Some(&[_, _, right, bottom]) = boxes.first() else { continue };
        if cursor.lit {
            for &[left, top, right, bottom] in &boxes {
                shape = stroke(shape, &[[left, top], [right, top], [right, bottom], [left, bottom]], true, color);
            }
        }
        let [width, height] = s.canvases[s.ui.view.canvas()].viewport();
        let tip = [right.clamp(8.0, (width as f32 - 20.0).max(8.0)), bottom.clamp(8.0, (height as f32 - 24.0).max(8.0))];
        let arrow = ARROW.map(|[x, y]| [tip[0] + x, tip[1] + y]);
        shape = stroke(shape, &arrow, true, color).line(arrow[0], arrow[2], 4.0, LineCap::Round, color);
        let name = s.agents.sessions.iter().find(|known| known.0 == session).map_or("Agent", |known| known.1.as_str());
        tags.push(tag(s, [width as f32, height as f32], &mut placed, format!("agent-cursor-{session}"), tip, [14.0, 16.0], name, color));
    }
    let mut out = Vec::new();
    if !tags.is_empty() {
        out.push(canvas(shape).key("agent-cursors").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).transition(motion::at_once()));
        out.extend(tags);
    }
    out.extend(follow_bar(s));
    out
}

fn follow_bar(s: &State) -> Option<El> {
    let c = &s.theme.c;
    let following = s.followed_agent();
    let session = following.or_else(|| s.newest_cursor())?;
    let cursor = s.agents.cursors.get(&session)?;
    let name = s.agents.sessions.iter().find(|known| known.0 == session).map_or("Agent", |known| known.1.as_str());
    let place = if cursor.sheet.is_none() { "the board" } else { "the schematic" };
    let words = if following.is_some() { format!("Following {name}") } else { format!("{name} edited {place}") };
    let label = if following.is_some() { "Stop following" } else { "Follow" };
    let button = Button::new(label).variant(ButtonVariant::Ghost).control_size(ControlSize::Regular)
        .on_press(|s: &mut State| s.run(Action::FollowAgent)).build(&kit(c)).key("agent-follow");
    let [left, top, _, _] = s.panel_insets(s.ui.view);
    let dot = el().size(6.0, 6.0).radius(radius::FULL).fill(marks::agent_mark(COLORS[session as usize % COLORS.len()])).a11y_hidden();
    Some(lifted(row().fill(c.panel).radius(radius::PANEL).border(0.5, c.edge), c)
        .key("agent-follow-bar")
        .pin(Some(left as f32 + 8.0), Some(top as f32 + 8.0), None, None)
        .px(12.0)
        .py(4.0)
        .items_center()
        .gap(8.0)
        .role("status")
        .label(&words)
        .child(dot)
        .child(text(words).font(ty::LABEL).color(c.ink))
        .child(button))
}
