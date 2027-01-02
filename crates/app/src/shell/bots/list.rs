use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use kelvin_ax::bots::{Bot, Schedule};
use kelvin_ax::crew::{Cause, Entry, Member, Phase};
use rune::{Cursor, El, Icon, Key, KeyEvent, LineCap, Phase as Stroke, Shape, TextEdit, Tx, canvas, col, edit_access, el, icon, row, spacer, text, text_input};
use rune_kit::glyphs;

use super::super::agentbar::glyph::HISTORY;
use super::super::chrome::{self, Cut, icon_button, scrolled};
use super::super::frame::BAR_H;
use super::super::keymap::Action;
use super::super::{State, icons};
use super::{Chat, Here, Side, Standing, act, faces, last_at, member_name, since};
use crate::theme::{marks, motion, radius, size, space, step, stroke, text as ty};

const BOT_H: f32 = 48.0;
const OFFER_H: f32 = 64.0;
const HELPER_H: f32 = 28.0;
const HEAD_H: f32 = 28.0;
const HEAD_GAP: f32 = 20.0;
const SMALL_H: f32 = 40.0;
const FACE: f32 = 28.0;
const HELPERS_SHOWN: usize = 6;
const MENU: [&str; 5] = ["list-menu-open", "list-menu-edit", "list-menu-new", "list-menu-up", "list-menu-down"];
const TRUNK_X: f32 = step::S2 + FACE / 2.0;
const HELPER_X: f32 = step::S2 + FACE + step::S2H;

#[derive(Default)]
pub struct Own {
    search: TextEdit,
    toggled: BTreeMap<String, bool>,
    menu: Option<String>,
    over: Option<String>,
}

#[derive(Clone, PartialEq)]
enum Head {
    Project(PathBuf),
    Specialists,
    Chats,
}

enum Item {
    Offer(PathBuf),
    Head(Head),
    Bot(String),
    Helper { bot: String, chat: String, member: String },
    More { bot: String, chat: String, count: usize },
    Found(String),
}

impl Item {
    fn key(&self) -> Option<String> {
        match self {
            Item::Offer(_) => Some("bot-offer".into()),
            Item::Head(_) => None,
            Item::Bot(id) => Some(format!("bot-row-{id}")),
            Item::Helper { bot, member, .. } => Some(format!("helper-row-{bot}-{member}")),
            Item::More { bot, .. } => Some(format!("more-row-{bot}")),
            Item::Found(chat) => Some(format!("chat-row-{chat}")),
        }
    }

    fn height(&self) -> f32 {
        match self {
            Item::Offer(_) => OFFER_H,
            Item::Bot(_) | Item::Found(_) => BOT_H,
            Item::Head(_) => HEAD_GAP + HEAD_H,
            Item::Helper { .. } | Item::More { .. } => HELPER_H,
        }
    }
}

fn stock(id: &str) -> bool {
    !id.starts_with("custom-")
}

fn open_project(s: &State) -> Option<PathBuf> {
    let path = &s.engine.as_ref()?.project.as_ref()?.path;
    path.extension().is_some_and(|extension| extension == "kicad_pro").then(|| path.clone())
}

fn stem(path: &Path) -> String {
    path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default()
}

fn ordered(s: &State) -> Vec<&Bot> {
    let desk = &s.bots;
    let listed = desk.order.iter().filter_map(|id| desk.bot(id));
    listed.chain(desk.bots.values().filter(|bot| !desk.order.contains(&bot.id))).collect()
}

fn specialist(bot: &Bot) -> bool {
    stock(&bot.id) && bot.id != "projects"
}

fn group(bot: &Bot) -> (bool, Option<&Path>) {
    (specialist(bot), bot.project.as_deref())
}

fn grouped(s: &State) -> Vec<(Option<Head>, Vec<&Bot>)> {
    let all = ordered(s);
    let own = |bot: &&&Bot| !specialist(bot);
    let mut out = vec![(None, all.iter().filter(own).filter(|bot| bot.project.is_none()).copied().collect::<Vec<_>>())];
    for bot in all.iter().filter(own) {
        let Some(project) = &bot.project else { continue };
        let head = Some(Head::Project(project.clone()));
        match out.iter_mut().find(|known| known.0 == head) {
            Some(known) => known.1.push(bot),
            None => out.push((head, vec![bot])),
        }
    }
    out.push((Some(Head::Specialists), all.into_iter().filter(|bot| specialist(bot)).collect()));
    out.retain(|group| !group.1.is_empty());
    out
}

fn helpers<'a>(s: &'a State, chat: &'a Chat) -> impl Iterator<Item = &'a Member> {
    chat.crew.members().skip(1).filter(move |member| !super::crew_map::archived(s, chat, member))
}

fn at_work(chat: &Chat) -> bool {
    !chat.held && chat.crew.members().any(|member| member.phase == Phase::Working)
}

