use kelvin_ax::bots::Model;
use rune::{Cursor, El, Key, KeyEvent, TextEdit, Tx, col, edit_access, el, icon, row, spacer, text, text_input};
use rune_kit::glyphs;

use super::{Account, Here, Offered, Standing, State, act};
use crate::shell::agentbar::view::mark_icon;
use crate::shell::chrome::{Cut, pressable, scrolled, surface};
use crate::theme::{radius, size, space, step, stroke, text as ty};

const WIDTH: f32 = 340.0;
const ROW: f32 = 32.0;
const SEARCH: &str = "bots-model-search";
const SAME: &str = "Same as the bot";

#[derive(Default)]
pub struct Own {
    query: TextEdit,
    cursor: Option<usize>,
    back: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Picking {
    Chat,
    Helpers,
    Page,
    Mate(String),
}

#[derive(Clone)]
enum Item {
    Same,
    Model(String, String),
    SignIn(String),
    Helpers,
    Add,
}

enum Line<'a> {
    Head(&'a Account),
    Rule,
    Item(Item),
}

fn bot_id(s: &State) -> Option<&str> {
    match &s.bots.here {
        Here::New { bot, .. } | Here::Page(bot) => Some(bot),
        Here::Chat { .. } => s.bots.chat().map(|chat| chat.bot.as_str()),
        Here::Accounts | Here::History => None,
    }
}

fn chosen(s: &State, picking: &Picking) -> Vec<Model> {
    let bot = bot_id(s).and_then(|id| s.bots.bot(id));
    let one = match picking {
        Picking::Chat => Some(s.bots.member().map_or_else(|| s.bots.model.clone(), |member| member.seat.model.clone())),
        Picking::Helpers => return bot.map(|bot| bot.helpers.clone()).unwrap_or_default(),
        Picking::Page => bot.map(|bot| match &bot.account {
            Some(account) => Model { account: account.clone(), model: bot.model.clone(), effort: bot.effort.clone() },
            None => super::programs::default_model(&s.bots),
        }),
        Picking::Mate(mate) => bot.and_then(|bot| bot.team.iter().find(|known| known.bot == *mate)?.model.clone()),
    };
    one.into_iter().filter(|model| !model.model.is_empty() || !model.account.is_empty()).collect()
}

fn offered<'a>(s: &'a State, model: &Model) -> (Option<&'a Account>, Option<&'a Offered>) {
    let account = s.bots.account(&model.account);
    (account, account.and_then(|account| account.models.iter().find(|known| known.id == model.model)))
}

fn twins(s: &State, account: &Account) -> bool {
    account.like.is_some() && s.bots.accounts.iter().filter(|other| other.like == account.like).count() > 1
}

