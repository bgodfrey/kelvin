mod above;
mod access;

pub(crate) use above::{Asker, card};
pub(super) use above::{asks, plate, quiet};
pub(super) use access::{ACCESS, Access, full_for, run};

use rune::{Cursor, El, Key, KeyEvent, Shadow, TextEdit, Tx, auto_grow, col, edit_access, icon, row, spacer, text, text_input};

use super::super::chrome::{Weight, button, icon_button, scrolled};
use super::super::{agentbar::menus, icons};
use super::{Here, Standing, State, act, busy, faces, picker, thread};
use crate::theme::{radius, space, step, stroke, text as ty};

pub(in crate::shell) const INPUT: &str = "bots-input";
const LINES: usize = 8;
const MENU_W: f32 = 280.0;
const MENU_H: f32 = 320.0;
const FACE: f32 = 20.0;

#[derive(Default)]
pub(super) struct Mentions {
    pub(super) selected: Vec<(usize, String)>,
    dismissed: Option<String>,
    cursor: usize,
}

fn shown_name(s: &State) -> String {
    match (&s.bots.here, s.bots.member()) {
        (Here::New { bot, .. }, _) => s.bots.name(bot).to_owned(),
        (_, Some(member)) => thread::who(s, member),
        _ => "the bot".into(),
    }
}

fn typed(draft: &str) -> Option<(usize, &str)> {
    let at = draft.rfind('@')?;
    let starts = draft[..at].chars().next_back().is_none_or(char::is_whitespace);
    let rest = &draft[at + 1..];
    (starts && !rest.contains('\n')).then_some((at, rest))
}

fn options(s: &State) -> Vec<String> {
    let draft = &s.bots.edit.text;
    if s.bots.thread.mentions.dismissed.as_ref() == Some(draft) { return Vec::new(); }
    let Some((_, rest)) = typed(draft) else { return Vec::new() };
    let rest = rest.to_lowercase();
    let own = match &s.bots.here {
        Here::New { bot, .. } => Some(bot.as_str()),
        _ => s.bots.member().map(|member| member.seat.bot.as_str()),
    };
    s.bots.order.iter().filter(|id| Some(id.as_str()) != own && s.bots.bot(id).is_some_and(|bot| bot.name.to_lowercase().starts_with(&rest))).cloned().collect()
}

fn insert(s: &mut State, tx: &mut Tx, bot: &str) {
    let Some((at, _)) = typed(&s.bots.edit.text) else { return };
    let next = format!("{}@{} ", &s.bots.edit.text[..at], s.bots.name(bot));
    s.bots.edit = TextEdit::new(&next);
    let picker = &mut s.bots.thread.mentions;
    picker.selected.retain(|(pos, _)| *pos < at);
    picker.selected.push((at, bot.into()));
    picker.cursor = 0;
    picker.dismissed = None;
    tx.focus(INPUT, false);
}

fn choose_mention(s: &mut State, tx: &mut Tx) {
    if typed(&s.bots.edit.text).is_some_and(|(_, rest)| rest.is_empty()) {
        s.bots.thread.mentions.dismissed = None;
    } else {
        let gap = if s.bots.edit.text.is_empty() || s.bots.edit.text.ends_with(char::is_whitespace) { "" } else { " " };
        let next = format!("{}{gap}@", s.bots.edit.text);
        s.bots.edit = TextEdit::new(&next);
        s.bots.thread.mentions.cursor = 0;
        s.bots.thread.mentions.dismissed = None;
    }
    tx.focus(INPUT, false);
}

fn dismiss_mentions(s: &mut State) {
    s.bots.thread.mentions.dismissed = Some(s.bots.edit.text.clone());
}

