use kelvin_engine::core::{Call, Diff, describe};
use rune::{El, ScrollSpec, col, el, icon, row, spacer, text};
use rune_kit::glyphs;
use serde_json::Value;

use super::State;
use super::chrome::{Cut, surface};
use super::keymap::Action;
use super::attach::RunCard;
use super::model::AgentSession;
use crate::theme::{Colors, motion, radius, size as sizes, space, text as ty};

pub const CARD_W: f32 = 440.0;
const LINE_H: f32 = 18.0;

pub(super) fn presence_dot(c: &Colors, busy: bool) -> El {
    let halo = el().key("presence-halo")
        .absolute(-4.0, -4.0)
        .size(14.0, 14.0)
        .radius(radius::FULL)
        .fill(c.ink.alpha(0.18));
    el().size(6.0, 6.0).radius(radius::FULL).fill(c.ink).children(busy.then_some(halo))
}

fn elapsed(secs: u32) -> String {
    format!("{}:{:02}", secs / 60, secs % 60)
}

fn short(text: String) -> String {
    text.chars().take(80).collect()
}

pub(super) fn activity(tool: &str, args: &Value) -> String {
    if let Some(why) = args["why"].as_str().filter(|text| !text.trim().is_empty()) {
        return why.trim().chars().take(80).map(|c| if c.is_control() { ' ' } else { c }).collect();
    }
    let words = match tool {
        "render" if args["view"].as_str() == Some("schematic") => "Looking at the schematic",
        "render" => "Looking at the board",
        "search" => "Looking for a command",
        "open" => "Opening the design",
        "check" => "Running the check",
        "query" if args["name"].as_str().is_some_and(|name| name.starts_with("schematic.")) => "Reading the schematic",
        "summary" | "query" => "Reading the design",
        "find" => "Finding items in the design",
        "edit" | "apply_batch" => return serde_json::from_value::<Vec<Call>>(args["calls"].clone()).map_or_else(|_| "Working".to_owned(), |calls| short(describe(&calls))),
        "execute" => "Running a script",
        "save" => "Saving the design",
        "undo" => "Taking the last change back",
        "redo" => "Making the change again",
        "vcs" => "Using Git",
        "project" => "Working on the project",
        _ => "Working",
    };
    words.to_owned()
}

pub(super) fn changed(diff: &Diff) -> String {
    let counts = [(diff.added.len(), "added"), (diff.modified.len(), "changed"), (diff.removed.len(), "removed")];
    counts.into_iter().filter(|(count, _)| *count > 0).map(|(count, verb)| format!("{count} {verb}")).collect::<Vec<_>>().join(", ")
}

pub fn presence(s: &State, session: &AgentSession) -> El {
    let c = &s.theme.c;
    let pending = s.doc.agent.proposal.is_some();
    let doing = if pending { "Waiting for your review".to_owned() } else { session.activity.clone() };
    row()
        .key("agent")
        .h(space::ROW_H)
        .px(space::ROW_PAD)
        .gap(space::ROW_PAD)
        .items_center()
        .max_w(280.0)
        .radius(radius::CHIP)
        .fill(c.hover)
        .role("status")
        .label(format!("{} is attached", session.name))
        .child(presence_dot(c, !pending))
        .child(text(session.name.clone()).font(ty::LABEL_STRONG).color(c.ink))
        .child(Cut::Tail.text(doing).font(ty::LABEL).color(c.ink_muted).shrink())
        .child(text(elapsed(session.elapsed_s)).font(ty::FIGURE).color(c.ink_muted))
}

fn button(s: &State, key: &str, label: &str, caps: Vec<String>, primary: bool) -> El {
    super::chrome::button_caps(&s.theme.kit, &s.theme.c, key, label, caps, super::chrome::Weight::of(primary))
}

pub(super) fn agent_run_card(s: &State, frame: &super::frame::Frame, notices: Option<[f32; 2]>) -> Option<El> {
    let card = s.agents.run_card.as_ref()?;
    if !crate::ai_switch::on(s) || s.doc.agent.proposal.is_some() {
        return None;
    }
    let [_, _, free_w, free_h] = frame.focus_rect(s);
    let below = if super::agentbar::occupies_palette(s) { super::agentbar::LIFT + 2.0 * space::ROW_H } else { 0.0 };
    let width = CARD_W.min((free_w - 2.0 * space::EDGE).max(0.0));
    let top = 56.0 + notices.map_or(0.0, |[_, h]| h + space::ROW_PAD);
    Some(frame.pin_in_focus(s, row().key("run-row").justify_end().child(run_card(s, card, width, free_h - top - space::ROW_PAD - below)), Some(top), Some(space::EDGE), None, None))
}

