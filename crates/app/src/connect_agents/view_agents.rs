use kelvin_ax::ax::{Link, Preview};
use kelvin_ax::talk::Talk;
use rune::{Cursor, El, col, el, icon, row, spacer, text};
use rune_kit::glyphs;

use super::agents::{Progress, Row};
use super::kit::{Weight, button, note};
use super::{ConnectAgents, marks};
use crate::ai_switch::Use;
use crate::shell::State;
use crate::shell::chrome::caps;
use crate::shell::keymap::Action;
use crate::shell::model::AgentMode;
use crate::shell::palette::form::chip;
use crate::theme::{Colors, radius, step, stroke, text as ty};

fn status(open: &ConnectAgents, c: &Colors, entry: &Row) -> El {
    let client = entry.seen.client;
    let enabled = open.agents.exe.is_some() && !open.agents.busy();
    match &entry.progress {
        _ if !entry.seen.found => note(c, "Not found"),
        Progress::Connected => row().gap(step::S1H).items_center().child(icon(&glyphs::CHECK, step::S3H).color(c.wire)).child(text("Connected").font(ty::BODY_MEDIUM).color(c.wire)),
        Progress::Connecting => note(c, "Connecting…"),
        _ if matches!(entry.seen.link, Link::Different(_)) => {
            button(c, &format!("replace-{}", client.id()), "Replace…", Weight::Secondary, enabled)
                .label(format!("Replace the kelvin entry of {}", client.name())).on_press(move |s: &mut State| s.replace_outside(Some(client)))
        }
        _ => button(c, &format!("connect-{}", client.id()), "Connect", Weight::Secondary, enabled)
            .label(format!("Connect {}", client.name())).on_press(move |s: &mut State| s.connect_agent(client, false)),
    }
}

fn diff(c: &Colors, change: &Result<Preview, String>) -> El {
    let change = match change {
        Err(error) => return note(c, error).color(c.error),
        Ok(change) => change,
    };
    let before = &change.before;
    let after = &change.after;
    let common = before.chars().zip(after.chars()).take_while(|(a, b)| a == b).map(|(ch, _)| ch.len_utf8()).sum::<usize>();
    let end = before[common..].chars().rev().zip(after[common..].chars().rev()).take_while(|(a, b)| a == b).map(|(ch, _)| ch.len_utf8()).sum::<usize>();
    let block = |label: &str, value: &str| {
        let delta = &value[common..value.len() - end];
        let lines = delta.lines().take(12).collect::<Vec<_>>().join("\n");
        col().gap(step::S1).child(note(c, label)).child(text(if lines.is_empty() { "(none)".to_owned() } else { lines }).font(ty::MONO).color(c.ink).wrap().selectable(true))
    };
    col().gap(step::S2).child(block("Before", before)).child(block("After", after))
}

fn client_row(open: &ConnectAgents, c: &Colors, entry: &Row) -> El {
    let client = entry.seen.client;
    let config = &entry.config;
    let paths = match &entry.skill {
        Some(skill) => format!("{config} and {}", skill.trim_end_matches("/SKILL.md")),
        None => config.clone(),
    };
    let mut details = col().gap(step::HALF).grow(1.0).min_w(0.0)
        .child(text(client.name()).font(ty::BODY_STRONG).color(c.ink))
        .child(text(paths).font(ty::MONO).color(c.ink_muted).wrap());
    if let Progress::Failed(cause) = &entry.progress {
        details = details.child(note(c, cause).color(c.error));
    }
    let mut body = col().gap(step::S1).py(step::S2).border_sides([stroke::HAIRLINE, 0.0, 0.0, 0.0], c.rule)
        .child(row().gap(step::S3).items_center().child(icon(marks::of(client), step::S5).color(c.ink)).child(details).child(status(open, c, entry)));
    if entry.seen.found && matches!(entry.progress, Progress::Waiting | Progress::Failed(_)) {
        let shown = open.preview.as_ref().filter(|(which, _)| *which == client);
        let toggle = button(c, &format!("show-{}", client.id()), if shown.is_some() { "Hide change" } else { "Show the change" }, Weight::Quiet, open.agents.exe.is_some() && !open.agents.busy())
            .on_press(move |s: &mut State| s.show_change(client));
        body = body.child(row().pl(step::S4).child(toggle)).children(shown.map(|(_, change)| diff(c, change)));
    }
    if let Link::Different(old) = &entry.seen.link && open.replacing == Some(client) {
        let backup = config.rsplit('/').next().unwrap_or(config);
        body = body.child(col().pl(step::S6).gap(step::S2)
            .child(text(format!("{} already has an entry in {config} ({old}). Replace it with this Kelvin?", client.name())).font(ty::BODY).color(c.ink).wrap())
            .child(note(c, format!("The old file is kept as {backup}.bak. Existing backups are numbered.")))
            .child(row().gap(step::S2)
                .child(button(c, "keep-existing", "Keep existing", Weight::Quiet, true).on_press(|s: &mut State| s.replace_outside(None)))
                .child(button(c, "confirm-replace", format!("Replace in {config}"), Weight::Primary, true).on_press(move |s: &mut State| s.connect_agent(client, true)))));
    }
    body
}

