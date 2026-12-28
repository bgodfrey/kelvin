mod account;

use super::super::{Menu, glyph, menus, view::soft};
use kelvin_ax::programs::models::Catalog;
use kelvin_ax::access::Job;
use kelvin_ax::bots::{Bot as Profile, Library, Schedule};
use rune::{El, FileDialogOptions, FileDialogResult, Icon, TextEdit, Tx, auto_grow, col, edit_access, el, icon, row, spacer, text, text_input};

use super::{Bot, Pane, State, editing, open, show, shown, work};
use crate::shell::chrome::{Cut, Weight, button, button_if, scrolled};
use crate::shell::icons;
use crate::theme::{radius, space, step, text as ty};

#[derive(Clone, Copy, PartialEq)]
enum Origin {
    Blank,
    Copy,
    Chat,
    Shared,
    Edit,
}

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Job,
    Memory,
    Activity,
}

pub(super) struct Form {
    item: Profile,
    origin: Origin,
    page: Page,
    name: TextEdit,
    instructions: TextEdit,
    memory: TextEdit,
    log: TextEdit,
    original_memory: String,
    original_log: String,
    access: bool,
    picker: Option<Menu>,
    catalog: Catalog,
    remove: bool,
    problem: Option<String>,
}

fn form(s: &State) -> &Form {
    work(s).form.as_ref().expect("bot settings are open")
}

fn draft(s: &mut State) -> &mut Form {
    editing(s).form.as_mut().expect("bot settings are open")
}

fn library(s: &State) -> Library {
    s.agent_bar.home.as_ref().expect("an open workspace has an agent folder").library()
}

pub(super) fn title(s: &State) -> &'static str {
    match form(s).origin {
        Origin::Blank => "New bot",
        Origin::Copy => "Copy a bot",
        Origin::Chat => "Make a bot from this chat",
        Origin::Shared => "Review a shared bot",
        Origin::Edit => "Bot settings",
    }
}

fn begin(s: &mut State, origin: Origin, shared: Option<Profile>) -> Result<(), String> {
    let bar = &s.agent_bar;
    let chat = &bar.history.active;
    let source = chat.bot;
    let library = library(s);
    let mut item = match origin {
        Origin::Shared => shared.ok_or("Choose a bot file.")?,
        Origin::Edit => source.profile(bar)?,
        Origin::Copy => {
            let mut item = library.duplicate(&source.profile(bar)?).map_err(|e| e.to_string())?;
            item.name.push_str(" copy");
            item.grant = Some(Job::Read);
            item
        }
        Origin::Blank | Origin::Chat => Profile {
            id: library.fresh_id().map_err(|e| e.to_string())?,
            name: String::new(),
            instructions: if origin == Origin::Chat {
                chat.turns.iter().rev().find(|turn| turn.outcome == super::super::store::Outcome::Answered)
                    .ok_or("Choose a conversation with an answer.")?.prompt.clone()
            } else { String::new() },
            requested: Job::Read,
            grant: Some(Job::Read),
            account: None,
            model: String::new(),
            effort: String::new(),
            schedule: Schedule::Manual,
            project: None,
            team: Vec::new(),
            helpers: Vec::new(),
            face: None,
            crew_trigger: String::new(), full: false,
            makes: false,
            made_by: None,
        },
    };
    if matches!(origin, Origin::Blank | Origin::Chat | Origin::Copy) && item.account.is_none() {
        use_current(s, &mut item);
    }
    let memory = library.memory(&item.id).map_err(|e| e.to_string())?;
    let log = library.log(&item.id).map_err(|e| e.to_string())?;
    let state = Form {
        origin, page: Page::Job, access: false, remove: false, problem: None, picker: None, catalog: Catalog::default(),
        name: TextEdit::new(&item.name),
        instructions: TextEdit::new(&item.instructions),
        memory: TextEdit::new(&memory),
        log: TextEdit::new(&log),
        original_memory: memory,
        original_log: log,
        item,
    };
    editing(s).form = Some(state);
    editing(s).pane = Pane::Settings;
    s.agent_bar.menu = None;
    s.agent_bar.problem = None;
    Ok(())
}

fn use_current(s: &State, profile: &mut Profile) {
    profile.account = s.agent_bar.agent().map(|agent| agent.key());
    let choice = s.agent_bar.choice();
    profile.model = choice.model;
    profile.effort = choice.effort;
}

