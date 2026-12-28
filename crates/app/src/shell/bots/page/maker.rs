use kelvin_ax::access::Job;
use kelvin_ax::bots::{Bot, Face, Schedule};
use kelvin_engine::kiid::Kiid;
use rune::{Align, auto_grow, Color, El, Shadow, TextEdit, Tx, col, edit_access, el, row, text, text_input};

use super::super::{Here, State, act, faces};
use super::home::open_project;
use super::pieces::quiet;
use crate::shell::chrome::{Weight, button_if};
use crate::theme::{radius, space, step, text as ty};

const INPUT: &str = "bot-words";
const ONE_LINE: f32 = 520.0;

const TOPICS: [(&[&str], &str, u8, u8, u8); 9] = [
    (&["stock", "shortage", "price", "buy", "order"], "Stock", 2, 3, 2),
    (&["part", "replacement", "footprint", "bom"], "Parts", 2, 3, 2),
    (&["route", "routing", "place", "layout"], "Routing", 3, 1, 3),
    (&["case", "enclosure", "lid", "print"], "Case", 5, 8, 5),
    (&["firmware", "code", "flash", "blink"], "Firmware", 6, 9, 6),
    (&["test", "review", "verify"], "Testing", 4, 11, 1),
    (&["power", "battery", "supply", "charge", "usb"], "Power", 7, 7, 0),
    (&["schematic", "circuit", "draw", "wire"], "Circuit", 1, 0, 1),
    (&["sensor", "temperature", "measure"], "Sensor", 1, 10, 4),
];

fn said(sentence: &str) -> Vec<String> {
    sentence.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).map(str::to_owned).collect()
}

fn mentions(words: &[String], stem: &str) -> bool {
    words.iter().any(|word| word.strip_prefix(stem).is_some_and(|rest| matches!(rest, "" | "s" | "es" | "d" | "ed" | "ing" | "er")))
}

fn topic(words: &[String]) -> Option<&'static (&'static [&'static str], &'static str, u8, u8, u8)> {
    words.iter().find_map(|word| TOPICS.iter().find(|topic| topic.0.iter().any(|stem| mentions(std::slice::from_ref(word), stem))))
}