fn is_open(s: &State, bot: &str) -> bool {
    s.bots.latest(bot).is_some_and(|chat| helpers(s, chat).next().is_some() && s.bots.list.toggled.get(bot).copied().unwrap_or_else(|| at_work(chat)))
}

fn items(s: &State) -> Vec<Item> {
    let query = s.bots.list.search.text.trim().to_lowercase();
    let mut out = Vec::new();
    let mut offer = open_project(s).filter(|path| query.is_empty() && !s.bots.bots.values().any(|bot| bot.project.as_ref() == Some(path)));
    for (head, bots) in grouped(s) {
        let bots: Vec<&Bot> = bots.into_iter().filter(|bot| query.is_empty() || bot.name.to_lowercase().contains(&query) || bot.line().to_lowercase().contains(&query)).collect();
        if bots.is_empty() { continue; }
        if head.is_some() {
            out.extend(offer.take().map(Item::Offer));
        }
        out.extend(head.map(Item::Head));
        for bot in bots {
            out.push(Item::Bot(bot.id.clone()));
            if !query.is_empty() || !is_open(s, &bot.id) { continue; }
            let Some(chat) = s.bots.latest(&bot.id) else { continue };
            let count = helpers(s, chat).count();
            out.extend(helpers(s, chat).take(HELPERS_SHOWN).map(|member| Item::Helper { bot: bot.id.clone(), chat: chat.id.clone(), member: member.seat.name.clone() }));
            if count > HELPERS_SHOWN {
                out.push(Item::More { bot: bot.id.clone(), chat: chat.id.clone(), count: count - HELPERS_SHOWN });
            }
        }
    }
    if !query.is_empty() {
        let found: Vec<Item> = s.bots.chats.iter().rev().filter(|chat| chat.title.to_lowercase().contains(&query)).map(|chat| Item::Found(chat.id.clone())).collect();
        if !found.is_empty() {
            out.push(Item::Head(Head::Chats));
            out.extend(found);
        }
    }
    out
}

fn sentence(words: &str) -> String {
    let line = words.lines().next().unwrap_or_default().trim();
    let line = line.find(". ").map_or(line, |end| &line[..=end]);
    line.replace("**", "").replace('`', "")
}

fn ending(member: &Member) -> String {
    let said = member.entries.iter().rev().find_map(|(_, entry)| match entry {
        Entry::Ended { text, .. } => Some(sentence(super::thread::reply::summary(text))),
        _ => None,
    });
    said.unwrap_or_default()
}

fn failure(cause: &Cause) -> &'static str {
    match cause {
        Cause::Limit => "Reached its limit",
        Cause::Account => "Could not use its account",
        Cause::Share => "Used its time or tokens",
        Cause::Died => "Stopped unexpectedly",
        Cause::Hung => "Stopped answering",
    }
}

fn did_at(member: &Member) -> u64 {
    member.entries.iter().rev().find(|(_, entry)| matches!(entry, Entry::Did(_))).map_or(0, |(at, _)| *at)
}

fn doing(member: &Member) -> String {
    match &member.phase {
        Phase::Working if !member.doing.is_empty() => member.doing.clone(),
        Phase::Working => "Working".into(),
        Phase::Ready => "Starting".into(),
        Phase::Waiting | Phase::Parked => "Waiting".into(),
        Phase::Done => "Finished".into(),
        Phase::Short => "Finished short".into(),
        Phase::Stopped => "Stopped".into(),
        Phase::Failed(cause) => failure(cause).into(),
    }
}

struct Line {
    asks: bool,
    words: String,
}

fn standing_line(s: &State, chat: &Chat) -> Option<String> {
    let lead = chat.crew.lead()?;
    if chat.held { return Some("Paused when Kelvin closed".into()); }
    match &lead.phase {
        Phase::Failed(cause) => Some(Some(ending(lead)).filter(|said| !said.is_empty()).unwrap_or_else(|| failure(cause).into())),
        Phase::Stopped => Some("Stopped".into()),
        Phase::Done | Phase::Short => Some(ending(lead)).filter(|said| !said.is_empty()),
        Phase::Working if !lead.doing.is_empty() => Some(lead.doing.clone()),
        _ => helpers(s, chat).filter(|member| member.phase == Phase::Working && !member.doing.is_empty())
            .max_by_key(|member| did_at(member))
            .map(|member| format!("{}: {}", member_name(s, member), member.doing))
            .or_else(|| Some(lead.doing.clone()).filter(|words| !words.is_empty())),
    }
}

