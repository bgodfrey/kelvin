use kelvin_engine::jobs::{RPT_SEVERITY_ERROR, RPT_SEVERITY_EXCLUSION, RPT_SEVERITY_WARNING};
use rune::{Align, Color, Cursor, El, Icon, Key, KeyEvent, LiveRegion, Side, Tx, col, el, row, spacer, text};
use rune_kit::{Button, ButtonVariant, Checkbox, ControlSize, Kit, SegmentedControl};

use super::edit::{CheckPick, pick_now};
use super::list::{back, list, subtitle};
use super::run::{Checker, Problem, Section};
use super::{panel_kit, severity_mark};
use super::super::chrome::{Weight, icon_button, scrolled};
use super::super::keymap::Action;
use super::super::model::{Severity, Violation};
use super::super::State;
use crate::theme::{Colors, motion, radius, space, step, stroke, text as ty};

pub const PANEL_W: f32 = 320.0;
pub const PANEL_MIN_W: f32 = 280.0;
const OPTIONS_MENU_W: f32 = 280.0;
const DETAIL_SHARE: f32 = 0.42;
const RUN_BAR_H: f32 = 52.0;
const TOUR_EMPTY_TOP: f32 = 59.0;

static PREVIOUS: Icon = Icon {
    name: "kelvin-marker-previous",
    view: 16.0,
    body: r#"<g fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"><path d="M4.5 10L8 6.5L11.5 10"/></g>"#,
};
static NEXT: Icon = Icon {
    name: "kelvin-marker-next",
    view: 16.0,
    body: r#"<g fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"><path d="M4.5 6.5L8 10L11.5 6.5"/></g>"#,
};
static OPTIONS: Icon = Icon {
    name: "kelvin-checks-options",
    view: 16.0,
    body: r#"<g fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"><path d="M2.5 5H5.5M10.5 5H13.5M2.5 11H8M12.5 11H13.5"/><circle cx="8" cy="5" r="2"/><circle cx="10.5" cy="11" r="2"/></g>"#,
};

pub(super) fn describe(s: &State, v: &Violation) -> String {
    let at = subtitle(s, v);
    if at.is_empty() { v.rule.clone() } else { format!("{} at {at}", v.rule) }
}

fn elapsed(seconds: f64) -> String {
    if seconds >= 60.0 { format!("{} min {} s", seconds as u64 / 60, seconds as u64 % 60) } else { format!("{seconds:.2} s") }
}

fn ago(s: &State) -> String {
    let ago = s.ui.now - s.checks.done_at;
    if s.checks.done_at == 0.0 || ago < 60.0 {
        "just now".to_owned()
    } else if ago < 3600.0 {
        format!("{} min ago", (ago / 60.0) as u64)
    } else {
        format!("{} h ago", (ago / 3600.0) as u64)
    }
}

fn run_why(s: &State) -> Option<String> {
    let available = s.engine.as_ref().is_some_and(|engine| match s.checks.shown {
        Checker::Electrical => engine.design().schematic.is_some(),
        Checker::Design => engine.design().board.is_some(),
    });
    let short = s.checks.shown.short();
    if s.checks.running.is_some() {
        Some(format!("A check is running. Cancel it to start {short} again."))
    } else if !available {
        Some(format!("Open a {} to run {short}.", if s.checks.shown == Checker::Design { "board" } else { "schematic" }))
    } else {
        None
    }
}

fn run_action(s: &State) -> Action {
    if s.checks.shown == Checker::Design { Action::RunDrc } else { Action::RunErc }
}

fn title_bar(s: &State, c: &Colors) -> El {
    row().key("checks-header")
        .h(space::HEADER_H)
        .pl(step::S4)
        .pr(step::S2)
        .items_center()
        .border_sides([0.0, 0.0, 0.5, 0.0], c.rule)
        .child(text("Checks").font(ty::BODY_STRONG).color(c.ink))
        .child(spacer())
        .child(
            icon_button(c, "checks-close".into(), &rune_kit::glyphs::CLOSE, space::ICON_BUTTON, false)
                .role("button")
                .label("Close Checks")
                .help("Close Checks")
                .help_keys(s.keymap.caps(Action::ToggleChecks))
                .on_press_tx(|s: &mut State, tx| super::super::dock::run_by_key(s, tx.by_keys(), Action::ToggleChecks)),
        )
}

