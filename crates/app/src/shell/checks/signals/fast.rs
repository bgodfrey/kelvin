use std::collections::BTreeSet;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use rune::{Color, Cursor, El, TextEdit, col, row, text};
use rune_kit::{Checkbox, TextInput};
use kelvin_engine::core::{SignalCheck, SignalFinding, check_signals};
use kelvin_engine::libeval::drc_rule::Severity as RuleSeverity;

use super::{Colors, REACH_NM, Severity, State, V2, View, line, panel_kit, scrolled, severity_mark, step, ty, Units, length_text};
use crate::shell::net_name::display_net;
use crate::shell::chrome::{Weight, button};

fn severity(finding: &SignalFinding) -> Severity {
    if finding.severity == RuleSeverity::Error { Severity::Error } else { Severity::Warning }
}

struct Edit {
    filter: TextEdit,
    choices: Vec<String>,
    nets: BTreeSet<String>,
}

pub(super) struct Check {
    revision: u64,
    job: Option<Receiver<Result<SignalCheck, String>>>,
    result: Option<Result<SignalCheck, String>>,
    custom: bool,
    edit: Option<Edit>,
    selected: Option<usize>,
}

pub(super) fn start(s: &mut State) {
    run(s, None);
}

fn run(s: &mut State, custom: Option<Vec<String>>) {
    let Some(engine) = s.engine.as_ref().map(|engine| engine.board_aside()) else { return };
    let (send, receive) = channel();
    let waker = s.waker.clone();
    s.checks.signals.fast = Some(Check {
        revision: engine.revision(), job: Some(receive), result: None, custom: custom.is_some(), edit: None, selected: None,
    });
    s.show_markers();
    kelvin_engine::threads::run_on_thread_or_here("kelvin-fast-signals", move || {
        let report = check_signals(&engine, custom.as_deref()).map_err(|error| error.to_string());
        let _ = send.send(report);
        if let Some(waker) = waker {
            waker();
        }
    });
}

pub(super) fn poll(s: &mut State) -> bool {
    let Some(check) = &mut s.checks.signals.fast else { return false };
    if s.engine.as_ref().is_none_or(|engine| engine.revision() != check.revision) {
        s.checks.signals.fast = None;
        s.show_markers();
        return true;
    }
    let Some(job) = &check.job else { return false };
    check.result = Some(match job.try_recv() {
        Ok(result) => result,
        Err(TryRecvError::Empty) => return false,
        Err(TryRecvError::Disconnected) => Err("The signal check stopped early.".into()),
    });
    check.job = None;
    s.show_markers();
    true
}

fn back(s: &mut State) {
    s.checks.signals.fast = None;
    s.show_markers();
}

fn edit(s: &mut State) {
    let Some(board) = s.board() else { return };
    let mut choices: Vec<_> = board.nets.iter().filter(|net| !net.is_empty()).cloned().collect();
    let Some(check) = &mut s.checks.signals.fast else { return };
    let Some(Ok(report)) = &check.result else { return };
    let nets: BTreeSet<_> = report.nets.iter().cloned().collect();
    choices.sort_unstable();
    choices.sort_by_key(|net| !nets.contains(net));
    check.edit = Some(Edit { filter: TextEdit::new(""), nets, choices });
}

fn draft(s: &mut State) -> &mut Edit {
    s.checks.signals.fast.as_mut().and_then(|check| check.edit.as_mut()).expect("editing the fast signal list")
}

fn select(s: &mut State, index: usize) {
    let Some(check) = &mut s.checks.signals.fast else { return };
    let Some(Ok(report)) = &check.result else { return };
    let Some(at) = report.findings().nth(index).map(|finding| finding.at) else { return };
    check.selected = Some(index);
    s.set_view(View::Board);
    s.set_selection(Default::default());
    let reach = V2::new(REACH_NM, REACH_NM);
    s.probe_to(at - reach, at + reach, false);
}

impl Check {
    pub(super) fn markers(&self) -> Vec<(V2, Severity)> {
        let Some(Ok(report)) = &self.result else { return Vec::new() };
        report.findings().map(|finding| (finding.at, severity(finding))).collect()
    }