fn start(s: &mut State, origin: Origin) {
    if let Err(problem) = begin(s, origin, None) {
        s.agent_bar.problem = Some(problem);
        show(s, Pane::Conversation);
    }
}

pub(super) fn create(s: &mut State) {
    start(s, Origin::Blank);
}

fn schedule_problem(item: &Profile) -> Option<&'static str> {
    if item.schedule == Schedule::Manual {
        None
    } else if item.project.is_none() {
        Some("Choose Manual for now. Open a project to schedule this bot.")
    } else if item.account.is_none() {
        Some("Choose an account for scheduled runs.")
    } else {
        None
    }
}

fn save(s: &mut State) -> Result<(), String> {
    let f = form(s);
    let mut item = f.item.clone();
    item.name = f.name.text.trim().to_owned();
    item.instructions = f.instructions.text.trim().to_owned();
    if item.name.is_empty() || item.name.starts_with('@') {
        return Err("Give your bot a name without an initial @.".into());
    }
    if item.instructions.is_empty() {
        return Err("Describe what you want this bot to do.".into());
    }
    if item.effective_job().is_none() {
        return Err("Choose what the bot may change before you add it.".into());
    }
    let bot = Bot::from_id(&item.id).ok_or("This bot has an invalid ID.")?;
    if s.agent_bar.bots().any(|other| other != bot && other.title(&s.agent_bar).to_lowercase() == item.name.to_lowercase()) {
        return Err("Another bot has this name. Pick a name you can use with @.".into());
    }
    if let Some(problem) = schedule_problem(&item) {
        return Err(problem.into());
    }
    library(s).update(&item, (&f.original_memory, &f.memory.text), (&f.original_log, &f.log.text)).map_err(|e| e.to_string())?;
    let fresh = f.origin != Origin::Edit;
    s.agent_bar.reload_bots();
    super::super::routines::refresh(s);
    editing(s).form = None;
    editing(s).pane = Pane::Conversation;
    if fresh {
        open(s, None, bot);
    } else if !s.agent_bar.busy() {
        s.agent_bar.bot_defaults(bot);
        s.agent_bar.save();
    }
    Ok(())
}

fn import(s: &mut State, tx: &mut Tx) {
    let options = FileDialogOptions { title: "Open a shared bot".into(), ..Default::default() }.filter("Kelvin bots", &["kelvinbot", "json"]);
    tx.open_file(options, |s: &mut State, result: FileDialogResult, _: &mut Tx| {
        if !shown(s) { return }
        let result = match result {
            Ok(Some(path)) => library(s).import(&path).map_err(|e| e.to_string()).and_then(|item| begin(s, Origin::Shared, Some(item))),
            Ok(None) => return,
            Err(e) => Err(e.to_string()),
        };
        if let Err(problem) = result {
            if editing(s).form.is_some() { draft(s).problem = Some(problem); } else { s.agent_bar.problem = Some(problem); }
        }
    });
    s.agent_bar.menu = None;
}

fn share(s: &mut State, tx: &mut Tx) {
    let Ok(profile) = s.agent_bar.history.active.bot.profile(&s.agent_bar) else { return };
    let folder = library(s);
    let options = FileDialogOptions { title: "Save a copy of this bot".into(), file_name: Some("Bot.kelvinbot".into()), ..Default::default() }.filter("Kelvin bot", &["kelvinbot"]);
    tx.save_file(options, move |s: &mut State, result: FileDialogResult, _: &mut Tx| {
        let problem = match result {
            Ok(Some(path)) => folder.export(&profile, &path).err().map(|e| e.to_string()),
            Err(e) => Some(e.to_string()),
            _ => return,
        };
        if let Some(problem) = problem {
            s.agent_bar.problem = Some(problem);
            if shown(s) { show(s, Pane::Conversation); }
        } else {
            s.say(crate::shell::feedback::Kind::Info, "Bot saved", "The file includes the job and requested access.");
        }
    });
}

