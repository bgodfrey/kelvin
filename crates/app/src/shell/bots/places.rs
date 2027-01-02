use std::path::Path;

use kelvin_ax::crew::Phase;
use rune::{Cursor, El, TextEdit, Tx, col, edit_access, el, icon, row, spacer, text, text_input};
use rune_kit::glyphs;

use super::{Account, Chat, Here, Side, Standing, State, act, busy, faces, last_at, member_name, programs};
use kelvin_ax::programs::{accounts, agents::Like, install};
use super::setup;
use crate::shell::agentbar::view::mark_icon;
use crate::shell::chrome::{Cut, Weight, button, button_if, icon_button, pressable, scrolled};
use crate::shell::feedback::Kind;
use crate::shell::frame::BAR_H;
use crate::shell::icons;
use crate::theme::{radius, space, step, stroke, text as ty};

const COLUMN: f32 = 640.0;
const TOP: f32 = 40.0;
const ACCOUNT_ROW: f32 = 56.0;
const CHAT_ROW: f32 = 48.0;
const UNDO_SECONDS: f64 = 5.0;
const DAY: u64 = 86_400;
const LIMITS: &str = "Kelvin cannot limit what this program does outside Kelvin.";

#[derive(Default)]
pub struct Own {
    query: TextEdit,
    pub(super) removed: Option<Removed>,
    adding: Option<Adding>,
    name: TextEdit,
    command: TextEdit,
    problem: Option<String>,
}

pub(super) struct Removed {
    at: usize,
    pub(super) chat: Chat,
    pub(super) until: f64,
}

#[derive(Clone, Copy, PartialEq)]
enum Adding {
    Choosing,
    Named(Like),
    Missing(Like),
    Other,
}

fn word_button(s: &State, key: impl Into<String>, words: &str, style: rune::TextStyle, muted: bool) -> El {
    let c = &s.theme.c;
    pressable(row().key(key.into()).h(space::ICON_BUTTON).min_w(0.0).shrink().px(step::S1).items_center().radius(radius::ROW), c)
        .cursor(Cursor::Pointer).focusable(true).focus_ring(stroke::RING, 1.0, c.focus_ring)
        .role("button").label(words.to_owned())
        .child(Cut::Tail.text(words).font(style).color(if muted { c.ink_muted } else { c.ink }).max_lines(1).min_w(0.0).shrink())
}

fn title(s: &State, words: &str) -> El {
    Cut::Tail.text(words).font(ty::BODY_STRONG).color(s.theme.c.ink).max_lines(1).min_w(0.0).shrink().px(step::S1)
}

fn bot_button(s: &State, bot: &str) -> El {
    let page = bot.to_owned();
    word_button(s, "bots-head-bot", s.bots.name(bot), ty::BODY_STRONG, false)
        .help("Open this bot")
        .on_press(move |s: &mut State| act::go(s, Here::Page(page.clone())))
}

fn named(s: &State, chat: &Chat, member: &str) -> String {
    chat.crew.member(member).map_or_else(|| member.to_owned(), |known| member_name(s, known))
}

fn path(s: &State, chat: &Chat, member: &str) -> Vec<El> {
    let c = &s.theme.c;
    let mut above = Vec::new();
    let mut next = chat.crew.member(member).and_then(|member| member.parent.as_deref());
    while let Some(parent) = next.and_then(|name| chat.crew.member(name)) {
        above.push(parent.seat.name.clone());
        next = parent.parent.as_deref();
    }
    let slash = || text("/").font(ty::BODY).color(c.ink_muted).a11y_hidden();
    let mut parts = Vec::new();
    for name in above.into_iter().rev() {
        let words = if parts.is_empty() { s.bots.name(&chat.bot).to_owned() } else { named(s, chat, &name) };
        parts.push(word_button(s, format!("bots-head-up-{name}"), &words, ty::BODY, true)
            .on_press(move |s: &mut State| act::open_member(s, &name)));
        parts.push(slash());
    }
    parts.push(title(s, &named(s, chat, member)));
    parts
}

