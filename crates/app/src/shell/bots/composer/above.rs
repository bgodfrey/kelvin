use kelvin_ax::crew::{Choice, Entry, Member, Message, Party, Phase, builds};
use rune::{Cursor, El, col, el, row, spacer, text};

use super::super::super::chrome::{Cut, Weight, button};
use super::super::{Chat, Here, Side, State, act, busy, faces, member_name, thread};
use thread::plan;
use crate::theme::{motion, radius, space, step, stroke, text as ty};

const FACE: f32 = 24.0;
const SMALL_FACE: f32 = 18.0;
const CHOICE_H: f32 = 36.0;
const MOST_FACES: usize = 5;

fn asked(s: &State) -> Option<&Message> {
    let number = act::question(s)?;
    s.bots.chat()?.crew.message(number)
}

pub(super) fn choose(s: &mut State) -> bool {
    let Some(message) = asked(s) else { return false };
    if !s.bots.member().is_some_and(|member| act::answers_question(s, &member.seat.name)) { return false; }
    let Some(choice) = s.bots.edit.text.trim().parse::<usize>().ok().and_then(|number| message.choices.get(number.checked_sub(1)?)) else { return false };
    let (number, choice) = (message.number, choice.label.clone());
    s.bots.edit = rune::TextEdit::default();
    act::answer(s, number, &choice);
    true
}

pub(crate) struct Asker {
    pub bot: String,
    pub name: String,
    pub waiting: usize,
}

const EXPLAIN: &str = "Explain this more simply: what does each choice change for me?";
const DECIDE: &str = "You decide.";

fn asked_more(chat: &Chat, message: &Message) -> bool {
    let crew = &chat.crew;
    let Party::Bot(name) = &message.from else { return false };
    let Some(sent) = crew.messages().iter().rev().find(|sent| sent.number > message.number && sent.from == Party::Person && sent.to == message.from && sent.text == EXPLAIN) else { return false };
    let Some(member) = crew.member(name) else { return false };
    let entries = member.entries.iter().skip_while(|(_, entry)| !matches!(entry, Entry::Message(number) if *number == sent.number)).skip(1);
    !entries.into_iter().any(|(_, entry)| match entry {
        Entry::Message(number) => crew.message(*number).is_some_and(|reply| reply.from == message.from),
        Entry::Ended { text, .. } => !text.is_empty(),
        _ => false,
    })
}

fn choice(s: &State, index: usize, choice: &Choice, number: u64, live: bool) -> El {
    let c = &s.theme.c;
    let answer = choice.label.clone();
    let words = col().grow(1.0).min_w(0.0)
        .child(text(&choice.label).font(ty::BODY_MEDIUM).color(c.ink).wrap())
        .children((!choice.effect.is_empty()).then(|| text(&choice.effect).font(ty::LABEL).color(c.ink_muted).wrap()));
    let spoken = match (choice.effect.as_str(), choice.advised) {
        ("", false) => choice.label.clone(),
        ("", true) => format!("{}, advised", choice.label),
        (effect, false) => format!("{}. {effect}", choice.label),
        (effect, true) => format!("{}, advised. {effect}", choice.label),
    };
    let face = row().key(format!("bots-choice-{}", index + 1)).min_h(CHOICE_H).gap(step::S3).px(step::S3).py(step::S1H).items_center().radius(radius::CONTROL).fill(c.hover)
        .role("button").label(spoken)
        .child(words)
        .children(choice.advised.then(|| text("Advised").font(ty::LABEL).color(c.ink)))
        .child(el().min_w(20.0).h(20.0).center().radius(radius::KEYCAP).fill(c.raised).border(0.5, c.edge).a11y_hidden()
            .child(text(format!("{}", index + 1)).font(ty::MICRO).color(c.keycap_ink)));
    if !live { return face; }
    face.cursor(Cursor::Pointer).hover(c.active).press(c.pressed).focusable(true).focus_ring(stroke::RING, -stroke::RING, c.focus_ring)
        .on_press(move |s: &mut State| act::answer(s, number, &answer))
}

