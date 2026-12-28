use kelvin_ax::access::Job;
use kelvin_ax::bots::{Bot, STOCK};
use rune::{auto_grow, Color, Cursor, El, Icon, TextEdit, col, edit_access, el, icon, row, text, text_input};

use super::super::picker::{self, Picking};
use super::super::{State};
use super::pieces::{heading, words};
use super::{bind, change};
use crate::shell::chrome::{disabled_with, pressable};
use crate::theme::{radius, step, stroke, text as ty};

macro_rules! drawing {
    ($name:literal, $body:literal) => {
        Icon { name: concat!("kelvin-may-", $name), view: 32.0, body: concat!(r#"<g fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round">"#, $body, "</g>") }
    };
}

static CHOICES: [(Job, &str, Icon); 7] = [
    (Job::Read, "Nothing", drawing!("nothing", r#"<path d="M3 16C6.5 10 11 7.5 16 7.5S25.5 10 29 16C25.5 22 21 24.5 16 24.5S6.5 22 3 16Z"/><circle cx="16" cy="16" r="4"/>"#)),
    (Job::Schematic, "Schematic", drawing!("schematic", r#"<path d="M2 11H7L8.500 8L11.500 14L14.500 8L17.500 14L19 11H25V17M25 21V26H7V11M21 17H29M21 21H29"/><circle cx="7" cy="11" r="1.2"/>"#)),
    (Job::Layout, "Board", drawing!("board", r#"<rect x="3" y="6" width="26" height="20" rx="3"/><circle cx="8" cy="11" r="1.6"/><circle cx="24" cy="21" r="1.6"/><path d="M9.600 11H13L18 16V21H22.400M8 20H12M20 11H24"/>"#)),
    (Job::Design, "Both", drawing!("both", r#"<path d="M12 9V5H29V21H22M16 9.500H20L22 12H25"/><rect x="3" y="11" width="19" height="16" rx="3"/><circle cx="8" cy="16" r="1.4"/><circle cx="17" cy="22" r="1.4"/><path d="M9.400 16H11.500L14.500 19V22H15.600"/>"#)),
    (Job::Whole, "Everything", drawing!("everything", r#"<path d="M3 5.500A2 2 0 0 1 5 3.500H16M27 10V15M3 5.500V15"/><rect x="3" y="12" width="17" height="13" rx="2.500"/><circle cx="7.500" cy="16.500" r="1.2"/><path d="M8.500 17.500L13 21H16M16 3.500H24L27 6.500V10H16ZM23 19L28 16.500L30 17.500V26L23 29.500L20 28M23 19L30 22M23 19V29.500"/>"#)),
    (Job::Case, "Case", drawing!("case", r#"<path d="M4 12L16 6L28 12V22L16 28L4 22ZM4 12L16 18L28 12M16 18V28"/>"#)),
    (Job::Firmware, "Firmware", drawing!("firmware", r#"<rect x="8" y="8" width="16" height="16" rx="2.500"/><path d="M12 4V8M16 4V8M20 4V8M12 24V28M16 24V28M20 24V28M4 12H8M4 16H8M4 20H8M24 12H28M24 16H28M24 20H28M13 16L15 18L19 14"/>"#)),
];

fn effect(job: Option<Job>) -> &'static str {
    match job {
        Some(Job::Read) => "Reads the design. Every change waits for you.",
        Some(Job::Schematic) => "Draws the schematic. The board stays yours.",
        Some(Job::Layout) => "Places and routes. The schematic stays yours.",
        Some(Job::Whole) => "Changes the whole project, and may pass any part of it to its team.",
        Some(Job::Design) => "Changes the schematic and the board.",
        Some(Job::Case) => "Designs the case around the board.",
        Some(Job::Firmware) => "Writes code for the board.",
        Some(Job::Brief) => "Writes the project brief.",
        Some(Job::Parts) => "Writes the parts list.",
        None => "Choose what it may change.",
    }
}

pub(super) fn instructions(s: &State, bot: &Bot) -> El {
    let c = &s.theme.c;
    let own = &s.bots.page;
    let value = if own.bound == bot.id { own.instructions.clone() } else { TextEdit::new(&bot.instructions) };
    let input = text_input(&value, ty::MESSAGE).key("bot-instructions").label("Instructions").color(c.ink)
        .placeholder("What does this bot take care of?", c.ink_muted).caret(c.ink, c.accent_wash)
        .on_edit(edit_access(|s: &mut State| {
            bind(s);
            &mut s.bots.page.instructions
        }))
        .on_input_change(|s: &mut State, _| {
            let instructions = s.bots.page.instructions.text.clone();
            change(s, |bot| bot.instructions = instructions);
        });
    col().min_w(0.0).ml(-step::S2H).mr(-step::S2H).padding(step::S2H).radius(radius::CONTROL)
        .border(1.0, if value.focused { c.edge } else { Color::TRANSPARENT })
        .hover(c.hover).press(c.pressed)
        .child(auto_grow(input, 2, 14))
}

fn allowed(bot: &Bot, job: Job) -> bool {
    STOCK.iter().find(|stock| stock.0 == bot.id).is_none_or(|stock| stock.3.narrow(job) == job)
}

const TILE: f32 = 84.0;

pub(super) fn access(s: &State, bot: &Bot) -> El {
    let c = &s.theme.c;
    let tiles = CHOICES.iter().map(|(job, name, drawing)| {
        let job = *job;
        let chosen = bot.grant == Some(job);
        let tile = pressable(col().key(format!("page-may-{}", job.name())), c)
            .size(TILE, 72.0).center().gap(step::S1H).radius(radius::CONTROL).fill(Color::TRANSPARENT)
            .border(if chosen { stroke::RING } else { 0.5 }, if chosen { c.ink } else { c.edge })
            .focusable(true).focus_ring(stroke::RING, 2.0, c.focus_ring).role("radio").label(format!("May change {name}")).checked(chosen)
            .child(icon(drawing, 32.0).color(if chosen { c.ink } else { c.ink_muted }).a11y_hidden())
            .child(text(*name).font(ty::LABEL).color(if chosen { c.ink } else { c.ink_muted }))
            .children(chosen.then(|| el().absolute(TILE - 20.0, 6.0).a11y_hidden().child(icon(&rune_kit::glyphs::CHECK_SMALL, 14.0).color(c.ink))));
        if allowed(bot, job) {
            let stock = STOCK.iter().any(|stock| stock.0 == bot.id);
            tile.cursor(Cursor::Pointer).on_press(move |s: &mut State| change(s, |bot| {
                if !stock {
                    bot.requested = job;
                }
                bot.grant = Some(job);
            }))
        } else {
            disabled_with(tile, Some("This bot does not ask for that"))
        }
    });
    col().gap(step::S3)
        .child(heading(s, "May change"))
        .child(row().flex_wrap().gap(step::S2).focus_group().children(tiles))
        .child(words(s, effect(bot.grant)))
}

pub(super) fn thinks(s: &State, bot: &Bot, width: f32) -> El {
    let c = &s.theme.c;
    let group = |label: &'static str, key: &'static str, picking: Picking| {
        row().items_center().gap(step::S2)
            .child(text(label).font(ty::BODY_MEDIUM).color(c.ink))
            .child(el().key(key).child(picker::button(s, picking)))
    };
    row().flex_wrap().max_w(width).gap(step::S6).items_center()
        .child(group("Thinks with", "page-model", Picking::Page))
        .children((!bot.team.is_empty() || !bot.helpers.is_empty()).then(|| group("Helpers think with", "page-helpers", Picking::Helpers)))
}