fn tool(s: &State, key: &str, glyph: &'static rune::Icon, words: &str) -> El {
    icon_button(&s.theme.c, key.to_owned(), glyph, space::ICON_BUTTON, false).role("button").label(words.to_owned()).help(words)
}

pub(super) fn head(s: &State, room: f32, leading: f32) -> El {
    let c = &s.theme.c;
    let narrow = s.ui.window_size[0] < super::PHONE;
    let drawer = narrow.then(|| tool(s, "bots-head-drawer", &icons::SIDEBAR, "Show bots").on_press(|s: &mut State| s.bots.drawer = true));
    let mut left: Vec<El> = Vec::new();
    let mut fresh = None;
    match &s.bots.here {
        Here::New { bot, project } => {
            left.push(faces::face(s, bot, 24.0));
            left.push(title(s, s.bots.name(bot)));
            let open = s.engine.as_ref().and_then(|engine| engine.project.as_ref()).map(|project| &project.path);
            if let Some(path) = project.as_ref().or(open).filter(|path| path.extension().is_some_and(|ext| ext == "kicad_pro" || ext == "kelvin-assembly")) {
                let name = path.file_stem().unwrap_or_default().to_string_lossy();
                let (label, hint, next) = if project.is_some() {
                    (format!("Working on {name}"), "Start a separate project instead", None)
                } else {
                    (format!("Use {name}"), "Work on the open project", Some(path.clone()))
                };
                left.push(word_button(s, "bots-project", &label, ty::LABEL_STRONG, false).help(hint)
                    .on_press(move |s: &mut State| {
                        if let Here::New { project, .. } = &mut s.bots.here { project.clone_from(&next); }
                    }));
            }
        }
        Here::Chat { member, .. } => {
            if let Some(chat) = s.bots.chat() {
                let lead = chat.crew.lead().is_none_or(|lead| lead.seat.name == *member);
                let face = chat.crew.member(member).map_or(chat.bot.as_str(), |member| member.seat.bot.as_str());
                left.push(faces::face(s, if lead { &chat.bot } else { face }, 24.0));
                if lead {
                    left.push(bot_button(s, &chat.bot));
                    if room >= 420.0 {
                        left.push(Cut::Tail.text(&chat.title).font(ty::BODY).color(c.ink_muted).max_lines(1).w(0.0).grow(1.0).min_w(0.0));
                    }
                } else {
                    left.extend(path(s, chat, member));
                }
                fresh = Some((chat.bot.clone(), chat.project.clone()));
            }
        }
        Here::Page(bot) => {
            let name = if bot.is_empty() { "New bot" } else { s.bots.name(bot) };
            left.push(title(s, name));
            fresh = s.bots.bot(bot).map(|known| (known.id.clone(), known.project.clone()));
        }
        Here::Accounts => left.push(title(s, "Accounts")),
        Here::History => left.push(title(s, "All chats")),
    }
    let new = fresh.map(|(bot, project)| {
        tool(s, "bots-head-new", &icons::PLUS, "New chat").on_press(move |s: &mut State| act::go(s, Here::New { bot: bot.clone(), project: project.clone() }))
    });
    let closed = s.bots.side.is_none();
    let crew = (closed && s.bots.chat().is_some_and(|chat| chat.crew.members().count() > 1))
        .then(|| tool(s, "bots-head-crew", &icons::BRANCH, "Show the crew").on_press(|s: &mut State| act::side(s, Side::Crew)));
    let design = (closed && (s.engine.is_some() || super::preview::available(s)) && s.bots.chat().is_some())
        .then(|| tool(s, "bots-head-design", &icons::PACKAGE, "Show the design").on_press(|s: &mut State| act::side(s, Side::Design)));
    row().key("bots-head").h(BAR_H).pl(leading).pr(step::S3).gap(step::S2).items_center().window_drag()
        .border_sides([0.0, 0.0, 0.5, 0.0], c.rule)
        .children(drawer)
        .child(row().min_w(0.0).grow(1.0).shrink().gap(step::S1H).items_center().children(left))
        .children(new)
        .children(crew)
        .children(design)
}