fn segments(s: &State, k: &Kit) -> El {
    let mut names = vec!["DRC", "ERC", "Parity", "Signal"];
    names.extend(crate::ai_switch::on(s).then_some("Chips"));
    let place = |name: &str| names.iter().position(|tab| *tab == name).unwrap_or(0);
    let selected = match (s.checks.shown, s.checks.page()) {
        _ if s.checks.old_files.open => usize::MAX,
        _ if s.checks.signals.open => 3,
        _ if s.checks.datasheets.open => place("Chips"),
        (Checker::Design, Section::Parity) => 2,
        (Checker::Design, _) => 0,
        (Checker::Electrical, _) => 1,
    };
    let tabs = names.clone();
    let main = SegmentedControl::new(&names, Some(selected).filter(|tab| *tab < names.len()))
        .fit()
        .label("Checker")
        .on_pick(move |s: &mut State, i, tx| {
            if tx.by_keys() {
                tx.instant();
            }
            super::old_files::close(s);
            if tabs[i] == "Chips" {
                super::signals::close(s);
                super::datasheets::open(s);
                return;
            }
            if i == 3 {
                super::signals::open(s);
                return;
            }
            super::datasheets::close(s);
            super::signals::close(s);
            match i {
                0 => {
                    s.show_checker(Checker::Design);
                    s.show_page(Section::Violations);
                }
                1 => {
                    s.show_checker(Checker::Electrical);
                    s.show_page(Section::Violations);
                }
                _ => {
                    s.show_checker(Checker::Design);
                    s.show_page(Section::Parity);
                }
            }
        })
        .build(k)
        .key("checks-checker")
        .w_full();
    let old = s.checks.old_files.found.as_ref().map(|_| {
        SegmentedControl::new(&["Old files"], s.checks.old_files.open.then_some(0))
            .width(None)
            .label("Old factory files")
            .on_pick(|s: &mut State, _, _tx| super::old_files::open(s))
            .build(k)
            .key("checks-old-files")
    });
    col().gap(step::S2).child(main).children(old)
}

fn count_text(count: usize, overflowed: bool, one: &str, many: &str) -> String {
    format!("{count}{} {}", if overflowed { "+" } else { "" }, if count == 1 && !overflowed { one } else { many })
}

fn filter_chip(key: &str, name: &str, on: bool, mark: El, words: Option<String>, c: &Colors, toggle: impl Fn(&mut State) + 'static) -> El {
    row().key(key)
        .h(space::FIELD_H)
        .px(step::S2)
        .gap(step::S1H)
        .items_center()
        .radius(radius::TIP)
        .fill(if on { c.active } else { Color::TRANSPARENT })
        .hover(c.hover).press(c.pressed)
        .cursor(Cursor::Pointer)
        .motion(motion::FAST)
        .role("checkbox")
        .checked(on)
        .label(format!("Show {name}"))
        .focusable(true)
        .help(if on { format!("Hide {name}") } else { format!("Show {name}") })
        .on_press_tx(move |s: &mut State, tx| {
            if tx.by_keys() {
                tx.instant();
            }
            toggle(s);
        })
        .child(el().size(step::S2H, step::S2H).center().opacity(if on { 1.0 } else { 0.45 }).child(mark))
        .children(words.map(|words| text(words).font(ty::FIGURE).color(if on { c.ink } else { c.ink_muted })))
}

