use std::path::PathBuf;

use kelvin_ax::attach::activity::{self, Location};
use kelvin_engine::core::DocId;
use kelvin_engine::geom::V2;
use rune::{El, LineCap, Shape, el, row, text};
use rune_kit::glyphs;

use super::{State, View};
use crate::shell::{frame::Frame, tools};
use crate::theme::{radius, step, text as ty};

#[derive(PartialEq)]
struct Camera {
    project: u64,
    view: View,
    sheet: Option<usize>,
    target: crate::shell::view_events::Bookmark,
}

fn camera(s: &State) -> Camera {
    let view = s.ui.view;
    Camera { project: s.engine_nonce, view, sheet: s.sheets.as_ref().map(|s| s.current), target: s.bookmark(view.canvas()) }
}

pub(super) struct Follow {
    design: PathBuf,
    expected: Camera,
    reading: rune::Latest<std::io::Result<Option<Location>>>,
    seen: Option<Location>,
    due: f64,
}

fn active(s: &State) -> Option<&Follow> {
    s.agent_bar.workspace.as_ref()?.inspection.as_ref()?.follow.as_ref()
}

fn toggle(s: &mut State) {
    let next = if active(s).is_some() {
        let canvas = &mut s.canvases[s.ui.view.canvas()];
        if canvas.flying() { canvas.jump_to((canvas.center, canvas.points_per_nm)); }
        None
    } else {
        let Some(design) = s.agent_bar.followed_copy() else { return };
        let reading = s.waker.clone().map(rune::Latest::new).unwrap_or_default();
        Some(Follow { design, expected: camera(s), reading, seen: None, due: s.ui.now })
    };
    if let Some(saved) = super::editing(s).inspection.as_mut() {
        saved.follow = next;
    }
}

pub(super) fn visit(s: &mut State, index: usize, group: Option<kelvin_engine::kiid::Kiid>) {
    let Some(sheets) = s.sheets.as_mut() else { return };
    if index >= sheets.entries.len() || index == sheets.current { return; }
    sheets.current = index;
    sheets.entered = group;
    s.arrive_at_sheet();
}

fn centre(s: &mut State, location: &Location) -> bool {
    let Some(engine) = &s.engine else { return false };
    let view = match engine.design().document(&location.document) {
        Ok(DocId::Board) if s.pcb.is_some() => View::Board,
        Ok(DocId::Screen(screen)) => {
            let Some(sheets) = &s.sheets else { return false };
            let hierarchy = &engine.design().schematic().hierarchy;
            if hierarchy.get(sheets.current).is_none_or(|sheet| sheet.screen != screen) {
                let Some(index) = hierarchy.iter().position(|sheet| sheet.screen == screen) else { return false };
                visit(s, index, None);
            }
            View::Schematic
        }
        _ => return false,
    };
    if s.ui.view != view {
        s.set_view(view);
        let [_, _, w, h] = Frame::of(s, s.ui.window_size).focus_rect(s);
        s.canvases[view.canvas()].set_viewport([f64::from(w), f64::from(h)]);
    }
    let [x, y] = location.at;
    let position = V2::new(x, y);
    let canvas = &s.canvases[view.canvas()];
    let bounds = kelvin_engine::kiid::Kiid::parse(&location.id).and_then(|id| {
        let ids = std::collections::HashSet::from([id]);
        match view {
            View::Board => s.pcb.as_ref()?.bounds(&canvas.scene, &ids),
            View::Schematic => s.sheets.as_ref()?.bounds(&canvas.scene, &ids),
            _ => None,
        }
    });
    let (lo, hi) = bounds.unwrap_or((position, position));
    let lo = V2::new(lo.x.min(x), lo.y.min(y));
    let hi = V2::new(hi.x.max(x), hi.y.max(y));
    if hi.x.checked_sub(lo.x).is_none() || hi.y.checked_sub(lo.y).is_none() { return false; }
    s.go_to(lo, hi, true);
    true
}

impl Follow {
    fn next(&mut self, now: f64) -> Result<bool, String> {
        let result = self.reading.take().transpose().map_err(|e| format!("Could not follow this edit. {e}"))?;
        if !self.reading.is_pending() && now >= self.due {
            self.reading.request(self.design.clone(), |path| activity::read(&path));
            self.due = now + 0.16;
        }
        if let Some(location) = result && location != self.seen {
            self.seen = location;
            return Ok(true);
        }
        Ok(false)
    }
}