fn column(key: &'static str, width: f32, children: Vec<El>) -> El {
    scrolled(col().key(key).grow(1.0).min_h(0.0).items_center())
        .child(col().w((width - 2.0 * step::S4).clamp(0.0, COLUMN)).pt(TOP).pb(step::S6).children(children))
}

fn and_list(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

fn page_of(like: Like) -> &'static str {
    match like {
        Like::Claude => "https://claude.com/product/claude-code",
        Like::Codex => "https://developers.openai.com/codex/cli",
        Like::Droid => "https://factory.ai",
        Like::OpenCode => "https://opencode.ai",
        Like::Acp => "https://agentclientprotocol.com",
    }
}

impl Own {
    pub(super) fn installed(&mut self, like: Like) {
        if self.adding == Some(Adding::Missing(like)) { self.adding = None; }
    }

    pub(super) fn look_for(&mut self, like: Like) {
        self.adding = Some(Adding::Missing(like));
    }
}

fn missing(s: &State, like: Like) -> El {
    row().gap(step::S3).flex_wrap().items_center().pt(step::S3).child(get_it(s, like))
}

pub(in crate::shell) fn install_choices(s: &State) -> El {
    col().gap(step::S2).children(Like::ALL.into_iter().filter(|like| !s.agent_bar.agents.iter().any(|agent| agent.like == *like)).map(|like| get_it(s, like)))
}

fn get_it(s: &State, like: Like) -> El {
    let kit = &s.theme.kit;
    let setup = &s.bots.setup;
    let site = install::site(like);
    let label = |words: &str| text(words).font(ty::LABEL).color(s.theme.c.ink_muted).wrap().min_w(0.0).shrink();
    let line = row().gap(step::S2).flex_wrap().items_center();
    if setup.installing == Some(like) {
        return line.child(label(&format!("Installing {} from {site}…", like.shown())))
            .child(button(kit, "install-stop", "Stop", Weight::Secondary).on_press(setup::stop));
    }
    let error = setup.failed.as_ref().filter(|(failed, _)| *failed == like);
    let name = if like == Like::Claude { "Claude Code" } else { like.shown() };
    let words = if error.is_some() { "Try again".to_owned() } else { format!("Install {name}") };
    let action = button_if(kit, format!("bots-get-{}", like.shown()), &words, Weight::Secondary, !setup::busy(s))
        .on_press(move |s: &mut State| setup::start(s, Some(like)));
    if let Some((_, problem)) = error {
        return line.child(label(problem)).child(action)
            .child(button(kit, "install-help", "Installation help", Weight::Secondary).on_press_tx(move |s, tx| open_page(s, tx, like)));
    }
    line.child(label(site)).child(action)
}

fn open_page(s: &mut State, tx: &mut Tx, like: Like) {
    let page = page_of(like);
    if tx.open_url(page).is_err() {
        s.say(Kind::Info, "Could not open the page", format!("Open {page} in your browser."));
    }
}

fn sign_in(s: &mut State, tx: &mut Tx, key: &str) {
    let Some(account) = s.bots.account(key) else { return };
    let (name, like) = (account.name.clone(), account.like);
    let agents = &s.bots.found.agents;
    let agent = agents.iter().find(|agent| agent.key() == key).or_else(|| agents.iter().find(|agent| Some(agent.like) == like));
    match agent.and_then(accounts::sign_in) {
        Some(command) => {
            tx.copy(command);
            s.say(Kind::Info, format!("Command copied for {name}"), "Paste it in a terminal and finish signing in.");
        }
        None => s.say(Kind::Info, format!("Sign in to {name}"), "Open its own program in a terminal and sign in there."),
    }
}

