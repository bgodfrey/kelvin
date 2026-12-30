use std::collections::HashMap;

use kelvin_engine::geom::V2;
use rune::{El, text};

use super::{Active, canvas};
use crate::shell::State;
use crate::shell::chrome;
use crate::theme::{space, text as ty};

const NEAR_USES: u8 = 3;
const CLAUSES: usize = 2;
const OFFSET: [f32; 2] = [20.0, 28.0];
const EDGE: f32 = 8.0;
const CHAR_WIDTH: f32 = 6.5;
const PAD: f32 = 20.0;

#[derive(Default)]
pub struct Hint {
    running: Option<String>,
    uses: HashMap<String, u8>,
    engaged: bool,
}

impl Hint {
    pub fn engage(&mut self) {
        self.engaged = true;
    }
}

fn split(s: &State) -> Option<(String, String)> {
    let line = super::status(s)?;
    let (name, rest) = line.split_once(" \u{b7} ")?;
    Some((name.to_owned(), rest.to_owned()))
}

pub fn name(s: &State) -> Option<String> {
    split(s).map(|(name, _)| name)
}

fn leaves_the_item_free(s: &State) -> bool {
    match &s.tools.active {
        Some(Active::SheetDraw(d)) => !d.has_ghost() && !d.wire_feedback(s),
        Some(Active::MicrowaveLine(line)) => !line.started(),
        Some(Active::Move(_) | Active::PointEdit(_)) | None => false,
        Some(_) => true,
    }
}

pub fn watch(s: &mut State) -> bool {
    if s.tools.active.is_some() {
        super::hover::clear(s);
    }
    let now = if s.tools.active.is_some() { split(s).map(|(name, _)| name) } else { None };
    if now == s.tools.hint.running {
        return false;
    }
    let started = now.is_some() && s.tools.hint.running.is_none();
    let hint = &mut s.tools.hint;
    hint.engaged = false;
    if let Some(name) = &now {
        *hint.uses.entry(name.clone()).or_default() += 1;
    }
    hint.running = now;
    if started && shown(s).is_some() && let Some(id) = &s.tools.hint.running {
        crate::ledger::record(crate::ledger::Event::Hint { id: id.clone(), shown_or_acted: crate::ledger::Hint::Shown });
    }
    if started && s.ui.pointer.is_none() {
        let point = s.ui.pointer_held.unwrap_or_else(|| {
            let [width, height] = super::canvas(s).viewport();
            [width as f32 / 2.0, height as f32 / 2.0]
        });
        super::dispatch(s, super::ToolEvent::Moved(point), &mut rune::Tx::default());
    }
    true
}

pub fn shown(s: &State) -> Option<String> {
    let hint = &s.tools.hint;
    let name = hint.running.as_ref()?;
    if !s.ui.hints_on || hint.engaged || hint.uses.get(name).copied().unwrap_or(0) > NEAR_USES || !leaves_the_item_free(s) {
        return None;
    }
    let (_, rest) = split(s)?;
    let clauses: Vec<&str> = rest.split("; ").map(|clause| clause.trim_end_matches(" \u{b7} Esc ends").trim()).filter(|clause| !clause.is_empty() && *clause != "Esc ends").take(CLAUSES).collect();
    Some(clauses.join(" \u{b7} "))
}

fn first_point(s: &State) -> Option<V2> {
    match &s.tools.active {
        Some(Active::SheetDraw(d)) => d.first_point(),
        Some(Active::Draw(d)) => d.first_corner(),
        Some(Active::Route(r)) => r.start_point(),
        _ => None,
    }
}

fn item_box(s: &State, point: [f32; 2]) -> [f32; 4] {
    let [centre_x, centre_y] = s.tools.snapped.pointer(s).map_or(point, |at| super::screen(s, super::editor(s).mirror(s, at)));
    [centre_x - 12.0, centre_y - 12.0, centre_x + 12.0, centre_y + 12.0]
}

fn overlaps([ax, ay]: [f32; 2], [width, height]: [f32; 2], b: [f32; 4]) -> bool {
    ax < b[2] && ax + width > b[0] && ay < b[3] && ay + height > b[1]
}