pub(super) fn actions(s: &State) -> El {
    let kit = &s.theme.kit;
    let chat = &s.agent_bar.history.active;
    let history = chat.turns.iter().any(|turn| turn.outcome == super::super::store::Outcome::Answered);
    let own = chat.bot != Bot::Assistant;
    row().justify_center().flex_wrap().gap(step::S2)
        .children(own.then(|| button(kit, "bot-settings", "Settings", Weight::Secondary).on_press(|s: &mut State| start(s, Origin::Edit))))
        .children(own.then(|| button(kit, "bot-duplicate", "Duplicate", Weight::Secondary).on_press(|s: &mut State| start(s, Origin::Copy))))
        .children(history.then(|| button(kit, "bot-from-chat", "Make a bot from this chat", Weight::Secondary).on_press(|s: &mut State| start(s, Origin::Chat))))
        .children(own.then(|| button(kit, "bot-share", "Save a copy", Weight::Secondary).help("Only the name, job and requested access go into the file.").on_press_tx(share)))
}
#[derive(Clone, Copy)]
enum Field {
    Name,
    Instructions,
    Memory,
    Log,
}

fn input(s: &State, field: Field) -> El {
    let c = &s.theme.c;
    let f = form(s);
    let (value, key, label, hint, min, max) = match field {
        Field::Name => (&f.name, "bot-name", "Bot name", "Name your bot", 1, 1),
        Field::Instructions => (&f.instructions, "bot-instructions", "Instructions", "Check the parts list for shortages. Suggest replacements that fit the same pads.", 4, 10),
        Field::Memory => (&f.memory, "bot-memory", "What should this bot remember?", "For example, use parts I can solder by hand.", 6, 20),
        Field::Log => (&f.log, "bot-log", "Run history", "Completed runs appear here.", 6, 20),
    };
    let name = matches!(field, Field::Name);
    let input = text_input(value, if name { ty::TITLE } else { ty::MESSAGE }).key(key).label(label).color(c.ink)
        .placeholder(hint, c.ink_muted).caret(c.ink, c.accent_wash)
        .on_edit(edit_access(move |s: &mut State| {
            let f = draft(s);
            match field {
                Field::Name => &mut f.name,
                Field::Instructions => &mut f.instructions,
                Field::Memory => &mut f.memory,
                Field::Log => &mut f.log,
            }
        }));
    let edge = if value.focused { c.ink_muted } else { c.edge };
    let field = auto_grow(input, min, max);
    if name {
        return col().min_w(0.0).pb(step::S1).border_sides([0.0, 0.0, 1.0, 0.0], edge).child(field);
    }
    col().min_w(0.0).gap(step::S2H)
        .child(text(label).font(ty::CONTACT).color(c.ink))
        .child(col().min_w(0.0).padding(step::S4).radius(radius::PANEL)
            .fill(c.panel).border(1.0, edge).child(field))
}

fn setting(s: &State, mark: &'static Icon, name: &str) -> El {
    let c = &s.theme.c;
    row().min_w(0.0).min_h(space::DIALOG_HEADER_H).items_center().flex_wrap().gap(step::S1)
        .border_sides([0.0, 0.0, 0.5, 0.0], c.rule)
        .child(row().items_center().gap(step::S2H)
            .child(icon(mark, 16.0).color(c.ink_muted))
            .child(text(name).font(ty::BODY_MEDIUM).color(c.ink)))
        .child(spacer())
}

fn choice(s: &State, key: &str, name: &str, value: &str, mark: Option<El>, open: bool) -> El {
    let c = &s.theme.c;
    let action = soft(c, key, format!("{name}: {value}")).expanded(open).min_w(0.0).shrink().h(space::CONTROL)
        .radius(radius::BUTTON).px(step::S2).gap(step::S1H)
        .children(mark)
        .child(Cut::Tail.text(value).font(ty::BODY_MEDIUM).color(c.ink).min_w(0.0).shrink().max_lines(1))
        .child(icon(&icons::CHEVRON_DOWN, 12.0).color(c.ink_muted));
    if open { action.fill(c.selected_wash) } else { action }
}

fn access_name(job: Job) -> &'static str {
    match job {
        Job::Read => "Read only",
        Job::Design => "Schematic and board",
        Job::Whole => "Whole project",
        Job::Brief => "Project brief",
        Job::Layout => "Board",
        Job::Schematic => "Schematic",
        Job::Parts => "Parts list",
        Job::Case => "Case files",
        Job::Firmware => "Firmware files",
    }
}