fn entry_row(s: &State, key: String, mark: El, name: &str, detail: Option<String>, state: Option<El>) -> El {
    let c = &s.theme.c;
    row().key(key).min_h(ACCOUNT_ROW).gap(step::S3).items_center().border_sides([0.0, 0.0, 0.5, 0.0], c.rule)
        .child(mark)
        .child(col().grow(1.0).min_w(0.0)
            .child(Cut::Tail.text(name).font(ty::BODY_MEDIUM).color(c.ink).max_lines(1))
            .children(detail.map(|detail| Cut::Tail.text(detail).font(ty::LABEL).color(c.ink_muted).max_lines(1))))
        .children(state)
}

fn account_row(s: &State, account: &Account) -> El {
    let c = &s.theme.c;
    let names: Vec<&str> = account.models.iter().map(|model| model.name.as_str()).collect();
    let word = |words: &str, color| text(words).font(ty::LABEL).color(color);
    let state = match account.standing {
        _ if !account.allowed => {
            let key = account.key.clone();
            let action = if account.like == Some(Like::Acp) { "Allow" } else { "Enable" };
            button(&s.theme.kit, format!("bots-allow-{key}"), action, Weight::Secondary)
                .label(format!("{action} {}", account.name))
                .on_press(move |s: &mut State| programs::enable(s, &key, true))
        }
        Standing::Unchecked if s.bots.found.checking => word("Checking…", c.ink_muted),
        Standing::Unchecked if account.like.is_none() || account.like != s.bots.setup.installed => el(),
        Standing::Ready if matches!(account.like, Some(Like::Codex | Like::Claude)) => word("Signed in", c.ink_muted),
        Standing::Ready => word("Ready", c.ink_muted),
        Standing::Limit => word("Limit reached", c.warning),
        Standing::SignedOut | Standing::Unchecked => {
            let key = account.key.clone();
            button(&s.theme.kit, format!("bots-sign-in-{key}"), "Sign in", Weight::Secondary)
                .label(format!("Sign in to {}", account.name))
                .on_press_tx(move |s: &mut State, tx| sign_in(s, tx, &key))
        }
        Standing::Missing => row().gap(step::S3).items_center().child(word("Not installed", c.ink_muted)).children(account.like.map(|like| get_it(s, like))),
    };
    let state = if account.allowed && account.like.is_some() && account.standing != Standing::Missing {
        let key = account.key.clone();
        let busy = s.agent_bar.running.is_some() || s.bots.chats.iter().any(|chat| !kelvin_ax::crew::at_rest(&chat.crew));
        let disable = button(&s.theme.kit, format!("bots-disable-{key}"), "Disable", Weight::Secondary)
            .label(format!("Disable {} in Kelvin", account.name)).disabled(busy)
            .help(if busy { "Wait for all agents to finish" } else { "Hide this account in Kelvin and keep its sign-in" })
            .on_press(move |s: &mut State| programs::enable(s, &key, false));
        row().items_center().gap(step::S2).child(state).child(disable)
    } else { state };
    let line = entry_row(s, format!("bots-account-{}", account.key), mark_icon(c, account.like, 24.0), &account.name, Some(and_list(&names)), Some(state));
    if account.allowed || account.like != Some(Like::Acp) { return line; }
    col().child(line).child(text(LIMITS).font(ty::LABEL).color(c.ink_muted).wrap().py(step::S2))
}

fn choose(s: &mut State, tx: &mut Tx, like: Like) {
    let installed = s.bots.accounts.iter().any(|account| account.like == Some(like) && account.standing != Standing::Missing);
    if !installed {
        s.bots.places.look_for(like);
    } else if like == Like::Droid {
        s.bots.places.adding = None;
        s.say(Kind::Info, "Droid keeps one account", "Sign in to another one from Droid itself.");
    } else {
        s.bots.places.adding = Some(Adding::Named(like));
        s.bots.places.name = TextEdit::default();
        s.bots.places.problem = None;
        tx.focus("bots-account-name", false);
    }
}

