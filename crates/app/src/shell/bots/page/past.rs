use kelvin_ax::bots::Bot;
use rune::{El, col, el, row, text};

use super::super::{Chat, Here, State, act};
use super::pieces::{heading, quiet, words};
use crate::shell::chrome::{Cut, icon_button};
use crate::theme::{space, step, text as ty};

pub(super) fn ago(at: u64) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs();
    crate::project_manager::welcome::ago(now.saturating_sub(at))
}

pub(super) fn memory(s: &State, bot: &Bot) -> El {
    let c = &s.theme.c;
    let lines: Vec<&str> = s.bots.page.memory.get(&bot.id).map_or_else(Vec::new, |text| text.lines().filter(|line| !line.trim().is_empty()).collect());
    let forget = bot.id.clone();
    let rows = lines.iter().enumerate().map(|(n, line)| {
        let id = bot.id.clone();
        let remove = icon_button(c, format!("page-forget-{n}"), &rune_kit::glyphs::CLOSE, space::ICON_BUTTON, false)
            .role("button").label(format!("Forget: {line}")).help("Forget this")
            .on_press(move |s: &mut State| {
                let Some(text) = s.bots.page.memory.get_mut(&id) else { return };
                *text = text.lines().filter(|line| !line.trim().is_empty()).enumerate()
                    .filter(|(at, _)| *at != n).map(|(_, line)| line).collect::<Vec<_>>().join("\n");
            });
        row().key(format!("page-memory-{n}")).min_h(space::ICON_BUTTON + step::S1).items_center().gap(step::S2).hover_group()
            .child(text((*line).to_owned()).font(ty::BODY).color(c.ink).wrap().grow(1.0).min_w(0.0))
            .child(el().group_opacity(0.0, 1.0).child(remove))
    });
    col().gap(step::S2)
        .child(heading(s, "Remembers"))
        .children(lines.is_empty().then(|| words(s, "Nothing yet.")))
        .child(col().children(rows))
        .children((!lines.is_empty()).then(|| row().ml(-step::S2).child(quiet(s, "page-forget-all", "Forget everything")
            .child(text("Forget everything").font(ty::LABEL_STRONG).color(c.ink_muted))
            .on_press(move |s: &mut State| {
                s.bots.page.memory.remove(&forget);
            }))))
}

pub(super) fn chats(s: &State, bot: &Bot) -> El {
    let c = &s.theme.c;
    let mine: Vec<&Chat> = s.bots.chats.iter().rev().filter(|chat| chat.bot == bot.id).take(5).collect();
    let rows = mine.iter().map(|chat| {
        let id = chat.id.clone();
        let when = ago(super::super::last_at(chat));
        quiet(s, format!("page-chat-{id}"), format!("{}. {when}", chat.title)).h(space::CONTROL).gap(step::S4)
            .child(Cut::Tail.text(chat.title.clone()).font(ty::BODY).color(c.ink).max_lines(1).grow(1.0).min_w(0.0))
            .child(text(when).font(ty::LABEL).color(c.ink_muted))
            .on_press(move |s: &mut State| act::open_chat(s, &id))
    });
    col().gap(step::S2)
        .child(heading(s, "Chats"))
        .children(mine.is_empty().then(|| words(s, "No chats yet.")))
        .child(col().ml(-step::S2).mr(-step::S2).children(rows))
        .children((!mine.is_empty()).then(|| row().ml(-step::S2).child(quiet(s, "page-all-chats", "All chats")
            .child(text("All chats").font(ty::LABEL_STRONG).color(c.ink_muted))
            .on_press(|s: &mut State| act::go(s, Here::History)))))
}