fn filters(s: &State, c: &Colors) -> Option<El> {
    let counts = s.checks.page_counts()?;
    let severities = s.checks.severities();
    let on = |bit: i32| severities & bit != 0;
    let (errors, warnings, excluded) = (counts[0], counts[1], counts[2]);
    let ignored = s.checks.ignored().len();
    let ignored_page = s.checks.page() == Section::Ignored;
    let mark = |severity, count: usize| if s.tour.is_some() && count == 0 { el().size(8.0, 8.0).radius(radius::FULL).border(1.25, c.ink_muted) } else { severity_mark(severity, c) };
    let error_chip = filter_chip("checks-show-errors", "errors", on(RPT_SEVERITY_ERROR), mark(Severity::Error, errors.0), Some(count_text(errors.0, errors.1, "error", "errors")), c, |s| s.toggle_severity(RPT_SEVERITY_ERROR));
    let warning_chip = filter_chip("checks-show-warnings", "warnings", on(RPT_SEVERITY_WARNING), mark(Severity::Warning, warnings.0), Some(count_text(warnings.0, warnings.1, "warning", "warnings")), c, |s| s.toggle_severity(RPT_SEVERITY_WARNING));
    let excluded_chip = (excluded.0 > 0 || on(RPT_SEVERITY_EXCLUSION))
        .then(|| filter_chip("checks-show-excluded", "excluded", on(RPT_SEVERITY_EXCLUSION), severity_mark(Severity::Exclusion, c), Some(format!("{} excluded", excluded.0)), c, |s| s.toggle_severity(RPT_SEVERITY_EXCLUSION)));
    let ignored_chip = (ignored > 0 || ignored_page).then(|| {
        filter_chip("checks-ignored-chip", "ignored tests", ignored_page, el().size(6.0, 1.5).radius(radius::FULL).fill(c.ink_muted), Some(format!("{ignored} ignored")), c, |s| {
            let back = if s.checks.page() == Section::Ignored { Section::Violations } else { Section::Ignored };
            s.show_page(back);
        })
    });
    let chips = row().key("checks-filters").flex_wrap().gap(step::HALF).items_center().children((errors.0 > 0 || !super::library::library_only(s)).then_some(error_chip)).child(warning_chip).children(excluded_chip).children(ignored_chip);
    let stale = s.tour.is_some() && (*s.checks.ran_at).is_some_and(|ran| s.engine.as_ref().is_some_and(|engine| engine.revision() != ran));
    Some(if stale { col().key("checks-previous").gap(step::HALF).child(text("Previous check").font(ty::LABEL).color(c.ink_muted)).child(chips) } else { chips })
}

fn warning_line(c: &Colors, key: &str, words: String) -> El {
    row().key(key)
        .px(step::S4)
        .py(step::S1)
        .gap(step::S2)
        .items_center()
        .role("status")
        .live_region(LiveRegion::Polite)
        .child(el().size(step::S2H, step::S2H).center().child(severity_mark(Severity::Warning, c)))
        .child(text(words).font(ty::LABEL).color(c.ink).wrap().shrink().min_w(0.0))
}

fn problem_card(k: &Kit, c: &Colors, problem: &Problem) -> El {
    let title = format!("{} incomplete", problem.checker.short());
    let mut said = problem.text.strip_prefix(&format!("{title}: ")).unwrap_or(&problem.text).to_owned();
    if let Some(first) = said.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    let rules = problem.rules.then(|| {
        Button::new("Show design rules")
            .variant(ButtonVariant::Ghost)
            .control_size(ControlSize::Regular)
            .on_press(|s: &mut State| s.run(Action::DrcRuleEditor))
            .build(k)
            .key("checks-show-design-rules")
    });
    row().key("checks-problem")
        .gap(step::S3)
        .px(step::S4)
        .py(step::S3)
        .role("alert")
        .child(el().w(step::S1).radius(radius::FULL).fill(c.error))
        .child(
            col().gap(step::S1).min_w(0.0).grow(1.0).shrink()
                .child(text(title).font(ty::LABEL_STRONG).color(c.ink))
                .child(text(said).font(ty::LABEL).color(c.ink_muted).wrap())
                .children(rules),
        )
}

