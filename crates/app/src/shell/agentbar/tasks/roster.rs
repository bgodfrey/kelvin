use rune::{Color, Cursor, El, TextEdit, col, edit_access, icon, row, spacer, text, text_input};
use rune_kit::glyphs;

use super::super::super::chrome::{Cut, icon_button, scrolled};
use super::super::super::{State, icons};
use super::super::store::{Conversation, Outcome};
use super::super::{Line, glyph, line};
use super::{Bot, Direction, Pane, editing, open, open_bot, show, title, work};
use crate::theme::{radius, space, step, text as ty};

fn has_draft(s: &State, chat: &Conversation) -> bool {
    let bar = &s.agent_bar;
    if bar.history.active.id == chat.id {
        !bar.edit.text.is_empty() || !bar.pictures.is_empty()
    } else {
        !chat.draft.is_empty() || bar.picture_drafts.contains_key(&(bar.project.clone(), chat.id))
    }
}

fn summary(s: &State, chat: &Conversation) -> String {
    if chat.task.as_ref().is_some_and(|task| task.stage == super::super::jobs::Stage::Review) {
        return "Review a proposed change".into();
    }
    let draft = if s.agent_bar.history.active.id == chat.id { &s.agent_bar.edit.text } else { &chat.draft };
    if !draft.is_empty() {
        return format!("Draft · {}", draft.trim());
    }
    if has_draft(s, chat) { return "Draft · Image".into(); }
    let Some(last) = chat.turns.last() else { return chat.bot.summary(&s.agent_bar).to_owned() };
    if let Some(point) = super::super::points::outstanding(last) {
        return format!("Still open · {point}");
    }
    match &last.outcome {
        Outcome::Running => last.steps.last().cloned().unwrap_or_else(|| "Working…".into()),
        Outcome::Failed(reason) => reason.clone(),
        Outcome::Stopped => "Stopped".into(),
        Outcome::Answered => last.reply.lines().next().unwrap_or("Answered").trim().replace("**", "").replace('`', ""),
    }
}

fn latest(s: &State, bot: Bot) -> Option<&Conversation> {
    let history = &s.agent_bar.history;
    if history.active.bot == bot {
        Some(&history.active)
    } else {
        history.saved.iter().filter(|chat| chat.bot == bot).max_by_key(|chat| chat.id)
    }
}

fn card(s: &State, bot: Bot, chat: Option<&Conversation>, named: bool, small: bool) -> El {
    let c = &s.theme.c;
    let selected = chat.is_some_and(|chat| chat.id == s.agent_bar.history.active.id);
    let id = chat.map(|c| c.id);
    let key = if named { format!("bot-{}", if matches!(bot, Bot::Custom(_)) { bot.id() } else { bot.name().into() }) } else { format!("task-{}", id.unwrap_or(0)) };
    let display = bot.title(&s.agent_bar);
    let name = if named { display } else { chat.map_or(display, title) };
    let attention = selected && line::of(s) == Line::Review || chat.is_some_and(|chat| chat.task.as_ref().is_some_and(|task| task.stage == super::super::jobs::Stage::Review));
    let preview = if attention {
        "Review a proposed change".into()
    } else if named {
        chat.map(|chat| summary(s, chat)).unwrap_or_else(|| bot.summary(&s.agent_bar).to_owned())
    } else {
        display.into()
    };
    let label = format!("{name}. {preview}");
    let body = row().key(key).h(if small { 48.0 } else { 60.0 }).items_center().min_w(0.0)
        .radius(radius::CONTROL).fill(if selected { c.selected_wash } else { Color::TRANSPARENT })
        .hover(c.hover).press(c.pressed).focusable(true).cursor(Cursor::Pointer).role("button").label(&label).help(label)
        .child(bot.face(if named { 34.0 } else { 26.0 }))
        .on_press(move |s: &mut State| {
            if named { open_bot(s, bot); } else { open(s, id, bot); }
        });
    if small {
        return body.justify_center();
    }
    body.px(step::S2H).gap(step::S3)
        .child(col().min_w(0.0).grow(1.0).gap(step::HALF)
            .child(Cut::Tail.text(name).font(ty::CONTACT).color(c.ink).max_lines(1).min_w(0.0))
            .child(Cut::Tail.text(preview).font(ty::LABEL).color(if attention { c.ink } else { c.ink_muted }).max_lines(1).min_w(0.0)))
        .children(attention.then(|| rune::el().size(7.0, 7.0).radius(radius::FULL).fill(c.accent).a11y_hidden()))
}

fn search(s: &State) -> El {
    let c = &s.theme.c;
    let input = &work(s).query;
    let field = text_input(input, ty::BODY).key("bot-search").label("Search bots and conversations")
        .color(c.ink).placeholder("Search", c.ink_muted).caret(c.ink, c.accent_wash)
        .on_edit(edit_access(|s: &mut State| &mut editing(s).query)).grow(1.0).min_w(0.0);
    row().items_center().mx(step::S3).h(34.0).pl(step::S2H).pr(step::S1).gap(step::S2)
        .radius(radius::CONTROL).fill(c.hover).child(icon(&glyphs::SEARCH, 16.0).color(c.ink_muted)).child(field)
        .children((!input.text.is_empty()).then(|| icon_button(c, "bot-search-clear".into(), &glyphs::CLOSE, space::FIELD_H, false)
            .role("button").label("Clear search").help("Clear search").on_press(|s: &mut State| editing(s).query = TextEdit::default())))
}