fn shown(effort: &str) -> String {
    if effort == "xhigh" { return "Extra high".to_owned(); }
    let mut letters = effort.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

pub(super) fn button(s: &State, picking: Picking) -> El {
    let c = &s.theme.c;
    let models = chosen(s, &picking);
    let first = models.first();
    let (account, known) = first.map_or((None, None), |model| offered(s, model));
    let name = match first {
        None => SAME.to_owned(),
        Some(model) => {
            let name = known.map_or(model.model.as_str(), |known| known.name.as_str());
            if models.len() > 1 { format!("{name} and {} more", models.len() - 1) } else { name.to_owned() }
        }
    };
    let effort = first.filter(|_| models.len() == 1).map(|model| shown(&model.effort)).filter(|effort| !effort.is_empty());
    let twin = account.filter(|account| twins(s, account)).map(|account| account.name.clone());
    let unready = account.is_some_and(|account| !account.allowed || !matches!(account.standing, Standing::Ready | Standing::Unchecked));
    let open = opened(s, &picking);
    let spoken = [Some("Model".to_owned()), Some(name.clone()), effort.clone(), twin.clone()].into_iter().flatten().collect::<Vec<_>>().join(", ");
    let face = pressable(row().key(format!("bots-model-{picking:?}")).h(space::ICON_BUTTON).min_w(0.0).shrink().items_center().px(step::S2).gap(step::S1H).radius(radius::BUTTON), c)
        .cursor(Cursor::Pointer).focusable(true).focus_ring(stroke::RING, 1.0, c.focus_ring)
        .role("button").label(spoken).expanded(open)
        .children(account.map(|account| mark_icon(c, account.like, 16.0)))
        .child(Cut::Tail.text(name).font(ty::LABEL).color(c.ink).max_lines(1).min_w(0.0).shrink())
        .children(effort.map(|effort| text(effort).font(ty::LABEL).color(c.ink_muted)))
        .children(twin.map(|twin| Cut::Tail.text(twin).font(ty::LABEL).color(c.ink_muted).max_lines(1).min_w(0.0).shrink()))
        .children(unready.then(|| el().size(size::DOT, size::DOT).radius(radius::FULL).fill(c.warning).a11y_hidden()))
        .child(icon(&glyphs::CHEVRON_DOWN, 12.0).color(c.ink_muted))
        .on_press_tx(move |s: &mut State, tx| {
            tx.instant();
            let open = opened(s, &picking);
            s.bots.picking = (!open).then(|| picking.clone());
            forget(s);
        });
    if open { face.fill(c.selected_wash) } else { face }
}

fn opened(s: &State, picking: &Picking) -> bool {
    let within = *picking == Picking::Chat && s.bots.picker.back && s.bots.picking == Some(Picking::Helpers);
    within || s.bots.picking.as_ref() == Some(picking)
}

fn forget(s: &mut State) {
    s.bots.picker.query = TextEdit::default();
    s.bots.picker.cursor = None;
    s.bots.picker.back = false;
}

fn lines<'a>(s: &'a State, picking: &Picking) -> Vec<Line<'a>> {
    let query = s.bots.picker.query.text.trim().to_lowercase();
    let mut lines = Vec::new();
    if query.is_empty() && matches!(picking, Picking::Helpers | Picking::Mate(_)) {
        lines.push(Line::Item(Item::Same));
    }
    for account in &s.bots.accounts {
        if s.bots.store.layout.access.disabled(&account.key) { continue; }
        let all = account.name.to_lowercase().contains(&query);
        let found: Vec<&Offered> = account.models.iter().filter(|model| all || model.name.to_lowercase().contains(&query)).collect();
        if found.is_empty() {
            continue;
        }
        lines.push(Line::Head(account));
        match account.standing {
            _ if !account.allowed => lines.push(Line::Item(Item::SignIn(account.key.clone()))),
            Standing::SignedOut | Standing::Missing => lines.push(Line::Item(Item::SignIn(account.key.clone()))),
            Standing::Ready | Standing::Limit | Standing::Unchecked => lines.extend(found.into_iter().map(|model| Line::Item(Item::Model(account.key.clone(), model.id.clone())))),
        }
    }
    if query.is_empty() {
        lines.push(Line::Rule);
        if *picking == Picking::Chat && bot_id(s).and_then(|id| s.bots.bot(id)).is_some_and(|bot| !bot.helpers.is_empty()) {
            lines.push(Line::Item(Item::Helpers));
        }
        lines.push(Line::Item(Item::Add));
    }
    lines
}

fn items(lines: &[Line]) -> Vec<Item> {
    lines.iter().filter_map(|line| if let Line::Item(item) = line { Some(item.clone()) } else { None }).collect()
}

fn cursor(s: &State, picking: &Picking, items: &[Item]) -> usize {
    let chosen = chosen(s, picking);
    let marked = |item: &Item| match item {
        Item::Model(account, id) => chosen.iter().any(|model| model.account == *account && model.model == *id),
        Item::Same => chosen.is_empty(),
        _ => false,
    };
    s.bots.picker.cursor.map_or_else(|| items.iter().position(marked).unwrap_or(0), |at| at.min(items.len().saturating_sub(1)))
}

fn write(s: &mut State, picking: &Picking, models: Vec<Model>) {
    let Some(id) = bot_id(s).map(str::to_owned) else { return };
    let one = models.first().cloned();
    if *picking == Picking::Chat {
        if let Some(model) = one { act::choose_model(s, model); }
        return;
    }
    let Some(bot) = s.bots.bots.get_mut(&id) else { return };
    match picking {
        Picking::Chat => {}
        Picking::Helpers => bot.helpers = models,
        Picking::Page => {
            if let Some(model) = one {
                bot.account = Some(model.account);
                bot.model = model.model;
                bot.effort = model.effort;
            }
        }
        Picking::Mate(mate) => {
            if let Some(known) = bot.team.iter_mut().find(|known| known.bot == *mate) {
                known.model = one;
            }
        }
    }
}

