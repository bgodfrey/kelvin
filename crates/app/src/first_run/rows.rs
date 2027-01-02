use std::time::SystemTime;

use kelvin_engine::project::carry_over::{Found, Missing, MissingLibrary, Part};
use rune::{Cursor, El, col, el, icon, row, spacer, text};
use rune_kit::glyphs;

use super::FirstRun;
use super::view::link;
use crate::project_manager::welcome::home_relative;
use crate::shell::State;
use crate::shell::inspector::switch;
use crate::shell::keymap::Action;
use crate::theme::{Colors, motion, radius, space, step, stroke, text as ty};

const ROW_H: f32 = 48.0;
const NAMED_THEMES: usize = 3;
const NAMED_MISSING: usize = 4;
const ENTER_STEP: [f32; 5] = [0.0, 0.05, 0.09, 0.12, 0.145];
const MARK_AFTER: f32 = 0.22;
const NEW_FORMAT: (i32, i32) = (10, 0);

pub fn part_name(part: Part) -> &'static str {
    match part {
        Part::Settings => "Settings",
        Part::Keys => "Keys",
        Part::Colours => "Colors",
        Part::Libraries => "Libraries",
    }
}

fn plural(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

fn themes(names: &[String]) -> String {
    let shown = names.iter().take(NAMED_THEMES).cloned().collect::<Vec<_>>().join(", ");
    let more = names.len().saturating_sub(NAMED_THEMES);
    let more = if more > 0 { format!(" and {more} more") } else { String::new() };
    format!("{}: {shown}{more}.", plural(names.len(), "color theme", "color themes"))
}

pub fn sentence(s: &State, found: &Found, part: Part, on: bool) -> String {
    match part {
        Part::Settings => "Units, grid, mouse and display options.".to_owned(),
        Part::Keys if !on => format!("Kelvin's own keys. {} switches to KiCad's.", s.keymap.caps(Action::SwitchKeymap).join(" ")),
        Part::Keys if found.keys.custom == 0 => "KiCad shortcuts.".to_owned(),
        Part::Keys => format!("KiCad shortcuts with {}.", plural(found.keys.custom, "change", "changes")),
        Part::Colours => themes(&found.colours.themes),
        Part::Libraries if !on => "Kelvin uses KiCad's standard libraries.".to_owned(),
        Part::Libraries if found.libraries.symbol + found.libraries.footprint == 0 => "KiCad's standard libraries.".to_owned(),
        Part::Libraries => {
            let paths = found.settings.variables.len();
            let paths = if paths > 0 { format!(" · {}", plural(paths, "custom path", "custom paths")) } else { String::new() };
            format!("{} symbol, {} footprint{paths}.", found.libraries.symbol, found.libraries.footprint)
        }
    }
}

fn recent_sentence(found: &Found) -> String {
    let gone = found.recent.gone;
    let gone = if gone > 0 { format!(" {gone} moved or deleted.") } else { String::new() };
    format!("{} found.{gone}", found.recent.present.len())
}

fn shown_parts(found: &Found) -> impl Iterator<Item = Part> {
    let colors = !found.colours.themes.is_empty();
    [Part::Settings, Part::Keys, Part::Colours, Part::Libraries].into_iter().filter(move |part| *part != Part::Colours || colors)
}

fn selectable(found: &Found, part: Part) -> bool {
    part != Part::Libraries || found.libraries.symbol + found.libraries.footprint > 0
}

pub(super) fn summary(open: &FirstRun, c: &Colors) -> El {
    let row = |label: &str, value: &str| row().gap(step::S3).py(step::S2)
        .border_sides([stroke::HAIRLINE, 0.0, 0.0, 0.0], c.rule)
        .child(text(label).w(100.0).font(ty::LABEL).color(c.ink_muted))
        .child(text(value).grow(1.0).min_w(0.0).wrap().font(ty::LABEL_STRONG).color(c.ink));
    let mode = crate::ai_switch::Use::of(open.ai, open.agent_mode);
    let parts = open.source().and_then(|found| {
        let selected = shown_parts(found).filter(|&part| selectable(found, part) && open.parts.holds(part)).map(part_name).collect::<Vec<_>>();
        (!selected.is_empty()).then(|| row(&found.name, &selected.join(", ")))
    });
    let agents = open.agents.found().filter(|agent| agent.ticked).map(|agent| agent.seen.client.name()).collect::<Vec<_>>();
    col().children(parts).child(row("AI", mode.title()))
        .children((open.ai && !agents.is_empty()).then(|| row("Connect", &agents.join(", "))))
}

fn check_mark(c: &Colors, key: String, delay: f32) -> El {
    el().key(key).size(16.0, 16.0).center().transition(motion::fade(motion::SLOW, motion::FAST_EXIT)).enter_delay(delay).a11y_hidden().child(icon(&glyphs::CHECK_SMALL, 16.0).color(c.ink))
}

struct Line {
    key: String,
    name: &'static str,
    words: String,
    first: bool,
    delay: f32,
}

fn ledger_row(c: &Colors, line: Line, control: Option<El>, under: Option<El>, below: Option<El>) -> El {
    let words = text(line.words).font(ty::LABEL).color(c.ink_muted).wrap().min_w(0.0);
    let body = col().grow(1.0).min_w(0.0).child(text(line.name).font(ty::BODY_MEDIUM).color(c.ink)).child(words).children(under);
    let head = row().min_h(ROW_H).py(step::S1H).gap(step::S3).items_center().child(body).children(control);
    col().key(line.key)
        .border_sides([if line.first { stroke::HAIRLINE } else { 0.0 }, 0.0, stroke::HAIRLINE, 0.0], c.rule)
        .transition(motion::rise(motion::SLOW, motion::FAST_EXIT, 6.0))
        .enter_delay(line.delay)
        .child(head)
        .children(below)
}

fn missing_list(c: &Colors, missing: &[MissingLibrary]) -> El {
    let reason = |library: &MissingLibrary| match &library.because {
        Missing::NotFound => "Folder not found".to_owned(),
        Missing::VariableUnset(name) => format!("Path variable {name} is not set"),
    };
    let rows = missing.iter().take(NAMED_MISSING).enumerate().map(|(at, library)| {
        col().key(format!("first-run-missing-{at}"))
            .gap(space::STRIP_GAP)
            .child(crate::shell::chrome::cut(text(&library.nickname).font(ty::LABEL_STRONG).color(c.ink), &library.nickname, crate::shell::chrome::Cut::Tail))
            .child(crate::shell::chrome::cut(text(home_relative(&library.expanded)).font(ty::MONO).color(c.ink_muted), home_relative(&library.expanded), crate::shell::chrome::Cut::Middle))
            .child(text(reason(library)).font(ty::LABEL).color(c.warning))
    });
    let more = missing.len().saturating_sub(NAMED_MISSING);
    col().key("first-run-missing")
        .gap(step::S2)
        .pb(step::S2)
        .children(rows)
        .children((more > 0).then(|| text(format!("and {more} more")).font(ty::LABEL).color(c.ink)))
}

fn libraries_under(s: &State, open: &FirstRun, found: &Found) -> Option<(El, Option<El>)> {
    let c = &s.theme.c;
    let missing = &found.libraries.missing;
    if missing.is_empty() || !open.parts.libraries {
        return None;
    }
    let count = plural(missing.len(), "missing folder", "missing folders");
    let see = link(c, "first-run-see-missing", if open.see_missing { "Hide" } else { "See which" }).ml(-step::S1H).on_press(|s: &mut State| s.first_run_see_missing());
    let line = row().gap(step::S2).items_center().flex_wrap().child(text(count).font(ty::LABEL).color(c.warning)).child(see);
    Some((line, open.see_missing.then(|| missing_list(c, missing))))
}

fn ledger(s: &State, open: &FirstRun, found: &Found) -> El {
    let c = &s.theme.c;
    let mut list = col().key("first-run-ledger");
    let mut at = 0;
    for part in shown_parts(found) {
        let on = open.parts.holds(part);
        let control = selectable(found, part).then(|| {
            el().key(format!("first-run-switch-{}", part_name(part)))
                .py(step::S1H).px(step::S1)
                .radius(radius::ROW)
                .role("switch")
                .label(format!("Import {}", part_name(part)))
                .checked(on)
                .cursor(Cursor::Pointer)
                .focus_ring(2.0, 0.0, c.accent)
                .on_press(move |s: &mut State| s.first_run_toggle(part))
                .child(switch(Some(on), c))
        });
        let (under, below) = (part == Part::Libraries).then(|| libraries_under(s, open, found)).flatten().map_or((None, None), |(line, list)| (Some(line), list));
        let line = Line { key: format!("first-run-row-{}", part_name(part)), name: part_name(part), words: sentence(s, found, part, on), first: at == 0, delay: ENTER_STEP[at] };
        list = list.child(ledger_row(c, line, control, under, below));
        at += 1;
    }
    let line = Line { key: "first-run-row-recent".into(), name: "Recent boards", words: recent_sentence(found), first: false, delay: ENTER_STEP[at] };
    list.child(ledger_row(c, line, Some(check_mark(c, "first-run-mark-recent".into(), ENTER_STEP[at] + MARK_AFTER)), None, None))
}

fn used(found: &Found) -> Option<String> {
    let seconds = SystemTime::now().duration_since(found.last_used?).ok()?.as_secs();
    let days = seconds / 86_400;
    Some(match days {
        0 => "Used today".to_owned(),
        1 => "Used yesterday".to_owned(),
        _ => format!("Used {days} days ago"),
    })
}

fn sources(s: &State, open: &FirstRun) -> El {
    let c = &s.theme.c;
    let chips = open.found.iter().enumerate().map(|(at, found)| {
        let on = at == open.source;
        let chip = el().key(format!("first-run-source-{at}"))
            .h(space::BUTTON_H)
            .px(step::S2H)
            .center()
            .radius(radius::BUTTON)
            .role("radio")
            .label(&found.name)
            .checked(on)
            .cursor(Cursor::Pointer)
            .motion(motion::FAST)
            .focus_ring(2.0, 0.0, c.accent)
            .on_press(move |s: &mut State| s.first_run_pick_source(at))
            .child(text(&found.name).font(ty::LABEL_STRONG).color(if on { c.ink } else { c.ink_muted }));
        if on { chip.border(stroke::RING, c.ink) } else { chip.border(stroke::HAIRLINE, c.edge).hover(c.hover).press(c.pressed) }
    });
    let used = open.source().and_then(used).map(|words| text(words).font(ty::LABEL).color(c.ink_muted));
    let chips = (open.found.len() > 1).then(|| row().gap(step::S1H).flex_wrap().role("radiogroup").label("KiCad version").children(chips));
    let single = (open.found.len() == 1).then(|| text(&open.found[0].name).font(ty::LABEL_STRONG).color(c.ink));
    row().gap(step::S2H).items_center().flex_wrap().children(chips).children(single).children(used)
}

fn format_note(open: &FirstRun) -> Option<String> {
    let found = open.source().filter(|found| found.version < NEW_FORMAT)?;
    let name = &found.name;
    Some(format!("{name} cannot open boards saved in KiCad 10’s format. With backups on, Kelvin keeps a copy before the first save."))
}

pub fn view(s: &State, open: &FirstRun) -> El {
    let c = &s.theme.c;
    let Some(found) = open.source() else { return col() };
    let note = |words: String| text(words).font(ty::LABEL).color(c.ink_muted).wrap().min_w(0.0);
    let other = link(c, "first-run-folder", "Change folder\u{2026}").on_press_tx(|s: &mut State, tx| s.first_run_browse_folder(tx));
    let error = open.folder_error.then(|| text("That folder holds no KiCad settings.").font(ty::LABEL).color(c.error));
    col().gap(step::S2)
        .child(row().mr(-step::S2).gap(step::S1).items_center().flex_wrap().child(sources(s, open)).child(spacer()).child(other))
        .children(format_note(open).map(note))
        .child(ledger(s, open, found))
        .children(error)
        .child(note(if kelvin_engine::flatpak::running() { "Kelvin sends anonymous counts. It never sends designs or file names. Change this in Preferences.".to_owned() } else { "Kelvin sends anonymous counts and checks GitHub for updates at startup and hourly. It never sends designs or file names. Change both in Preferences.".to_owned() }))
}
