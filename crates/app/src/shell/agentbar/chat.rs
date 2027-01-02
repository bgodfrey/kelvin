use rune::{El, ScrollSpec, Shadow, col, el, icon, row, spacer, text};
use rune_kit::{MarkdownStyle, glyphs};

use super::super::agent::presence_dot;
use super::super::chrome::{Cut, Weight, button_caps, chat_markdown, chat_prompt, disabled_with, disclosure, icon_button, lifted};
use super::super::keymap::Action;
use super::super::{State, dock, frame::BAR_H, icons};
use super::store::{Outcome, Turn};
use super::{Line, Menu, line, place, tasks, view};
use crate::theme::{radius, space, step, text as ty};

pub(crate) const DEFAULT_WIDTH: f32 = 440.0;
const MIN_WIDTH: f32 = 320.0;
const MAX_WIDTH: f32 = 760.0;
const BUBBLE_INSET: f32 = 40.0;
const EDGE_FADE: f32 = 24.0;
const EXAMPLES: [&str; 3] = ["Review the power and decoupling", "Explain the open design-rule violations", "Which parts have no part number?"];

pub(crate) fn shown(s: &State) -> bool {
    !tasks::shown(s) && s.agent_bar.docked && s.agent_bar.open && s.ui.panels && !s.tour_agent_intro() && !s.reviewing_sample() && matches!(line::of(s), Line::Ask | Line::Working | Line::Review | Line::NoAgent)
}

pub(crate) fn resize(s: &mut State, width: f32) {
    s.agent_bar.chat_width = width.clamp(MIN_WIDTH, MAX_WIDTH);
}

pub(crate) fn to_value(s: &State) -> serde_json::Value {
    serde_json::json!({ "docked": s.agent_bar.docked, "open": s.agent_bar.docked && s.agent_bar.open, "width": s.agent_bar.chat_width })
}

pub(crate) fn restore(s: &mut State, value: &serde_json::Value) {
    let was_docked = std::mem::replace(&mut s.agent_bar.docked, value["docked"] == true);
    if let Some(width) = value["width"].as_f64().filter(|width| *width > 0.0) {
        resize(s, width as f32);
    }
    if s.agent_bar.docked && value["open"] == true {
        if !s.agent_bar.open {
            s.agent_bar.scan();
            s.agent_bar.open = true;
        }
    } else if was_docked || s.agent_bar.docked {
        s.agent_bar.open = false;
    }
}

pub(crate) fn hand_over(from: &State, to: &mut State) {
    if to.agent_bar.home.is_none() {
        to.agent_bar.home = from.agent_bar.home.clone();
    }
    if let Some(opening) = &from.agent_bar.jobs.opening {
        to.agent_bar.jobs.opening = Some(opening.clone());
    }
    restore(to, &to_value(from));
}

pub(crate) fn reserve(s: &State, width: f32, mut layout: dock::Resolved) -> dock::Resolved {
    if shown(s) {
        let wanted = match s.agent_bar.chat_width { 0.0 => DEFAULT_WIDTH, w => w };
        layout.inspector = wanted.min((width - dock::MIN_CANVAS_W).max(MIN_WIDTH)).min(width);
        if width - layout.inspector - layout.sidebar < dock::MIN_CANVAS_W {
            layout.sidebar = 0.0;
        }
    }
    layout
}

pub(crate) fn set(s: &mut State, docked: bool) {
    dock::keeping_still(s, |s| {
        if docked { s.ui.panels = true; }
        s.agent_bar.menu = None;
        s.agent_bar.docked = docked;
        s.agent_bar.scrolled_up = false;
    });
    dock::save_chat(s);
}

pub(super) fn move_to(s: &mut State, docked: bool) {
    set(s, docked);
    s.agent_bar.edit.focused = true;
}

pub(in crate::shell) fn can_open_from_presence(s: &State) -> bool {
    s.agent_bar.docked && crate::ai_switch::on(s) && !tasks::shown(s)
}