fn second_line(s: &State, bot: &Bot) -> Line {
    let chat = s.bots.latest(&bot.id);
    if let Some(asked) = chat.and_then(|chat| chat.crew.for_person()) {
        return Line { asks: true, words: asked.text.clone() };
    }
    let words = chat.and_then(|chat| standing_line(s, chat)).unwrap_or_else(|| match bot.schedule {
        Schedule::Weekly => "Every week".into(),
        Schedule::AfterCommit => "After each commit".into(),
        Schedule::Manual => bot.line().into(),
    });
    Line { asks: false, words }
}


fn chosen(s: &State) -> Option<&str> {
    match &s.bots.here {
        Here::Chat { .. } => s.bots.chat().map(|chat| chat.bot.as_str()),
        Here::New { bot, .. } => Some(bot),
        Here::Page(bot) => Some(bot),
        _ => None,
    }
}

fn face_of(s: &State, bot: &str, size: f32) -> El {
    if s.bots.latest(bot).is_some_and(at_work) { faces::alive(s, bot, size) } else { faces::face(s, bot, size) }
}

fn focus_row(s: &mut State, tx: &mut Tx, from: &str, by: isize) {
    let keys: Vec<String> = items(s).iter().filter_map(Item::key).collect();
    let Some(at) = keys.iter().position(|key| key == from) else { return };
    if let Some(next) = keys.get(at.saturating_add_signed(by)) {
        tx.focus(next.clone(), true);
    }
}

fn open_menu(s: &mut State, tx: &mut Tx, bot: &str) {
    s.bots.list.menu = Some(bot.to_owned());
    tx.focus("list-menu-open", true);
}

fn row_keys(s: &mut State, ev: &KeyEvent, tx: &mut Tx, key: &str, bot: Option<&str>) -> bool {
    match (&ev.key, bot) {
        (Key::Up, _) => focus_row(s, tx, key, -1),
        (Key::Down, _) => focus_row(s, tx, key, 1),
        (Key::Right, Some(bot)) => { s.bots.list.toggled.insert(bot.to_owned(), true); }
        (Key::Left, Some(bot)) => { s.bots.list.toggled.insert(bot.to_owned(), false); }
        (Key::Function(2), Some(bot)) => open_menu(s, tx, bot),
        _ => return false,
    }
    true
}

fn pressable_row(s: &State, key: String, bot: Option<String>, height: f32) -> El {
    let c = &s.theme.c;
    let own = key.clone();
    row().key(key).h(height).w_full().min_w(0.0).items_center().radius(radius::ROW)
        .cursor(Cursor::Pointer).focusable(true).role("button").hover(c.hover).press(c.pressed)
        .on_key(move |s: &mut State, ev, tx| row_keys(s, ev, tx, &own, bot.as_deref()))
}

fn open_row(s: &mut State, id: &str) {
    let project = s.bots.bot(id).and_then(|bot| bot.project.clone());
    act::open_bot(s, id, project);
}

fn dragged(s: &State, moved: &str, at: f32) -> Option<String> {
    let items = items(s);
    let source = items.iter().position(|item| matches!(item, Item::Bot(id) if id == moved))?;
    let pointer: f32 = items[..source].iter().map(Item::height).sum::<f32>() + at;
    let mut top = 0.0;
    for item in &items {
        top += item.height();
        if pointer < top {
            return match item {
                Item::Bot(id) if id != moved && stock(id) == stock(moved) => Some(format!("bot-row-{id}")),
                Item::Head(Head::Project(path)) if !stock(moved) => Some(path.to_string_lossy().into_owned()),
                _ => None,
            };
        }
    }
    None
}

fn drop_on(s: &mut State, moved: &str, target: &str, down: bool) {
    let mut order: Vec<String> = ordered(s).iter().map(|bot| bot.id.clone()).collect();
    order.retain(|id| id != moved);
    let (at, project) = match target.strip_prefix("bot-row-") {
        Some(other) => {
            let Some(at) = order.iter().position(|id| id == other) else { return };
            (at + usize::from(down), s.bots.bot(other).and_then(|bot| bot.project.clone()))
        }
        None => {
            let project = Some(PathBuf::from(target));
            let first = order.iter().position(|id| s.bots.bot(id).is_some_and(|bot| bot.project == project));
            (first.unwrap_or(order.len()), project)
        }
    };
    order.insert(at, moved.to_owned());
    s.bots.order = order;
    if let Some(bot) = s.bots.bots.get_mut(moved) {
        bot.project = project;
    }
}

fn drag_row(s: &mut State, id: &str, drag: &rune::Drag, tx: &mut Tx) {
    let moved = drag.dx.abs() + drag.dy.abs() > 8.0;
    match drag.phase {
        Stroke::Down => {}
        Stroke::Move => {
            tx.instant();
            s.bots.list.over = moved.then(|| dragged(s, id, drag.y)).flatten();
        }
        Stroke::Up => {
            let target = s.bots.list.over.take();
            if let Some(target) = target.filter(|_| moved && !drag.cancelled()) {
                drop_on(s, id, &target, drag.dy > 0.0);
            }
        }
    }
}