fn progress_block(s: &State, c: &Colors) -> Option<El> {
    let running = s.checks.running.as_ref().filter(|running| running.busy)?;
    let phase = running.progress.message();
    let phase = if phase.is_empty() { "Starting\u{2026}".to_owned() } else { phase };
    let fraction = running.progress.fraction().map(|f| f as f32);
    let count = (running.phases > 0).then_some((fraction.map_or(0, |at| (f64::from(at) * running.phases as f64).round() as u64).min(running.phases), running.phases));
    let elapsed = std::time::Duration::from_secs_f64((s.ui.now - running.started).max(0.0));
    Some(
        col().key("checks-progress")
            .transition(motion::enter_only(motion::FAST))
            .px(step::S4)
            .py(step::S2)
            .gap(step::S1)
            .child(crate::shell::progress::progress_row(c, &phase, count, fraction, Some(elapsed), None)),
    )
}

impl State {
    fn checked_rules_note(&self) -> Option<&'static str> {
        let design = self.engine.as_ref()?.design();
        match self.checks.shown {
            Checker::Electrical => design.schematic.as_ref()?.kicad11_rules_note(),
            Checker::Design => kelvin_engine::kicad11::rules_note(&design.board.as_ref()?.1.kicad11),
        }
    }
}

fn status(s: &State, k: &Kit, c: &Colors, problem: Option<&Problem>) -> Vec<El> {
    let mut lines = Vec::new();
    lines.extend(problem.map(|problem| problem_card(k, c, problem)));
    lines.extend(progress_block(s, c));
    lines.extend(super::library::summary(s, k, c));
    if let Some(note) = s.checks.ran().then(|| s.checked_rules_note()).flatten() {
        lines.push(text(note).key("checks-rules-note").font(ty::LABEL).color(c.ink_muted).wrap().px(step::S4).py(step::S1));
    }
    if let Some(released) = &s.checks.released {
        lines.push(
            text(released).key("checks-released").font(ty::LABEL).color(c.ink).wrap().px(step::S4).py(step::S1).role("status").live_region(LiveRegion::Polite),
        );
    }
    if problem.is_some() || s.checks.running.is_some() || !s.checks.ran() {
        return lines;
    }
    let short = s.checks.shown.short();
    match s.checks.finished() {
        Some((seconds, true)) => lines.push(warning_line(c, "checks-cancelled", format!("{short} cancelled after {}. Results are partial.", elapsed(seconds)))),
        Some((_, false)) if s.checks_out_of_date() => {
            let what = if s.checks.shown == Checker::Design { "Board" } else { "Design" };
            lines.push(warning_line(c, "checks-stale", format!("{what} changed since the last {short}.")));
        }
        Some((_, false)) if super::library::library_only(s) => {}
        Some((seconds, false)) => lines.push(text(format!("Checked {}", ago(s))).help(format!("Completed in {}", elapsed(seconds))).key("checks-stamp").font(ty::LABEL).color(c.ink_muted).px(step::S4).py(step::S1)),
        None => {}
    }
    lines
}

fn empty_page(s: &State) -> String {
    let page = s.checks.page();
    if page == Section::Parity {
        if !s.checks.test_footprints {
            return "The parity test did not run. Open options, check \u{201c}Test for parity between PCB and schematic\u{201d} and run DRC again.".to_owned();
        }
        if s.checks.drc.as_ref().is_some_and(|f| !f.markers.footprint_tests_run) {
            return "The parity test did not run.".to_owned();
        }
    }
    if page == Section::Ignored {
        return "No test is set to ignore.".to_owned();
    }
    if s.checks.hides_markers() {
        return "The filter hides the findings of this page. Turn on a severity above to show them.".to_owned();
    }
    match page {
        Section::Unconnected => "Every connection is routed.".to_owned(),
        Section::Parity => "The board and the schematic agree on parts, nets and fields.".to_owned(),
        _ => "No errors or warnings.".to_owned(),
    }
}