fn effort_for(s: &State, account: &str, id: &str, wanted: &str) -> String {
    let efforts = offered(s, &Model { account: account.into(), model: id.into(), effort: String::new() }).1.map(|model| model.efforts.as_slice()).unwrap_or_default();
    efforts.iter().find(|effort| *effort == wanted)
        .or_else(|| efforts.iter().find(|effort| *effort == "medium"))
        .or_else(|| efforts.first())
        .cloned().unwrap_or_default()
}

fn close(s: &mut State) {
    s.bots.picking = None;
    forget(s);
}

fn activate(s: &mut State, tx: &mut Tx, item: &Item) {
    let Some(picking) = s.bots.picking.clone() else { return };
    let mut models = chosen(s, &picking);
    match item {
        Item::Same => {
            write(s, &picking, Vec::new());
            if picking != Picking::Helpers { close(s); }
        }
        Item::Model(account, id) => {
            let at = models.iter().position(|model| model.account == *account && model.model == *id);
            let wanted = models.first().map(|model| model.effort.clone()).unwrap_or_default();
            let model = Model { account: account.clone(), model: id.clone(), effort: effort_for(s, account, id, &wanted) };
            match (&picking, at) {
                (Picking::Helpers, Some(at)) => { models.remove(at); write(s, &picking, models); }
                (Picking::Helpers, None) => { models.push(model); write(s, &picking, models); }
                (_, Some(_)) => close(s),
                (_, None) => write(s, &picking, vec![model]),
            }
        }
        Item::SignIn(_) | Item::Add => {
            close(s);
            act::go(s, Here::Accounts);
        }
        Item::Helpers => {
            forget(s);
            s.bots.picker.back = true;
            s.bots.picking = Some(Picking::Helpers);
            tx.focus(SEARCH, false);
        }
    }
}

fn set_effort(s: &mut State, account: &str, id: &str, effort: String) {
    let Some(picking) = s.bots.picking.clone() else { return };
    let mut models = chosen(s, &picking);
    if let Some(model) = models.iter_mut().find(|model| model.account == account && model.model == id) {
        model.effort = effort;
        write(s, &picking, models);
    }
}

fn step_effort(s: &mut State, account: &str, id: &str, by: i32) -> bool {
    let Some(picking) = s.bots.picking.clone() else { return false };
    let models = chosen(s, &picking);
    let Some(model) = models.iter().find(|model| model.account == account && model.model == id) else { return false };
    let Some(known) = offered(s, model).1 else { return false };
    let Some(at) = known.efforts.iter().position(|effort| *effort == model.effort) else { return false };
    let next = at.saturating_add_signed(by as isize).min(known.efforts.len() - 1);
    let effort = known.efforts[next].clone();
    set_effort(s, account, id, effort);
    true
}

fn key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if matches!(ev.key, Key::Left | Key::Right) && !s.bots.picker.query.text.is_empty() { return false; }
    let Some(picking) = s.bots.picking.clone() else { return false };
    let items = items(&lines(s, &picking));
    let at = cursor(s, &picking, &items);
    match ev.key {
        Key::Up | Key::Down if !items.is_empty() => {
            let offset = if ev.key == Key::Down { 1 } else { items.len() - 1 };
            let next = (at + offset) % items.len();
            s.bots.picker.cursor = Some(next);
            tx.scroll_into_view(format!("bots-pick-{next}"));
        }
        Key::Enter => {
            s.bots.picker.cursor = Some(at);
            if let Some(item) = items.get(at) { activate(s, tx, item); }
        }
        Key::Left | Key::Right => {
            let Some(Item::Model(account, id)) = items.get(at) else { return false };
            if !step_effort(s, account, id, if ev.key == Key::Left { -1 } else { 1 }) { return false; }
        }
        Key::Escape => close(s),
        _ => return false,
    }
    tx.instant();
    true
}