fn chevron(s: &State, bot: &str, open: bool) -> El {
    let c = &s.theme.c;
    let id = bot.to_owned();
    let words = if open { "Hide helpers" } else { "Show helpers" };
    let face = el().key(format!("bot-helpers-{bot}")).size(space::ICON_BUTTON, space::ICON_BUTTON).my(-step::S1H).center()
        .radius(radius::BUTTON).hover(c.hover).press(c.pressed).cursor(Cursor::Pointer).focusable(true).role("button").label(words).help(words)
        .child(icon(if open { &icons::CHEVRON_DOWN } else { &icons::FORWARD }, 14.0).color(c.ink_muted))
        .on_press(move |s: &mut State| { s.bots.list.toggled.insert(id.clone(), !open); });
    if open { face } else { face.group_opacity(0.0, 1.0) }
}

fn over_line(s: &State, target: &str) -> Option<El> {
    (s.bots.list.over.as_deref() == Some(target))
        .then(|| el().pin(Some(step::S2), Some(-step::HAIR), Some(step::S2), None).h(step::HALF).fill(s.theme.c.ink).a11y_hidden())
}

fn bot_row(s: &State, id: &str) -> El {
    let c = &s.theme.c;
    let Some(bot) = s.bots.bot(id) else { return el() };
    let line = second_line(s, bot);
    let chat = s.bots.latest(id);
    let key = format!("bot-row-{id}");
    let words = if line.asks { format!("{}. Needs you: {}", bot.name, line.words) } else { format!("{}. {}", bot.name, line.words) };
    let open = is_open(s, id);
    let (press, secondary, drag) = (id.to_owned(), id.to_owned(), id.to_owned());
    let second = row().min_w(0.0).gap(step::S1)
        .children(line.asks.then(|| text("Needs you:").font(ty::LABEL).color(c.warning)))
        .child(Cut::Tail.text(line.words).font(ty::LABEL).color(c.ink_muted).max_lines(1).min_w(0.0).grow(1.0).shrink());
    let first = row().min_w(0.0).gap(step::S1H).items_center()
        .child(Cut::Tail.text(bot.name.clone()).font(ty::BODY_MEDIUM).color(c.ink).max_lines(1).min_w(0.0).grow(1.0).shrink())
        .children(chat.filter(|chat| helpers(s, chat).next().is_some()).map(|_| chevron(s, id, open)))
        .children(chat.map(|chat| text(since(last_at(chat))).font(ty::LABEL).color(c.ink_muted)))
        .children(unread(s, id).then(|| el().size(size::DOT, size::DOT).radius(radius::FULL).fill(c.accent).label("Unread")));
    let face = pressable_row(s, key.clone(), Some(id.to_owned()), BOT_H).px(step::S2).gap(step::S2H).label(words)
        .child(face_of(s, id, FACE))
        .child(col().min_w(0.0).grow(1.0).gap(step::HALF).child(first).child(second))
        .children(over_line(s, &key))
        .on_press(move |s: &mut State| open_row(s, &press))
        .on_secondary_press(move |s: &mut State, _, tx| open_menu(s, tx, &secondary))
        .on_drag(move |s: &mut State, d: &mut rune::Drag, tx: &mut Tx| drag_row(s, &drag, d, tx));
    let face = if s.bots.store.arrived.contains(id) && !motion::reduced() { face.transition(motion::fade(motion::MODERATE, motion::FAST_EXIT)) } else { face };
    if chosen(s) == Some(id) { face.fill(c.active) } else { face }
}

fn unread(s: &State, id: &str) -> bool {
    s.bots.store.layout.fresh.contains(id) || s.bots.latest(id).is_some_and(|chat| chat.unread)
}

fn helper_row(s: &State, bot: &str, chat: &str, name: &str) -> El {
    let c = &s.theme.c;
    let Some(member) = s.bots.chats.iter().find(|known| known.id == chat).and_then(|known| known.crew.member(name)) else { return el() };
    let title = member_name(s, member);
    let words = doing(member);
    let face = if member.phase == Phase::Working { faces::alive(s, &member.seat.bot, 16.0) } else { faces::face(s, &member.seat.bot, 16.0) };
    let (chat_id, member_id) = (chat.to_owned(), name.to_owned());
    let line = pressable_row(s, format!("helper-row-{bot}-{name}"), Some(bot.to_owned()), HELPER_H).pl(HELPER_X).pr(step::S2).gap(step::S2)
        .label(format!("{title}. {words}"))
        .child(face)
        .child(text(title).font(ty::LABEL).color(c.ink).max_lines(1))
        .child(Cut::Tail.text(words).font(ty::LABEL).color(c.ink_muted).max_lines(1).min_w(0.0).grow(1.0).shrink())
        .on_press(move |s: &mut State| {
            act::open_chat(s, &chat_id);
            act::open_member(s, &member_id);
        });
    let here = s.bots.chat().is_some_and(|known| known.id == chat) && s.bots.member().is_some_and(|member| member.seat.name == name && member.parent.is_some());
    if here { line.fill(c.active) } else { line }
}

