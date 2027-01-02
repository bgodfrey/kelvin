use rune::{Cursor, El, Shadow, el, row, spacer, text};
use rune_kit::glyphs;

use super::{Side, State, cursors, preview, side_left, window};
use crate::shell::{View, chrome, frame::{BAR_H, Frame}, stage};
use crate::theme::{motion, radius, space, step, text as ty};

const SEGMENT_H: f32 = space::ROW_H;
const SEGMENTS: [(Option<View>, &str, f32); 4] = [(None, "Crew", 56.0), (Some(View::Board), "Board", 60.0), (Some(View::Schematic), "Schematic", 84.0), (Some(View::Board3d), "3D", 44.0)];

pub(in crate::shell) fn design_left(s: &State, width: f32) -> Option<f32> {
    (s.bots.shown && s.bots.side == Some(Side::Design)).then(|| side_left(s, width)).flatten()
}

pub(super) fn view(s: &State, frame: &Frame, _left: f32, scale: f32) -> El {
    el().key("bots-design").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .child(preview::view(s, frame).unwrap_or_else(|| stage::view(s, frame, scale))).children(cursors::view(s, frame)).children(window::marks(s, frame))
}

pub(super) fn divider(s: &State, list: f32, x: f32, width: f32) -> El {
    use crate::shell::workspace::{split, split_memory};
    use crate::theme::size;
    use rune::{Drag, Key, KeyEvent, Phase, Tx};

    let c = &s.theme.c;
    let room = width - list;
    let resize = move |s: &mut State, tx: &mut Tx, wanted: f32, save: bool| {
        let pixels = super::chat_width(wanted, room);
        s.bots.chat_width = Some(pixels);
        if s.bots.side == Some(Side::Design) { split::settle(s); }
        if save {
            if s.engine.as_ref().and_then(|engine| engine.project.as_ref()).is_some() {
                split_memory::remember_chat(s, pixels);
            } else {
                s.bots.store.layout.chat_width = Some(pixels);
            }
        }
        tx.instant();
    };
    el().key("bots-divider").pin(Some(x - split::DIVIDER / 2.0), Some(BAR_H), None, Some(0.0))
        .w(split::DIVIDER).center().role("separator").label("Chat width")
        .help("Drag or use the arrow keys to resize. Double-click or press Enter to split evenly.")
        .focusable(true).focus_ring(2.0, 0.0, c.accent).cursor(Cursor::ResizeColumn)
        .hover(c.hover).press(c.pressed)
        .child(el().size(size::GRIP_W, size::GRIP_H).radius(radius::FULL).fill(c.ink_muted).inert())
        .on_key(move |s: &mut State, event: &KeyEvent, tx: &mut Tx| {
            if event.mods.cmd || event.mods.ctrl || event.mods.alt { return false; }
            let next = match event.key {
                Key::Left => x - list - 24.0,
                Key::Right => x - list + 24.0,
                Key::Enter => room / 2.0,
                _ => return false,
            };
            resize(s, tx, next, true);
            true
        })
        .on_drag(move |s: &mut State, drag: &mut Drag, tx: &mut Tx| {
            if drag.phase == Phase::Down {
                drag.data = if drag.clicks == 2 { room / 2.0 } else { x - list };
            }
            resize(s, tx, drag.data + drag.dx, drag.phase == Phase::Up);
        })
}

fn switch(s: &State, compact: bool) -> El {
    let c = &s.theme.c;
    let crewed = s.bots.chat().is_some_and(|chat| chat.crew.members().nth(1).is_some());
    let copy = preview::available(s);
    let mut x = 0.0;
    let mut thumb = None;
    let mut segments = Vec::new();
    for (view, name, width) in SEGMENTS {
        if view.is_none() && !crewed { continue; }
        if view.is_some() && s.engine.is_none() && !copy { continue; }
        let width = if compact { width - step::S2 } else { width };
        let on = match view {
            None => s.bots.side == Some(Side::Crew),
            Some(view) => s.bots.side == Some(Side::Design) && s.ui.view == view,
        };
        if on {
            thumb = Some(el().key("bots-side-thumb").pin(Some(x + step::HALF), Some(step::HALF), None, None).size(width, SEGMENT_H)
                .radius(radius::SEGMENT).fill(c.overlay).border(0.5, c.edge)
                .box_shadow(Shadow { y: 1.0, blur: 2.0, color: c.shadow.alpha(0.5), ..Shadow::default() }).motion(motion::AT_ONCE));
        }
        x += width;
        segments.push(el().key(format!("bots-side-{name}")).size(width, SEGMENT_H).center().radius(radius::SEGMENT)
            .role("tab").label(name).focus_selected(on).cursor(Cursor::Pointer)
            .hover(if on { rune::Color::TRANSPARENT } else { c.hover }).press(c.pressed)
            .on_press_tx(move |s: &mut State, tx| {
                tx.instant();
                match view {
                    None => s.bots.side = Some(Side::Crew),
                    Some(view) => {
                        s.bots.side = Some(Side::Design);
                        s.set_view(view);
                    }
                }
            })
            .child(text(name).font(ty::BODY_MEDIUM).color(if on { c.ink } else { c.ink_muted })));
    }
    if segments.len() == 1 {
        return text("Crew").font(ty::BODY_STRONG).color(c.ink).pl(step::S1);
    }
    el().padding(step::HALF).radius(radius::SEGMENTED).fill(c.active).children(thumb)
        .child(row().role("tablist").label("Beside the conversation").focus_group().children(segments))
}

pub(super) fn bar(s: &State, left: f32, room: f32) -> El {
    let c = &s.theme.c;
    let compact = room < 320.0;
    let pad = if compact { step::S1 } else { step::S3 };
    row().key("bots-side-bar").pin(Some(left), Some(0.0), Some(0.0), None).h(BAR_H).pl(pad).pr(pad).gap(if compact { step::HALF } else { step::S2 })
        .items_center().fill(c.panel).border_sides([0.0, 0.0, 0.5, 0.5], c.rule).window_drag()
        .child(switch(s, compact))
        .child(spacer())
        .child(chrome::icon_button(c, "bots-side-close".into(), &glyphs::CLOSE, space::ICON_BUTTON, false)
            .role("button").label("Close").help("Close").on_press(|s: &mut State| s.bots.side = None))
}
