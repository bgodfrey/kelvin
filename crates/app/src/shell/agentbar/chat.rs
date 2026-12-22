use rune::{El, ScrollSpec, Shadow, col, el, icon, row, spacer, text};
use rune_kit::{Markdown, MarkdownStyle, glyphs};

use super::super::agent::presence_dot;
use super::super::chrome::{Cut, Weight, button_caps, disabled_with, disclosure, icon_button, lifted};
use super::super::keymap::Action;
use super::super::{State, dock, frame::BAR_H, icons};
use super::store::{Outcome, Turn};
use super::{Line, Menu, line, place, view};
use crate::theme::{radius, space, step, text as ty};

pub(crate) const DEFAULT_WIDTH: f32 = 440.0;
const MIN_WIDTH: f32 = 320.0;
const MAX_WIDTH: f32 = 760.0;
const BUBBLE_INSET: f32 = 40.0;
const EDGE_FADE: f32 = 24.0;
const EXAMPLES: [&str; 3] = ["Review the power and decoupling", "Explain the open design-rule violations", "Which parts have no part number?"];

pub(crate) fn shown(s: &State) -> bool {
    s.agent_bar.docked && s.agent_bar.open && s.ui.panels && !s.tour_agent_intro() && !s.reviewing_sample() && matches!(line::of(s), Line::Ask | Line::Working | Line::Review | Line::NoAgent)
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

pub(super) fn open_button(s: &State) -> El {
    let c = &s.theme.c;
    view::soft(c, "agent-chat-open", "Open chat sidebar").w(view::SEG_H).justify_center()
        .help("Open chat sidebar").child(icon(&super::glyph::CHAT, 17.0).color(c.ink_muted))
        .on_press(|s: &mut State| move_to(s, true))
}

fn tool(s: &State, key: &str, glyph: &'static rune::Icon, label: &str) -> El {
    icon_button(&s.theme.c, key.into(), glyph, space::ICON_BUTTON, false).role("button").label(label.to_owned())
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
        .children((!bar.conversation.turns.is_empty()).then_some(fresh))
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
    let since = s.agent_bar.running.as_ref().filter(|_| running).map(|run| view::elapsed((s.ui.now - run.started).max(0.0) as u32));
    let line = row().key(format!("chat-steps-{index}")).mx(-step::S1H).px(step::S1H).gap(step::S1).items_center().min_h(space::FIELD_H)
        .children(running.then(|| el().size(step::S3, step::S4).items_center().justify_center().child(presence_dot(c, true))))
        .child(Cut::Tail.text(words.clone()).font(ty::LABEL).color(if running { c.ink } else { c.ink_muted }).max_lines(1).shrink().min_w(0.0))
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
            text(words.clone()).key(format!("chat-step-{index}-{i}")).font(ty::LABEL).color(c.ink_muted).wrap_anywhere().selectable(true)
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
    let retry = (last && s.agent_bar.running.is_none()).then(|| button_caps(&s.theme.kit, c, "agent-retry", "Try again", Vec::new(), Weight::Secondary).on_press(super::retry));
    let words = row().gap(step::S1H).items_start().w_full().min_w(0.0)
        .children(failed.then(|| icon(&glyphs::CIRCLE_X, 14.0).color(c.error).mt(step::S1 - step::HAIR)))
        .child(text(words).font(ty::BODY).color(color).wrap_anywhere().selectable(true).grow(1.0).min_w(0.0));
    Some(col().gap(step::S2).min_w(0.0).child(words).children(retry.map(|retry| row().child(retry))))
}

fn entry(s: &State, index: usize, named: bool, style: &MarkdownStyle) -> El {
    let c = &s.theme.c;
    let turns = &s.agent_bar.conversation.turns;
    let turn = &turns[index];
    let asked = row().pl(BUBBLE_INSET).justify_end().child(
        row().min_w(0.0).shrink().px(step::S3).py(step::S2).radius(radius::PANEL).fill(c.well)
            .child(text(turn.prompt.clone()).font(ty::BODY).color(c.ink).wrap_anywhere().selectable(true).shrink().min_w(0.0)),
    );
    let name = named.then(|| row().gap(step::S1H).items_center()
        .child(view::mark_icon(c, super::review::like_named(&turn.agent), 14.0))
        .child(Cut::Tail.text(turn.agent.clone()).font(ty::LABEL_STRONG).color(c.ink_muted).max_lines(1)));
    let reply = (!turn.reply.is_empty()).then(|| Markdown::new(turn.reply.clone()).selectable(true).tasks_read_only().scroll_wide(true)
        .render(style).key(format!("chat-reply-{index}")).min_w(0.0));
    col().key(format!("chat-turn-{index}")).gap(step::S3).min_w(0.0)
        .child(asked)
        .child(col().gap(step::S2).min_w(0.0)
            .children(name)
            .children(steps(s, index, turn))
            .children(reply)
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

fn thread(s: &State, line: Line) -> El {
    let c = &s.theme.c;
    let style = MarkdownStyle::from_kit(&s.theme.kit).text(c.ink).muted(c.ink_muted).body_font(ty::BODY)
        .heading_font(1, ty::BODY_STRONG).heading_font(2, ty::BODY_STRONG).heading_font(3, ty::BODY_STRONG).heading_font(4, ty::BODY_STRONG)
        .strong_weight(600.0).list(step::S5, step::S1)
        .code_block(c.well, c.rule).code_block_font(ty::MONO).code_block_padding(step::S3, step::S2H).code_margin(step::S2, step::S3)
        .table_font(ty::LABEL).table_outline(None).table_rules(c.rule).table_header_rule(c.edge).table_header_fill(c.panel).table_header_text(c.ink_muted).table_header_weight(500.0)
        .table_cell_padding(step::S2, step::S1H).table_min_column(64.0).table_flush_left(true).table_full_width(true);
    let turns = &s.agent_bar.conversation.turns;
    let mixed = turns.windows(2).any(|pair| pair[0].agent != pair[1].agent);
    let list = col().key("chat-thread").grow(1.0).min_h(0.0).min_w(0.0).px(step::S4).py(step::S4).gap(step::S6)
        .scroll(ScrollSpec { stick_bottom: true }).scroll_edge_fade(EDGE_FADE).focusable(true).role("region").label("Conversation")
        .on_at_bottom(|s: &mut State, at| s.agent_bar.scrolled_up = !at)
        .children((turns.is_empty() && line == Line::Ask).then(|| empty(s)))
        .children((0..turns.len()).map(|index| entry(s, index, mixed && (index == 0 || turns[index - 1].agent != turns[index].agent), &style)))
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
    let name = if choice.model.is_empty() { agent.map_or_else(|| "Agent".to_owned(), |agent| agent.name.clone()) } else { choice.title(Menu::Model) };
    let effort = (!choice.effort.is_empty()).then(|| choice.title(Menu::Effort));
    view::soft(c, "agent-mark", view::provider_label(s)).min_w(0.0).shrink().px(step::S2).gap(step::S1H)
        .child(view::mark_icon(c, agent.map(|agent| agent.like), 16.0))
        .child(Cut::Tail.text(name).font(ty::LABEL).color(c.ink).max_lines(1).shrink().min_w(0.0))
        .children(effort.map(|effort| text(effort).font(ty::LABEL).color(c.ink_muted).max_lines(1)))
        .child(icon(&icons::CHEVRON_DOWN, 12.0).color(c.ink_muted))
        .on_press(|s: &mut State| super::toggle_menu(s, Menu::Provider))
}

fn composer(s: &State, working: bool) -> El {
    let c = &s.theme.c;
    let send = if working { stop_button(s) } else { view::send_button(s) };
    col().key("agent-bar").padding(step::S1H).gap(step::S1).fill(c.panel).border(1.0, c.edge).radius(radius::PANEL).role("region").label("Ask an agent")
        .child(row().px(step::S1H).pt(step::HALF).child(view::input(s)))
        .child(row().items_center().gap(step::HALF).child(agent_button(s)).children((!working).then(|| view::mode_button(s, true))).child(spacer()).child(send))
}

fn no_agent(s: &State) -> El {
    let c = &s.theme.c;
    col().key("agent-bar").padding(step::S3).gap(step::S3).fill(c.panel).border(1.0, c.edge).radius(radius::PANEL)
        .child(col().gap(step::HALF)
            .child(text("No agent found").font(ty::BODY_STRONG).color(c.ink))
            .child(text(view::no_agent_words(s)).key("agent-notice").font(ty::BODY).color(c.ink_muted).wrap().role("status")))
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
    col().key("agent-chat").pin(None, Some(BAR_H), Some(0.0), Some(0.0)).w(width).fill(c.panel)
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
                rune::Key::Text(typed) if composes && !ev.mods.alt => {
                    tx.instant();
                    s.agent_bar.edit.paste(typed);
                    s.agent_bar.edit.focused = true;
                    true
                }
                _ => false,
            }
        })
}