fn more_row(s: &State, bot: &str, chat: &str, count: usize) -> El {
    let c = &s.theme.c;
    let chat = chat.to_owned();
    pressable_row(s, format!("more-row-{bot}"), Some(bot.to_owned()), HELPER_H).pl(HELPER_X).label(format!("{count} more helpers"))
        .child(text(format!("{count} more")).font(ty::LABEL).color(c.ink))
        .on_press(move |s: &mut State| {
            act::open_chat(s, &chat);
            s.bots.side = Some(Side::Crew);
        })
}

fn trace(count: usize) -> El {
    let top = -(BOT_H - FACE) / 2.0;
    let ends = (0..count).map(|at| at as f32 * HELPER_H + HELPER_H / 2.0 - top);
    let end = HELPER_X - step::S1;
    let bend = step::S2;
    let last = count.saturating_sub(1) as f32 * HELPER_H + HELPER_H / 2.0 - top;
    let height = count as f32 * HELPER_H - top;
    let shape = ends.fold(Shape::new().stroke(vec![[TRUNK_X, 0.0], [TRUNK_X, last - bend]], stroke::RING, marks::copper()), |shape, y| {
        shape.stroke(vec![[TRUNK_X, y - bend - step::HALF], [TRUNK_X, y - bend], [TRUNK_X + 1.0, y - bend + 1.5], [TRUNK_X + bend - 1.5, y - 1.0], [TRUNK_X + bend, y], [end, y]], stroke::RING, marks::copper())
    });
    canvas(shape).pin(Some(0.0), Some(top), None, None).size(HELPER_X, height).a11y_hidden()
}

fn dashed(points: &[[f32; 2]], color: rune::Color) -> Shape {
    let mut shape = Shape::new();
    for (at, from) in points.iter().enumerate() {
        let to = points[(at + 1) % points.len()];
        let length = (to[0] - from[0]).hypot(to[1] - from[1]);
        let dashes = (length / 5.0).round().max(1.0);
        for dash in 0..dashes as usize {
            let point = |t: f32| [from[0] + (to[0] - from[0]) * t, from[1] + (to[1] - from[1]) * t];
            let start = dash as f32 / dashes;
            shape = shape.line(point(start + 0.2 / dashes), point(start + 0.7 / dashes), 1.25, LineCap::Butt, color);
        }
    }
    shape
}

fn offer_face(s: &State, side: f32) -> El {
    let c = &s.theme.c;
    let (near, far, cut) = (1.0, side - 1.0, side * 0.24);
    let outline = [[near + cut, near], [far - cut, near], [far, near + cut], [far, far - cut], [far - cut, far], [near + cut, far], [near, far - cut], [near, near + cut]];
    el().size(side, side).center().a11y_hidden()
        .child(canvas(dashed(&outline, c.ink_muted)).pin(Some(0.0), Some(0.0), None, None).size(side, side))
        .child(icon(&icons::PLUS, 16.0).color(c.ink_muted))
}

fn make_offered(s: &mut State, path: PathBuf) {
    let id = act::add_bot(s, stem(&path), path);
    open_row(s, &id);
}

fn offer_row(s: &State, path: &Path) -> El {
    let c = &s.theme.c;
    let name = format!("A bot for {}", stem(path));
    let team = "With Schematic, Parts, Layout and Reviewer";
    let path = path.to_owned();
    pressable_row(s, "bot-offer".into(), None, OFFER_H).px(step::S2).gap(step::S2H).label(format!("{name}. {team}"))
        .child(offer_face(s, FACE))
        .child(col().min_w(0.0).grow(1.0).gap(step::HALF)
            .child(Cut::Tail.text(name).font(ty::BODY_MEDIUM).color(c.ink).max_lines(1).min_w(0.0))
            .child(text(team).font(ty::LABEL).color(c.ink_muted).max_lines(2).wrap()))
        .on_press(move |s: &mut State| make_offered(s, path.clone()))
}

