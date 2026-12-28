mod files;
mod staged;

pub(in super::super) use staged::{Stage, stage};

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use kelvin_ax::crew::{self, Entry, Party, Phase};
use kelvin_engine::core::Engine;
use kelvin_engine::datasheet_check::{self, Listed, Unchecked, sheets};
use kelvin_engine::fab::parts_order::{self as order, Order, Short, dollars};
use rune::{Cursor, El, TextEdit, Tx, col, el, icon, row, spacer, text};
use rune_kit::{RollingText, glyphs};

use super::super::super::chrome::{Weight, button as plain, button_if, icon_button, pressable, tick};
use super::super::preview::Shot;
use super::super::{Here, State, act, composer};
use super::{finished, pins};
use crate::shell::icons;
use crate::theme::{motion, radius, space, step, stroke, text as ty};

const BOARDS: u32 = 30;
const COUNT_W: f32 = 76.0;
const SAVES_W: f32 = 84.0;
const A_CENT: f64 = 0.005;
const OFFER: &str = "Check it before I order";
const LOOKS_UP: &str = "Kelvin sends the part numbers to LCSC for stock and prices, and gets datasheets from the makers' sites.";

pub struct Found {
    pub order: Order,
    pub faults: Vec<Listed>,
    pub unchecked: Vec<Unchecked>,
}

#[derive(Default)]
pub(in super::super) struct Own {
    pub(in super::super) found: Option<Found>,
    asked: Option<(String, u64)>,
    landing: bool,
    reading: rune::Latest<Result<Option<Found>, String>>,
    boards: BTreeMap<String, u32>,
    pub(in super::super) asking: bool,
    pub(in super::super) files: files::Own,
}

#[derive(Clone, Copy, PartialEq)]
enum Pick {
    Fault(usize),
    Swap(usize),
}

impl Found {
    fn picks(&self) -> impl Iterator<Item = Pick> + '_ {
        (0..self.faults.len()).map(Pick::Fault).chain((0..self.order.swaps.len()).map(Pick::Swap))
    }

    fn key(&self, pick: Pick) -> String {
        match pick {
            Pick::Fault(at) => format!("fault: {}", self.faults[at].finding.claim),
            Pick::Swap(at) => format!("swap: {} {} {}", self.order.swaps[at].parts.join(" "), self.order.swaps[at].from, self.order.swaps[at].to.number),
        }
    }

    fn advised(&self, pick: Pick) -> bool {
        match pick {
            Pick::Fault(at) => self.faults[at].finding.unproven.is_none(),
            Pick::Swap(at) => self.order.swaps[at].same_package,
        }
    }

    fn parts(&self, pick: Pick) -> &[String] {
        match pick {
            Pick::Fault(at) => &self.faults[at].finding.parts,
            Pick::Swap(at) => &self.order.swaps[at].parts,
        }
    }

    fn words(&self, pick: Pick) -> String {
        match pick {
            Pick::Fault(at) => self.faults[at].finding.claim.clone(),
            Pick::Swap(at) => self.renamed(at),
        }
    }

    fn renamed(&self, at: usize) -> String {
        let swap = &self.order.swaps[at];
        let before = swap.parts.first().and_then(|part| self.order.line_of(part)).map_or(swap.from.as_str(), |line| line.name());
        format!("{} instead of {before}", swap.to.mpn)
    }
}

fn read(work: &Path, run: &str) -> Result<Option<Found>, String> {
    let project = crew::working_project(work, run)?;
    let Some(order) = project.parent().map(order::load).transpose()?.flatten() else { return Ok(None) };
    let engine = Engine::open(&project).map_err(|error| error.to_string())?;
    let faults = datasheet_check::findings(&engine).map_err(|error| error.to_string())?.into_iter().filter(|fault| !fault.dismissed && !fault.out_of_date).collect();
    let unchecked = datasheet_check::unchecked(&engine).map_err(|error| error.to_string())?.unwrap_or_default();
    Ok(Some(Found { order, faults, unchecked }))
}

fn settled(s: &State) -> Option<&crew::Member> {
    s.bots.member().filter(|member| member.parent.is_none() && matches!(member.phase, Phase::Done | Phase::Short))
}

