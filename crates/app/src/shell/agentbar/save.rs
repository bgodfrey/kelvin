use rune::{El, Key, TextEdit, edit_access, icon, row, text, text_input};
use rune_kit::glyphs;
use serde_json::Value;

use super::super::State;
use super::super::chrome::{Cut, caps};
use super::super::keymap::Action;
use super::store::{Outcome, Turn};
use super::view::soft;
use crate::theme::{radius, text as ty};

const MOST_SCRIPTS: usize = 6;
const LONGEST_SCRIPT: usize = 24_000;
const LONGEST_NAME: usize = 60;
const SUGGESTED_NAME: usize = 40;
const DESCRIBED: usize = 160;

#[derive(Default)]
pub(super) struct SaveAs {
    awaiting: Option<String>,
    pub(super) asking: Option<usize>,
    pub(super) name: TextEdit,
    pub(super) problem: Option<String>,
    pub(super) saved: Option<(usize, String)>,
}

impl SaveAs {
    pub(super) fn clear(&mut self) {
        *self = SaveAs::default();
    }

    pub(super) fn call(&mut self, tool: &str, args: &Value) {
        self.awaiting = (tool == "execute" && args["preview"] != true).then(|| args["code"].as_str().map(str::to_owned)).flatten().filter(|code| code.len() <= LONGEST_SCRIPT);
    }
}

pub(super) fn applied(s: &mut State) {
    let bar = &mut s.agent_bar;
    let Some(code) = bar.save.awaiting.take() else { return };
    if let Some(turn) = bar.turn().filter(|turn| turn.scripts.len() < MOST_SCRIPTS) {
        turn.scripts.push(code);
    }
}

fn suggested(prompt: &str) -> String {
    let line = prompt.lines().next().unwrap_or_default().trim().trim_end_matches(['.', '?', '!', ':']);
    match line.char_indices().nth(SUGGESTED_NAME) {
        Some((at, _)) => line[..at].rsplit_once(' ').map_or(&line[..at], |(words, _)| words).to_owned(),
        None => line.to_owned(),
    }
}

pub(super) fn begin(s: &mut State, turn: usize) {
    let Some(prompt) = s.agent_bar.conversation.turns.get(turn).map(|turn| turn.prompt.clone()) else { return };
    let mut name = TextEdit::new(suggested(&prompt));
    name.set_selection(0, name.text.len());
    name.focused = true;
    s.agent_bar.edit.focused = false;
    s.agent_bar.save = SaveAs { asking: Some(turn), name, ..SaveAs::default() };
}

fn cancel(s: &mut State) {
    s.agent_bar.save.asking = None;
    s.agent_bar.save.problem = None;
    s.agent_bar.edit.focused = true;
}

pub(super) fn commit(s: &mut State) {
    let Some(turn) = s.agent_bar.save.asking else { return };
    let name = s.agent_bar.save.name.text.trim().to_owned();
    let problem = |s: &mut State, words: String| s.agent_bar.save.problem = Some(words);
    if name.is_empty() {
        return problem(s, "Name the command.".to_owned());
    }
    if name.chars().count() > LONGEST_NAME {
        return problem(s, format!("Use at most {LONGEST_NAME} characters."));
    }
    let Some((scripts, prompt)) = s.agent_bar.conversation.turns.get(turn).map(|turn| (turn.scripts.clone(), turn.prompt.clone())) else { return };
    let Some(folder) = s.engine.as_ref().map(|engine| engine.design().dir.clone()).filter(|dir| !dir.as_os_str().is_empty()) else {
        return problem(s, "Save the project first. A command is kept in its .kelvin/plugins folder.".to_owned());
    };
    let root = kelvin_plugins::project_plugins(&folder);
    let id = kelvin_plugins::command_id(&root, &name);
    let described: String = prompt.chars().take(DESCRIBED).collect();
    match kelvin_plugins::save_command(&root, &id, &name, &described, &scripts) {
        Ok(_) => {
            s.plugin_saved(&id);
            s.agent_bar.save = SaveAs { saved: Some((turn, name)), ..SaveAs::default() };
            s.agent_bar.edit.focused = true;
        }
        Err(failure) => problem(s, failure.to_string()),
    }
}

fn on_key(s: &mut State, ev: &rune::KeyEvent, tx: &mut rune::Tx) -> bool {
    if s.agent_bar.save.name.is_composing() {
        return false;
    }
    match ev.key {
        Key::Enter if !ev.mods.shift => {
            tx.instant();
            commit(s);
            true
        }
        Key::Escape => {
            tx.instant();
            cancel(s);
            true
        }
        _ => false,
    }
}

pub(super) fn view(s: &State, k: usize, turn: &Turn) -> Option<El> {
    let c = &s.theme.c;
    let save = &s.agent_bar.save;
    if turn.outcome != Outcome::Answered || turn.scripts.is_empty() || s.agent_bar.running.is_some() {
        return None;
    }
    if let Some((_, name)) = save.saved.as_ref().filter(|(saved, _)| *saved == k) {
        return Some(
            row().key("agent-save-done").gap(8.0).items_center().role("status")
                .child(icon(&glyphs::CHECK_SMALL, 14.0).color(c.ink_muted))
                .child(Cut::Middle.text(format!("Saved as \u{201c}{name}\u{201d}. Run it from")).font(ty::LABEL).color(c.ink_muted).max_lines(1).shrink())
                .child(caps(c, &s.keymap.caps(Action::Palette))),
        );
    }
    if save.asking == Some(k) {
        let field = text_input(&save.name, ty::BODY)
            .color(c.ink)
            .key("agent-save-name")
            .label("Command name")
            .autofocus()
            .placeholder("Name this command", c.ink_muted)
            .caret(c.accent, c.accent_wash)
            .on_edit(edit_access(|s: &mut State| &mut s.agent_bar.save.name))
            .on_input_key(on_key);
        let line = row().gap(8.0).items_center().child(row().grow(1.0).min_w(0.0).h(28.0).px(8.0).items_center().radius(radius::ROW).fill(c.well).child(field.grow(1.0).min_w(0.0)))
            .child(soft(c, "agent-save-confirm", "Save the command").px(8.0).h(24.0).child(text("Save").font(ty::LABEL_STRONG).color(c.ink)).on_press(commit))
            .child(soft(c, "agent-save-cancel", "Cancel saving").px(8.0).h(24.0).child(text("Cancel").font(ty::LABEL).color(c.ink_muted)).on_press(cancel));
        return Some(rune::col().key("agent-save").gap(4.0).child(line).children(save.problem.as_ref().map(|words| text(words.clone()).font(ty::LABEL).color(c.error).wrap().role("alert"))));
    }
    Some(soft(c, "agent-save-command", "Save this run as a command in the palette").px(8.0).h(24.0).child(text("Save as command").font(ty::LABEL).color(c.ink_muted)).on_press(move |s: &mut State| begin(s, k)))
}

#[cfg(test)]
mod tests {
    use super::suggested;

    #[test]
    fn the_suggested_name_is_the_first_line_of_the_request_cut_at_a_word() {
        assert_eq!(suggested("Align selected LEDs on a ring."), "Align selected LEDs on a ring");
        assert_eq!(suggested("Append the omega sign to every resistor that has an MPN field\nthen check"), "Append the omega sign to every resistor");
        assert_eq!(suggested("  "), "");
    }
}