pub(in crate::shell) fn open_from_presence(s: &mut State, tx: &mut rune::Tx) {
    if !can_open_from_presence(s) { return; }
    if !s.ui.panels { dock::keeping_still(s, |s| s.ui.panels = true); }
    if !s.agent_bar.open { super::toggle(s); }
    if matches!(line::of(s), Line::Ask | Line::Working) {
        tx.focus_when_shown("agent-input", true);
    }
}

pub(super) fn open_button(s: &State) -> El {
    let c = &s.theme.c;
    view::soft(c, "agent-chat-open", "Open chat sidebar").w(view::SEG_H).justify_center()
        .help("Open chat sidebar").child(icon(&super::glyph::CHAT, 17.0).color(c.ink_muted))
        .on_press(|s: &mut State| move_to(s, true))
}

fn tool(s: &State, key: &str, glyph: &'static rune::Icon, label: &str) -> El {
    icon_button(&s.theme.c, key.into(), glyph, space::ICON_BUTTON, false).role("button").label(label)
}

fn header(s: &State) -> El {
    let c = &s.theme.c;
    let bar = &s.agent_bar;
    let fresh = tool(s, "chat-new", &icons::PLUS, "New conversation");
    let fresh = if bar.running.is_some() {
        disabled_with(fresh, Some("Stop the run to start a new conversation"))
    } else {
        fresh.help("New conversation").on_press(|s: &mut State| {
            super::new_conversation(s);
            s.agent_bar.edit.focused = true;
        })
    };
    row().key("chat-header").h(space::HEADER_H).pl(step::S4).pr(step::S2).gap(step::HALF).items_center().border_sides([0.0, 0.0, 0.5, 0.0], c.rule)
        .child(text("Chat").font(ty::BODY_STRONG).color(c.ink))
        .child(spacer())
        .children((!bar.history.active.turns.is_empty()).then_some(fresh))
        .child(tool(s, "chat-float", &super::glyph::FLOAT, "Move chat to the floating bar").help("Move chat to the floating bar").on_press(|s: &mut State| move_to(s, false)))
        .child(tool(s, "chat-close", &glyphs::CLOSE, "Close chat").help("Close chat").help_keys(s.keymap.caps(Action::AgentBar)).on_press(super::close))
}

fn steps(s: &State, index: usize, turn: &Turn) -> Option<El> {
    let c = &s.theme.c;
    let running = turn.outcome == Outcome::Running;
    let count = turn.steps.len();
    if count == 0 && !running {
        return None;
    }
    let open = count > 0 && s.agent_bar.expanded_steps.contains(&index);
    let counted = format!("{count} step{}", if count == 1 { "" } else { "s" });
    let words = if running && line::of(s) == Line::Review { "Waiting for your review".to_owned() } else if running { view::step_words(s) } else { counted.clone() };
    let since = s.agent_bar.started().filter(|_| running).map(|started| view::elapsed((s.ui.now - started).max(0.0) as u32));
    let line = row().key(format!("chat-steps-{index}")).mx(-step::S1H).px(step::S1H).gap(step::S1).items_center().min_h(space::FIELD_H)
        .children(running.then(|| el().size(step::S3, step::S4).items_center().justify_center().child(presence_dot(c, true))))
        .child(Cut::Tail.text(&words).font(ty::LABEL).color(if running { c.ink } else { c.ink_muted }).max_lines(1).shrink().min_w(0.0))
        .children((count > 0).then(|| disclosure(c, open)))
        .children(since.map(|since| text(since).font(ty::FIGURE).color(c.ink_muted).pl(step::S1)));
    let line = if count == 0 { line.role("status").label(words) } else {
        line.radius(radius::ROW).cursor(rune::Cursor::Pointer).hover(c.hover).press(c.pressed).focusable(true).role("button")
            .label(format!("{} {counted}", if open { "Hide" } else { "Show" }))
            .on_press(move |s: &mut State| {
                let expanded = &mut s.agent_bar.expanded_steps;
                if !expanded.remove(&index) { expanded.insert(index); }
            })
    };
    let list = open.then(|| col().gap(step::S1).pl(step::S3).ml(step::HAIR).mb(step::S1).border_sides([0.0, 0.0, 0.0, 1.0], c.edge)
        .children(turn.steps.iter().enumerate().map(|(i, words)| {
            text(words).key(format!("chat-step-{index}-{i}")).font(ty::LABEL).color(c.ink_muted).wrap_anywhere().selectable(true)
        })));
    Some(col().gap(step::S1).min_w(0.0).child(row().child(line.min_w(0.0))).children(list))
}