pub(in super::super) fn poll(s: &mut State) -> bool {
    let mut heard = files::poll(s);
    let work = s.bots.store.home.as_ref().filter(|_| s.bots.shown).map(|home| home.work.clone());
    let next = work.as_ref().and(settled(s)).filter(|member| !member.seat.run.is_empty()).map(|member| (member.seat.run.clone(), member.result));
    let waker = s.waker.clone();
    let own = &mut s.bots.thread.order;
    if own.asked != next {
        own.asked.clone_from(&next);
        heard |= own.found.take().is_some();
        own.reading.cancel();
        if let Some(waker) = waker { own.reading.set_waker(waker); }
        if let (Some((run, _)), Some(work)) = (next, work) { own.reading.request(run, move |run| read(&work, &run)); }
    }
    let Some(result) = own.reading.take() else { return heard };
    match result {
        Ok(found) => (own.landing, own.found) = (found.is_some(), found),
        Err(problem) => s.bots.problem = Some(problem),
    }
    true
}

pub(in super::super) fn land(s: &mut State, tx: &mut Tx) -> bool {
    let own = &s.bots.thread;
    if !own.order.landing || own.reply.drawing() || shown(s).is_none() { return false; }
    let (Here::Chat { chat, member: name }, Some(member)) = (&s.bots.here, s.bots.member()) else { return false };
    if let Some(index) = member.entries.iter().rposition(|(_, entry)| matches!(entry, Entry::Ended { .. })) {
        tx.scroll_into_view_in(format!("bots-list-{chat}-{name}"), super::reply::first(s, index));
    }
    s.bots.thread.order.landing = false;
    true
}

pub(super) fn shown(s: &State) -> Option<&Found> {
    let member = settled(s)?;
    let crew = &s.bots.chat()?.crew;
    let asked = member.entries.iter().rev().find_map(|(at, entry)| match entry {
        Entry::Message(number) if crew.message(*number).is_some_and(|message| message.from == Party::Person) => Some(*at),
        _ => None,
    });
    s.bots.thread.order.found.as_ref().filter(|found| asked.is_none_or(|asked| found.order.at >= asked))
}

fn boards(s: &State, found: &Found) -> u32 {
    s.bots.chat().and_then(|chat| s.bots.thread.order.boards.get(&chat.id)).copied().unwrap_or(found.order.boards)
}

fn picked(s: &State, found: &Found, pick: Pick) -> bool {
    let flipped = s.bots.chat().and_then(|chat| s.bots.store.layout.looked.get(&chat.id)).is_some_and(|looked| looked.contains(&found.key(pick)));
    found.advised(pick) != flipped
}

fn chosen(s: &State, found: &Found) -> Vec<Pick> {
    found.picks().filter(|&pick| picked(s, found, pick)).collect()
}

fn taken(chosen: &[Pick]) -> impl Fn(usize) -> bool + '_ {
    |at| chosen.contains(&Pick::Swap(at))
}

fn count(number: usize, one: &str, many: &str) -> String {
    if number == 1 { format!("1 {one}") } else { format!("{number} {many}") }
}

fn folder(project: Option<&PathBuf>) -> Option<&Path> {
    project.and_then(|file| file.parent())
}

fn project(s: &State) -> Option<&PathBuf> {
    match &s.bots.here {
        Here::New { project, .. } => project.as_ref(),
        _ => s.bots.chat()?.project.as_ref(),
    }
}

fn ask(s: &mut State) {
    if !folder(project(s)).is_some_and(sheets::downloads_allowed) {
        s.bots.thread.order.asking = true;
        return;
    }
    s.bots.edit = TextEdit::new(&format!("Check this board before I order {BOARDS}. Tell me about anything wrong first, then stock, then cost."));
    act::send(s);
}

fn allow(s: &mut State) {
    let copy = s.bots.store.home.as_ref().zip(s.bots.member()).and_then(|(home, member)| crew::working_project(&home.work, &member.seat.run).ok());
    let folders: Vec<PathBuf> = [project(s), copy.as_ref()].into_iter().filter_map(|file| folder(file).map(Path::to_path_buf)).collect();
    if let Some(error) = folders.iter().find_map(|folder| sheets::allow_downloads(folder).err()) {
        s.bots.problem = Some(error.to_string());
        return;
    }
    s.bots.thread.order.asking = false;
    ask(s);
}