    pub(super) fn page(&self, c: &Colors, units: Units, segments: Option<El>) -> El {
        let k = panel_kit(c);
        let page = col().key("signal-page").grow(1.0).min_h(0.0)
            .child(col().padding(step::S3).children(segments));
        if let Some(edit) = &self.edit {
            let filter = edit.filter.text.to_lowercase();
            let field = TextInput::new(&edit.filter).placeholder("Find a net").label("Find a net").width(None)
                .on_edit(|s: &mut State| &mut draft(s).filter).build(&k).key("fast-filter");
            let mut nets = edit.choices.iter().filter(|net| filter.is_empty() || display_net(net).to_lowercase().contains(&filter)).peekable();
            let list = col().key("fast-nets").px(step::S4).gap(step::S2)
                .children(nets.peek().is_none().then(|| line(c, "fast-empty", "No matching nets.")))
                .children(nets.map(|net| {
                    let name = net.clone();
                    let label = display_net(net);
                    Checkbox::new(edit.nets.contains(net)).label(label.clone()).hide_label().on_toggle(move |s: &mut State| {
                        let nets = &mut draft(s).nets;
                        if !nets.remove(&name) { nets.insert(name.clone()); }
                    }).build(&k).key(format!("fast-net-{net}"))
                        .child(text(label).font(ty::LABEL).color(c.ink).wrap().min_w(0.0).shrink().a11y_hidden())
                }));
            return page.child(col().px(step::S4).gap(step::S2).pb(step::S3)
                .child(line(c, "fast-count", format!("{} selected", edit.nets.len()))).child(field))
                .child(scrolled(list.shrink().min_h(0.0).grow(1.0)))
                .child(row().padding(step::S3).gap(step::S2)
                    .child(button(&k, "fast-apply", "Check selected", Weight::Primary).on_press(|s: &mut State| {
                        let nets = draft(s).nets.iter().cloned().collect();
                        run(s, Some(nets));
                    }))
                    .child(button(&k, "fast-cancel", "Cancel", Weight::Secondary).on_press(|s: &mut State| {
                        if let Some(check) = &mut s.checks.signals.fast { check.edit = None; }
                    })));
        }
        let page = page.child(row().px(step::S3).items_center().gap(step::S3)
            .child(button(&k, "fast-back", "Back", Weight::Secondary).on_press(back))
            .child(text("Fast signals").font(ty::BODY_STRONG).color(c.ink)));
        let report = match &self.result {
            None => return page.child(line(c, "fast-running", "Checking fast signals…").padding(step::S4)),
            Some(Err(error)) => return page.child(line(c, "fast-error", error).padding(step::S4)),
            Some(Ok(report)) => report,
        };
        let count = report.warnings.len() + report.rules.len();
        let mode = if self.custom { "selected" } else { "detected" };
        let unit = match (report.rules.is_empty(), count) {
            (true, 1) => "warning",
            (true, _) => "warnings",
            (false, 1) => "finding",
            (false, _) => "findings",
        };
        let summary = format!("{} {} {mode} · {count} {unit}", report.nets.len(), if report.nets.len() == 1 { "net" } else { "nets" });
        let list = col().key("fast-list").pb(step::S3)
            .children(report.notes.iter().enumerate().map(|(i, note)| line(c, &format!("fast-note-{i}"), note).px(step::S4).py(step::S1)))
            .children(report.findings().enumerate().map(|(i, finding)| {
                let source = if i >= report.warnings.len() { "Rule · " } else { "" };
                let title = format!("{source}{} · {}", finding.nets.iter().map(|name| display_net(name)).collect::<Vec<_>>().join(", "), finding.layer);
                let selected = self.selected == Some(i);
                row().key(format!("fast-warning-{i}")).px(step::S4).py(step::S2).gap(step::S2)
                    .fill(if selected { c.active } else { Color::TRANSPARENT }).hover(c.hover).press(c.pressed)
                    .cursor(Cursor::Pointer).role("button").focusable(true).label(format!("{title}. {}", finding.message))
                    .on_press(move |s: &mut State| select(s, i))
                    .child(severity_mark(severity(finding), c).mt(step::S1))
                    .child(col().gap(step::S1).min_w(0.0).grow(1.0).shrink()
                        .child(text(title).font(ty::LABEL_STRONG).color(c.ink).wrap())
                        .child(text(&finding.message).font(ty::LABEL).color(c.ink).wrap())
                        .children(selected.then(|| line(c, "fast-position", format!("X {}   Y {}", length_text(i64::from(finding.at.x), units), length_text(i64::from(finding.at.y), units))))))
            }));
        page.child(line(c, "fast-summary", summary).px(step::S4).py(step::S2).role("status"))
            .child(row().px(step::S3).pb(step::S3).gap(step::S2)
                .child(button(&k, "fast-edit", "Edit nets", Weight::Secondary).on_press(edit))
                .children(self.custom.then(|| button(&k, "fast-auto", "Detect again", Weight::Secondary).on_press(start))))
            .child(scrolled(list.shrink().min_h(0.0).grow(1.0)))
    }
}
