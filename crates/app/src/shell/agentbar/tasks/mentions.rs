use rune::{El, Key, KeyEvent, TextEdit, Tx, row};

use super::super::super::chrome::scrolled;
use super::super::menus;
use super::{Bot, State, editing, shown, work};

#[derive(Default)]
pub(super) struct Picker {
    explicit: Option<String>,
    dismissed: Option<String>,
    cursor: usize,
}

pub(in crate::shell::agentbar) fn choose_mention(s: &mut State, tx: &mut Tx) {
    let original = s.agent_bar.edit.text.clone();
    s.agent_bar.menu = None;
    let picker = &mut editing(s).mentions;
    *picker = if picker.explicit.as_ref() == Some(&original) {
        Picker { dismissed: Some(original), ..Picker::default() }
    } else {
        Picker { explicit: Some(original), ..Picker::default() }
    };
    tx.focus("agent-input", false);
}

fn options(s: &State) -> Vec<Bot> {
    if !shown(s) || s.agent_bar.menu.is_some() { return Vec::new(); }
    let bar = &s.agent_bar;
    let picker = &work(s).mentions;
    let draft = &bar.edit.text;
    if picker.dismissed.as_ref() == Some(draft) { return Vec::new(); }
    let name = if picker.explicit.as_ref() == Some(draft) {
        String::new()
    } else if let Some(input) = draft.trim_start().strip_prefix('@') {
        input.to_lowercase()
    } else {
        return Vec::new();
    };
    bar.bots().filter(|bot| bot.title(bar).to_lowercase().starts_with(&name)).collect()
}

fn insert(s: &mut State, tx: &mut Tx, bot: Bot) {
    let bar = &s.agent_bar;
    let draft = bar.edit.text.trim_start();
    let rest = if let Some(text) = draft.strip_prefix('@') {
        bar.bots().filter_map(|bot| {
            let title = bot.title(bar);
            let typed = text.get(..title.len())?;
            let rest = text.get(title.len()..)?;
            (typed.to_lowercase() == title.to_lowercase() && rest.starts_with([' ', '\n', '\t', ',', ':']))
                .then_some(rest.trim_start_matches([' ', '\n', '\t', ',', ':']))
        }).min_by_key(|rest| rest.len()).unwrap_or_else(|| {
            if bar.bots().any(|candidate| candidate.title(bar).to_lowercase().starts_with(&text.to_lowercase())) { "" } else { draft }
        })
    } else {
        draft
    };
    let next = format!("@{} {rest}", bot.title(bar));
    s.agent_bar.edit = TextEdit::new(&next);
    editing(s).mentions = Picker::default();
    tx.focus("agent-input", false);
}

pub(in crate::shell::agentbar) fn mention_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if !shown(s) { return false; }
    let options = options(s);
    if options.is_empty() { return false; }
    let cursor = work(s).mentions.cursor.min(options.len() - 1);
    match ev.key {
        Key::Down | Key::Up => {
            let offset = if ev.key == Key::Down { 1 } else { options.len() - 1 };
            let next = (cursor + offset) % options.len();
            editing(s).mentions.cursor = next;
            tx.scroll_into_view(format!("mention-{}", options[next].id()));
        }
        Key::Enter | Key::Tab if !ev.mods.shift => insert(s, tx, options[cursor]),
        Key::Escape => {
            let draft = s.agent_bar.edit.text.clone();
            editing(s).mentions = Picker { dismissed: Some(draft), ..Picker::default() };
        }
        _ => return false,
    }
    tx.instant();
    true
}

pub(super) fn menu(s: &State, width: f32, room: f32) -> Option<El> {
    let options = options(s);
    if options.is_empty() { return None; }
    let bar = &s.agent_bar;
    let cursor = work(s).mentions.cursor.min(options.len() - 1);
    let c = &s.theme.c;
    let card = scrolled(menus::card(c, "bot-mentions", width).max_h(room))
        .children(options.into_iter().enumerate().map(|(index, bot)| {
            menus::item(c, format!("mention-{}", bot.id()), bot.face(26.0), bot.title(bar),
                Some(bot.summary(bar)), index == cursor)
                .on_press_tx(move |s: &mut State, tx| insert(s, tx, bot))
        }));
    Some(row().w_full().child(card))
}