pub(super) fn button(s: &State, weight: Weight) -> Option<El> {
    (!s.bots.thread.order.asking).then(|| plain(&s.theme.kit, "bots-order-ask", OFFER, weight).h(space::PRIMARY_H).on_press(ask))
}

pub(super) fn consent(s: &State) -> Option<El> {
    s.bots.thread.order.asking.then(|| permission(s))
}

fn permission(s: &State) -> El {
    row().key("bots-order-allow").gap(space::BUTTON_GAP).items_center().flex_wrap().min_w(0.0)
        .child(text(LOOKS_UP).font(ty::BODY).color(s.theme.c.ink).wrap().grow(1.0).min_w(COUNT_W * 3.0))
        .child(composer::quiet(s, "bots-order-not-now", "Not now", true).on_press(|s: &mut State| s.bots.thread.order.asking = false))
        .child(plain(&s.theme.kit, "bots-order-yes", "Allow and check", Weight::Primary).h(space::PRIMARY_H).on_press(allow))
}

pub(super) fn offer(s: &State, width: f32) -> Option<El> {
    let Here::New { bot, project: Some(_) } = &s.bots.here else { return None };
    if matches!(bot.as_str(), "schematic" | "case" | "firmware") { return None; }
    Some(match button(s, Weight::Secondary) {
        Some(button) => row().justify_center().child(button),
        None => permission(s).w(width),
    })
}

fn flip(s: &mut State, key: &str) {
    let Some(id) = s.bots.chat().map(|chat| chat.id.clone()) else { return };
    let looked = s.bots.store.layout.looked.entry(id).or_default();
    if !looked.remove(key) { looked.insert(key.to_owned()); }
}

pub(super) fn pins(s: &State, shot: &Shot, area: [f32; 4]) -> Option<Vec<El>> {
    let found = shown(s)?;
    Some(pins::laid(s, area, found.picks().enumerate().map(|(index, pick)| {
        let (key, words) = (found.key(pick), found.words(pick));
        let state = if picked(s, found, pick) { "Ticked" } else { "Not ticked" };
        pins::Mark {
            spots: found.parts(pick).iter().filter_map(|part| shot.spots.get(part).copied()).collect(),
            label: format!("{}, {words}. {state}", index + 1), words, press: Box::new(move |s, _| flip(s, &key)),
        }
    })))
}

fn item(s: &State, found: &Found, index: usize, pick: Pick, said: El, price: Option<El>) -> El {
    let c = &s.theme.c;
    let on = picked(s, found, pick);
    let key = found.key(pick);
    let shot = super::reply::shown(s);
    let spot = shot.and_then(|shot| Some((shot, *found.parts(pick).iter().find_map(|part| shot.spots.get(part))?)));
    pressable(row().key(format!("bots-order-{index}")).gap(step::S3).items_start().px(step::S2).py(step::S2H).mx(-step::S2).min_w(0.0).radius(radius::CONTROL), c)
        .fill(if finished::lit(s) == Some(index) { c.hover } else { rune::Color::TRANSPARENT })
        .cursor(Cursor::Pointer).focusable(true).focus_ring(stroke::RING, -stroke::RING, c.focus_ring)
        .role("checkbox").label(found.words(pick)).checked(on)
        .child(el().size(pins::SIZE, pins::SIZE).center().a11y_hidden().child(tick(c, on)))
        .child(said.grow(1.0).min_w(0.0))
        .children(price)
        .children(spot.map(|(shot, spot)| el().a11y_hidden().child(finished::glimpse(shot, spot))
            .child(pins::badge(s, index + 1, true).absolute(-pins::SIZE / 2.0, -pins::SIZE / 2.0))))
        .on_hover_change(move |s: &mut State, inside, _| finished::light(s, index, inside))
        .on_press(move |s: &mut State| flip(s, &key))
}