fn add_named(s: &mut State, like: Like) {
    let name = s.bots.places.name.text.trim().to_owned();
    if name.is_empty() { return; }
    let Some(home) = &s.bots.store.home else {
        s.bots.places.problem = Some("Kelvin has no folder for accounts here.".to_owned());
        return;
    };
    match accounts::add(&home.config, &home.dirs, like, &name) {
        Ok(_) => {
            programs::scan(s);
            s.bots.places.adding = None;
        }
        Err(error) => {
            s.bots.places.problem = Some(match error.kind() {
                std::io::ErrorKind::AlreadyExists => "Choose a different name for this account.".to_owned(),
                std::io::ErrorKind::InvalidInput => "Use letters, numbers, spaces, hyphens or underscores.".to_owned(),
                _ => format!("Could not add the account. {error}"),
            });
        }
    }
}

fn add_other(s: &mut State) {
    let own = &s.bots.places;
    let (name, command) = (own.name.text.trim().to_owned(), own.command.text.trim().to_owned());
    if name.is_empty() || command.is_empty() { return; }
    match programs::add_other(&s.bots, &name, &command) {
        Ok(()) => {
            programs::scan(s);
            s.bots.places.adding = None;
        }
        Err(problem) => s.bots.places.problem = Some(problem),
    }
}

fn field(s: &State, key: &'static str, label: &str, hint: &str, value: &TextEdit, access: fn(&mut State) -> &mut TextEdit) -> El {
    let c = &s.theme.c;
    let edge = if value.focused { c.ink_muted } else { c.edge };
    row().min_w(0.0).grow(1.0).h(space::PRIMARY_H).px(step::S2H).items_center().border(1.0, edge).radius(radius::CONTROL)
        .child(text_input(value, ty::BODY).key(key).label(label).placeholder(hint, c.ink_muted).color(c.ink)
            .caret(c.ink, c.accent_wash).min_w(0.0).grow(1.0).on_edit(edit_access(access)))
}

fn adding(s: &State) -> El {
    let c = &s.theme.c;
    let kit = &s.theme.kit;
    let own = &s.bots.places;
    let toggle = row().pt(step::S3).child(button(kit, "bots-account-add", "Add an account", Weight::Secondary)
        .expanded(own.adding.is_some())
        .on_press_tx(|s: &mut State, tx| {
            tx.instant();
            s.bots.places.problem = None;
            s.bots.places.adding = s.bots.places.adding.is_none().then_some(Adding::Choosing);
        }));
    let choices = own.adding.map(|adding| {
        let known = Like::ALL.into_iter().filter(|_| !s.bots.accounts.is_empty())
            .map(|like| (Adding::Named(like), like.shown()));
        row().flex_wrap().gap(step::S2).pt(step::S3).children(known.chain([(Adding::Other, "Another agent")]).map(|(choice, words)| {
            button(kit, format!("bots-add-{words}"), words, Weight::Secondary).checked(adding == choice || matches!((adding, choice), (Adding::Missing(missing), Adding::Named(like)) if missing == like))
                .on_press_tx(move |s: &mut State, tx| {
                    tx.instant();
                    if let Adding::Named(like) = choice {
                        choose(s, tx, like);
                    } else {
                        s.bots.places.adding = Some(choice);
                        s.bots.places.name = TextEdit::default();
                        s.bots.places.problem = None;
                        tx.focus("bots-account-name", false);
                    }
                })
        }))
    });
    let form = match own.adding {
        Some(Adding::Named(like)) => Some(row().gap(step::S2).items_center().pt(step::S3)
            .child(field(s, "bots-account-name", "Account name", "Work or Personal", &own.name, |s| &mut s.bots.places.name))
            .child(button_if(kit, "bots-account-create", "Add", Weight::Primary, !own.name.text.trim().is_empty()).on_press(move |s: &mut State| add_named(s, like)))),
        Some(Adding::Other) => {
            let ready = !own.name.text.trim().is_empty() && !own.command.text.trim().is_empty();
            Some(col().gap(step::S2).pt(step::S3)
                .child(row().gap(step::S2).items_center()
                    .child(field(s, "bots-account-name", "Name", "Name", &own.name, |s| &mut s.bots.places.name))
                    .child(field(s, "bots-account-command", "Command", "gemini --acp", &own.command, |s| &mut s.bots.places.command))
                    .child(button_if(kit, "bots-account-create", "Add", Weight::Primary, ready).on_press(add_other)))
                .child(text("Any program that speaks the Agent Client Protocol works.").font(ty::LABEL).color(c.ink_muted).wrap())
                .child(text(LIMITS).font(ty::LABEL).color(c.ink_muted).wrap()))
        }
        Some(Adding::Missing(like)) => Some(missing(s, like)),
        _ => None,
    };
    col().child(toggle).children(choices).children(form)
        .children(own.problem.as_ref().map(|problem| text(problem).font(ty::LABEL).color(c.error).wrap().pt(step::S2)))
}

