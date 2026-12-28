use std::collections::HashSet;

use kelvin_ax::crew::Pointer;
use kelvin_engine::core::DocId;
use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use rune::{Color, El, Shape, canvas, el, row};

use super::{State, busy, crew_map, faces, preview, works};
use crate::shell::{View, agentbar::tasks::Bot as Drawn, chrome::Cut, frame::Frame};
use crate::theme::{marks, motion, radius, step, stroke, text as ty};

const ARROW: [[f32; 2]; 7] = [[1.0, 1.0], [1.0, 14.5], [4.8, 11.2], [7.4, 16.5], [10.2, 15.2], [7.6, 10.2], [12.5, 10.0]];
const TAG_H: f32 = 18.0;
const TAG_W: f32 = 168.0;
fn colour(s: &State, bot: &str) -> Color {
    let index = s.bots.bot(bot).and_then(|bot| bot.face.as_ref()).map(|face| usize::from(face.color)).unwrap_or_else(|| {
        match Drawn::from_id(bot).unwrap_or_default() {
            Drawn::Assistant | Drawn::Projects => 0,
            Drawn::Schematic => 1,
            Drawn::Parts => 2,
            Drawn::Layout => 3,
            Drawn::Reviewer => 4,
            Drawn::Case => 5,
            Drawn::Firmware => 6,
            Drawn::Custom(id) => usize::from(id[0]) % 7,
        }
    });
    marks::bot(index)
}

fn place(s: &State, pointer: &Pointer) -> Option<V2> {
    let design = s.engine.as_ref()?.design();
    let shown = |doc: DocId| match doc {
        DocId::Board => s.ui.view == View::Board,
        DocId::Screen(screen) => s.ui.view == View::Schematic && s.sheets.as_ref().is_some_and(|sheets| {
            design.schematic().hierarchy.get(sheets.current).is_some_and(|sheet| sheet.screen == screen)
        }),
        _ => false,
    };
    match pointer {
        Pointer::Item { id, .. } => {
            let kiid = Kiid::parse(id)?;
            let (doc, slot) = design.find_one(kiid).ok()?;
            if !shown(doc) { return None; }
            let ids = HashSet::from([kiid]);
            let scene = &s.canvases[s.ui.view.canvas()].scene;
            let bounds = match s.ui.view {
                View::Board => s.pcb.as_ref()?.bounds(scene, &ids),
                _ => s.sheets.as_ref()?.bounds(scene, &ids),
            };
            match design.get(doc, slot) {
                kelvin_engine::core::Item::Board(item) => kelvin_engine::core::pcb_item::position(item.as_ref()),
                kelvin_engine::core::Item::Sch(item) => kelvin_engine::core::sch_item::position(&item),
            }.or_else(|| bounds.map(|(lo, _)| lo))
        }
        Pointer::Place { document, at, .. } => {
            shown(design.document(document).ok()?).then_some(V2::new(at[0], at[1]))
        }
        Pointer::Net { .. } => None,
    }
}

fn arrow(color: Color) -> El {
    let shape = Shape::new().fill(ARROW.to_vec(), color).stroke_with(ARROW.to_vec(), true, 1.5, rune::LineCap::Round, marks::silkscreen());
    canvas(shape).size(16.0, 18.0)
}

pub(super) fn view(s: &State, frame: &Frame) -> Vec<El> {
    let Some(chat) = s.bots.chat() else { return Vec::new() };
    let [left, top, width, height] = frame.focus_rect(s);
    let live = preview::slot(s);
    let canvas_view = &s.canvases[live.map_or_else(|| s.ui.view.canvas(), |(index, _)| index)];
    let mut taken: Vec<[f32; 4]> = Vec::new();
    let mut marks_out = Vec::new();
    for member in chat.crew.members().filter(|member| busy(&member.phase)) {
        let name = &member.seat.name;
        let (position, target) = if s.bots.store.home.is_none() {
            let Some(pointer) = s.bots.map.at.get(name) else { continue };
            let Some(position) = place(s, pointer) else { continue };
            (position, pointer.label())
        } else {
            let Some((_, document)) = live else { continue };
            let Some(edit) = s.bots.preview.edits.get(name) else { continue };
            if !works(s, member) || document != edit.document || s.bots.member().is_none_or(|shown| shown.seat.project != member.seat.project) { continue; }
            (edit.at, edit.label.as_str())
        };
        let [x, y] = canvas_view.screen_at([position.x.into(), position.y.into()]).map(|p| p as f32);
        if x < 0.0 || y < 0.0 || x > width || y > height { continue; }
        let color = colour(s, &member.seat.bot);
        let who = crew_map::name(&chat.crew, s, member);
        let caption = if target.is_empty() || target.chars().count() > 18 { who.clone() } else { format!("{who} · {target}") };
        let tag_width = (30.0 + caption.chars().count() as f32 * 6.4).min(TAG_W);
        let mut tag = [(x + 12.0).min(width - tag_width).max(0.0), (y + 14.0).min(height - TAG_H).max(0.0), tag_width, TAG_H];
        let step = TAG_H + step::HALF;
        let direction = if tag[1] + (taken.len() as f32 * step) + TAG_H > height { -step } else { step };
        while taken.iter().any(|other| tag[0] < other[0] + other[2] && other[0] < tag[0] + tag[2] && tag[1] < other[1] + other[3] && other[1] < tag[1] + tag[3]) {
            tag[1] += direction;
        }
        taken.push(tag);
        if s.bots.preview.lighting(name) {
            marks_out.push(el().key(format!("bot-flash-{name}")).absolute(x - 13.0, y - 13.0).size(26.0, 26.0)
                .radius(radius::FULL).border(stroke::RING, color).fill(color.alpha(0.12))
                .transition(motion::fade(motion::AT_ONCE, motion::MODERATE_EXIT)).a11y_hidden());
        }
        marks_out.push(el().key(format!("bot-pointer-{name}-{target}")).transition(motion::fade(motion::AT_ONCE, motion::MODERATE_EXIT)).matched(format!("bot-pointer-{name}"))
            .absolute(x - 1.0, y - 1.0).size(16.0, 18.0).child(arrow(color)));
        marks_out.push(row().key(format!("bot-tag-{name}-{target}")).transition(motion::fade(motion::AT_ONCE, motion::MODERATE_EXIT)).matched(format!("bot-tag-{name}"))
            .absolute(tag[0], tag[1]).h(TAG_H).max_w(TAG_W).px(step::HALF).pr(step::S1H).gap(step::S1).items_center()
            .radius(radius::KEYCAP).fill(color).role("status").label(format!("{who} at {target}"))
            .child(faces::face(s, &member.seat.bot, 14.0))
            .child(Cut::Tail.text(&caption).font(ty::MICRO).color(marks::silkscreen()).max_lines(1).min_w(0.0)));
    }
    if marks_out.is_empty() && live.is_none() { return Vec::new(); }
    vec![el().key("bot-pointers").absolute(left, top).size(width, height).clip_rounded(0.0).inert().children(marks_out)]
}
