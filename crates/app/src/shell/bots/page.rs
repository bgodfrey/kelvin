mod home;
mod job;
mod maker;
mod past;
mod pieces;
mod team;
mod versions;
mod who;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use kelvin_ax::bots::Bot;
use rune::{Align, El, Side, TextEdit, col, row, text};

use super::picker::{self, Picking};
use super::{Here, State};
use crate::shell::chrome::scrolled;
use crate::theme::{step, text as ty};

pub(super) use home::open_project;
pub(super) use pieces::Open;

const WIDTH: f32 = 640.0 + 2.0 * step::S6;
const TOP: f32 = 40.0;
const BETWEEN: f32 = 2.0 * step::S4;

type Stamped = Option<((u64, u64), Option<Rc<Vec<[f32; 2]>>>)>;

#[derive(Default)]
pub struct Own {
    pub bound: String,
    pub name: TextEdit,
    pub instructions: TextEdit,
    pub words: TextEdit,
    pub memory: BTreeMap<String, String>,
    pub open: Option<Open>,
    pub earlier: bool,
    pub version: Option<usize>,
    pub sheet: bool,
    pub problem: Option<String>,
    pub board: RefCell<Stamped>,
}

pub(super) fn current(s: &State) -> Option<&Bot> {
    let Here::Page(id) = &s.bots.here else { return None };
    s.bots.bot(id)
}

pub(super) fn change(s: &mut State, change: impl FnOnce(&mut Bot)) {
    let Here::Page(id) = &s.bots.here else { return };
    if let Some(bot) = s.bots.bots.get_mut(id) {
        change(bot);
    }
}

fn bind(s: &mut State) {
    let Some(bot) = current(s) else { return };
    if s.bots.page.bound == bot.id { return; }
    let (id, name, instructions) = (bot.id.clone(), TextEdit::new(&bot.name), TextEdit::new(&bot.instructions));
    s.bots.page.bound = id;
    s.bots.page.name = name;
    s.bots.page.instructions = instructions;
    s.bots.page.open = None;
    s.bots.page.earlier = false;
    s.bots.page.version = None;
    s.bots.page.problem = None;
}

fn own_popover(s: &State, bot: &Bot) -> Option<El> {
    Some(match s.bots.page.open? {
        Open::Face => who::chooser(s, bot),
        Open::Mate => team::adding(s, bot),
        Open::Project => home::project_menu(s, bot),
        Open::Starts => home::starts_menu(s, bot),
    })
}

fn model_popover(s: &State) -> Option<El> {
    let anchor = match s.bots.picking.as_ref()? {
        Picking::Page => "page-model".to_owned(),
        Picking::Helpers => "page-helpers".to_owned(),
        Picking::Mate(id) => format!("page-mate-{id}"),
        Picking::Chat => return None,
    };
    let menu = picker::menu(s, 340.0, 420.0)?;
    Some(menu.anchored_fit(anchor, Side::Bottom, Align::Start, step::S1).modal(true, |s: &mut State| s.bots.picking = None))
}

pub(super) fn view(s: &State, width: f32) -> El {
    if s.bots.page.sheet {
        return pieces::sheet(s, width);
    }
    let Some(bot) = current(s) else {
        return maker::view(s, width);
    };
    let inner = width.min(WIDTH) - 2.0 * step::S6;
    let body = col().w(inner + 2.0 * step::S6).min_w(0.0).px(step::S6).pt(TOP).pb(TOP).gap(BETWEEN)
        .children(s.bots.problem.as_ref().map(|words| text(words).key("bot-problem").font(ty::LABEL).color(s.theme.c.error).wrap().role("alert")))
        .child(who::view(s, bot))
        .child(col().min_w(0.0).gap(step::S2).child(job::instructions(s, bot)).children(versions::view(s, bot)))
        .child(job::access(s, bot))
        .child(who::when(s, bot))
        .child(job::thinks(s, bot, inner))
        .child(team::view(s, bot))
        .child(home::view(s, bot))
        .child(past::memory(s, bot))
        .child(past::chats(s, bot))
        .child(who::end(s, bot));
    col().key("bot-page").grow(1.0).min_h(0.0).h(0.0)
        .child(scrolled(col().key(format!("bot-page-scroll-{}", bot.id)).grow(1.0).min_h(0.0))
            .child(row().justify_center().shrink().child(body)))
        .children(own_popover(s, bot))
        .children(model_popover(s))
}