pub(super) fn accounts(s: &State, width: f32) -> El {
    let c = &s.theme.c;
    let mut children: Vec<El> = Vec::new();
    if s.bots.accounts.is_empty() {
        children.push(text("Install an agent to get started.").font(ty::HEADING).color(c.ink).wrap().pb(step::S3));
        children.extend(Like::ALL.into_iter().map(|like| {
            entry_row(s, format!("bots-program-{}", like.shown()), mark_icon(c, Some(like), 24.0), like.shown(), None, Some(get_it(s, like)))
        }));
    } else {
        children.extend(s.bots.accounts.iter().map(|account| account_row(s, account)));
    }
    children.push(adding(s));
    column("bots-accounts", width, children)
}

fn day(now: u64, at: u64) -> &'static str {
    match (now / DAY).saturating_sub(at / DAY) {
        0 => "Today",
        1 => "Yesterday",
        2..7 => "This week",
        _ => "Earlier",
    }
}

fn standing(chat: &Chat) -> (&'static str, bool) {
    if chat.held || chat.crew.for_person().is_some() {
        ("Needs you", true)
    } else if chat.crew.members().any(|member| busy(&member.phase)) {
        ("Working", false)
    } else if chat.crew.lead().is_some_and(|lead| matches!(lead.phase, Phase::Done | Phase::Short)) {
        ("Finished", false)
    } else {
        ("Stopped", false)
    }
}

fn matches(chat: &Chat, query: &str) -> bool {
    chat.title.to_lowercase().contains(query) || chat.crew.messages().iter().any(|message| message.text.to_lowercase().contains(query))
}

fn remove(s: &mut State, id: &str) {
    if let Some(at) = s.bots.chats.iter().position(|chat| chat.id == id) {
        s.bots.places.removed = Some(Removed { at, chat: s.bots.chats.remove(at), until: s.ui.now + UNDO_SECONDS });
    }
}

fn restore(s: &mut State) {
    if let Some(Removed { at, chat, .. }) = s.bots.places.removed.take() {
        let at = at.min(s.bots.chats.len());
        s.bots.chats.insert(at, chat);
    }
}