fn access(s: &State) -> El {
    let f = form(s);
    let c = &s.theme.c;
    let limited = f.origin == Origin::Shared || !f.item.id.starts_with("custom-");
    let status = f.item.grant.map(access_name).unwrap_or("Choose access");
    let change = choice(s, "bot-access", "Access", status, None, f.access)
        .on_press_tx(|s: &mut State, tx| {
            tx.instant();
            let f = draft(s);
            f.access = !f.access;
            f.picker = None;
            if f.access { tx.scroll_into_view("bot-permissions"); }
        });
    col().min_w(0.0)
        .child(setting(s, &glyph::ACCESS, "Access").child(change))
        .children((f.origin == Origin::Shared).then(|| {
            let scope = access_name(f.item.requested).to_lowercase();
            text(format!("Requested access: {scope}. This file includes no account or memory."))
                .font(ty::BODY).color(c.ink).wrap().py(step::S2)
        }))
        .children(f.access.then(|| {
            let jobs = [Job::Read, Job::Brief, Job::Schematic, Job::Layout, Job::Design, Job::Parts, Job::Case, Job::Firmware];
            let options = jobs.into_iter().filter(|job| !limited || f.item.requested.narrow(*job) == *job);
            col().key("bot-permissions").py(step::S2).gap(step::HALF).children(options.map(|job| {
                menus::item(c, format!("bot-access-{}", job.name()), el().w(step::S2), access_name(job), None, f.item.grant == Some(job))
                    .on_press_tx(move |s: &mut State, tx| {
                        tx.instant();
                        let f = draft(s);
                        f.access = false;
                        if !limited { f.item.requested = job; }
                        f.item.grant = Some(job);
                        tx.focus("bot-access", false);
                    })
            }))
        }))
}

fn segment(s: &State, key: String, title: &str, selected: bool) -> El {
    let c = &s.theme.c;
    let label = soft(c, key, title).checked(selected).px(step::S3).h(space::ROW_H).radius(radius::SEGMENT)
        .child(text(title).font(ty::LABEL_STRONG).color(if selected { c.ink } else { c.ink_muted }));
    if selected { label.fill(c.raised).border(0.5, c.edge) } else { label }
}

fn job(s: &State) -> El {
    let f = form(s);
    let c = &s.theme.c;
    let run = [(Schedule::Manual, "Manual"), (Schedule::Weekly, "Weekly"), (Schedule::AfterCommit, "After each commit")];
    let when = row().padding(step::HALF).radius(radius::SEGMENTED).fill(c.well)
        .children(run.into_iter().enumerate().map(|(index, (schedule, title))| {
            segment(s, format!("bot-schedule-{index}"), title, f.item.schedule == schedule)
                .on_press_tx(move |s: &mut State, tx| {
                    tx.instant();
                    let project = s.agent_bar.project.clone();
                    let f = draft(s);
                    f.access = false;
                    f.picker = None;
                    f.item.schedule = schedule;
                    if schedule == Schedule::Manual {
                        f.item.project = None;
                    } else if f.item.project.is_none() {
                        f.item.project = project;
                    }
                    if f.item.project.is_some() { tx.scroll_into_view("bot-schedule-project"); }
                })
        }));
    col().min_w(0.0).gap(step::S4)
        .child(input(s, Field::Instructions))
        .child(col().min_w(0.0)
            .child(access(s))
            .child(account::view(s))
            .child(setting(s, &glyph::HISTORY, "Schedule").child(when))
            .children(f.item.project.as_ref().filter(|_| f.item.schedule != Schedule::Manual).map(|path| {
                let name = path.file_stem().and_then(|stem| stem.to_str()).unwrap_or("this project");
                text(format!("Runs while {name} is open in Kelvin."))
                    .key("bot-schedule-project").font(ty::LABEL).color(c.ink).wrap_anywhere().pt(step::S2)
            })))
}

fn remove(s: &mut State) {
    if !form(s).remove {
        draft(s).remove = true;
        return;
    }
    match library(s).remove(&form(s).item.id) {
        Ok(()) => {
            s.agent_bar.reload_bots();
            editing(s).form = None;
            show(s, Pane::Conversation);
        }
        Err(error) => draft(s).problem = Some(error.to_string()),
    }
}