fn ended(s: &State, turn: &Turn, last: bool) -> Option<El> {
    let c = &s.theme.c;
    let (words, color, failed) = match &turn.outcome {
        Outcome::Failed(cause) => (cause.clone(), c.error, true),
        Outcome::Stopped => ("Stopped".to_owned(), c.ink_muted, false),
        _ => return None,
    };
    let retry = (last && !s.agent_bar.busy() && !super::jobs::board_request(&s.agent_bar)).then(|| button_caps(&s.theme.kit, c, "agent-retry", "Try again", Vec::new(), Weight::Secondary).on_press(super::retry));
    let words = row().gap(step::S1H).items_start().w_full().min_w(0.0)
        .children(failed.then(|| icon(&glyphs::CIRCLE_X, 14.0).color(c.error).mt(step::S1 - step::HAIR)))
        .child(text(words).font(ty::BODY).color(color).wrap_anywhere().selectable(true).grow(1.0).min_w(0.0));
    Some(col().gap(step::S2).min_w(0.0).child(words).children(retry.map(|retry| row().child(retry))))
}

fn entry(s: &State, index: usize, named: bool, style: &MarkdownStyle) -> El {
    let c = &s.theme.c;
    let turns = &s.agent_bar.history.active.turns;
    let turn = &turns[index];
    let bubbles = tasks::contacts(s);
    let asked = row().pl(BUBBLE_INSET).justify_end().child(
        col().min_w(0.0).shrink().gap(step::S1H).px(if bubbles { step::S4 } else { step::S3 }).py(if bubbles { step::S2H } else { step::S2 }).radius(if bubbles { radius::PLATE } else { radius::PANEL }).fill(if bubbles { c.primary_fill } else { c.well })
            .children(super::gallery::strip(s, index, turn))
            .children((!turn.prompt.is_empty() || turn.attachments.is_empty()).then(|| chat_prompt(&turn.shown(), if tasks::shown(s) { ty::MESSAGE } else { ty::BODY }, if bubbles { c.primary_ink } else { c.ink }, if bubbles { c.primary_ink } else { s.theme.kit.c.text_accent }))),
    );
    let name = named.then(|| row().gap(step::S1H).items_center()
        .child(view::mark_icon(c, super::review::like_named(&turn.agent), 14.0))
        .child(Cut::Tail.text(&turn.agent).font(ty::LABEL_STRONG).color(c.ink_muted).max_lines(1)));
    let reply = (!turn.reply.is_empty()).then(|| chat_markdown(format!("chat-reply-{index}"), &turn.reply, style));
    let reply = reply.map(|body| if bubbles {
        row().pr(BUBBLE_INSET).child(col().min_w(0.0).shrink().radius(radius::PLATE).fill(c.ground).px(step::S4).py(step::S2H).child(body))
    } else { body });
    let downloads = if index + 1 == turns.len() && super::editor_chat(s) && turn.outcome == Outcome::Answered {
        s.engine.as_ref().and_then(|engine| super::super::checks::datasheets::chat_downloads(s, &engine.design().dir, &turn.reply, |s, error| s.agent_bar.problem = Some(error)))
    } else { None };
    col().key(format!("chat-turn-{index}")).gap(step::S3).min_w(0.0)
        .child(asked)
        .child(col().gap(step::S2).min_w(0.0)
            .children(name)
            .children(steps(s, index, turn))
            .children(reply)
            .children(downloads)
            .children(super::points::view(s, index, turn))
            .children(ended(s, turn, index + 1 == turns.len()))
            .children(super::save::view(s, index, turn).map(|save| row().ml(-step::S2).child(save.min_w(0.0)))))
}