fn note_block(shown: Checker, available: Option<bool>, c: &Colors) -> El {
    let note = match available {
        None => "Open a project to run checks.".to_owned(),
        Some(false) => match shown {
            Checker::Electrical => "Open a schematic to run ERC.".to_owned(),
            Checker::Design => "Open a board to run DRC.".to_owned(),
        },
        Some(true) => format!("No {} results yet.", shown.short()),
    };
    text(note).key("checks-note").font(ty::LABEL).color(c.ink_muted).wrap().px(step::S4).py(step::S3)
}

fn step_bar(s: &State, c: &Colors) -> Option<El> {
    if s.checks.page() == Section::Ignored {
        return None;
    }
    let markers = s.checks.page_ids();
    if markers.is_empty() {
        return None;
    }
    let current = s.ui.selected_violation.and_then(|id| markers.iter().position(|held| *held == id));
    let words = match current {
        Some(index) => format!("{} of {}", index + 1, markers.len()),
        None => format!("{} {}", markers.len(), if markers.len() == 1 { "finding" } else { "findings" }),
    };
    let step_button = |key: &str, glyph: &'static Icon, action: Action| {
        icon_button(c, key.into(), glyph, space::ICON_BUTTON, false)
            .role("button")
            .label(s.action_name(action))
            .help(s.action_name(action))
            .help_keys(s.keymap.caps(action))
            .on_press_tx(move |s: &mut State, tx| super::super::dock::run_by_key(s, tx.by_keys(), action))
    };
    Some(
        row().key("checks-steps")
            .h(space::ICON_BUTTON)
            .pl(step::S4)
            .pr(step::S2)
            .items_center()
            .child(text(&words).key("checks-position").font(ty::FIGURE).color(c.ink_muted).role("status").label(words))
            .child(spacer())
            .child(step_button("checks-previous", &PREVIOUS, Action::PrevMarker))
            .child(step_button("checks-next", &NEXT, Action::NextMarker)),
    )
}

fn run_bar(s: &State, k: &Kit, c: &Colors) -> El {
    let run = if s.checks.running.is_some() {
        Button::new("Cancel")
            .variant(ButtonVariant::Submit)
            .control_size(ControlSize::Regular)
            .help(s.action_name(Action::CancelCheck))
            .on_press_tx(|s: &mut State, tx| super::super::dock::run_by_key(s, tx.by_keys(), Action::CancelCheck))
            .build(k)
            .key("checks-run")
    } else {
        let action = run_action(s);
        let why = run_why(s);
        let guided = s.tour_run_primary();
        Button::new(format!("Run {}", s.checks.shown.short()))
            .variant(Weight::of((s.tour.is_none() || guided) && s.checks.library.selected().is_none()).variant())
            .control_size(ControlSize::Regular)
            .disabled(why.is_some())
            .help(why.unwrap_or_else(|| s.action_name(action)))
            .on_press_tx(move |s: &mut State, tx| super::super::dock::run_by_key(s, tx.by_keys(), action))
            .build(k)
            .key("checks-run")
            .min_h(if guided { 32.0 } else { 0.0 })
    };
    row().key("checks-run-bar")
        .h(RUN_BAR_H)
        .px(step::S3)
        .items_center()
        .border_sides([0.5, 0.0, 0.0, 0.0], c.rule)
        .child(run.children(super::super::tour::Cue::Run.mark(s)))
        .child(spacer())
        .children(s.tour.is_none().then(|| {
            icon_button(c, "checks-more".into(), &OPTIONS, space::ICON_BUTTON, s.checks.more_open)
                .role("button")
                .label("Check options")
                .help("Options, reports, rules and markers")
                .on_press(|s: &mut State| s.checks.more_open = !s.checks.more_open)
        }))
}