fn chat_row(s: &State, chat: &Chat) -> El {
    let c = &s.theme.c;
    let (state, needs) = standing(chat);
    let project = chat.project.as_deref().and_then(Path::file_stem).and_then(|stem| stem.to_str());
    let spoken = [Some(chat.title.as_str()), project, Some(state)].into_iter().flatten().collect::<Vec<_>>().join(", ");
    let detail = row().gap(step::S1H).min_w(0.0)
        .children(project.map(|project| Cut::Tail.text(project).font(ty::LABEL).color(c.ink_muted).max_lines(1).min_w(0.0).shrink()))
        .children(project.map(|_| text("·").font(ty::LABEL).color(c.ink_muted).a11y_hidden()))
        .child(text(state).font(ty::LABEL).color(if needs { c.warning } else { c.ink_muted }));
    let (open, gone) = (chat.id.clone(), chat.id.clone());
    let face = pressable(row().key(format!("bots-chat-{}", chat.id)).min_w(0.0).grow(1.0).h(CHAT_ROW).px(step::S2).gap(step::S3).items_center().radius(radius::ROW), c)
        .cursor(Cursor::Pointer).focusable(true).focus_ring(stroke::RING, -1.0, c.focus_ring)
        .role("button").label(spoken)
        .child(faces::face(s, &chat.bot, 24.0))
        .child(col().min_w(0.0).grow(1.0)
            .child(Cut::Tail.text(&chat.title).font(ty::BODY).color(c.ink).max_lines(1))
            .child(detail))
        .on_press(move |s: &mut State| act::open_chat(s, &open));
    let forget = icon_button(c, format!("bots-forget-{}", chat.id), &icons::REMOVE, space::ICON_BUTTON, false)
        .role("button").label(format!("Remove {}", chat.title)).help("Remove chat")
        .group_opacity(0.0, 1.0)
        .on_press(move |s: &mut State| remove(s, &gone));
    row().key(format!("bots-chat-row-{}", chat.id)).hover_group().gap(step::S1).items_center().child(face).child(forget)
}

fn removed_row(s: &State, chat: &Chat) -> El {
    let c = &s.theme.c;
    row().key("bots-removed").h(CHAT_ROW).px(step::S2).gap(step::S3).items_center().role("status")
        .child(Cut::Tail.text(format!("Removed “{}”", chat.title)).font(ty::LABEL).color(c.ink).max_lines(1).min_w(0.0).shrink())
        .child(spacer())
        .child(button(&s.theme.kit, "bots-restore", "Undo", Weight::Secondary).on_press(restore))
}

pub(super) fn history(s: &State, width: f32) -> El {
    let c = &s.theme.c;
    let own = &s.bots.places;
    if s.bots.chats.is_empty() && own.removed.is_none() {
        return column("bots-history", width, vec![text("Chats will be kept here.").font(ty::BODY).color(c.ink_muted).wrap()]);
    }
    let query = own.query.text.trim().to_lowercase();
    let now = super::now();
    let mut chats: Vec<&Chat> = s.bots.chats.iter().filter(|chat| matches(chat, &query)).collect();
    chats.sort_by_key(|chat| std::cmp::Reverse(last_at(chat)));
    let edge = if own.query.focused { c.ink_muted } else { c.edge };
    let search = row().h(space::CONTROL).px(step::S3).gap(step::S2).items_center().border(1.0, edge).radius(radius::CONTROL)
        .child(icon(&glyphs::SEARCH, 14.0).color(c.ink_muted))
        .child(text_input(&own.query, ty::BODY).key("bots-history-search").label("Find a chat").placeholder("Find a chat", c.ink_muted)
            .color(c.ink).caret(c.ink, c.accent_wash).min_w(0.0).grow(1.0)
            .on_edit(edit_access(|s: &mut State| &mut s.bots.places.query)));
    let mut children = vec![search];
    let gone = own.removed.as_ref().map(|removed| (last_at(&removed.chat), &removed.chat));
    let mut group = "";
    let mut entries: Vec<(u64, &Chat, bool)> = chats.iter().map(|chat| (last_at(chat), *chat, false)).collect();
    if let Some((at, chat)) = gone {
        let place = entries.iter().position(|entry| entry.0 < at).unwrap_or(entries.len());
        entries.insert(place, (at, chat, true));
    }
    if entries.is_empty() {
        children.push(el().pt(step::S4).child(text("No chat has those words.").font(ty::BODY).color(c.ink_muted)));
    }
    for (at, chat, removed) in entries {
        let name = day(now, at);
        if name != group {
            group = name;
            children.push(text(name).font(ty::LABEL_STRONG).color(c.ink_muted).px(step::S2).pt(step::S5).pb(step::S1));
        }
        children.push(if removed { removed_row(s, chat) } else { chat_row(s, chat) });
    }
    column("bots-history", width, children)
}

#[cfg(test)]
mod tests;