fn empty(s: &State) -> El {
    let c = &s.theme.c;
    let example = |(index, words): (usize, &'static str)| {
        row().child(row().key(format!("chat-example-{index}")).min_w(0.0).shrink().px(step::S3).py(step::S1H).radius(radius::PANEL).border(1.0, c.edge)
            .hover(c.hover).press(c.pressed).cursor(rune::Cursor::Pointer).focusable(true).role("button").label(format!("Use the request: {words}"))
            .child(text(words).font(ty::BODY).color(c.ink).wrap().shrink().min_w(0.0))
            .on_press(move |s: &mut State| {
                s.agent_bar.edit = rune::TextEdit::new(words);
                s.agent_bar.edit.focused = true;
            }))
    };
    let reads = if view::edits_wait(s) { "The agent reads the open board and schematic. Its edits wait for your review." } else { "The agent reads the open board and schematic." };
    col().key("chat-empty").grow(1.0).justify_end().gap(step::S1H)
        .child(text("Ask about this design").font(ty::BODY_STRONG).color(c.ink))
        .child(text(reads).font(ty::BODY).color(c.ink_muted).wrap().pb(step::S2))
        .children(EXAMPLES.into_iter().enumerate().map(example))
}

pub(super) fn reply_style(s: &State, bot: bool) -> MarkdownStyle {
    let c = &s.theme.c;
    MarkdownStyle::from_kit(&s.theme.kit).text(c.ink).muted(c.ink_muted).body_font(if bot { ty::MESSAGE } else { ty::BODY })
        .heading_font(1, ty::BODY_STRONG).heading_font(2, ty::BODY_STRONG).heading_font(3, ty::BODY_STRONG).heading_font(4, ty::BODY_STRONG)
        .strong_weight(600.0).list(step::S5, step::S1)
        .code_block(c.well, c.rule).code_block_font(ty::MONO).code_block_padding(step::S3, step::S2H).code_margin(step::S2, step::S3)
        .table_font(ty::LABEL).table_outline(None).table_rules(c.rule).table_header_rule(c.edge).table_header_fill(c.panel).table_header_text(c.ink_muted).table_header_weight(500.0)
        .table_cell_padding(step::S2, step::S1H).table_min_column(64.0).table_flush_left(true).table_full_width(true)
}