pub fn overlay(s: &State) -> Option<El> {
    if !s.checks.more_open {
        return None;
    }
    let c = &s.theme.c;
    let k = panel_kit(c);
    let busy = s.checks.running.is_some();
    let option = |label: &str, on: bool, flip: fn(&mut State)| {
        Checkbox::new(on).label(label).disabled(busy).on_toggle(move |s: &mut State| flip(s)).build(&k).key(format!("checks-option-{}", label.to_lowercase().replace(' ', "-")))
    };
    let mut menu = col().key("checks-more-menu").w(OPTIONS_MENU_W).padding(step::S2).gap(step::S1);
    if s.checks.shown == Checker::Electrical {
        menu = menu
            .child(option("Cross-probe Selected Items", s.ui.eeschema.erc_crossprobe, State::toggle_erc_crossprobe))
            .child(option("Center on Cross-probe", s.ui.eeschema.erc_scroll_on_crossprobe, State::toggle_erc_scroll_on_crossprobe))
            .child(option("Show all errors", s.ui.eeschema.erc_show_all_errors, State::toggle_show_all_errors));
    } else {
        menu = menu
            .child(option("Refill all zones before performing DRC", s.checks.refill_zones, |s| s.checks.refill_zones ^= true))
            .child(option("Test for parity between PCB and schematic", s.checks.test_footprints, |s| s.checks.test_footprints ^= true))
            .child(option("Report all errors for each track", s.ui.pcbnew.drc_report_all_track_errors, State::toggle_report_all_track_errors));
    }
    let action = |key: &str, label: &str, pick: CheckPick, k: &Kit| {
        Button::new(label)
            .variant(ButtonVariant::Ghost)
            .control_size(ControlSize::Regular)
            .on_press(move |s: &mut State| {
                pick_now(s, pick.clone());
                s.checks.more_open = false;
            })
            .build(k)
            .key(key)
    };
    let exclusions = s.checks.page_counts().is_some_and(|counts| counts[2].0 > 0);
    menu = menu
        .child(el().h(stroke::HAIRLINE).fill(c.rule).my(step::S1))
        .child(action("checks-more-save", "Save report", CheckPick::Save, &k))
        .child(action("checks-more-delete-all", "Delete all markers", CheckPick::DeleteAll(false), &k))
        .children(exclusions.then(|| action("checks-more-delete-everything", "Delete exclusions too", CheckPick::DeleteAll(true), &k)));
    if s.checks.shown == Checker::Design {
        menu = menu.child(
            Button::new("Edit design rules")
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Regular)
                .on_press(|s: &mut State| {
                    s.checks.more_open = false;
                    s.run(Action::DrcRuleEditor);
                })
                .build(&k)
                .key("checks-show-design-rules-menu"),
        );
    }
    Some(
        menu.fill(c.overlay)
            .radius(radius::PANEL)
            .border(0.5, c.edge)
            .shadow(8.0, 24.0, c.shadow)
            .anchored_fit("checks-more", Side::Top, Align::End, step::S1)
            .modal_tx(true, |s: &mut State, _tx| s.checks.more_open = false),
    )
}