fn run_card(s: &State, card: &RunCard, width: f32, height: f32) -> El {
    let c = &s.theme.c;
    let caps = |action| if width < CARD_W { Vec::new() } else { s.keymap.caps(action) };
    let step_word = if card.steps == 1 { "step" } else { "steps" };
    let mut details = col().key("run-details").gap(4.0).padding(space::ROW_PAD);
    match &card.review {
        None => {
            details = details.child(Cut::Tail.text(card.latest.clone()).font(ty::BODY_STRONG).color(c.ink))
                .child(text("Comparing with the saved design…").font(ty::LABEL).color(c.ink_muted));
        }
        Some(Err(error)) => {
            details = details
                .child(text("Could not compare the changes. Check the saved design before you decide.").font(ty::LABEL).color(c.warning).wrap())
                .child(super::explain::details(error, c));
        }
        Some(Ok(review)) => {
            for line in &review.summaries {
                details = details.child(text(line.clone()).font(ty::LABEL_STRONG).color(c.ink).wrap());
            }
            let item = |line: &String| text(line.clone()).font(ty::LABEL).color(c.ink).wrap();
            details = details.children(review.items.iter().take(2).map(item));
            for picture in &review.pictures {
                let (w, h) = picture.size();
                let wide = (width - 5.0 * space::ROW_PAD).max(1.0);
                details = details.child(el().size(wide, wide * h as f32 / w as f32).pixels(picture).role("img").label("Before, after and changes"));
            }
            details = details.children(review.items.iter().skip(2).map(item));
        }
    }
    let notice = card.person_changed.then(|| row().gap(space::ROW_PAD).items_center()
        .child(el().size(sizes::STATUS_DOT, sizes::STATUS_DOT).radius(radius::FULL).fill(c.warning).a11y_hidden())
        .child(text("You changed the design during this run. Undo run stops at your change.").font(ty::LABEL).color(c.ink).shrink().wrap()));
    let body = col().key("run-lines").mx(space::ROW_PAD).radius(radius::ROW).fill(c.well)
        .max_h((height - if card.person_changed { 160.0 } else { 112.0 }).clamp(56.0, 400.0))
        .scroll(ScrollSpec { stick_bottom: false }).scroll_edge_fade(LINE_H).focusable(true).role("region").label("Changes since the last save").child(details);
    surface(c)
        .key("agent-run")
        .w(width)
        .padding(4.0)
        .transition(motion::rise(motion::MODERATE, motion::MODERATE_EXIT, -6.0))
        .role("dialog")
        .label(format!("Run from {}", card.author))
        .child(col().px(12.0).py(space::ROW_PAD).gap(4.0)
            .child(row().gap(space::ROW_PAD).items_center()
                .child(icon(&glyphs::SPARKLE, 14.0).color(c.ink))
                .child(Cut::Tail.text(format!("{} · {} {step_word}", card.author, card.steps)).font(ty::BODY_STRONG).color(c.ink).shrink()))
            .child(text("Changes since the last save").font(ty::LABEL).color(c.ink_muted))
            .children(notice))
        .child(body)
        .child(row().padding(space::ROW_PAD).gap(space::ROW_PAD).items_center()
            .child(spacer())
            .child(button(s, "undo-run", "Undo run", caps(Action::UndoAgentRun), false).on_press(|s: &mut State| s.run(Action::UndoAgentRun)))
            .child(button(s, "keep-run", "Keep", caps(Action::KeepAgentRun), true).on_press(|s: &mut State| s.run(Action::KeepAgentRun))))
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use kelvin_ax::ax::TOOLS;
    use kelvin_ax::do_keys::Keys;
    use kelvin_ax::do_tool::{Answer, run};

    use super::activity;

    type Log = Vec<(String, Value)>;

    fn recorded(log: &mut Log, tool: &str, args: Value) -> Result<Answer, String> {
        log.push((tool.to_owned(), args));
        Ok(Answer { text: "{}".to_owned(), png_base64: Vec::new() })
    }

    #[test]
    fn the_presence_line_never_shows_a_tool_name() {
        let mut tools: Vec<&str> = TOOLS.iter().map(|def| def.name).collect();
        tools.extend(["open", "do", "execute", "plugin", "vcs", "project", "preview_batch", "redo"]);
        for tool in &tools {
            let words = activity(tool, &json!({}));
            assert!(!words.is_empty() && words != *tool && words != tool.replace('_', " "), "{tool}: {words}");
        }
        assert_eq!(activity("render", &json!({})), "Looking at the board");
        assert_eq!(activity("render", &json!({ "view": "schematic" })), "Looking at the schematic");
        assert_eq!(activity("search", &json!({})), "Looking for a command");
        assert_eq!(activity("open", &json!({})), "Opening the design");
        assert_eq!(activity("check", &json!({})), "Running the check");
        assert_eq!(activity("execute", &json!({ "why": "Moving 6 capacitors near U3" })), "Moving 6 capacitors near U3");
        let long = "x".repeat(120);
        assert_eq!(activity("do", &json!({ "why": long })).chars().count(), 80);
    }

    #[test]
    fn why_reaches_the_inner_call_truncated_at_eighty_characters() {
        let mut log = Log::new();
        run(&mut log, &mut Keys::default(), recorded, json!({ "code": "return 1;", "verify": "none", "why": "y".repeat(120) })).unwrap();
        let sent = log.iter().find(|(tool, _)| tool == "execute").expect("the execute inner call").1["why"].as_str().unwrap();
        assert_eq!(sent.chars().count(), 80);
        let mut log = Log::new();
        run(&mut log, &mut Keys::default(), recorded, json!({ "code": "return 1;", "verify": "none" })).unwrap();
        let sent = log.iter().find(|(tool, _)| tool == "execute").expect("the execute inner call").1.clone();
        assert!(sent.get("why").is_none(), "{sent}");
    }
}