pub(in crate::shell::agentbar) fn poll(s: &mut State) -> bool {
    let Some(saved) = s.agent_bar.workspace.as_mut().and_then(|w| w.inspection.as_mut()) else { return false };
    let Some(mut follow) = saved.follow.take() else { return false };
    if camera(s) != follow.expected || s.agent_bar.followed_copy().as_ref() != Some(&follow.design) || tools::moving(s) {
        return true;
    }
    let changed = match follow.next(s.ui.now) {
        Ok(true) => {
            if let Some(location) = &follow.seen && !centre(s, location) { return true; }
            follow.expected = camera(s);
            true
        }
        Ok(false) => false,
        Err(problem) => {
            s.agent_bar.problem = Some(problem);
            return true;
        }
    };
    if let Some(saved) = super::editing(s).inspection.as_mut() { saved.follow = Some(follow); }
    changed
}

pub(super) fn button(s: &State, named: bool) -> Option<El> {
    s.agent_bar.followed_copy()?;
    let on = active(s).is_some();
    let label = if on { "Following" } else { "Follow" };
    let help = if on { "Pan, zoom or click to stop following" } else { "Follow this bot’s edits on the design" };
    let button = super::view::soft(s, "bot-follow", &glyphs::EYE, label, named)
        .label(help).help(help).on_press(toggle);
    Some(if on { button.fill(s.theme.c.selected_wash) } else { button })
}

fn footprint(s: &State, location: &Location) -> Option<(V2, i32)> {
    if s.ui.view != View::Board { return None; }
    let design = s.engine.as_ref()?.design();
    let (doc, slot) = design.find_one(kelvin_engine::kiid::Kiid::parse(&location.id)?).ok()?;
    if doc != DocId::Board || slot.list != kelvin_engine::core::design::List::Footprints { return None; }
    let part = design.pcb().footprints.get(slot.index)?;
    let (lo, _) = s.pcb.as_ref()?.bounds(&s.canvases[View::Board.canvas()].scene, &std::collections::HashSet::from([part.uuid]))?;
    Some((part.pos, lo.y))
}

pub(super) fn marker(s: &State, frame: &Frame) -> Option<El> {
    let follow = active(s)?;
    let location = follow.seen.as_ref()?;
    if camera(s) != follow.expected || s.agent_bar.followed_copy()? != follow.design { return None; }
    let canvas = &s.canvases[s.ui.view.canvas()];
    let [x, y] = canvas.screen_at(location.at.map(f64::from)).map(|p| p as f32);
    let [left, top, width, height] = frame.focus_rect(s);
    if x < 16.0 || y < 16.0 || x > width - 16.0 || y > height - 16.0 { return None; }
    let c = &s.theme.c;
    let mut label = format!("On copy · {}", location.label);
    let mut above = y;
    let mut trace = None;
    if let Some((start, upper)) = footprint(s, location) {
        let [a, b] = canvas.screen_at([start.x.into(), start.y.into()]).map(|p| p as f32);
        above = above.min(canvas.screen_at([start.x.into(), upper.into()])[1] as f32);
        let dx = f64::from(location.at[0]) - f64::from(start.x);
        let dy = f64::from(location.at[1]) - f64::from(start.y);
        if (x - a).hypot(y - b) > 10.0 {
            let units = s.doc.cursor.units;
            let length = crate::shell::model::field_length(dx.hypot(dy).round() as i64, units);
            label.push_str(&format!(" · {length} {}", units.short_name()));
            let line = Shape::new().line([a, b], [x, y], 4.0, LineCap::Round, c.overlay)
                .line([a, b], [x, y], 2.0, LineCap::Round, c.accent);
            trace = Some(rune::canvas(line).absolute(0.0, 0.0).size(width, height));
        }
    }
    let tag_width = width.min(256.0);
    let tag = row().absolute((x - tag_width / 2.0).clamp(0.0, width - tag_width), (above - 44.0).max(0.0)).w(tag_width)
        .justify_center().child(row().radius(radius::BUTTON).px(step::S2).py(step::S1).fill(c.raised)
            .border(1.0, c.rule).child(text(&label).font(ty::LABEL_STRONG).color(c.ink).max_lines(1)));
    Some(el().key("bot-edit-location").role("status").label(label).absolute(left, top).size(width, height).clip_rounded(0.0).inert()
        .children(trace)
        .child(el().absolute(x - 7.0, y - 7.0).size(14.0, 14.0).fill(c.overlay).radius(radius::FULL).border(2.0, c.accent))
        .child(tag))
}