fn matches(s: &State, chat: &Conversation, query: &str) -> bool {
    chat.bot.title(&s.agent_bar).to_lowercase().contains(query) || chat.draft.to_lowercase().contains(query)
        || chat.turns.iter().any(|turn| turn.prompt.to_lowercase().contains(query) || turn.reply.to_lowercase().contains(query))
}

pub(super) fn history(s: &State, query: &str) -> El {
    conversations(s, query, None)
}

pub(super) fn conversations(s: &State, query: &str, bot: Option<Bot>) -> El {
    let mut chats: Vec<_> = s.agent_bar.history.chats()
        .filter(|c| !c.turns.is_empty() || has_draft(s, c))
        .filter(|c| bot.is_none_or(|bot| c.bot == bot) && matches(s, c, query)).collect();
    chats.sort_unstable_by_key(|c| std::cmp::Reverse(c.id));
    let status = if query.is_empty() { "No conversations yet" } else { "No matching conversations" };
    scrolled(col().key(if bot.is_some() { "bot-thread-list" } else { "bot-history" }).w_full().min_w(0.0).min_h(0.0).grow(1.0).gap(step::HALF))
        .children(chats.is_empty().then(|| text(status).font(ty::BODY).color(s.theme.c.ink_muted).padding(step::S3).wrap()))
        .children(chats.into_iter().map(|chat| card(s, chat.bot, Some(chat), false, false)))
}

pub(super) fn bots(s: &State, small: bool) -> El {
    let list = scrolled(col().key("bot-contacts").min_w(0.0).min_h(0.0).grow(1.0).gap(step::HALF));
    let has_quick = s.agent_bar.history.chats().any(|c| c.bot == Bot::Assistant && (!c.turns.is_empty() || has_draft(s, c)));
    list.children(s.agent_bar.bots().chain(has_quick.then_some(Bot::Assistant)).map(|bot| card(s, bot, latest(s, bot), true, small)))
}

pub(super) fn strip(s: &State, names: bool) -> El {
    let c = &s.theme.c;
    let mut strip = row().items_center().gap(if names { step::S2 } else { step::S1 });
    for bot in Bot::STOCK {
        let active = s.agent_bar.history.active.bot == bot;
        let button = row().key(format!("pick-{}", bot.name())).items_center().justify_center().gap(step::S1H)
            .radius(radius::CONTROL).h(if names { 42.0 } else { 32.0 }).px(if names { step::S2H } else { step::S1 })
            .fill(if active { c.selected_wash } else { Color::TRANSPARENT }).hover(c.hover).press(c.pressed).cursor(Cursor::Pointer)
            .focusable(true).role("button").label(bot.name()).help(bot.name())
            .child(bot.face(if names { 24.0 } else { 23.0 }))
            .children(names.then(|| text(bot.name()).font(ty::BODY_MEDIUM).color(c.ink)))
            .on_press(move |s: &mut State| open_bot(s, bot));
        strip = strip.child(button);
    }
    strip
}

pub(super) fn sidebar(s: &State, width: f32, leading: f32) -> El {
    let c = &s.theme.c;
    let small = width < 180.0;
    let journal = work(s).direction == Direction::Journal && !small;
    let query = work(s).query.text.to_lowercase();
    let toggle = icon_button(c, "bots-collapse".into(), &icons::SIDEBAR, space::ICON_BUTTON, false)
        .role("button").label("Toggle bot names").help("Toggle bot names")
        .on_press(|s: &mut State| editing(s).collapsed = !work(s).collapsed);
    let add = icon_button(c, "bots-add".into(), &icons::PLUS, space::ICON_BUTTON, false)
        .role("button").label("Create a bot").help("Create a bot")
        .on_press(super::settings::create);
    let head = row().h(super::super::super::frame::BAR_H).pl(leading.max(step::S4)).pr(step::S3).items_center().window_drag();
    let head = if small {
        head.justify_center().child(toggle)
    } else {
        head.child(text(if journal { "Conversations" } else { "Bots" }).font(ty::HEADING).color(c.ink)).child(spacer()).child(toggle).child(add)
    };
    let contents = if journal || !query.is_empty() {
        if query.is_empty() {
            history(s, "")
        } else {
            let matched = s.agent_bar.bots().filter(|bot| bot.title(&s.agent_bar).to_lowercase().contains(query.trim()));
            col().grow(1.0).min_h(0.0).gap(step::S2)
                .children(matched.take(3).map(|bot| card(s, bot, latest(s, bot), true, false)))
                .child(history(s, query.trim()))
        }
    } else {
        bots(s, small)
    };
    let accounts = super::view::soft(s, "bot-accounts", &icons::PLUGIN, "Accounts", !small).on_press(super::logins::open);
    let history = super::view::soft(s, "bot-past", &glyph::HISTORY, "All conversations", !small).on_press(|s: &mut State| show(s, Pane::History));
    col().key("bots").pin(Some(0.0), Some(0.0), None, Some(0.0)).w(width).fill(c.ground)
        .border_sides([0.0, 0.5, 0.0, 0.0], c.rule).clip_rounded(0.0)
        .child(head)
        .children((!small).then(|| search(s)))
        .children(journal.then(|| row().pt(step::S3).justify_center().child(strip(s, false))))
        .child(col().min_h(0.0).min_w(0.0).grow(1.0).px(step::S2).pt(step::S3).child(contents))
        .child(col().padding(step::S3).gap(step::S1).child(history).child(accounts).child(super::switch(s, !small)))
}
