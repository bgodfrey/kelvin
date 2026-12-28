use kelvin_ax::bots::Standing;
use kelvin_ax::crew::Member;
use rune::{Color, Cursor, El, col, row, text};

use super::super::super::chrome::{Cut, pressable};
use super::super::{Here, State, act, faces};
use super::entries::{Block, trace_block};
use super::listed;
use crate::theme::{radius, space, step, stroke, text as ty};

const FACE: f32 = 20.0;

fn action(s: &State, key: String, words: &'static str, label: String) -> El {
    let c = &s.theme.c;
    pressable(row().key(key), c).h(space::ICON_BUTTON).px(step::S2).items_center().radius(radius::BUTTON)
        .fill(Color::TRANSPARENT).cursor(Cursor::Pointer).focusable(true).focus_ring(stroke::RING, 0.0, c.focus_ring).role("button").label(label)
        .child(text(words).font(ty::LABEL_STRONG).color(c.ink))
}

fn line_of(s: &State, key: String, bots: &[&str], words: String, after: Option<String>, actions: Vec<El>) -> Block {
    let c = &s.theme.c;
    trace_block(row().key(key).flex_wrap().gap(step::S2).items_center().min_h(space::ICON_BUTTON).min_w(0.0)
        .child(row().gap(step::S1).items_center().a11y_hidden().children(bots.iter().map(|bot| faces::face(s, bot, FACE))))
        .child(Cut::Tail.text(words).font(ty::LABEL).color(c.ink).max_lines(1).shrink().min_w(0.0))
        .children(after.map(|after| col().min_w(0.0).shrink().child(text(after).font(ty::LABEL).color(c.ink_muted).wrap())))
        .child(row().gap(step::HALF).children(actions)))
}

pub(super) fn line(s: &State, first: usize, ids: &[&str]) -> Block {
    let made = s.bots.chat().map_or(&[][..], |chat| chat.crew.made());
    let names: Vec<String> = ids.iter().map(|id| s.bots.name(id).to_owned()).collect();
    let here: Vec<String> = ids.iter().filter(|id| s.bots.bot(id).is_some()).map(|id| (*id).to_owned()).collect();
    let mut words = format!("Made {}", listed(&names));
    if let [only] = ids
        && let Some(project) = made.iter().find(|bot| bot.id == *only).and_then(|bot| bot.project.as_deref()).and_then(|path| path.file_stem())
    {
        words = format!("{words} for {}", project.to_string_lossy());
    }
    let mut actions = Vec::new();
    match here.first().cloned() {
        None => words.push_str(", removed"),
        Some(open) => {
            if let [_] = ids {
                actions.push(action(s, format!("bots-made-open-{first}"), "Open", format!("Open {}", s.bots.name(&open)))
                .on_press(move |s: &mut State| act::go(s, Here::Page(open.clone()))));
            }
            actions.push(action(s, format!("bots-made-undo-{first}"), "Undo", format!("Undo: remove {}", listed(&names)))
                .on_press(move |s: &mut State| here.iter().for_each(|id| act::drop_bot(s, id))));
        }
    }
    line_of(s, format!("bots-made-{first}"), ids, words, None, actions)
}

pub(super) fn lesson(s: &State, member: &Member, index: usize) -> Option<Block> {
    let chat = s.bots.chat()?;
    let lesson = chat.crew.lessons().get(index)?;
    let key = format!("{}:{index}", chat.id);
    let bot = lesson.bot.clone();
    let standing = s.bots.store.versions.get(&bot).and_then(|versions| versions.iter().find(|version| version.key == key)).map_or(Standing::Used, |version| version.standing);
    let mut words = match standing {
        Standing::Used => "Changed its instructions",
        Standing::Undone => "Changed its instructions, undone",
        Standing::Unused => "Suggested new instructions",
    }.to_owned();
    if bot != member.seat.bot {
        words = format!("{}: {words}", s.bots.name(&bot));
    }
    let mut actions = Vec::new();
    let known = s.bots.bot(&bot);
    if known.is_some() {
        let page = bot.clone();
        actions.push(action(s, format!("bots-taught-show-{index}"), "Show", format!("Show {}", s.bots.name(&bot)))
            .on_press(move |s: &mut State| act::go(s, Here::Page(page.clone()))));
    }
    if standing == Standing::Used && known.is_some_and(|known| known.instructions == lesson.instructions) {
        let (bot, key) = (bot.clone(), key.clone());
        actions.push(action(s, format!("bots-taught-undo-{index}"), "Undo", "Undo this change".into())
            .on_press(move |s: &mut State| act::take_back(s, &bot, &key)));
    }
    if standing == Standing::Unused && known.is_some() {
        let (bot, instructions) = (bot.clone(), lesson.instructions.clone());
        actions.push(action(s, format!("bots-taught-use-{index}"), "Use", "Use these instructions".into())
            .on_press(move |s: &mut State| act::use_version(s, &bot, &key, instructions.clone())));
    }
    Some(line_of(s, format!("bots-taught-{index}"), &[bot.as_str()], words, Some(lesson.because.clone()), actions))
}
