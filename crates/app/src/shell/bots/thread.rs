mod entries;
pub(super) mod reply;
mod made;
pub(super) mod order;
mod pins;
mod run;
pub(super) mod finished;
pub(super) mod plan;

pub(super) use entries::items;

use std::collections::BTreeSet;

use kelvin_ax::crew::{Entry, Member, Party};
use rune::{El, ScrollSpec, Shadow, col, row, text};
use rune_kit::MarkdownStyle;

use super::super::chrome::{icon_button, lifted};
use super::super::icons;
use super::{Here, State, composer, faces};
use crate::theme::{radius, space, step, text as ty};

const EDGE_FADE: f32 = 24.0;
const EMPTY_WIDTH: f32 = 680.0;
const TEAM_FACE: f32 = 20.0;

#[derive(Default)]
pub struct Own {
    pub(super) editing: Option<u64>,
    pub(super) correction: rune::TextEdit,
    pub(super) open: BTreeSet<(String, usize)>,
    pub(super) scrolled_up: bool,
    pub(super) mentions: composer::Mentions,
    pub(super) access: composer::Access,
    pub(super) plan: plan::Own,
    pub(super) finished: finished::Own,
    pub(super) reply: reply::Own,
    pub(super) order: order::Own,
}

pub(super) fn who(s: &State, member: &Member) -> String {
    let name = s.bots.name(&member.seat.bot).to_owned();
    match member.seat.name.rsplit_once('-').and_then(|(_, number)| number.parse::<u32>().ok()) {
        Some(number) => format!("{name} {number}"),
        None => name,
    }
}

pub(super) fn faces_of(s: &State, bots: &[&str], size: f32) -> El {
    row().items_center().gap(step::S1).a11y_hidden().children(bots.iter().map(|bot| faces::face(s, bot, size)))
}

pub(super) fn listed(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

fn shown_bot(s: &State) -> &str {
    match &s.bots.here {
        Here::New { bot, .. } => bot,
        _ => s.bots.member().map_or("projects", |member| member.seat.bot.as_str()),
    }
}

fn question_for(s: &State, bot: &str) -> String {
    match bot {
        "projects" => "What would you like to build?".into(),
        "schematic" => "What should the circuit do?".into(),
        "parts" => "Which part do you need?".into(),
        "layout" => "What needs to fit on the board?".into(),
        "reviewer" => "What would you like me to check?".into(),
        "case" => "Where will the board live?".into(),
        "firmware" => "What should happen at power-up?".into(),
        _ => format!("What should {} do?", s.bots.name(bot)),
    }
}

fn team(s: &State, bot: &str) -> Option<El> {
    let team = &s.bots.bot(bot)?.team;
    if team.is_empty() { return None; }
    let ids: Vec<&str> = team.iter().map(|mate| mate.bot.as_str()).collect();
    let names: Vec<String> = ids.iter().map(|id| s.bots.name(id).to_owned()).collect();
    let words = format!("Works with {}", listed(&names));
    Some(row().key("bots-team").gap(step::S2).items_center().justify_center().min_w(0.0)
        .child(faces_of(s, &ids, TEAM_FACE))
        .child(text(words).font(ty::LABEL).color(s.theme.c.ink_muted).wrap().shrink().min_w(0.0)))
}

fn empty(s: &State, width: f32, height: f32) -> El {
    let bot = shown_bot(s);
    let inner = (width - 2.0 * step::S6).min(EMPTY_WIDTH);
    col().key("bots-thread").grow(1.0).min_h(0.0).items_center().justify_center().px(step::S6).pb((height * 0.12).round()).gap(step::S6)
        .child(col().items_center().gap(step::S4).w(inner)
            .child(faces::face(s, bot, 56.0))
            .child(text(question_for(s, bot)).font(ty::ONBOARD).color(s.theme.c.ink).wrap().align(rune::Align::Center).w(inner).role("heading")))
        .child(composer::view(s, inner))
        .children(order::offer(s, inner))
        .children(team(s, bot))
}

fn style(s: &State) -> MarkdownStyle {
    let c = &s.theme.c;
    MarkdownStyle::from_kit(&s.theme.kit).text(c.ink).muted(c.ink_muted).body_font(ty::MESSAGE)
        .heading_font(1, ty::BODY_STRONG).heading_font(2, ty::BODY_STRONG).heading_font(3, ty::BODY_STRONG).heading_font(4, ty::BODY_STRONG)
        .strong_weight(600.0).list(step::S5, step::S1)
        .code_block(c.well, c.rule).code_block_font(ty::MONO).code_block_padding(step::S3, step::S2H).code_margin(step::S2, step::S3)
        .table_font(ty::LABEL).table_outline(None).table_rules(c.rule).table_header_rule(c.edge).table_header_fill(c.panel).table_header_text(c.ink_muted).table_header_weight(500.0)
        .table_cell_padding(step::S2, step::S1H).table_min_column(64.0).table_flush_left(true).table_full_width(true)
}

fn downloads(s: &State, member: &Member) -> Option<El> {
    let dir = member.seat.project.as_deref()?.parent()?;
    let crew = &s.bots.chat()?.crew;
    let reply = member.entries.iter().rev().find_map(|(_, entry)| match entry {
        Entry::Ended { text, .. } => Some(text.as_str()),
        Entry::Message(number) => crew.message(*number).map(|message| match message.from {
            Party::Bot(_) => message.text.as_str(),
            _ => "",
        }),
        _ => None,
    })?;
    super::super::checks::datasheets::chat_downloads(s, dir, reply, |s, error| s.bots.problem = Some(error))
}

pub(super) fn view(s: &State, width: f32, height: f32) -> El {
    let (Here::Chat { chat, member: name }, Some(member)) = (&s.bots.here, s.bots.member()) else { return empty(s, width, height) };
    if member.entries.is_empty() && member.seat.job.is_empty() {
        return empty(s, width, height);
    }
    let c = &s.theme.c;
    let key = format!("bots-list-{chat}-{name}");
    let column = width - 2.0 * step::S6;
    let list = col().key(key.clone()).grow(1.0).min_h(0.0).min_w(0.0)
        .scroll(ScrollSpec { stick_bottom: true }).scroll_margin(2.0 * step::S6).scroll_edge_fade(EDGE_FADE).focusable(true).role("region").label("Conversation")
        .on_at_bottom(|s: &mut State, at| s.bots.thread.scrolled_up = !at)
        .child(col().px(step::S6).py(step::S6).min_w(0.0)
            .children(entries::view(s, member, column, &style(s)))
            .children(downloads(s, member).map(|offer| offer.mt(step::S3))));
    let latest = s.bots.thread.scrolled_up.then(|| {
        let button = icon_button(c, "bots-latest".into(), &icons::MOVE_DOWN, space::ICON_BUTTON, false)
            .radius(radius::FULL).fill(c.raised).border(0.5, c.edge)
            .box_shadow(Shadow { y: 3.0, blur: 8.0, color: c.shadow, ..Shadow::default() })
            .role("button").label("Go to the latest message").help("Go to the latest message")
            .on_press_tx(move |_: &mut State, tx| tx.scroll_to_bottom_instant(key.clone()));
        row().pin(Some(0.0), None, Some(0.0), Some(step::S2)).justify_center().child(lifted(button, c))
    });
    col().key("bots-thread").grow(1.0).min_h(0.0).min_w(0.0)
        .child(col().grow(1.0).min_h(0.0).min_w(0.0).child(list).children(latest))
        .child(col().px(step::S6).pb(step::S4).items_center().child(composer::view(s, column)))
        .children(finished::files_menu(s, member))
}