fn fault(s: &State, found: &Found, at: usize) -> El {
    let c = &s.theme.c;
    let finding = &found.faults[at].finding;
    let proof = match (&finding.unproven, finding.page) {
        (None, Some(page)) => {
            let address = format!("{}#page={page}", finding.url);
            let source = row().key(format!("bots-order-proof-{at}")).items_center().radius(radius::INSET).child(text(format!("Datasheet, page {page}")).font(ty::LABEL_STRONG).color(c.ink).max_lines(1));
            let source = if finding.url.is_empty() { source } else {
                source.cursor(Cursor::Pointer).hover(c.hover).press(c.pressed).focusable(true).focus_ring(stroke::RING, 0.0, c.focus_ring).role("link").help("Open the datasheet at this page")
                    .on_press_tx(move |s: &mut State, tx| if let Err(error) = tx.open_url(&address) { s.bots.problem = Some(error.to_string()); })
            };
            col().min_w(0.0).gap(step::HALF)
                .child(text(format!("“{}”", finding.quote)).font(ty::LABEL).color(c.ink).max_lines(2).wrap_anywhere())
                .child(row().child(source))
        }
        _ => col().min_w(0.0).child(text("No datasheet shows this, so look at it yourself first.").font(ty::LABEL).color(c.ink).wrap()),
    };
    let said = col().min_w(0.0).gap(step::HALF)
        .child(text(&finding.claim).font(ty::BODY_MEDIUM).color(c.ink).wrap_anywhere())
        .child(text(&finding.fix).font(ty::BODY).color(c.ink).wrap_anywhere())
        .child(row().mt(step::S1).gap(step::S2H).min_w(0.0)
            .child(el().w(stroke::RING).radius(radius::FULL).fill(c.edge).a11y_hidden())
            .child(proof.grow(1.0)));
    item(s, found, at, Pick::Fault(at), said, None)
}

fn stock(short: &Short) -> String {
    match short.stock {
        0 => format!("None in stock, you need {}.", short.need),
        left => format!("Only {left} in stock, you need {}.", short.need),
    }
}

fn swap(s: &State, found: &Found, at: usize, short: &[Short]) -> El {
    let c = &s.theme.c;
    let swap = &found.order.swaps[at];
    let saves = found.order.saving(at, boards(s, found));
    let runs_short = short.iter().find(|short| found.order.lines[short.line].number == swap.from);
    let package = (!swap.same_package).then(|| format!("Another package, {}. Check that it fits the footprint.", swap.to.package));
    let said = col().min_w(0.0).gap(step::HALF)
        .child(text(found.renamed(at)).font(ty::BODY_MEDIUM).color(c.ink).wrap_anywhere())
        .children(runs_short.map(|short| text(stock(short)).font(ty::BODY).color(c.error).wrap()))
        .children(package.map(|words| text(words).font(ty::BODY).color(c.error).wrap()))
        .child(text(&swap.why).font(ty::BODY).color(c.ink).wrap_anywhere());
    let price = (saves.abs() >= A_CENT).then(|| col().w(SAVES_W).mr(step::S2).items_end()
        .child(text(dollars(saves.abs())).font(ty::BODY_MEDIUM.features(ty::TNUM)).color(c.ink))
        .child(text(if saves > 0.0 { "saved" } else { "more" }).font(ty::LABEL).color(c.ink_muted)));
    item(s, found, found.faults.len() + at, Pick::Swap(at), said, price)
}

fn lacking(s: &State, index: usize, name: &str, parts: &[String], why: String) -> El {
    let c = &s.theme.c;
    let words = format!("Find a replacement for {name} on {}. {why}", super::listed(parts));
    row().key(format!("bots-order-lacks-{index}")).gap(step::S3).items_start().py(step::S2).min_w(0.0)
        .child(el().size(pins::SIZE, pins::SIZE).center().a11y_hidden().child(icon(&glyphs::CIRCLE_X, 16.0).color(c.error)))
        .child(col().grow(1.0).min_w(0.0).gap(step::HALF)
            .child(text(format!("{name} on {}", super::listed(parts))).font(ty::BODY_MEDIUM).color(c.ink).wrap_anywhere())
            .child(text(why).font(ty::BODY).color(c.error).wrap()))
        .child(plain(&s.theme.kit, format!("bots-order-find-{index}"), "Find another", Weight::Secondary).on_press(move |s: &mut State| {
            s.bots.edit = TextEdit::new(&words);
            act::send(s);
        }))
}