fn head_row(s: &State, head: &Head) -> El {
    let c = &s.theme.c;
    let (name, project) = match head {
        Head::Project(path) => (stem(path), Some(path)),
        Head::Specialists => ("Specialists".into(), None),
        Head::Chats => ("Chats".into(), None),
    };
    let open = project.is_some() && project == open_project(s).as_ref();
    let add = project.map(|path| {
        let (label, path) = (format!("New bot for {name}"), path.clone());
        icon_button(c, format!("group-add-{name}"), &icons::PLUS, space::ICON_BUTTON, false)
            .role("button").label(&label).help(label).group_opacity(0.0, 1.0)
            .on_press(move |s: &mut State| {
                let id = act::add_bot(s, format!("{} 2", stem(&path)), path.clone());
                act::go(s, Here::Page(id));
            })
    });
    let key = project.map(|path| path.to_string_lossy().into_owned());
    col().pt(HEAD_GAP).w_full()
        .child(row().h(HEAD_H).px(step::S2).gap(step::S1H).items_center().hover_group()
            .child(Cut::Tail.text(name.clone()).font(ty::LABEL_STRONG).color(c.ink_muted).max_lines(1).min_w(0.0).shrink())
            .children(open.then(|| el().size(size::DOT, size::DOT).radius(radius::FULL).fill(c.ink_muted).label("Open in this window")))
            .child(spacer())
            .children(add)
            .children(key.and_then(|key| over_line(s, &key))))
}

fn found_row(s: &State, id: &str) -> El {
    let c = &s.theme.c;
    let Some(chat) = s.bots.chats.iter().find(|chat| chat.id == id) else { return el() };
    let bot = s.bots.name(&chat.bot).to_owned();
    let id = id.to_owned();
    pressable_row(s, format!("chat-row-{id}"), None, BOT_H).px(step::S2).gap(step::S2H).label(format!("{}. {bot}", chat.title))
        .child(faces::face(s, &chat.bot, FACE))
        .child(col().min_w(0.0).grow(1.0).gap(step::HALF)
            .child(Cut::Tail.text(chat.title.clone()).font(ty::BODY_MEDIUM).color(c.ink).max_lines(1).min_w(0.0))
            .child(Cut::Tail.text(bot).font(ty::LABEL).color(c.ink_muted).max_lines(1).min_w(0.0)))
        .on_press(move |s: &mut State| act::open_chat(s, &id))
}

fn rows(s: &State) -> Vec<El> {
    let items = items(s);
    if items.is_empty() {
        return vec![text("No bot or chat has that name.").font(ty::BODY).color(s.theme.c.ink_muted).px(step::S2).pt(step::S3).wrap()];
    }
    let mut out = Vec::new();
    let mut at = 0;
    while at < items.len() {
        let helping = items[at..].iter().take_while(|item| matches!(item, Item::Helper { .. } | Item::More { .. })).count();
        if helping > 0 {
            let block = items[at..at + helping].iter().map(|item| match item {
                Item::Helper { bot, chat, member } => helper_row(s, bot, chat, member),
                Item::More { bot, chat, count } => more_row(s, bot, chat, *count),
                _ => el(),
            });
            out.push(col().w_full().child(trace(helping)).children(block));
            at += helping;
            continue;
        }
        out.push(match &items[at] {
            Item::Offer(path) => offer_row(s, path),
            Item::Head(head) => head_row(s, head),
            Item::Bot(id) => bot_row(s, id),
            Item::Found(chat) => found_row(s, chat),
            Item::Helper { .. } | Item::More { .. } => el(),
        });
        at += 1;
    }
    out
}

fn search(s: &State) -> El {
    let c = &s.theme.c;
    let input = &s.bots.list.search;
    let field = text_input(input, ty::BODY).key("list-search").label("Search bots and chats")
        .color(c.ink).placeholder("Search bots and chats", c.ink_muted).caret(c.ink, c.accent_wash)
        .on_edit(edit_access(|s: &mut State| &mut s.bots.list.search)).grow(1.0).min_w(0.0)
        .on_key(|s: &mut State, ev, tx| match ev.key {
            Key::Escape if !s.bots.list.search.text.is_empty() => {
                s.bots.list.search = TextEdit::default();
                true
            }
            Key::Down => {
                if let Some(first) = items(s).iter().find_map(Item::key) {
                    tx.focus(first, true);
                }
                true
            }
            _ => false,
        });
    row().mx(step::S3).h(32.0).px(step::S2H).gap(step::S2).items_center().radius(radius::FIELD).fill(c.well)
        .child(icon(&glyphs::SEARCH, 14.0).color(c.ink_muted))
        .child(field)
        .children((!input.text.is_empty()).then(|| icon_button(c, "list-search-clear".into(), &glyphs::CLOSE, space::ICON_BUTTON, false)
            .role("button").label("Clear search").help("Clear search").on_press(|s: &mut State| s.bots.list.search = TextEdit::default())))
}

fn troubled(s: &State) -> bool {
    s.bots.accounts.iter().any(|account| matches!(account.standing, Standing::SignedOut | Standing::Limit))
}

fn to_editor(s: &mut State) {
    s.run(Action::AgentWorkspace);
    s.bots.shown = false;
}

struct Foot {
    key: &'static str,
    mark: &'static Icon,
    name: &'static str,
    press: fn(&mut State),
}

