use rune::{Cursor, Cx, El, Icon, col, el, icon, row, spacer, text};
use rune_kit::glyphs;

use super::super::super::chrome::{Cut, Weight, button, icon_button};
use super::super::super::frame::{BAR_H, Frame};
use super::super::super::{State, confirm, hud, icons, stage, titlebar, toasts};
use super::super::{Line, answer, chat, glyph, line, place};
use super::{Bot, Direction, Pane, drawing_left, inspect, open, roster, show, sidebar, work};
use crate::theme::{radius, space, step, text as ty};

const COLUMN: f32 = 888.0;

pub(super) fn soft(s: &State, key: &str, mark: &'static Icon, label: &str, named: bool) -> El {
    let c = &s.theme.c;
    let face = row().key(key.to_owned()).h(space::CONTROL).gap(step::S2).items_center()
        .cursor(Cursor::Pointer).focusable(true).role("button").label(label).help(label)
        .radius(radius::BUTTON).hover(c.hover).press(c.pressed).px(step::S2).child(icon(mark, 16.0).color(c.ink));
    if named { face.child(text(label).font(ty::BODY_MEDIUM).color(c.ink)) } else { face.justify_center() }
}

fn project(s: &State) -> Option<&str> {
    s.agent_bar.project.as_ref()?.file_stem()?.to_str().filter(|name| !name.is_empty())
}

fn head(s: &State, width: f32, left: f32, leading: f32) -> El {
    let c = &s.theme.c;
    let bot = s.agent_bar.history.active.bot;
    let title = match work(s).pane {
        Pane::History => "All conversations",
        Pane::Bots => "Choose a bot",
        Pane::Settings => super::settings::title(s),
        Pane::Accounts => "Accounts",
        Pane::Details | Pane::Conversation => bot.title(&s.agent_bar),
    };
    let compact = left == 0.0;
    let preview = work(s).inspection.is_some();
    let back = work(s).pane != Pane::Conversation;
    let face = row().key("bot-heading").gap(step::S2).items_center().min_w(0.0).shrink()
        .h(space::CONTROL).px(step::S1H).radius(radius::BUTTON).hover(c.hover).press(c.pressed)
        .cursor(Cursor::Pointer).focusable(true).role("button")
        .label(if back { "Back to conversation".to_owned() } else { format!("About {}", bot.title(&s.agent_bar)) })
        .child(if back { icon(&icons::BACK, 16.0).color(c.ink) } else { bot.face(26.0) })
        .child(Cut::Tail.text(title).font(ty::CONTACT).color(c.ink).max_lines(1).min_w(0.0).shrink())
        .children((!back).then(|| icon(&icons::CHEVRON_DOWN, 14.0).color(c.ink_muted)))
        .on_press(move |s: &mut State| show(s, if back { Pane::Conversation } else { Pane::Details }));
    row().key("bot-header").h(BAR_H).pl(if compact { leading.max(step::S3) } else { step::S3 }).pr(step::S3).gap(step::S1)
        .items_center().window_drag().border_sides([0.0, 0.0, 0.5, 0.0], c.rule)
        .children(compact.then(|| soft(s, "bot-drawer", &icons::MENU, "Choose a bot", false).on_press(|s: &mut State| show(s, Pane::Bots))))
        .child(face)
        .children(project(s).filter(|_| !back && !preview && width > 570.0).map(|name| {
            row().items_center().gap(step::S2).min_w(0.0).shrink()
                .child(el().w(1.0).h(14.0).fill(c.rule))
                .child(Cut::Tail.text(name).font(ty::BODY).color(c.ink_muted).max_lines(1).min_w(0.0).max_w(width * 0.34).shrink())
        }))
        .child(spacer())
        .children((compact && width > 420.0).then(|| soft(s, "bot-past", &glyph::HISTORY, "All conversations", false).on_press(|s: &mut State| show(s, Pane::History))))
        .children((!back && !s.agent_bar.history.active.turns.is_empty()).then(|| soft(s, "chat-new", &icons::PLUS, "New conversation", false)
            .on_press(move |s: &mut State| open(s, None, bot))))
        .children((!back && s.engine.is_none()).then(|| soft(s, "bot-project-open", &glyphs::FOLDER_OPEN, "Open project…", width >= 580.0)
            .on_press_tx(super::super::jobs::attach)))
        .children((s.engine.is_some() && !preview).then(|| soft(s, "bot-inspect", &icons::LAYERS, "View design", width >= 580.0).on_press(inspect)))
        .children(compact.then(|| super::switch(s, width >= 620.0)))
}