fn mention_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let options = options(s);
    if options.is_empty() { return false; }
    let cursor = s.bots.thread.mentions.cursor.min(options.len() - 1);
    match ev.key {
        Key::Down | Key::Up => {
            let offset = if ev.key == Key::Down { 1 } else { options.len() - 1 };
            let next = (cursor + offset) % options.len();
            s.bots.thread.mentions.cursor = next;
            tx.scroll_into_view(format!("bots-mention-{}", options[next]));
        }
        Key::Enter | Key::Tab if !ev.mods.shift => insert(s, tx, &options[cursor]),
        Key::Escape => dismiss_mentions(s),
        _ => return false,
    }
    tx.instant();
    true
}

fn mention_menu(s: &State, width: f32) -> Option<El> {
    let options = options(s);
    if options.is_empty() { return None; }
    let c = &s.theme.c;
    let cursor = s.bots.thread.mentions.cursor.min(options.len() - 1);
    Some(scrolled(menus::card(c, "bots-mentions", MENU_W.min(width))).max_h(MENU_H)
        .role("menu").label("Mention a bot")
        .children(options.into_iter().enumerate().map(|(index, bot)| {
            menus::item(c, format!("bots-mention-{bot}"), faces::face(s, &bot, FACE), s.bots.name(&bot), None, index == cursor)
                .role("menuitem").focus_ring(stroke::RING, -stroke::RING, c.focus_ring)
                .on_press_tx(move |s: &mut State, tx| insert(s, tx, &bot))
        })))
}

fn connected(s: &State) -> bool {
    s.bots.accounts.iter().any(|account| account.allowed && matches!(account.standing, Standing::Ready | Standing::Unchecked))
}

fn submit(s: &mut State) {
    if s.bots.pictures.preparing() { return; }
    if s.bots.pictures.ready.is_empty() && above::choose(s) { return; }
    if connected(s) { act::send(s); } else { act::go(s, Here::Accounts); }
}

fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if s.bots.edit.is_composing() { return false; }
    if mention_key(s, ev, tx) { return true; }
    match &ev.key {
        Key::Escape if s.bots.thread.finished.changing.is_some() => {
            s.bots.thread.finished.changing = None;
            true
        }
        Key::Enter if !ev.mods.shift => {
            tx.instant();
            submit(s);
            true
        }
        _ => false,
    }
}

fn input(s: &State) -> El {
    let c = &s.theme.c;
    let name = shown_name(s);
    let answering = s.bots.member().is_some_and(|member| act::answers_question(s, &member.seat.name));
    let hint = if s.bots.thread.finished.changing.is_some() { "What should it be instead?".to_owned() } else if answering { "Type your answer".to_owned() } else { format!("Message {name}") };
    let field = text_input(&s.bots.edit, ty::MESSAGE)
        .color(c.ink)
        .key(INPUT)
        .label(format!("Message {name}"))
        .placeholder(hint, c.ink_muted)
        .caret(c.accent, c.accent_wash)
        .on_edit(edit_access(|s: &mut State| &mut s.bots.edit))
        .on_input_change(super::mentions::edited)
        .on_input_key(on_key)
        .autofocus();
    let field = super::images::field(s, field);
    col().grow(1.0).min_w(0.0).min_h(space::ICON_BUTTON).justify_center()
        .children(super::images::previews(s)).child(auto_grow(field, 1, LINES))
}

fn round(key: &str, label: &str) -> El {
    row().key(key.to_owned()).size(space::PRIMARY_H, space::PRIMARY_H).items_center().justify_center().radius(radius::FULL)
        .role("button").label(label.to_owned())
}

fn send_button(s: &State) -> El {
    let c = &s.theme.c;
    let preparing = s.bots.pictures.preparing();
    let empty = preparing || (s.bots.edit.text.trim().is_empty() && s.bots.pictures.ready.is_empty());
    let stop = s.bots.member().filter(|member| busy(&member.phase) && !s.bots.chat().is_some_and(|chat| chat.held)).map(|member| {
        let name = member.seat.name.clone();
        round("bots-stop", "Stop").fill(if empty { c.ink } else { c.well }).cursor(Cursor::Pointer).focusable(true).help("Stop")
            .child(icon(&icons::STOP, 16.0).color(if empty { c.panel } else { c.ink }))
            .on_press(move |s: &mut State| act::stop(s, &name))
    });
    if empty && let Some(stop) = stop { return stop; }
    let button = round("bots-send", "Send").fill(if empty { c.well } else { c.ink })
        .child(icon(&&icons::MOVE_UP, 16.0).color(if empty { c.ink_muted } else { c.panel }));
    if empty {
        button.disabled(true).help(if preparing { "Preparing attachments…" } else { "Write a message to send" })
    } else {
        row().gap(step::S1).children(stop).child(button.help("Send").cursor(Cursor::Pointer).focusable(true).on_press(submit))
    }
}