fn line(s: &State, key: String, label: String, selected: bool, lit: bool) -> El {
    let c = &s.theme.c;
    let face = pressable(row().key(key).min_h(ROW).px(step::S2).gap(step::S2).items_center().radius(radius::ROW), c)
        .cursor(Cursor::Pointer).focusable(true).focus_ring(stroke::RING, -1.0, c.focus_ring)
        .role("button").label(label).checked(selected);
    if lit { face.fill(c.hover) } else { face }
}

fn words(s: &State, value: impl Into<String>, muted: bool) -> El {
    let c = &s.theme.c;
    Cut::Tail.text(value).font(ty::BODY).color(if muted { c.ink_muted } else { c.ink }).max_lines(1).min_w(0.0).shrink()
}

fn tick(s: &State, on: bool) -> El {
    el().size(14.0, 14.0).children(on.then(|| icon(&glyphs::CHECK_SMALL, 14.0).color(s.theme.c.ink)))
}

fn efforts(s: &State, account: &str, model: &Offered, effort: &str) -> El {
    let c = &s.theme.c;
    let segments = model.efforts.iter().map(|level| {
        let on = level == effort;
        let (account, id, level) = (account.to_owned(), model.id.clone(), level.clone());
        let face = pressable(row().key(format!("bots-effort-{account}-{id}-{level}")).grow(1.0).h(space::ICON_BUTTON).center().radius(radius::SEGMENT), c)
            .cursor(Cursor::Pointer).focusable(true).focus_ring(stroke::RING, -1.0, c.focus_ring)
            .role("button").label(format!("{} effort", shown(&level))).checked(on)
            .child(text(shown(&level)).font(ty::LABEL_STRONG).color(if on { c.ink } else { c.ink_muted }))
            .on_press_tx(move |s: &mut State, tx| {
                tx.instant();
                set_effort(s, &account, &id, level.clone());
            });
        if on { face.fill(c.raised).border(0.5, c.edge) } else { face }
    });
    row().mx(step::S2).mb(step::S1).padding(step::HALF).radius(radius::SEGMENTED).fill(c.well).children(segments)
}

fn heading(s: &State, account: &Account) -> El {
    let c = &s.theme.c;
    row().h(space::ROW_H).px(step::S2).mt(step::S1).gap(step::S1H).items_center()
        .child(mark_icon(c, account.like, 14.0))
        .child(Cut::Tail.text(&account.name).font(ty::LABEL).color(c.ink_muted).max_lines(1).min_w(0.0).shrink())
        .child(spacer())
        .children((account.standing == Standing::Limit).then(|| text("Limit reached").font(ty::LABEL).color(c.warning)))
}

fn entry(s: &State, at: usize, item: &Item, lit: bool, chosen: &[Model]) -> El {
    let c = &s.theme.c;
    let key = format!("bots-pick-{at}");
    let owned = item.clone();
    let face = match item {
        Item::Same => {
            let on = chosen.is_empty();
            line(s, key, SAME.to_owned(), on, lit).child(words(s, SAME, false)).child(spacer()).child(tick(s, on))
        }
        Item::Model(account, id) => {
            let known = s.bots.account(account);
            let model = known.and_then(|account| account.models.iter().find(|model| model.id == *id));
            let name = model.map_or(id.as_str(), |model| model.name.as_str()).to_owned();
            let picked = chosen.iter().find(|picked| picked.account == *account && picked.model == *id);
            let muted = known.is_some_and(|account| account.standing == Standing::Limit);
            let face = line(s, key, name.clone(), picked.is_some(), lit).child(words(s, name, muted)).child(spacer()).child(tick(s, picked.is_some()))
                .on_press_tx(move |s: &mut State, tx| {
                    tx.instant();
                    s.bots.picker.cursor = Some(at);
                    activate(s, tx, &owned);
                });
            return col().child(face).children(picked.zip(model).filter(|(_, model)| !model.efforts.is_empty()).map(|(picked, model)| efforts(s, account, model, &picked.effort)));
        }
        Item::SignIn(account) => {
            let known = s.bots.account(account);
            let label = match known {
                Some(account) if !account.allowed => "Allow in Accounts",
                Some(account) if account.standing == Standing::Missing => "Not installed",
                _ => "Sign in",
            };
            line(s, key, label.to_owned(), false, lit).child(words(s, label, false))
        }
        Item::Helpers => {
            let present = bot_id(s).and_then(|id| s.bots.bot(id)).and_then(|bot| bot.helpers.first().map(|model| (bot.helpers.len(), model)));
            let name = present.map_or_else(|| SAME.to_owned(), |(count, model)| {
                let name = offered(s, model).1.map_or(model.model.as_str(), |known| known.name.as_str());
                if count > 1 { format!("{name} and {} more", count - 1) } else { name.to_owned() }
            });
            line(s, key, format!("Helpers think with {name}"), false, lit)
                .child(text("Helpers think with").font(ty::BODY).color(c.ink))
                .child(spacer())
                .child(words(s, name, true))
                .child(icon(&glyphs::CARET_RIGHT, 12.0).color(c.ink_muted))
        }
        Item::Add => line(s, key, "Add an account".to_owned(), false, lit).child(words(s, "Add an account", false)),
    };
    face.on_press_tx(move |s: &mut State, tx| {
        tx.instant();
        activate(s, tx, &owned);
    })
}