pub(super) fn thread(s: &State, line: Line) -> El {
    let c = &s.theme.c;
    let bot = tasks::shown(s);
    let style = reply_style(s, bot);
    let turns = &s.agent_bar.history.active.turns;
    let mixed = turns.array_windows().any(|[a, b]| a.agent != b.agent);
    let list = col().key("chat-thread").grow(1.0).min_h(0.0).min_w(0.0).px(step::S4).py(step::S4).gap(step::S6)
        .scroll(ScrollSpec { stick_bottom: true }).scroll_edge_fade(EDGE_FADE).focusable(true).role("region").label("Conversation")
        .on_at_bottom(|s: &mut State, at| s.agent_bar.scrolled_up = !at)
        .children((turns.is_empty() && !super::jobs::has_result(s) && (line == Line::Ask || bot && line == Line::NoAgent)).then(|| if bot { tasks::welcome(s) } else { empty(s) }))
        .children((0..turns.len()).map(|index| entry(s, index, mixed && (index == 0 || turns[index - 1].agent != turns[index].agent), &style)))
        .children((line != Line::Review).then(|| super::jobs::result(s)).flatten())
        .children(bot.then(|| super::jobs::project_card(s)).flatten())
        .children(bot.then(|| super::jobs::casing::card(s).or_else(|| super::jobs::firmware::card(s))).flatten())
        .children((bot && line == Line::Review).then(|| super::review::result(s)))
        .children((!turns.is_empty()).then(|| el().h(0.0).a11y_hidden()));
    let latest = (s.agent_bar.scrolled_up && !turns.is_empty()).then(|| {
        let button = icon_button(c, "chat-latest".into(), &icons::MOVE_DOWN, space::ICON_BUTTON, false)
            .radius(radius::FULL).fill(c.raised).border(0.5, c.edge)
            .box_shadow(Shadow { y: 3.0, blur: 8.0, color: c.shadow, ..Shadow::default() })
            .role("button").label("Go to the latest message").help("Go to the latest message")
            .on_press_tx(|_: &mut State, tx| tx.scroll_to_bottom_instant("chat-thread"));
        row().pin(Some(0.0), None, Some(0.0), Some(step::S2)).justify_center().child(lifted(button, c))
    });
    col().grow(1.0).min_h(0.0).min_w(0.0).child(list).children(latest)
}

fn stop_button(s: &State) -> El {
    let c = &s.theme.c;
    row().key("agent-stop").size(view::SEG_H, view::SEG_H).items_center().justify_center().radius(radius::FULL).fill(c.ink)
        .cursor(rune::Cursor::Pointer).focusable(true).role("button").label("Stop the agent").help("Stop the agent").help_keys(s.keymap.caps(Action::StopAgent))
        .child(icon(&icons::STOP, 16.0).color(c.panel)).on_press(|s: &mut State| {
            s.run(Action::StopAgent);
            s.agent_bar.edit.focused = true;
        })
}

fn agent_button(s: &State) -> El {
    let c = &s.theme.c;
    let agent = s.agent_bar.agent();
    let choice = s.agent_bar.choice();
    let account = agent.map_or("Agent", |agent| agent.name.as_str());
    let name = if choice.model.is_empty() { account.to_owned() } else { format!("{account} · {}", choice.model_title()) };
    let effort = (!choice.effort.is_empty()).then(|| choice.effort_title());
    view::soft(c, "agent-mark", view::provider_label(s)).min_w(0.0).shrink().px(step::S2).gap(step::S1H)
        .child(view::mark_icon(c, agent.map(|agent| agent.like), 16.0))
        .child(Cut::Tail.text(name).font(ty::LABEL).color(c.ink).max_lines(1).shrink().min_w(0.0))
        .children(effort.map(|effort| text(effort).font(ty::LABEL).color(c.ink_muted).max_lines(1)))
        .child(icon(&icons::CHEVRON_DOWN, 12.0).color(c.ink_muted))
        .on_press(|s: &mut State| {
            if tasks::shown(s) && s.agent_bar.agents.is_empty() && s.agent_bar.needs_access.is_empty() {
                tasks::logins::open(s);
            } else {
                super::toggle_menu(s, Menu::Provider);
            }
        })
}