pub(in crate::shell::agentbar) fn welcome(s: &State) -> El {
    greeting(s, false).grow(1.0)
}

fn greeting(s: &State, large: bool) -> El {
    let c = &s.theme.c;
    let bot = s.agent_bar.history.active.bot;
    let words = match bot {
        Bot::Projects => "What would you like to build?",
        Bot::Schematic => "What should the circuit do?",
        Bot::Parts => "Which part do you need?",
        Bot::Layout => "What needs to fit on the board?",
        Bot::Reviewer => "What would you like me to check?",
        Bot::Case => "Where will the board live?",
        Bot::Firmware => "What should happen at power-up?",
        Bot::Assistant => "What would you like to know?",
        Bot::Custom(_) => "What do you need help with?",
    };
    col().key("chat-empty").min_h(0.0).justify_center().items_center().gap(step::S4)
        .child(bot.face(54.0))
        .child(text(words).font(if large { ty::ONBOARD } else { ty::TITLE }).color(c.ink).wrap())
}

fn details(s: &State) -> El {
    let c = &s.theme.c;
    let bot = s.agent_bar.history.active.bot;
    col().key("bot-details").grow(1.0).padding(step::S6).items_center().gap(step::S3)
        .child(bot.face(52.0))
        .child(text(bot.title(&s.agent_bar)).font(ty::HEADING).color(c.ink))
        .child(text(bot.summary(&s.agent_bar)).font(ty::BODY).color(c.ink_muted))
        .child(button(&s.theme.kit, "bot-write", "New conversation", Weight::Secondary)
            .on_press(move |s: &mut State| open(s, None, bot)))
        .child(super::settings::actions(s))
        .child(col().w_full().max_w(560.0).min_h(0.0).grow(1.0).pt(step::S5).gap(step::S2)
            .child(text("Conversations").font(ty::BODY_MEDIUM).color(c.ink))
            .child(roster::conversations(s, "", Some(bot))))
}

fn conversation(s: &State, width: f32, height: f32) -> El {
    if let Some(edit) = super::super::jobs::edit_brief(s) { return edit; }
    let line = line::of(s);
    let padding = if width < 460.0 { step::S3 } else { step::S5 };
    let inner = width - 2.0 * padding;
    let centered = !super::super::jobs::has_result(s) && width >= 430.0 && height >= 490.0 && s.agent_bar.history.active.turns.is_empty()
        && matches!(line, Line::Ask | Line::NoAgent);
    let width = if centered { inner.min(680.0) } else { inner };
    let room = if centered { height * 0.5 - 84.0 } else { height - BAR_H - 140.0 }.max(100.0);
    let menu = place::popover(s, line, width, room).or_else(|| super::mentions::menu(s, width, room));
    let popover = menu.map(|menu| el().h(0.0).child(menu.pin(Some(0.0), None, Some(0.0), Some(step::S2))));
    let foot = col().min_w(0.0).gap(step::S2)
        .children(answer::problem(s, width))
        .children(popover)
        .child(chat::composer(s, line == Line::Working || line == Line::Review && s.agent_bar.busy()));
    let page = col().key("agent-chat").grow(1.0).min_h(0.0).min_w(0.0);
    if centered {
        let examples = s.agent_bar.history.active.bot == Bot::Projects && s.engine.is_none();
        return page.items_center().justify_center().pb(step::S6)
            .child(col().w(width).gap(step::S4)
                .child(greeting(s, width >= 510.0))
                .child(foot)
                .children(super::super::jobs::casing::actions(s).or_else(|| super::super::jobs::firmware::action(s)).map(|buttons| row().justify_center().child(buttons)))
                .children(examples.then(|| starters(s))));
    }
    page.child(chat::thread(s, line)).child(foot.px(padding).pb(padding))
}

