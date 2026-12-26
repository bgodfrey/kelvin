use rune::{Cursor, El, Key, KeyEvent, KeyPlatform, Tx, col, el, row, text};

use super::keymap::Action;
use super::{State, chrome, frame, modal_open, palette, tools};
use crate::theme::{motion, space, text as ty};

pub(super) fn start(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if tx.key_repeat() || palette::blocks_canvas_keys(s, tx) || modal_open(s) || s.manager.shown {
        return false;
    }
    let area = s.area();
    let Some(first) = s.keymap.starts_sequence(ev, tx, area) else { return false };
    if !s.keymap.after(first, area).any(|(_, b)| crate::ai_switch::visible(s, b.action)) {
        return false;
    }
    s.keymap.pending = Some(first);
    true
}

pub(super) fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(first) = s.keymap.pending else { return false };
    if matches!(ev.key, Key::Modifier { .. }) || tx.key_repeat() {
        return true;
    }
    s.keymap.pending = None;
    if palette::blocks_canvas_keys(s, tx) || modal_open(s) {
        return false;
    }
    if ev.key == Key::Escape {
        return true;
    }
    let found: Vec<Action> = s.keymap.after(first, s.area()).filter(|(second, b)| second.matches_tx(ev, tx) && crate::ai_switch::visible(s, b.action)).map(|(_, b)| b.action).collect();
    if let Some(action) = found.into_iter().next() {
        run(s, action, tx);
    }
    true
}

fn run(s: &mut State, action: Action, tx: &mut Tx) {
    tx.instant();
    let idle = s.tools.active.is_none();
    s.ui.action_by_key = true;
    s.run_deferred(action);
    s.ui.action_by_key = false;
    if idle {
        tools::prime(s, tx);
    }
    tools::hint::watch(s);
    if s.edit_tail.is_some() || s.away.is_some() {
        tx.live_only();
    }
}

pub(super) fn view(s: &State, frame: &frame::Frame) -> Vec<El> {
    let Some(first) = s.keymap.pending else { return Vec::new() };
    let c = &s.theme.c;
    let platform = KeyPlatform::current();
    let choices: Vec<_> = s.keymap.after(first, s.area()).filter(|(_, b)| crate::ai_switch::visible(s, b.action)).map(|(second, b)| (second, b.action, s.tr(&b.name).to_owned())).collect();
    let rows = choices.into_iter().enumerate().map(|(at, (second, action, name))| {
        row().key(format!("sequence-{at}"))
            .h(space::ROW_H)
            .px(space::ROW_PAD)
            .gap(12.0)
            .items_center()
            .radius(crate::theme::radius::ROW)
            .hover(c.hover)
            .press(c.pressed)
            .cursor(Cursor::Pointer)
            .role("menuitem")
            .label(name.clone())
            .on_press_tx(move |s: &mut State, tx| {
                s.keymap.pending = None;
                run(s, action, tx);
            })
            .child(el().w(40.0).child(chrome::caps(c, &[second.label_on(platform)])))
            .child(text(name).font(ty::BODY).color(c.ink))
    });
    let title = format!("{}, then", first.label_on(platform));
    let list = chrome::surface(c)
        .key("sequence-list")
        .padding(4.0)
        .role("menu")
        .label(title.clone())
        .transition(motion::fade(motion::FAST, motion::FAST_EXIT))
        .child(row().h(space::ROW_H).px(space::ROW_PAD).items_center().child(text(title).font(ty::MICRO).color(c.ink_muted)))
        .children(rows);
    let dismiss = el().key("sequence-dismiss").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).a11y_hidden().on_press(|s: &mut State| s.keymap.pending = None);
    let anchored = frame.pin_in_focus(s, col().key("sequence-anchor").items_center().child(list), None, Some(0.0), Some(frame::ABOVE_PALETTE), Some(0.0));
    vec![dismiss, anchored]
}

pub fn scene(s: &mut State) {
    s.use_keymap_in(super::keymap::Preset::Altium, None);
    s.set_view(super::View::Board);
    s.keymap.pending = "p".parse().ok();
}

pub fn scene_settings(s: &mut State) {
    crate::preferences::scenes::hotkeys(s);
    if let Some(editor) = s.preferences.as_mut().and_then(|p| p.hotkeys.as_mut()) {
        editor.show_set(super::keymap::Preset::Altium);
        editor.filter = rune::TextEdit::new("single track");
        editor.update_shown_items();
    }
}

#[cfg(test)]
mod tests;