pub fn place(s: &State, point: [f32; 2], size: [f32; 2], viewport: [f64; 2]) -> [f32; 2] {
    let from = first_point(s).map(|at| super::screen(s, super::editor(s).mirror(s, at)));
    let (right, below) = from.map_or((true, true), |[from_x, from_y]| (point[0] >= from_x, point[1] >= from_y));
    let [room_x, room_y] = [(viewport[0] as f32 - size[0] - EDGE).max(EDGE), (viewport[1] as f32 - size[1] - crate::shell::frame::ABOVE_PALETTE).max(EDGE)];
    let kept = item_box(s, point);
    let mut fallback: Option<[f32; 2]> = None;
    for (r, b) in [(right, below), (!right, below), (right, !below), (!right, !below)] {
        let x = if r { point[0] + OFFSET[0] } else { point[0] - OFFSET[0] - size[0] };
        let y = if b { point[1] + OFFSET[1] } else { point[1] - OFFSET[1] - size[1] };
        let at = [x.clamp(EDGE, room_x), y.clamp(EDGE, room_y)];
        if fallback.is_none() {
            fallback = Some(at);
        }
        if !overlaps(at, size, kept) {
            return at;
        }
    }
    fallback.unwrap_or([EDGE, EDGE])
}

pub fn view(s: &State) -> Option<El> {
    if s.chooser.is_some() || s.palette.menu.is_some() || (s.ui.view == crate::shell::View::Board && s.tools.via_nets.is_some()) || matches!(&s.tools.active, Some(Active::Route(r)) if r.hud_shown()) {
        return None;
    }
    let blocked = match &s.tools.active {
        Some(Active::Route(r)) => r.blocked(),
        _ => None,
    };
    if let Some(Active::Route(route)) = &s.tools.active
        && route.dragging()
        && blocked.is_none()
        && let Some(details) = super::route::measure::card(s, route)
    {
        return Some(details);
    }
    if blocked.is_none() && s.ui.view == crate::shell::View::Board && s.net.is_some() && matches!(s.tools.active, None | Some(Active::HighlightNets | Active::Route(_))) {
        return super::route_hud::legend(s);
    }
    let words = match &s.tools.active {
        _ if blocked.is_some() => blocked?.to_owned(),
        Some(Active::Meander(m)) if s.palette.form.is_none() => super::meander::pointer_hint(m)?.to_owned(),
        _ => shown(s)?,
    };
    let point = super::draw_marks::via_target(s).or(s.ui.pointer).or(s.ui.pointer_held)?;
    if matches!(s.tools.active, Some(Active::Probe | Active::Tune)) {
        let mut viewport = canvas(s).viewport();
        let free = crate::shell::frame::Frame::of(s, s.ui.window_size).free();
        viewport[0] = viewport[0].min(f64::from(free[2]));
        let width = (viewport[0] as f32 - 2.0 * EDGE).max(PAD);
        let short = if s.probing() { "Wire for voltage · Pin for current" } else { "Click a component to tune it" };
        let words = if words.chars().count() as f32 * CHAR_WIDTH + PAD > width { short.to_owned() } else { words };
        let w = (words.chars().count() as f32 * CHAR_WIDTH + PAD).min(width);
        let [x, y] = place(s, point, [w, space::CONTROL], viewport);
        let c = &s.theme.c;
        return Some(chrome::pill(c).key("tool-hint").pin(Some(x), Some(y), None, None).max_w(w).px(space::ROW_PAD)
            .child(text(&words).font(ty::LABEL).color(c.ink).min_w(0.0).shrink().truncate().help_when_truncated(words)));
    }
    let size = [words.chars().count() as f32 * CHAR_WIDTH + PAD, space::CONTROL];
    let [x, y] = place(s, point, size, canvas(s).viewport());
    let c = &s.theme.c;
    Some(chrome::pill(c).key("tool-hint").px(crate::theme::step::S2H).pin(Some(x), Some(y), None, None).child(text(words).font(ty::LABEL).color(c.ink)))
}