fn picks<T: Copy + PartialEq + 'static>(c: &Colors, key: &str, label: &str, all: [T; 3], chosen: T, name: fn(T) -> &'static str, pick: fn(&mut State, T)) -> El {
    let chips = all.into_iter().enumerate().map(|(at, value)| {
        chip(format!("{key}-{at}"), name(value).to_owned(), value == chosen, c).on_press(move |s: &mut State| pick(s, value))
    });
    col().gap(step::S1H)
        .child(text(label).font(ty::BODY_STRONG).color(c.ink).wrap())
        .child(row().role("radiogroup").label(label).gap(step::S1H).flex_wrap().children(chips))
}

fn level(value: Talk) -> &'static str {
    match value {
        Talk::New => "is new to electronics",
        Talk::Some => "has built a few boards",
        Talk::Expert => "designs electronics",
    }
}

fn in_kelvin(s: &State) -> El {
    let c = &s.theme.c;
    let chosen = Use::of(crate::ai_switch::on(s), s.ui.agent_mode);
    let talk = (chosen != Use::Off).then(|| picks(c, "preferences-talk", "Bots talk to me as someone who", [Talk::New, Talk::Some, Talk::Expert], s.ui.talk, level, |s, value| crate::ai_switch::keep(s, s.ui.agent_mode, value)));
    col().gap(step::S3).pb(step::S3)
        .child(col().gap(step::S1H)
            .child(picks(c, "preferences-ai", "AI in Kelvin", Use::ALL, chosen, Use::title, crate::ai_switch::choose))
            .child(text(if chosen == Use::Off { "No agent bar, no agent commands, no MCP. Your chats and bots stay on this computer." } else { chosen.words() }).font(ty::LABEL).color(c.ink_muted).wrap()))
        .children(talk)
}

const OUTSIDE_MODES: [(AgentMode, &str, &str); 3] = [
    (AgentMode::Review, "Review", "Accept or reject each change before it applies. The agent waits for you."),
    (AgentMode::ApplyThenReview, "Auto-apply", "Changes apply at once. Keep or undo the run afterwards. Saving and file operations still ask."),
    (AgentMode::TrustedLive, "Trusted", "Changes apply and save inside the project without asking. Undo the run any time."),
];

fn review_choice(s: &State, c: &Colors) -> El {
    let choices = OUTSIDE_MODES.map(|(mode, title, detail)| {
        let on = s.preferences.as_ref().is_some_and(|p| p.outside_review == mode);
        row().key(format!("outside-review-{title}")).gap(step::S3).items_center().px(step::S2).py(step::S1H).radius(radius::ROW)
            .fill(if on { c.selected_wash } else { c.panel.alpha(0.0) })
            .hover(c.hover).press(c.pressed).cursor(Cursor::Pointer).focusable(true)
            .role("radio").label(format!("{title}. {detail}")).checked(on)
            .child(col().gap(step::HALF).grow(1.0).min_w(0.0).child(text(title).font(ty::BODY_STRONG).color(c.ink)).child(note(c, detail)))
            .child(el().w(step::S4).children(on.then(|| icon(&glyphs::CHECK, step::S3H).color(c.ink))))
            .on_press(move |s: &mut State| s.set_outside_review(mode))
    });
    col().gap(step::S1).role("radiogroup").label("Review for agents outside Kelvin")
        .child(text("When an outside agent changes a design").font(ty::BODY_STRONG).color(c.ink))
        .children(choices)
        .child(note(c, "Save preferences to apply this choice to every project on this computer. Access permissions stay the same."))
}

pub fn view(s: &State) -> El {
    let c = &s.theme.c;
    let page = col().px(step::S4).gap(step::S2).child(in_kelvin(s));
    if !s.ui.ai {
        return page;
    }
    let page = page.child(review_choice(s, c));
    if kelvin_engine::flatpak::running() {
        let command = format!("{} mcp --attach", kelvin_engine::flatpak::CLI);
        let copied = command.clone();
        let copy = button(c, "copy-attach", "Copy", Weight::Quiet, true).on_press_tx(move |_: &mut State, tx| tx.copy(copied.clone()));
        return page
            .child(note(c, "Flatpak keeps Kelvin apart from the agents on this computer. Add this MCP server to your agent:"))
            .child(row().items_center().child(text(command).font(ty::MONO).color(c.ink).selectable(true)).child(spacer()).child(copy));
    }
    let Some(open) = s.connect_agents.as_deref() else { return page.child(note(c, "No agents found.")) };
    let keys = s.keymap.caps(Action::AgentBar);
    let copy = button(c, "copy-attach", "Copy", Weight::Quiet, true).on_press_tx(|_: &mut State, tx| tx.copy("kelvin mcp --attach"));
    page.child(row().items_center().gap(step::S2).child(note(c, "Kelvin’s own agent bar")).child(caps(c, &keys)).child(note(c, "needs none of this.")).child(spacer())
            .child(button(c, "scan-agents", "Look again", Weight::Quiet, !open.agents.busy()).on_press(State::scan_outside_agents)))
        .child(note(c, "Connect adds a kelvin entry to the config file listed under the agent. Connect only agents you use outside Kelvin."))
        .children(open.agents.exe.is_none().then(|| note(c, "The kelvin command was not found beside this app.").color(c.error)))
        .children(open.agents.rows.iter().map(|entry| client_row(open, c, entry)))
        .child(row().items_center().child(text("kelvin mcp --attach").font(ty::MONO).color(c.ink).selectable(true)).child(spacer()).child(copy))
}
