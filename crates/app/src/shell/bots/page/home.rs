use std::path::PathBuf;

use kelvin_ax::bots::{Bot, Schedule};
use rune::{El, col, icon, row, text};

use super::super::State;
use super::pieces::{Open, item, menu, quiet, toggle, words};
use super::change;
use crate::shell::chrome::Cut;
use crate::theme::{step, text as ty};

const STARTS: [(Schedule, &str); 3] = [(Schedule::Manual, "when I ask"), (Schedule::Weekly, "every week"), (Schedule::AfterCommit, "after each commit")];

pub(in super::super) fn open_project(s: &State) -> Option<PathBuf> {
    s.agent_bar.project.clone().or_else(|| {
        let board = &s.engine.as_ref()?.design().board.as_ref()?.0;
        Some(board.with_extension("kicad_pro"))
    })
}

fn stem(path: &std::path::Path) -> String {
    path.file_stem().map_or_else(|| "this project".into(), |stem| stem.to_string_lossy().into_owned())
}

fn projects(s: &State) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = open_project(s).into_iter()
        .chain(s.bots.bots.values().filter_map(|bot| bot.project.clone()))
        .chain(s.bots.chats.iter().filter_map(|chat| chat.project.clone()))
        .collect();
    found.sort();
    found.dedup();
    found
}

fn sentence(s: &State, lead: &'static str, key: &'static str, value: String, open: Open) -> El {
    let c = &s.theme.c;
    row().items_center().gap(step::S1).min_w(0.0)
        .child(text(lead).font(ty::BODY_MEDIUM).color(c.ink))
        .child(quiet(s, key, format!("{lead} {value}")).expanded(s.bots.page.open == Some(open))
            .child(Cut::Tail.text(value).font(ty::BODY).color(c.ink).max_lines(1).min_w(0.0))
            .child(icon(&rune_kit::glyphs::CHEVRON_DOWN, 12.0).color(c.ink_muted).a11y_hidden())
            .on_press(move |s: &mut State| toggle(s, open)))
}

pub(super) fn project_menu(s: &State, bot: &Bot) -> El {
    let choices = std::iter::once(None).chain(projects(s).into_iter().map(Some));
    menu(s, "page-project-menu", "page-project", 260.0, choices.enumerate().map(|(n, path)| {
        let title = path.as_deref().map_or_else(|| "any project".into(), stem);
        let selected = bot.project == path;
        item(s, format!("page-project-{n}"), None, &title, selected).on_press(move |s: &mut State| {
            s.bots.page.open = None;
            let path = path.clone();
            change(s, |bot| bot.project = path);
        })
    }))
}

pub(super) fn starts_menu(s: &State, bot: &Bot) -> El {
    menu(s, "page-starts-menu", "page-starts", 220.0, STARTS.iter().enumerate().map(|(n, &(schedule, title))| {
        item(s, format!("page-starts-{n}"), None, title, bot.schedule == schedule).on_press(move |s: &mut State| {
            s.bots.page.open = None;
            change(s, |bot| bot.schedule = schedule);
        })
    }))
}

pub(super) fn view(s: &State, bot: &Bot) -> El {
    let home = bot.project.as_deref().map_or_else(|| "any project".into(), stem);
    let starts = STARTS.iter().find(|choice| choice.0 == bot.schedule).map_or("", |choice| choice.1);
    col().gap(step::S2)
        .child(sentence(s, "Works on", "page-project", home, Open::Project))
        .child(sentence(s, "Starts", "page-starts", starts.to_owned(), Open::Starts))
        .children((bot.schedule != Schedule::Manual).then(|| words(s, "Only while Kelvin is open.")))
}