pub(super) fn view(s: &State, width: f32) -> El {
    let c = &s.theme.c;
    let above = above::view(s);
    let joined = above.as_ref().is_some_and(|(_, joined)| *joined);
    let (panel, line) = match above {
        Some((panel, true)) => (Some(panel), None),
        Some((line, false)) => (None, Some(line)),
        None => (None, None),
    };
    let attach = icon_button(c, "bots-attach".into(), &icons::PLUS, space::ICON_BUTTON, false)
        .role("button").label("Add a project or manufacturing files").help("Add a project, Gerber ZIP, BOM or placement file").on_press_tx(act::attach);
    let mention = row().key("bots-at").size(space::ICON_BUTTON, space::ICON_BUTTON).items_center().justify_center().radius(radius::FULL)
        .cursor(Cursor::Pointer).hover(c.hover).press(c.pressed).focusable(true).role("button").label("Mention a bot").help("Mention a bot")
        .child(text("@").font(ty::CONTACT).color(c.ink_muted))
        .on_press_tx(choose_mention);
    let linked = connected(s);
    let tools = row().min_w(0.0).items_center().gap(step::S1)
        .child(attach)
        .child(mention)
        .children(linked.then(|| access::button(s)))
        .children(linked.then(|| picker::button(s, picker::Picking::Chat)))
        .child(spacer())
        .child(if linked { send_button(s) } else {
            button(&s.theme.kit, "bots-connect", "Connect an agent", Weight::Primary).on_press(|s: &mut State| act::go(s, Here::Accounts))
        });
    let prompt = row().px(step::S2).child(input(s));
    let (prompt, tools) = match mention_menu(s, width) {
        Some(menu) => (prompt.key("bots-mention-prompt").modal(true, dismiss_mentions)
            .child(menu.above("bots-box", step::S2)), tools.inert()),
        None => (prompt, tools),
    };
    let field = col().key("bots-box").min_w(0.0).padding(step::S2H).gap(step::S2).fill(c.raised)
        .border(1.0, c.edge)
        .role("region").label("Message a bot")
        .children(thread::finished::chip(s))
        .child(prompt)
        .child(tools);
    let field = if joined {
        field.corners([0.0, 0.0, radius::PLATE, radius::PLATE])
    } else {
        field.radius(radius::PLATE).box_shadow(Shadow { y: 2.0, blur: 6.0, color: c.shadow, ..Shadow::default() })
    };
    let menu = matches!(s.bots.picking, Some(picker::Picking::Chat | picker::Picking::Helpers)).then(|| picker::menu(s, width, MENU_H)).flatten()
        .map(|menu| menu.above("bots-box", step::S2));
    let problem = s.bots.problem.as_ref().map(|words| text(words).key("bots-problem").font(ty::LABEL).color(c.error).wrap().pb(step::S2).role("alert"));
    let composer = col().key("bots-composer").w(width).min_w(0.0)
        .children(problem)
        .children(s.bots.pictures.preparing().then(|| text("Preparing attachments…").font(ty::LABEL).color(c.ink_muted).pb(step::S2).role("status")))
        .children(line.map(|line| col().pb(step::S2).child(line)))
        .children(panel)
        .child(field)
        .children(menu)
        .children(s.bots.thread.access.open.then(|| access::menu(s)));
    super::images::target(s, composer)
}