const FOOT: [Foot; 3] = [
    Foot { key: "list-history", mark: &HISTORY, name: "All chats", press: |s| act::go(s, Here::History) },
    Foot { key: "list-accounts", mark: &icons::PLUGIN, name: "Accounts", press: |s| act::go(s, Here::Accounts) },
    Foot { key: "list-editor", mark: &icons::COLUMNS, name: "Editor", press: to_editor },
];

fn foot(s: &State, small: bool) -> El {
    let c = &s.theme.c;
    let keys = s.keymap.caps(Action::AgentWorkspace);
    let lines = FOOT.iter().map(|entry| {
        let trouble = entry.key == "list-accounts" && troubled(s);
        let editor = entry.key == "list-editor";
        let here = matches!((&s.bots.here, entry.key), (Here::History, "list-history") | (Here::Accounts, "list-accounts"));
        let label = if trouble { format!("{}. An account needs attention", entry.name) } else { entry.name.to_owned() };
        let dot = trouble.then(|| el().size(size::DOT, size::DOT).radius(radius::FULL).fill(c.warning).a11y_hidden());
        let line = row().key(entry.key).h(32.0).items_center().radius(radius::ROW).hover(c.hover).press(c.pressed)
            .cursor(Cursor::Pointer).focusable(true).role("button").label(label)
            .on_press(entry.press);
        let line = if here { line.fill(c.active) } else { line };
        if small {
            let line = line.w(32.0).justify_center().help(entry.name).help_side(rune::Side::Right)
                .child(icon(entry.mark, 16.0).color(c.ink))
                .children(dot.map(|dot| dot.pin(None, None, Some(step::S1), Some(step::S1))));
            return if editor { line.help_keys(keys.clone()) } else { line };
        }
        line.px(step::S2).gap(step::S2H)
            .child(icon(entry.mark, 16.0).color(c.ink_muted))
            .child(text(entry.name).font(ty::BODY).color(c.ink))
            .child(spacer())
            .children(dot)
            .children(editor.then(|| chrome::caps(c, &keys)))
    });
    let lines = col().padding(step::S3).gap(step::HALF).border_sides([0.5, 0.0, 0.0, 0.0], c.rule).children(lines);
    if small { lines.items_center() } else { lines }
}

fn small_face(s: &State, id: &str) -> El {
    let c = &s.theme.c;
    let Some(bot) = s.bots.bot(id) else { return el() };
    let line = second_line(s, bot);
    let words = if line.asks { format!("Needs you: {}", line.words) } else { line.words };
    let mark = if line.asks { Some(c.warning) } else { unread(s, id).then_some(c.accent) };
    let tip = format!("{}. {words}", bot.name);
    let press = id.to_owned();
    let face = pressable_row(s, format!("bot-row-{id}"), None, SMALL_H).w(SMALL_H).justify_center().label(&tip).help(tip).help_side(rune::Side::Right)
        .child(face_of(s, id, 32.0))
        .children(mark.map(|color| el().pin(None, None, Some(step::HALF), Some(step::HALF)).size(11.0, 11.0).center().radius(radius::FULL).fill(c.ground).a11y_hidden()
            .child(el().size(7.0, 7.0).radius(radius::FULL).fill(color))))
        .on_press(move |s: &mut State| open_row(s, &press));
    if chosen(s) == Some(id) { face.fill(c.active) } else { face }
}

fn faces_only(s: &State) -> El {
    let c = &s.theme.c;
    let divider = || el().w(32.0).h(1.0).my(step::S1).fill(c.rule).a11y_hidden();
    let shown = items(s).into_iter().filter_map(|item| match item {
        Item::Head(_) => Some(divider()),
        Item::Bot(id) => Some(small_face(s, &id)),
        Item::Offer(path) => {
            let tip = format!("A bot for {}", stem(&path));
            Some(pressable_row(s, "bot-offer".into(), None, SMALL_H).w(SMALL_H).justify_center().label(&tip).help(tip).help_side(rune::Side::Right)
                .child(offer_face(s, 32.0))
                .on_press(move |s: &mut State| make_offered(s, path.clone())))
        }
        _ => None,
    });
    scrolled(col().key("list-bots").min_h(0.0).grow(1.0).items_center().gap(step::S2).pt(step::S2)).children(shown)
}

fn step_order(s: &State, id: &str, by: isize) -> Option<String> {
    let bot = s.bots.bot(id)?;
    let peers: Vec<&Bot> = ordered(s).into_iter().filter(|other| group(other) == group(bot)).collect();
    let at = peers.iter().position(|other| other.id == id)?;
    peers.get(at.checked_add_signed(by)?).map(|other| other.id.clone())
}

