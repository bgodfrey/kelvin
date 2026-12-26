use std::path::{Path, PathBuf};

use rune::{Cursor, El, col, el, icon, row, spacer, text};
use rune_kit::glyphs;
use serde_json::{Value, json};

use crate::shell::State;
use crate::shell::chrome::surface;
use crate::theme::{motion, radius, size, step, text as ty};
use crate::shell::feedback::Kind;

pub const REPOSITORY: &str = "https://github.com/hridaya423/kelvin";
pub const SPONSOR: &str = "https://github.com/sponsors/hridaya423";
const FIRST_AT: u64 = 5;
const LATER: u64 = 10;
const WIDTH: f32 = 320.0;

#[derive(Default)]
pub struct Support {
    pub due: Option<(u64, PathBuf)>,
    pub helper_launch: bool,
    pub won: bool,
}

pub fn count_start(dir: &Path) -> Support {
    if crate::ledger::read_in(dir).first_board.is_none() {
        return Support::default();
    }
    let held = crate::update_notice::section(dir, "support");
    let number = |key: &str| held.get(key).and_then(Value::as_u64);
    let opens = number("opens").unwrap_or(0).saturating_add(1);
    crate::update_notice::remember_in(dir, "support", "opens", json!(opens));
    let never = held.get("never").and_then(Value::as_bool) == Some(true);
    let due = !never && opens >= number("next").unwrap_or(FIRST_AT);
    Support { due: due.then(|| (opens, dir.to_path_buf())), helper_launch: false, won: true }
}

impl State {
    pub fn start_launch_services(&mut self, waker: rune::Waker) {
        if self.support.helper_launch {
            return;
        }
        self.crash = crate::crash::left_behind().or(self.crash.take());
        self.start_whats_new();
        if self.first_run.is_none() {
            crate::update_notice::start(&mut self.updates, waker);
            crate::usage::start(&mut self.usage);
        }
        self.count_start_for_support();
    }

    fn count_start_for_support(&mut self) {
        if crate::dialogs::session_only() || self.first_run.is_some() {
            return;
        }
        if let Some(dir) = kelvin_engine::project::user_settings_dir() {
            self.support = count_start(&dir);
        }
    }

    pub fn support_later(&mut self) {
        if let Some((opens, dir)) = self.support.due.take() {
            crate::update_notice::remember_in(&dir, "support", "next", json!(opens.saturating_add(LATER)));
        }
    }

    pub fn support_never(&mut self) {
        if let Some((_, dir)) = self.support.due.take() {
            crate::update_notice::remember_in(&dir, "support", "never", json!(true));
        }
    }

    pub fn open_page(&mut self, page: &str) {
        if !crate::remote_symbols::open_in_browser(page) {
            self.say(Kind::Refusal { near: None }, "Kelvin", format!("The page could not be opened: {page}"));
        }
    }

    pub fn support_visit(&mut self, page: &'static str) {
        self.open_page(page);
        self.support_never();
    }
}

fn shown(s: &State) -> bool {
    s.support.won && s.support.due.is_some() && !crate::shell::modal_open(s) && s.intro.is_none() && s.manager.prompt.is_none() && (crate::project_manager::welcome_shown(s) || s.engine.is_some())
}

fn link(s: &State, key: &'static str, label: &'static str, strong: bool) -> El {
    let c = &s.theme.c;
    row().key(key)
        .h(step::S6 + step::S1)
        .px(step::S2)
        .items_center()
        .radius(radius::ROW)
        .hover(c.hover)
        .press(c.pressed)
        .motion(motion::FAST)
        .cursor(Cursor::Pointer)
        .role("button")
        .label(label)
        .focus_ring(2.0, 2.0, c.accent)
        .child(text(label).font(ty::LABEL_STRONG).color(if strong { c.ink } else { c.ink_muted }))
}

pub fn card(s: &State) -> Option<El> {
    if !shown(s) {
        return None;
    }
    let c = &s.theme.c;
    let close = el()
        .key("support-close")
        .size(step::S5, step::S5)
        .center()
        .radius(radius::KEYCAP)
        .hover(c.hover)
        .press(c.pressed)
        .cursor(Cursor::Pointer)
        .role("button")
        .label("Close and remind me later")
        .focus_ring(2.0, 1.0, c.accent)
        .on_press(|s: &mut State| s.support_later())
        .child(icon(&glyphs::CLOSE, step::S3).color(c.ink_muted));
    let primary = link(s, "support-star", "Star on GitHub", true).fill(c.active).on_press(|s: &mut State| s.support_visit(REPOSITORY));
    let sponsor = link(s, "support-sponsor", "Sponsor", true).border(0.5, c.edge).on_press(|s: &mut State| s.support_visit(SPONSOR));
    Some(
        surface(c)
            .key("support-card")
            .w(WIDTH)
            .px(step::S3)
            .py(step::S3)
            .gap(step::S2)
            .role("status")
            .transition(motion::rise(motion::MODERATE, motion::MODERATE_EXIT, size::DOT))
            .child(row().px(step::S1).gap(step::S2).items_center().child(text("Enjoying Kelvin?").font(ty::BODY_STRONG).color(c.ink)).child(spacer()).child(close))
            .child(col().px(step::S1).child(text("One person builds it. Your support keeps it going.").font(ty::LABEL).color(c.ink_muted).wrap()))
            .child(row().gap(step::S2).pt(step::S1).child(primary).child(sponsor))
            .child(
                row().gap(step::S1)
                    .child(link(s, "support-later", "Remind me later", false).on_press(|s: &mut State| s.support_later()))
                    .child(link(s, "support-never", "Never show again", false).on_press(|s: &mut State| s.support_never())),
            ),
    )
}

pub fn scene(s: &mut State) {
    crate::project_manager::welcome::scene(s);
    s.support = Support { due: Some((FIRST_AT, std::env::temp_dir().join("kelvin-support-scene"))), helper_launch: false, won: true };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start(dir: &Path) -> State {
        let mut s = State::blank();
        s.support = count_start(dir);
        s
    }

    #[test]
    fn a_broken_settings_file_does_not_stop_the_start() {
        let dir = crate::test_ref::scratch("broken");
        for text in ["", r#"{"support":5}"#, r#"{"support":{"opens":"many","next":null}}"#] {
            std::fs::write(dir.join("kelvin.json"), text).unwrap();
            assert!(start(&dir).support.due.is_none(), "{text}");
            crate::ledger::record_in(&dir, crate::ledger::Event::FirstBoard { own: false, open_ms: 100, footprints: 1, layers: 2 }, 5_000);
            assert!(start(&dir).support.due.is_none(), "{text}");
            assert_eq!(crate::update_notice::section(&dir, "support")["opens"], 1, "{text}");
        }
        for text in ["not json", "[]"] {
            std::fs::write(dir.join("kelvin.json"), text).unwrap();
            assert!(start(&dir).support.due.is_none(), "{text}");
            assert_eq!(std::fs::read_to_string(dir.join("kelvin.json")).unwrap(), text, "a file that is not a JSON object is left as it is: {text}");
        }
    }

}