fn finding_page(s: &State, k: &Kit, c: &Colors, width: f32, height: f32) -> El {
    if s.checks.old_files.open {
        return super::old_files::page(s, c, Some(segments(s, k)));
    }
    if s.checks.datasheets.open && crate::ai_switch::on(s) {
        return super::datasheets::page(s, c, Some(segments(s, k)));
    }
    if s.checks.signals.open {
        return super::signals::page(s, c, Some(segments(s, k)));
    }
    let shown = s.checks.shown;
    let problem = s.checks.problem.as_ref().filter(|problem| problem.checker == shown);
    let available = s.engine.as_ref().map(|engine| match shown {
        Checker::Electrical => engine.design().schematic.is_some(),
        Checker::Design => engine.design().board.is_some(),
    });
    let show_note = available != Some(true) || (!s.checks.ran() && s.checks.running.is_none() && problem.is_none());
    let show_empty = available == Some(true) && problem.is_none() && s.checks.running.is_none()
        && matches!(s.checks.finished(), Some((_, false))) && s.checks.rows.is_empty() && !s.checks_out_of_date();
    let selected = s.ui.selected_violation.and_then(|id| s.doc.violations.iter().find(|v| v.id == id)).filter(|_| !show_note && s.checks.page() != Section::Ignored);
    let progress_rule = s.checks.running.as_ref().filter(|running| running.busy).map(|running| {
        let fraction = running.progress.fraction().map_or(1.0, |f| f as f32);
        row().key("checks-progress-rule")
            .h(step::HALF)
            .w_full()
            .child(el().grow(fraction).h_full().fill(c.accent))
            .child(el().grow(1.0 - fraction).h_full().fill(c.rule))
    });
    let controls = col().key("checks-controls")
        .px(step::S3)
        .pt(step::S3)
        .pb(step::S2)
        .gap(step::S2)
        .children(s.tour.is_none().then(|| segments(s, k)))
        .children(problem.is_none().then(|| filters(s, c)).flatten());
    let compact = super::library::compact(s);
    let cause = s.checks.library.selected().filter(|_| !show_note && s.checks.page() != Section::Ignored);
    let (detail, actions) = match (selected, cause) {
        (Some(v), _) => (Some(super::detail::finding(s, v, k, c)), None),
        (_, Some(index)) => {
            let (body, actions) = super::library::detail(s, index, k, c);
            (Some(body), actions)
        }
        _ => (None, None),
    };
    let reviewing = actions.is_some() && s.checks.library.reviewing();
    let detail = detail.map(|body| {
        let panel = col().key("checks-detail");
        scrolled(
            (if actions.is_some() { panel } else { panel.shrink() })
                .max_h(height * if reviewing { 0.6 } else { DETAIL_SHARE })
                .px(step::S4)
                .pt(step::S3)
                .pb(if actions.is_some() { step::S2 } else { step::S3 })
                .border_sides([0.5, 0.0, 0.0, 0.0], c.rule),
        )
        .child(body)
    });
    col().key("checks-body")
        .grow(1.0).min_h(0.0).min_w(0.0)
        .children(progress_rule)
        .child(controls)
        .children(status(s, k, c, problem))
        .children(show_note.then(|| note_block(shown, available, c)))
        .children(show_empty.then(|| col().key("checks-empty").px(step::S4).pt(if s.tour.is_some() { TOUR_EMPTY_TOP } else { step::S2 }).pb(step::S2).child(text(empty_page(s)).font(ty::LABEL).color(c.ink_muted).wrap())))
        .children((!show_note && !super::library::library_only(s) && !reviewing).then(|| step_bar(s, c)).flatten())
        .children((!show_note && !s.checks.rows.is_empty()).then(|| {
            let rows = list(s, width);
            if reviewing { rows.max_h(height * 0.4) } else { rows }
        }))
        .children((show_note || s.checks.rows.is_empty()).then(|| el().grow(1.0)))
        .children(detail)
        .children(actions)
        .children(compact.then(spacer))
        .children((!reviewing).then(|| run_bar(s, k, c)))
}

fn report_page(report: El) -> El {
    col().key("checks-body")
        .grow(1.0).min_h(0.0).min_w(0.0)
        .child(scrolled(col().key("checks-report-scroll").grow(1.0).min_h(0.0).px(step::S4).py(step::S3)).child(report))
}

pub fn right_panel(s: &State, width: f32, height: f32) -> El {
    let c = &s.theme.c;
    let k = panel_kit(c);
    let body = match super::inspection(s, &k, c) {
        Some(report) => report_page(report),
        None => finding_page(s, &k, c, width, height),
    };
    col().key("checks-panel")
        .w(width).h(height).min_w(0.0)
        .on_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
            if ev.key == Key::Escape {
                back(s, tx);
                true
            } else {
                false
            }
        })
        .children((!crate::shell::dock::properties::docked(s)).then(|| title_bar(s, c)))
        .child(body)
}