pub(super) fn menu(s: &State, width: f32, room: f32) -> Option<El> {
    let picking = s.bots.picking.clone()?;
    let c = &s.theme.c;
    let lines = lines(s, &picking);
    let at = cursor(s, &picking, &items(&lines));
    let moved = s.bots.picker.cursor.is_some() || !s.bots.picker.query.text.is_empty();
    let chosen = chosen(s, &picking);
    let back = s.bots.picker.back.then(|| {
        pressable(row().key("bots-pick-back").h(ROW).mx(step::S1).mt(step::S1).px(step::S2).gap(step::S2).items_center().radius(radius::ROW), c)
            .cursor(Cursor::Pointer).focusable(true).focus_ring(stroke::RING, -1.0, c.focus_ring)
            .role("button").label("Back to the chat's model")
            .child(icon(&crate::shell::icons::BACK, 14.0).color(c.ink_muted))
            .child(text("Helpers think with").font(ty::BODY_MEDIUM).color(c.ink))
            .on_press_tx(|s: &mut State, tx| {
                tx.instant();
                forget(s);
                s.bots.picking = Some(Picking::Chat);
                tx.focus(SEARCH, false);
            })
    });
    let search = row().h(space::HEADER_H).px(step::S3).gap(step::S2).items_center().border_sides([0.0, 0.0, 0.5, 0.0], c.rule)
        .child(icon(&glyphs::SEARCH, 14.0).color(c.ink_muted))
        .child(text_input(&s.bots.picker.query, ty::BODY).key(SEARCH).label("Find a model").placeholder("Find a model", c.ink_muted)
            .color(c.ink).caret(c.ink, c.accent_wash).min_w(0.0).grow(1.0).autofocus()
            .on_edit(edit_access(|s: &mut State| &mut s.bots.picker.query))
            .on_input_change(|s: &mut State, _| s.bots.picker.cursor = None)
            .on_input_key(key));
    let mut number = 0;
    let mut rows = Vec::with_capacity(lines.len());
    for item in &lines {
        rows.push(match item {
            Line::Head(account) => heading(s, account),
            Line::Rule => el().h(1.0).mx(step::S2).my(step::S1).fill(c.rule).a11y_hidden(),
            Line::Item(item) => {
                number += 1;
                entry(s, number - 1, item, moved && number - 1 == at, &chosen)
            }
        });
    }
    let none = lines.is_empty().then(|| text("No model by that name").font(ty::LABEL).color(c.ink_muted).padding(step::S2));
    let head = if back.is_some() { space::HEADER_H + ROW + step::S1 } else { space::HEADER_H };
    Some(surface(c).key("bots-model-menu").w(width.min(WIDTH)).min_w(0.0).fill(c.raised).border(1.0, c.edge).radius(radius::PANEL)
        .modal(true, close).role("dialog").label("Choose a model")
        .on_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| ev.key != Key::Enter && key(s, ev, tx))
        .children(back)
        .child(search)
        .child(scrolled(col().key(format!("bots-model-list-{picking:?}")).max_h((room - head).max(ROW)).padding(step::S1)).children(rows).children(none)))
}