pub(super) fn view(s: &State) -> El {
    let c = &s.theme.c;
    let kit = &s.theme.kit;
    let f = form(s);
    let fresh = f.origin != Origin::Edit;
    let custom = f.item.id.starts_with("custom-");
    let bot = Bot::from_id(&f.item.id).expect("a profile has a valid bot id");
    let name = f.name.text.trim();
    let heading = if custom && f.page == Page::Job {
        input(s, Field::Name)
    } else {
        text(name).font(ty::TITLE).color(c.ink).wrap_anywhere()
    };
    let hint = if !custom {
        bot.job().to_owned()
    } else if name.is_empty() {
        "Use @ to call this bot in any chat.".to_owned()
    } else {
        format!("Mention @{name} in any chat.")
    };
    let title = row().items_center().gap(step::S4).min_w(0.0)
        .child(bot.face(56.0))
        .child(col().grow(1.0).min_w(0.0).gap(step::S1).child(heading)
            .child(text(hint).font(ty::BODY).color(c.ink_muted).wrap_anywhere()));
    let tabs = [(Page::Job, "Job"), (Page::Memory, "Memory"), (Page::Activity, "Activity")];
    let pages = row().child(row().padding(step::HALF).radius(radius::SEGMENTED).fill(c.well)
        .children(tabs.into_iter().enumerate().map(|(i, (page, label))| {
            segment(s, format!("bot-tab-{i}"), label, page == f.page)
                .on_press_tx(move |s: &mut State, tx| {
                    tx.instant();
                    let f = draft(s);
                    f.page = page;
                    f.remove = false;
                    f.picker = None;
                    f.access = false;
                    tx.scroll_to_instant("bot-settings-form", 0.0, 0.0);
                })
        })));
    let body = match f.page {
        Page::Job => job(s),
        page => {
            let memory = page == Page::Memory;
            let key = if memory { "bot-clear-memory" } else { "bot-clear-log" };
            col().gap(step::S3).child(input(s, if memory { Field::Memory } else { Field::Log }))
                .children((if memory { !f.memory.text.is_empty() } else { !f.log.text.is_empty() }).then(|| row().child(button(kit, key, if memory { "Clear memory" } else { "Clear activity" }, Weight::Secondary)
                    .on_press(move |s: &mut State| {
                        if memory { draft(s).memory = TextEdit::default(); } else { draft(s).log = TextEdit::default(); }
                    }))))
        }
    };
    let schedule = schedule_problem(&f.item);
    let enabled = !name.is_empty() && !f.instructions.text.trim().is_empty() && f.item.grant.is_some() && schedule.is_none();
    let label = match f.origin { Origin::Shared => "Add bot", Origin::Edit => "Save changes", _ => "Create bot" };
    let controls = row().gap(step::S2).items_center().flex_wrap()
        .children((f.origin == Origin::Blank).then(|| super::view::soft(s, "bot-import", &rune_kit::glyphs::FOLDER_OPEN, "Import bot…", true).on_press_tx(import)))
        .children((!fresh && custom).then(|| button(kit, "bot-remove", if f.remove { "Remove this bot?" } else { "Remove bot" }, if f.remove { Weight::Danger } else { Weight::Secondary }).on_press(remove)))
        .child(spacer())
        .child(button(kit, "bot-cancel", "Cancel", Weight::Secondary).h(space::PRIMARY_H).on_press(|s: &mut State| show(s, Pane::Conversation)))
        .child(button_if(kit, "bot-save", label, Weight::Primary, enabled).h(space::PRIMARY_H).on_press(|s: &mut State| {
            if let Err(error) = save(s) { draft(s).problem = Some(error); }
        }));
    let panel = col().min_w(0.0).w_full().gap(step::S5).py(step::S6)
        .child(title).children((!fresh).then_some(pages)).child(body);
    let footer = col().w_full().min_w(0.0).py(step::S4).gap(step::S2)
        .children(schedule.map(|reason| text(reason).font(ty::LABEL).color(c.ink_muted).wrap_anywhere()))
        .children(f.problem.as_ref().map(|problem| text(problem).font(ty::BODY).color(c.error).wrap_anywhere()))
        .child(controls);
    col().grow(1.0).min_h(0.0).min_w(0.0).items_center().px(step::S5)
        .child(col().w_full().max_w(600.0).min_h(0.0).shrink()
            .child(scrolled(col().key("bot-settings-form").min_h(0.0).shrink()).child(panel))
            .child(footer))
}