pub(in super::super) fn quiet(s: &State, key: &str, label: &str, live: bool) -> El {
    let c = &s.theme.c;
    let face = row().key(key).h(space::BUTTON_H).px(step::S2H).items_center().radius(radius::BUTTON)
        .role("button").label(label)
        .child(text(label).font(ty::LABEL_STRONG).color(c.ink_muted));
    if !live { return face; }
    face.cursor(Cursor::Pointer).hover(c.hover).press(c.pressed).motion(motion::FAST).focusable(true).focus_ring(stroke::RING, -stroke::RING, c.focus_ring)
}

fn more(s: &State, message: &Message, live: bool) -> Option<El> {
    let number = message.number;
    let explain = (!message.why.is_empty() || !message.choices.is_empty()).then(|| {
        let asked = live && s.bots.chat().is_some_and(|chat| asked_more(chat, message));
        let explain = quiet(s, "bots-explain", if asked { "Asked" } else { "Explain more" }, live && !asked);
        match asked {
            true => explain.disabled(true).group_opacity(motion::DISABLED_OPACITY, motion::DISABLED_OPACITY),
            false => explain.on_press(move |s: &mut State| act::explain(s, number, EXPLAIN)),
        }
    });
    let write = message.choices.is_empty().then(|| {
        let name = message.on_behalf.clone().or_else(|| match &message.from {
            Party::Bot(name) => Some(name.clone()),
            _ => None,
        });
        let write = quiet(s, "bots-write-answer", "Write an answer", live);
        if !live { return write; }
        write.on_press_tx(move |s: &mut State, tx| {
            if let Some(name) = &name && s.bots.member().is_none_or(|member| member.seat.name != *name) { act::open_member(s, name); }
            tx.focus(super::INPUT, false);
        })
    });
    let decide = message.choices.iter().any(|choice| choice.advised).then(|| quiet(s, "bots-decide", "You decide", live).on_press(move |s: &mut State| act::answer(s, number, DECIDE)));
    let approval = s.bots.chat().and_then(|chat| chat.crew.plan_approval_question()).is_some_and(|question| question.number == number);
    let build = approval.then(|| button(&s.theme.kit, "bots-build", "Build it", Weight::Primary).on_press(plan::agree));
    if explain.is_none() && write.is_none() && decide.is_none() && build.is_none() { return None; }
    Some(row().mx(-step::S2H).gap(space::BUTTON_GAP).items_center().flex_wrap().children(explain).children(write).children(decide).children(build))
}

fn words_in() -> rune::Transition {
    if motion::reduced() { motion::at_once() } else { motion::fade(motion::MODERATE, motion::FAST_EXIT) }
}

pub(in super::super) fn plate(s: &State, key: &str, label: &str) -> El {
    let c = &s.theme.c;
    col().key(key).min_w(0.0).padding(step::S4).gap(step::S3).fill(c.raised)
        .corners([radius::PLATE, radius::PLATE, 0.0, 0.0]).border_sides([1.0, 1.0, 0.0, 1.0], c.edge)
        .role("region").label(label)
}

pub(in super::super) fn asks(s: &State, bot: &str, name: String, wants: &str) -> El {
    let c = &s.theme.c;
    row().gap(step::S2).items_center().min_w(0.0)
        .child(faces::face(s, bot, FACE))
        .child(Cut::Tail.text(name).font(ty::BODY_STRONG).color(c.ink).max_lines(1).min_w(0.0).shrink())
        .child(Cut::Tail.text(wants).font(ty::BODY).color(c.ink_muted).max_lines(1).min_w(0.0).shrink())
}