pub(super) fn composer(s: &State, working: bool) -> El {
    let c = &s.theme.c;
    let send = if working { stop_button(s) } else { view::send_button(s) };
    if tasks::shown(s) {
        let linked = s.agent_bar.agent().is_some();
        let send = if linked || working {
            send
        } else {
            super::super::chrome::button(&s.theme.kit, "bot-connect", "Connect an agent", Weight::Primary)
                .on_press(tasks::logins::open)
        };
        let mention = view::soft(c, "mention-bot", "Mention another bot").w(view::SEG_H).justify_center()
            .help("Mention another bot")
            .child(text("@").font(ty::CONTACT).color(c.ink))
            .on_press_tx(tasks::choose_mention);
        let tools = row().min_w(0.0).items_center().gap(step::S1)
            .child(mention)
            .children(linked.then(|| agent_button(s)))
            .child(spacer()).child(send);
        return col().key("agent-bar").min_w(0.0).padding(step::S2H).gap(step::S2).fill(c.raised)
            .border(1.0, c.edge).radius(radius::PLATE).role("region").label("Message a bot")
            .box_shadow(Shadow { y: 2.0, blur: 6.0, color: c.shadow, ..Shadow::default() })
            .child(row().px(step::S2).child(view::input(s))).child(tools);
    }
    col().key("agent-bar").padding(step::S1H).gap(step::S1).fill(c.panel).border(1.0, c.edge).radius(radius::PANEL).role("region").label("Ask an agent")
        .child(row().px(step::S1H).pt(step::HALF).child(view::input(s)))
        .child(row().items_center().gap(step::HALF).child(agent_button(s)).children((!working && s.agent_bar.history.active.bot == tasks::Bot::Assistant).then(|| view::mode_button(s, true))).child(spacer()).child(send))
}

pub(super) fn no_agent(s: &State) -> El {
    let c = &s.theme.c;
    col().key("agent-bar").padding(step::S3).gap(step::S3).fill(c.panel).border(1.0, c.edge).radius(radius::PANEL)
        .child(col().gap(step::HALF)
            .child(text("No agent found").font(ty::BODY_STRONG).color(c.ink))
            .child(text("Choose an agent to install.").key("agent-notice").font(ty::BODY).color(c.ink_muted).wrap().role("status")))
        .child(crate::shell::bots::install_choices(s))
        .child(row().gap(space::BUTTON_GAP).flex_wrap()
            .child(button_caps(&s.theme.kit, c, "agent-look-again", "Look again", Vec::new(), Weight::Secondary).on_press(super::look_again))
            .child(view::action_button(s, "agent-connect-outside", "Connect\u{2026}", Action::ConnectAgentOutside, false, true)))
}

pub(crate) fn panel(s: &State, width: f32, height: f32) -> El {
    let c = &s.theme.c;
    let line = line::of(s);
    let inner = width - 2.0 * step::S3;
    let room = (height - space::HEADER_H - 140.0).max(100.0);
    let foot = match line {
        Line::Review => super::review::chat_card(s, inner),
        Line::NoAgent => no_agent(s),
        _ => composer(s, line == Line::Working),
    };
    let menu = place::popover(s, line, inner, room).map(|menu| el().h(0.0).child(menu.pin(Some(0.0), None, Some(0.0), Some(step::S2))));
    let panel = col().key("agent-chat").pin(None, Some(BAR_H), Some(0.0), Some(0.0)).w(width).fill(c.panel)
        .border_sides([0.0, 0.0, 0.0, 0.5], c.rule).clip_rounded(0.0)
        .child(header(s))
        .child(thread(s, line))
        .child(col().px(step::S3).pb(step::S3).gap(step::S2)
            .children(super::answer::problem(s, inner))
            .children(menu)
            .child(foot))
        .preserve_focus_on_press(true)
        .on_key(|s: &mut State, ev: &rune::KeyEvent, tx: &mut rune::Tx| {
            let composes = s.agent_bar.menu.is_none() && matches!(line::of(s), Line::Ask | Line::Working);
            match &ev.key {
                rune::Key::Escape => {
                    tx.instant();
                    view::escape(s, tx)
                }
                rune::Key::Text(typed) if composes && !ev.mods.alt && (typed != " " || tx.focused().is_none()) => {
                    tx.instant();
                    s.agent_bar.edit.paste(typed);
                    s.agent_bar.edit.focused = true;
                    true
                }
                _ => false,
            }
        });
    if matches!(line, Line::Ask | Line::Working) { super::images::target(s, panel) } else { panel }
}