fn menu_item(s: &State, key: &str, name: &str, bot: &str, act: impl Fn(&mut State, &str) + 'static) -> El {
    let c = &s.theme.c;
    let bot = bot.to_owned();
    let own = key.to_owned();
    row().key(key.to_owned()).h(space::ROW_H).px(space::ROW_PAD).items_center().radius(radius::ROW)
        .hover(c.hover).press(c.pressed).cursor(Cursor::Pointer).focusable(true).role("button").label(name)
        .child(text(name).font(ty::BODY).color(c.ink))
        .on_key(move |s: &mut State, ev, tx| {
            match ev.key {
                Key::Escape => {
                    if let Some(bot) = s.bots.list.menu.take() {
                        tx.focus(format!("bot-row-{bot}"), true);
                    }
                }
                Key::Up | Key::Down => {
                    let by = if ev.key == Key::Down { 1 } else { MENU.len() - 1 };
                    let at = MENU.iter().position(|item| *item == own).unwrap_or_default();
                    tx.focus(MENU[(at + by) % MENU.len()], true);
                }
                _ => return false,
            }
            true
        })
        .on_press(move |s: &mut State| {
            s.bots.list.menu = None;
            act(s, &bot);
        })
}

fn menu(s: &State) -> Vec<El> {
    let c = &s.theme.c;
    let Some(bot) = s.bots.list.menu.as_deref().and_then(|id| s.bots.bot(id)) else { return Vec::new() };
    let id = &bot.id;
    let shift = |key: &str, name: &str, by: isize| {
        let other = step_order(s, id, by);
        let enabled = other.is_some();
        let item = menu_item(s, key, name, id, move |s, id| {
            if let Some(other) = &other {
                drop_on(s, id, &format!("bot-row-{other}"), by > 0);
            }
        });
        if enabled { item } else { chrome::disabled_with(item, None) }
    };
    let catcher = el().key("list-menu-catcher").pin(Some(0.0), Some(0.0), None, None).size(8000.0, 8000.0).raise().a11y_hidden()
        .on_press(|s: &mut State| s.bots.list.menu = None)
        .on_secondary_press(|s: &mut State, _, _| s.bots.list.menu = None);
    let card = chrome::surface(c).key("list-menu").anchored(format!("bot-row-{id}"), rune::Side::Bottom, rune::Align::End, step::S1).raise()
        .w(180.0).padding(step::S1).gap(step::HALF).role("menu").label(format!("Actions for {}", bot.name))
        .child(menu_item(s, "list-menu-open", "Open", id, open_row))
        .child(menu_item(s, "list-menu-edit", "Edit bot", id, |s, id| act::go(s, Here::Page(id.to_owned()))))
        .child(menu_item(s, "list-menu-new", "New chat", id, |s, id| {
            let project = s.bots.bot(id).and_then(|bot| bot.project.clone());
            act::go(s, Here::New { bot: id.to_owned(), project });
        }))
        .child(el().h(1.0).mx(space::ROW_PAD).my(step::HALF).fill(c.rule).a11y_hidden())
        .child(shift("list-menu-up", "Move up", -1))
        .child(shift("list-menu-down", "Move down", 1));
    vec![catcher, card]
}

pub(super) fn view(s: &State, width: f32, leading: f32) -> El {
    let c = &s.theme.c;
    let small = width < 180.0;
    let drawer = s.bots.drawer;
    let collapse = icon_button(c, "list-collapse".into(), &icons::SIDEBAR, space::ICON_BUTTON, false)
        .role("button").label(if drawer { "Close the list" } else if small { "Show names" } else { "Hide names" })
        .help(if drawer { "Close the list" } else if small { "Show names" } else { "Hide names" })
        .on_press(|s: &mut State| {
            if s.bots.drawer { s.bots.drawer = false; } else { s.bots.small = !s.bots.small; }
        });
    let add = icon_button(c, "list-new".into(), &icons::PLUS, space::ICON_BUTTON, false)
        .role("button").label("New bot").help("New bot")
        .on_press(|s: &mut State| act::go(s, Here::Page(String::new())));
    let head = row().h(BAR_H).items_center().window_drag();
    let top = if !small {
        col().child(head.pl(leading).pr(step::S3).gap(step::S1).child(spacer()).child(collapse).child(add))
    } else if leading > width / 2.0 {
        col().items_center().child(head).child(collapse)
    } else {
        col().child(head.justify_center().child(collapse))
    };
    let list = col().key("bots-list").pin(Some(0.0), Some(0.0), None, Some(0.0)).w(width).fill(c.ground)
        .border_sides([0.0, 0.5, 0.0, 0.0], c.rule).child(top);
    if small {
        return list.child(faces_only(s)).child(foot(s, true));
    }
    list.child(search(s))
        .child(scrolled(col().key("list-bots").min_h(0.0).min_w(0.0).grow(1.0).px(step::S2).pt(step::S2).gap(step::HALF)).children(rows(s)))
        .child(foot(s, false))
        .children(menu(s))
}