fn name(sentence: &str) -> String {
    const SKIPPED: [&str; 24] = ["a", "an", "the", "my", "this", "that", "these", "those", "every", "each", "and", "or", "of", "for", "to", "in", "on", "with", "keep", "look", "after", "please", "check", "make"];
    let words = said(sentence);
    if let Some(topic) = topic(&words) {
        return topic.1.to_owned();
    }
    let word = words.iter().find(|word| !SKIPPED.contains(&word.as_str())).map_or("New bot", String::as_str);
    let mut letters = word.chars().take(24);
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

fn job(words: &[String]) -> Job {
    let asks = |stems: &[&str]| stems.iter().any(|stem| mentions(words, stem));
    let schematic = asks(&["draw", "schematic"]);
    let layout = asks(&["route", "routing", "place"]);
    match (schematic, layout) {
        (true, true) => Job::Design,
        (true, false) => Job::Schematic,
        (false, true) => Job::Layout,
        _ if asks(&["case", "enclosure"]) => Job::Case,
        _ if asks(&["firmware"]) => Job::Firmware,
        _ => Job::Read,
    }
}

fn schedule(sentence: &str) -> Schedule {
    let words = said(sentence).join(" ");
    if words.contains("after each commit") || words.contains("after every commit") {
        Schedule::AfterCommit
    } else if words.contains("every week") || words.contains("weekly") {
        Schedule::Weekly
    } else {
        Schedule::Manual
    }
}

fn face_for(sentence: &str) -> Face {
    let words = said(sentence);
    topic(&words).map_or_else(|| {
        let sum = words.first().map_or(0, |word| word.bytes().map(usize::from).sum::<usize>());
        Face { outline: 7, mark: (sum % faces::MARKS) as u8, color: (sum % faces::COLORS) as u8 }
    }, |topic| Face { outline: topic.2, mark: topic.3, color: topic.4 })
}

fn make(s: &mut State, tx: &mut Tx) {
    let sentence = s.bots.page.words.text.trim().to_owned();
    if sentence.is_empty() { return; }
    let words = said(&sentence);
    let requested = job(&words);
    let here = words.join(" ");
    let home = (here.contains("this board") || here.contains("this project")).then(|| open_project(s)).flatten();
    let model = s.bots.model.clone();
    let bot = Bot {
        id: format!("custom-{}", Kiid::random()),
        name: name(&sentence),
        instructions: sentence.clone(),
        requested,
        grant: Some(requested),
        account: (!model.account.is_empty()).then_some(model.account),
        model: model.model,
        effort: model.effort,
        schedule: schedule(&sentence),
        project: home,
        team: Vec::new(),
        helpers: Vec::new(),
        face: Some(face_for(&sentence)),
        crew_trigger: String::new(), full: false,
        makes: false,
        made_by: None,
    };
    open(s, tx, bot);
}

fn open(s: &mut State, tx: &mut Tx, bot: Bot) {
    let id = bot.id.clone();
    let mut name = TextEdit::new(&bot.name);
    name.set_selection(0, bot.name.len());
    let instructions = TextEdit::new(&bot.instructions);
    s.bots.order.push(id.clone());
    s.bots.bots.insert(id.clone(), bot);
    act::go(s, Here::Page(id.clone()));
    s.bots.page.words = TextEdit::default();
    s.bots.page.bound = id;
    s.bots.page.name = name;
    s.bots.page.instructions = instructions;
    tx.focus_when_shown("bot-name", true);
}

fn taking_shape(s: &State, sentence: &str) -> El {
    const SIZE: f32 = 72.0;
    if sentence.trim().is_empty() {
        return faces::outline_only(7, SIZE, s.theme.c.edge);
    }
    if topic(&said(sentence)).is_none() {
        return faces::outline_only(7, SIZE, s.theme.c.ink_muted);
    }
    faces::made(face_for(sentence), SIZE)
}

pub(super) fn view(s: &State, width: f32) -> El {
    let c = &s.theme.c;
    let value = &s.bots.page.words;
    let ready = !value.text.trim().is_empty();
    let input = text_input(value, ty::MESSAGE).key(INPUT).label("What should this bot take care of?").color(c.ink)
        .placeholder("Check stock for 25 boards every week and suggest replacements", c.ink_muted).caret(c.ink, c.accent_wash)
        .autofocus()
        .on_edit(edit_access(|s: &mut State| &mut s.bots.page.words))
        .on_submit(make);
    let composer = col().w_full().padding(step::S4).gap(step::S3).radius(radius::PLATE).fill(c.raised).border(1.0, c.edge)
        .box_shadow(Shadow { y: 2.0, blur: 6.0, color: c.shadow, ..Shadow::default() })
        .child(auto_grow(input, 2, 8))
        .child(row().justify_end().child(button_if(&s.theme.kit, "bot-make", "Make the bot", Weight::Primary, ready)
            .h(space::PRIMARY_H).on_press_tx(make)));
    let starters = Bot::stock().filter(|bot| ["layout", "parts", "reviewer", "case"].contains(&bot.id.as_str())).map(|bot| {
        let id = bot.id.clone();
        let name = s.bots.name(&id).to_owned();
        quiet(s, format!("bot-start-{id}"), format!("Start from {name}")).h(space::CONTROL).gap(step::S2)
            .child(faces::face(s, &id, 22.0))
            .child(text(name).font(ty::BODY_MEDIUM).color(c.ink))
            .on_press_tx(move |s: &mut State, tx| {
                let Some(from) = s.bots.bot(&id) else { return };
                let copy = Bot { id: format!("custom-{}", Kiid::random()), name: format!("{} 2", from.name), face: faces::copied(s, &id), made_by: None, ..from.clone() };
                open(s, tx, copy);
            })
    });
    let inner = width.min(640.0 + 2.0 * step::S6) - 2.0 * step::S6;
    col().key("bot-new").grow(1.0).min_h(0.0).items_center().justify_center().px(step::S6).pb(space::DIALOG_HEADER_H * 2.0)
        .child(col().w(inner).items_center().gap(step::S5)
            .child(taking_shape(s, &value.text))
            .child(text("What should this bot take care of?").font(ty::ONBOARD).color(c.ink).wrap().align(Align::Center))
            .child(composer)
            .child(if inner < ONE_LINE { col() } else { row() }.justify_center().items_center().gap(step::S2)
                .child(el().px(step::S1).child(text("or start from").font(ty::LABEL).color(c.ink_muted)))
                .child(row().flex_wrap().justify_center().gap(step::S1).children(starters)))
            .fill(Color::TRANSPARENT))
}