pub(crate) fn card(s: &State, asker: Asker, message: &Message, live: bool) -> El {
    let c = &s.theme.c;
    let head = asks(s, &asker.bot, asker.name, "needs a decision")
        .child(spacer())
        .children((asker.waiting > 0).then(|| text(format!("{} more", asker.waiting)).font(ty::LABEL).color(c.ink)));
    let number = message.number;
    let choices = message.choices.iter().enumerate().map(|(index, known)| choice(s, index, known, number, live));
    let card = plate(s, "bots-question", "A decision is needed")
        .child(head)
        .child(col().key(format!("bots-question-words-{number}")).gap(step::S1).transition(words_in())
            .child(text(&message.text).font(ty::MESSAGE).color(c.ink).wrap_anywhere().selectable(live))
            .children((!message.why.is_empty()).then(|| text(&message.why).font(ty::BODY).color(c.ink_muted).wrap_anywhere().selectable(live))))
        .children(thread::items(s, "bots-question", &message.about))
        .children((!message.choices.is_empty()).then(|| col().key(format!("bots-question-choices-{number}")).gap(step::S1).transition(words_in()).children(choices)))
        .children(more(s, message, live));
    if live { card } else { card.radius(radius::PLATE).border(1.0, c.edge).inert() }
}

fn question(s: &State, chat: &Chat, message: &Message) -> El {
    let name = message.on_behalf.as_deref().or(match &message.from {
        Party::Bot(name) => Some(name.as_str()),
        _ => None,
    });
    let member = name.and_then(|name| chat.crew.member(name));
    let asker = Asker {
        bot: member.map_or_else(|| "projects".to_owned(), |member| member.seat.bot.clone()),
        name: member.map_or_else(|| "Kelvin".to_owned(), |member| thread::who(s, member)),
        waiting: chat.crew.open_questions().filter(|other| other.to == Party::Person).count().saturating_sub(1),
    };
    card(s, asker, message, true)
}

fn ready(s: &State, lead: &Member) -> El {
    plate(s, "bots-ready", "Ready to build").transition(words_in())
        .child(row().gap(space::BUTTON_GAP).items_center().min_w(0.0)
            .child(asks(s, &lead.seat.bot, thread::who(s, lead), "is ready to build").grow(1.0))
            .child(quiet(s, "bots-change", "Change something", true).on_press_tx(|_: &mut State, tx| tx.focus(super::INPUT, false)))
            .child(button(&s.theme.kit, "bots-build", "Build it", Weight::Primary).on_press(plan::agree)))
}

fn held(s: &State, chat: &Chat) -> El {
    let c = &s.theme.c;
    let at_work: Vec<&Member> = chat.crew.members().filter(|member| busy(&member.phase)).collect();
    let (bots, title) = match at_work.as_slice() {
        [] => (Vec::new(), "The bot stopped when Kelvin closed".to_owned()),
        [member] => (vec![member.seat.bot.as_str()], format!("{} stopped when Kelvin closed", member_name(s, member))),
        more => (more.iter().take(MOST_FACES).map(|member| member.seat.bot.as_str()).collect(), format!("{} bots stopped when Kelvin closed", more.len())),
    };
    plate(s, "bots-held", "Work was held")
        .child(row().gap(step::S2).items_center().min_w(0.0)
            .children((!bots.is_empty()).then(|| thread::faces_of(s, &bots, FACE)))
            .child(text(title).font(ty::BODY_STRONG).color(c.ink).wrap().min_w(0.0).shrink()))
        .child(row().gap(space::BUTTON_GAP).items_center().flex_wrap()
            .child(text("The work so far is kept.").font(ty::BODY).color(c.ink_muted).grow(1.0))
            .child(quiet(s, "bots-leave", "Leave stopped", true).on_press(act::leave))
            .child(button(&s.theme.kit, "bots-continue", "Continue", Weight::Primary).on_press(act::resume)))
}

fn last_did(member: &Member) -> Option<(u64, &str)> {
    member.entries.iter().rev().find_map(|(at, entry)| match entry {
        Entry::Did(words) => Some((*at, words.as_str())),
        _ => None,
    })
}