fn supply(s: &State, found: &Found) -> Option<El> {
    let short = found.order.short(boards(s, found), &|_| false);
    let offered = |number: &str| found.order.swaps.iter().any(|swap| swap.from == number);
    let gone = found.order.lines.iter().filter(|line| line.supply.is_none() && !offered(&line.number)).map(|line| (line, "LCSC does not list this part number.".to_owned()));
    let lacks: Vec<El> = short.iter().map(|short| (&found.order.lines[short.line], stock(short))).filter(|(line, _)| !offered(&line.number)).chain(gone)
        .enumerate().map(|(index, (line, why))| lacking(s, index, line.name(), &line.parts, why)).collect();
    let swaps = (0..found.order.swaps.len()).map(|at| swap(s, found, at, &short));
    (!lacks.is_empty() || !found.order.swaps.is_empty()).then(|| finished::section(s, "Parts to change").children(swaps).children(lacks))
}

fn faults(s: &State, found: &Found) -> El {
    if found.faults.is_empty() {
        let c = &s.theme.c;
        return finished::section(s, "Before you order").pb(step::S4).child(row().gap(step::S2).items_center().min_w(0.0)
            .child(icon(&glyphs::CHECK_SMALL, 16.0).color(c.ink).a11y_hidden())
            .child(text("No faults found in the circuit").font(ty::BODY).color(c.ink).wrap().min_w(0.0)));
    }
    finished::section(s, "Fix first").children((0..found.faults.len()).map(|at| fault(s, found, at)))
}

fn left(s: &State, found: &Found) -> Option<El> {
    let c = &s.theme.c;
    let numberless = (!found.order.unnumbered.is_empty()).then(|| (super::listed(&found.order.unnumbered), "No LCSC number, so not in this price.".to_owned()));
    let rows: Vec<El> = found.unchecked.iter().map(|item| (super::listed(&item.parts), item.why.clone())).chain(numberless)
        .map(|(parts, why)| col().min_w(0.0).gap(step::HALF)
            .child(text(parts).font(ty::BODY).color(c.ink).wrap_anywhere())
            .child(text(why).font(ty::LABEL).color(c.ink_muted).wrap_anywhere())).collect();
    (!rows.is_empty()).then(|| finished::section(s, "Not checked").gap(step::S2).pb(step::S4).children(rows))
}

fn stepped(boards: u32, up: bool) -> u32 {
    let size = |at: u32| match at { 0..50 => 5, 50..100 => 10, 100..500 => 50, 500..1000 => 100, _ => 500 };
    let next = if up { boards + size(boards) } else { boards.saturating_sub(size(boards.saturating_sub(1))) };
    let size = size(next);
    (if up { next / size * size } else { next.div_ceil(size) * size }).clamp(5, order::MOST_BOARDS)
}

fn total(s: &State, found: &Found, chosen: &[Pick]) -> El {
    let c = &s.theme.c;
    let kit = &s.theme.kit;
    let boards = boards(s, found);
    let cost = found.order.cost(boards, &taken(chosen));
    let saved = found.order.cost(boards, &|_| false) - cost;
    let turn = |id: &str, glyph, label: &'static str, up: bool| icon_button(c, format!("bots-order-{id}"), glyph, space::ICON_BUTTON, false).role("button").label(label).help(label)
        .on_press(move |s: &mut State| {
            let Some(id) = s.bots.chat().map(|chat| chat.id.clone()) else { return };
            s.bots.thread.order.boards.insert(id, stepped(boards, up));
        });
    let spring = motion::MODERATE;
    let more = if saved >= A_CENT { format!(", {} less than now", dollars(saved)) } else if saved <= -A_CENT { format!(", {} more than now", dollars(-saved)) } else { String::new() };
    row().px(step::S4).py(step::S3).gap(step::S3).items_center().flex_wrap().min_w(0.0).role("group").label("Parts cost")
        .child(row().items_center().gap(step::S1).ml(-step::S1H)
            .child(turn("fewer", &icons::MIXED, "Fewer boards", false))
            .child(row().w(COUNT_W).justify_center().child(RollingText::new("bots-order-boards", format!("{boards} boards")).font(ty::BODY_MEDIUM.features(ty::TNUM)).color(c.ink).value(f64::from(boards)).spring(spring).build(kit)))
            .child(turn("more", &icons::PLUS, "More boards", true)))
        .child(spacer())
        .child(col().items_end().min_w(0.0)
            .child(row().gap(step::S2).items_end()
                .child(text("Parts").font(ty::BODY).color(c.ink_muted))
                .child(RollingText::new("bots-order-cost", dollars(cost)).font(ty::TITLE.features(ty::TNUM)).color(c.ink).value(cost).spring(spring).trailing().build(kit)))
            .child(RollingText::new("bots-order-each", format!("{} a board{more}", dollars(cost / f64::from(boards)))).font(ty::LABEL.features(ty::TNUM)).color(c.ink).spring(spring).trailing().build(kit)))
}