fn starters(s: &State) -> El {
    let c = &s.theme.c;
    let drafts = [
        ("weather", "Weather sensor", "I want a small weather sensor for my windowsill. It should measure temperature and humidity and run on a battery."),
        ("light", "Bike light", "Help me make a rechargeable rear bike light with a single button to switch between steady and flashing."),
        ("plant", "Plant monitor", "I want a soil moisture monitor that lights up when my basil needs water. It should fit in a small pot."),
    ];
    row().key("bot-starters").justify_center().items_center().gap(step::S2).flex_wrap()
        .children(drafts.into_iter().map(|(key, title, draft)| {
            let hint = row().key(format!("bot-example-{key}")).px(step::S3).h(space::CONTROL).items_center()
                .radius(radius::BUTTON).child(text(title).font(ty::BODY_MEDIUM).color(c.ink_muted));
            if s.agent_bar.edit.text.is_empty() {
                hint.cursor(Cursor::Pointer).focusable(true).role("button").label(format!("Draft a request for a {title}")).help(draft)
                    .hover(c.hover).press(c.pressed).on_press_tx(move |s: &mut State, tx| {
                        s.agent_bar.edit = rune::TextEdit::new(draft);
                        tx.focus("agent-input", false);
                    })
            } else {
                el().h(space::CONTROL)
            }
        }))
}

fn drawing(s: &State, frame: &Frame, left: f32, scale: f32) -> El {
    let c = &s.theme.c;
    let room = frame.window[0] - left;
    let name = project(s).unwrap_or("Design");
    let follow = super::follow::button(s, room >= 350.0);
    let reserved = if follow.is_some() { if room >= 350.0 { 198.0 } else { 122.0 } } else { 70.0 };
    let head = row().key("agent-drawing-bar").pin(Some(left), Some(0.0), Some(0.0), None).h(BAR_H).items_center()
        .window_drag().pl(step::S4).pr(step::S3).gap(step::S2).fill(c.panel)
        .border_sides([0.0, 0.0, 0.5, 0.5], c.rule)
        .children((room > 442.0).then(|| Cut::Tail.text(name).font(ty::BODY_MEDIUM).color(c.ink).min_w(0.0).shrink().max_lines(1)))
        .child(spacer()).children(follow).child(hud::switch(s, hud::switch_w(s).min((room - reserved).max(64.0))))
        .child(icon_button(c, "bot-hide-design".into(), &glyphs::CLOSE, space::ICON_BUTTON, false)
            .role("button").label("Close design").help("Close design").on_press(inspect));
    el().key("inspecting-design").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .child(stage::view(s, frame, scale)).children(super::follow::marker(s, frame)).child(head)
}

pub(in crate::shell) fn root(s: &State, cx: &Cx<State>, frame: &Frame) -> El {
    let c = &s.theme.c;
    let [width, height] = frame.window;
    let leading = titlebar::leading(cx) + step::S3;
    let preview = drawing_left(s, width);
    let left = sidebar(s, width);
    let room = (preview.unwrap_or(width) - left).max(0.0);
    let page = room.min(COLUMN);
    let focus = work(s).direction == Direction::Focus;
    let body = match work(s).pane {
        Pane::Conversation => conversation(s, page, height),
        Pane::History => roster::history(s, ""),
        Pane::Bots => col().grow(1.0).min_h(0.0).padding(step::S3).gap(step::S2)
            .child(row().items_center().flex_wrap().gap(step::S1)
                .child(soft(s, "drawer-new", &icons::PLUS, "Create a bot", true).on_press(super::settings::create))
                .child(soft(s, "drawer-accounts", &icons::PLUGIN, "Accounts", true).on_press(super::logins::open))
                .child(soft(s, "drawer-history", &glyph::HISTORY, "All conversations", true).on_press(|s: &mut State| show(s, Pane::History))))
            .child(roster::bots(s, false)),
        Pane::Details => details(s),
        Pane::Settings => super::settings::view(s),
        Pane::Accounts => super::logins::view(s),
    };
    let chat = col().key("bot-window").pin(Some(left), Some(0.0), preview.map(|x| width - x).or(Some(0.0)), Some(0.0))
        .fill(c.raised).clip_rounded(0.0)
        .child(head(s, room, left, leading))
        .children((focus && room >= 420.0).then(|| row().justify_center().pt(step::S3).child(roster::strip(s, room >= 846.0))))
        .child(row().min_h(0.0).grow(1.0).justify_center().child(col().w(page).min_w(0.0).min_h(0.0).child(body)));
    el().key("shell").w_full().h_full().fill(c.raised).on_window_focus(stage::window_focus)
        .children((preview != Some(0.0) && left > 0.0).then(|| roster::sidebar(s, left, leading)))
        .children((room > 0.0).then_some(chat))
        .children(preview.map(|x| drawing(s, frame, x, cx.env().scale)))
        .child(col().pin(None, None, Some(space::EDGE), Some(90.0)).child(toasts::view(s)))
        .children(confirm::view(s, [width, height]))
        .children(crate::shell::palette::menu::text_menu::layer(s, [width, height]))
}