fn looked_up(s: &State, chat: &Chat, others: &[&Member]) -> Option<String> {
    if chat.crew.plan().is_some() || others.iter().any(|member| member.parent.is_none() || builds(member.seat.access)) { return None; }
    let mut names: Vec<String> = Vec::new();
    for name in others.iter().map(|member| s.bots.name(&member.seat.bot).to_owned()) {
        if !names.contains(&name) { names.push(name); }
    }
    let subjects: Vec<String> = others.iter().map(|member| {
        let job = member.seat.job.lines().next().unwrap_or_default().trim_end_matches('.');
        job.strip_prefix("Look up ").or_else(|| job.strip_prefix("Find ")).unwrap_or(job).to_owned()
    }).collect();
    let verb = if names.len() == 1 { "looks" } else { "look" };
    Some(format!("{} {verb} up {}", thread::listed(&names), thread::listed(&subjects)))
}

fn matters(s: &State, chat: &Chat, others: &[&Member]) -> String {
    let crew = &chat.crew;
    if let Some(words) = looked_up(s, chat, others) { return words; }
    let waits = crew.open_questions().find_map(|message| {
        let (Party::Bot(from), Party::Bot(to)) = (&message.from, &message.to) else { return None };
        others.iter().any(|member| member.seat.name == *from).then(|| Some((crew.member(from)?, crew.member(to)?)))?
    });
    if let Some((from, to)) = waits {
        return format!("{} waits for {}", thread::who(s, from), thread::who(s, to));
    }
    match others.iter().filter_map(|member| Some((last_did(member)?, *member))).max_by_key(|((at, _), _)| *at) {
        Some(((_, words), member)) => format!("{}: {words}", thread::who(s, member)),
        None => format!("{} is working", thread::who(s, others[0])),
    }
}

fn crew_line(s: &State, chat: &Chat, member: &Member) -> Option<El> {
    let c = &s.theme.c;
    let helpers = member.parent.is_some();
    let others: Vec<&Member> = if helpers {
        chat.crew.below(&member.seat.name)
    } else {
        chat.crew.members().filter(|other| other.seat.name != member.seat.name).collect()
    }.into_iter().filter(|other| busy(&other.phase)).collect();
    if others.is_empty() || s.bots.side == Some(Side::Crew) { return None; }
    let bots: Vec<&str> = others.iter().take(MOST_FACES).map(|other| other.seat.bot.as_str()).collect();
    let words = matters(s, chat, &others);
    let working = others.iter().filter(|other| other.phase == Phase::Working).count();
    let count = if working == 0 { "Waiting".to_owned() } else { format!("{working} working") };
    Some(row().key("bots-crew-line").h(space::PRIMARY_H).gap(step::S2).px(step::S2H).items_center().min_w(0.0).radius(radius::CONTROL)
        .cursor(Cursor::Pointer).hover(c.hover).press(c.pressed).focusable(true).role("button").label(format!("{words}, {count}. Show the crew"))
        .child(thread::faces_of(s, &bots, SMALL_FACE))
        .child(Cut::Tail.text(words).font(ty::LABEL).color(c.ink).max_lines(1).grow(1.0).min_w(0.0))
        .child(text(count).font(ty::LABEL).color(c.ink_muted))
        .on_press(|s: &mut State| act::side(s, Side::Crew)))
}

fn elsewhere(s: &State) -> El {
    row().key("bots-elsewhere").h(space::PRIMARY_H).px(step::S2H).items_center().min_w(0.0).role("status")
        .child(Cut::Tail.text("Another Kelvin window runs your bots.").font(ty::LABEL).color(s.theme.c.ink_muted).max_lines(1).grow(1.0).min_w(0.0))
}

pub(super) fn view(s: &State) -> Option<(El, bool)> {
    let chat = s.bots.chat()?;
    if let Some(message) = asked(s) {
        return Some((question(s, chat, message), true));
    }
    if chat.held {
        return Some((held(s, chat), true));
    }
    let Here::Chat { .. } = s.bots.here else { return None };
    if let Some(card) = super::super::window::offer(s, chat) {
        return Some((card, true));
    }
    if let Some(card) = super::super::accept::card(s, chat) {
        return Some((card, true));
    }
    if s.bots.elsewhere {
        return Some((elsewhere(s), false));
    }
    let member = s.bots.member()?;
    if member.parent.is_none() && plan::awaited(chat) {
        return Some((ready(s, member), true));
    }
    crew_line(s, chat, member).map(|line| (line, false))
}