fn go(found: &Found, chosen: &[Pick], boards: u32) -> String {
    let fixes = chosen.iter().filter_map(|pick| match pick { Pick::Fault(at) => Some(&found.faults[*at].finding), Pick::Swap(_) => None })
        .map(|finding| format!("- Fix {}: {}", if finding.pins.is_empty() { &finding.parts } else { &finding.pins }.join(", "), finding.fix));
    let swaps = chosen.iter().filter_map(|pick| match pick { Pick::Swap(at) => Some((*at, &found.order.swaps[*at])), Pick::Fault(_) => None })
        .map(|(at, swap)| format!("- Change {}: {} ({}, was {})", swap.parts.join(", "), found.renamed(at), swap.to.number, swap.from));
    let kept: Vec<String> = found.picks().filter(|pick| !chosen.contains(pick)).map(|pick| found.parts(pick).join(", ")).collect();
    let kept = (!kept.is_empty()).then(|| format!("Don't change {}.", super::listed(&kept)));
    std::iter::once("Make these changes:".to_owned()).chain(fixes).chain(swaps).chain(kept).chain([format!("Then check it again for {boards} boards.")]).collect::<Vec<_>>().join("\n")
}

fn change(chosen: &[Pick]) -> Option<String> {
    let fixes = chosen.iter().filter(|pick| matches!(pick, Pick::Fault(_))).count();
    let swaps = chosen.len() - fixes;
    match (fixes, swaps) {
        (0, 0) => None,
        (0, swaps) => Some(format!("Change {}", count(swaps, "part", "parts"))),
        (fixes, 0) => Some(format!("Fix {}", count(fixes, "fault", "faults"))),
        (fixes, swaps) => Some(format!("Fix {} and change {}", count(fixes, "fault", "faults"), count(swaps, "part", "parts"))),
    }
}

fn foot(s: &State, found: &Found, chosen: &[Pick]) -> El {
    let c = &s.theme.c;
    let bar = finished::foot(row().gap(space::BUTTON_GAP).items_center().min_w(0.0));
    if let Some(label) = change(chosen) {
        let words = go(found, chosen, boards(s, found));
        return bar.child(text("You see every change before it reaches your project.").font(ty::LABEL).color(c.ink_muted).wrap().grow(1.0).min_w(0.0))
            .child(plain(&s.theme.kit, "bots-order-go", &label, Weight::Primary).h(space::PRIMARY_H).on_press(move |s: &mut State| {
                s.bots.edit = TextEdit::new(&words);
                act::send(s);
            }));
    }
    let (ready, words) = match files::board(s) {
        Ok(_) if s.bots.thread.order.files.busy() => (false, "Making the order files…".to_owned()),
        Ok(_) => (true, "JLCPCB adds the boards and assembly to this price.".to_owned()),
        Err(why) => (false, why),
    };
    bar.child(text(words).font(ty::LABEL).color(c.ink).wrap().grow(1.0).min_w(0.0).role("status"))
        .child(button_if(&s.theme.kit, "bots-order-make", "Make the order files", Weight::Primary, ready).h(space::PRIMARY_H).on_press(files::make))
}

pub(super) fn sections(s: &State) -> Option<El> {
    let found = shown(s)?;
    let chosen = chosen(s, found);
    let all: Vec<El> = if !found.order.allowed {
        vec![faults(s, found), finished::foot(permission(s))]
    } else if let Some(made) = files::shown(s) {
        [files::view(s, made, boards(s, found)), vec![total(s, found, &chosen), files::foot(s, made)]].concat()
    } else {
        [Some(faults(s, found)), supply(s, found), left(s, found), Some(total(s, found, &chosen)), Some(foot(s, found, &chosen))].into_iter().flatten().collect()
    };
    Some(col().key("bots-order").min_w(0.0).role("region").label("Before you order")
        .children(all.into_iter().map(|section| section.border_sides([1.0, 0.0, 0.0, 0.0], s.theme.c.rule))))
}
