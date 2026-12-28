use rune::{El, col, el, row, spacer, text};

use super::{Product, Project, State, audit, build, current, editor, open};
use kelvin_ax::programs::agents::Like;
use crate::shell::chrome::{Weight, button};
use crate::theme::{radius, step, text as ty};

fn summary(s: &State, title: &str, value: impl Into<String>) -> El {
    let c = &s.theme.c;
    row().gap(step::S3).min_w(0.0)
        .child(text(title.to_owned()).font(ty::BODY).color(c.ink_muted).w(92.0))
        .child(text(value.into()).font(ty::BODY_MEDIUM).color(c.ink).wrap_anywhere().min_w(0.0).grow(1.0))
}

fn line(s: &State, label: &str, problem: Option<&str>) -> El {
    let c = &s.theme.c;
    let status = if problem.is_some() { "Missing" } else { "Checked" };
    col().min_w(0.0).gap(step::HALF)
        .child(row().items_center().gap(step::S3)
            .child(text(label.to_owned()).font(ty::BODY).color(c.ink).min_w(0.0).grow(1.0).wrap_anywhere())
            .child(text(status).font(ty::LABEL_STRONG).color(if problem.is_some() { c.error } else { c.ink })))
        .children(problem.map(|why| text(why.to_owned()).font(ty::LABEL).color(c.ink_muted).wrap_anywhere().selectable(true)))
}

fn price(usd: f64) -> String {
    format!("{} per board", super::materials::price((usd * 1e6).round() as u64))
}

fn cost(s: &State, project: &Project) -> String {
    let replies = if project.repair { 3 } else { 2 };
    let money = if s.agent_bar.agent().is_some_and(|agent| agent.like == Like::Claude) {
        format!("Up to {replies} USD total, 1 USD per reply.")
    } else {
        "Your provider sets the price. This account has no dollar cap in Kelvin.".to_owned()
    };
    format!("Up to {replies} replies, 3 minutes each. {money}")
}

fn approval(s: &State, project: &Project) -> El {
    let c = &s.theme.c;
    let kit = &s.theme.kit;
    let brief = &project.brief;
    let size = format!("{} × {} mm · {} boards", brief.size_mm[0], brief.size_mm[1], brief.quantity);
    let who = s.agent_bar.agent().map(|account| account.name.as_str());
    let action = match who {
        Some(_) => button(kit, "brief-build", "Build it", Weight::Primary).on_press(build),
        None => button(kit, "brief-connect", "Connect an agent", Weight::Primary).on_press(super::tasks::logins::open),
    };
    let details = col().gap(step::S2)
        .child(summary(s, "Size", size))
        .child(summary(s, "Power", brief.power.clone()))
        .child(summary(s, "Connectors", brief.connectors.clone()))
        .child(summary(s, "Parts", price(brief.usd_per_board)))
        .child(summary(s, "Case", if brief.case { "Base and lid · 2 mm walls · 1 mm edge gap" } else { "Board only" }));
    let checks = col().gap(step::S1H)
        .child(text("What to check").font(ty::BODY_MEDIUM).color(c.ink))
        .children(brief.requirements.iter().enumerate().map(|(i, item)| {
            row().gap(step::S2)
                .child(text(format!("{}.", i + 1)).font(ty::BODY).color(c.ink))
                .child(text(item).font(ty::BODY).color(c.ink).min_w(0.0).grow(1.0).wrap_anywhere())
        }));
    let retry = button(kit, "brief-repair", if project.repair { "One repair" } else { "No repairs" }, Weight::Secondary)
        .help("Choose whether to retry once if Kelvin rejects the pin plan")
        .on_press(|s: &mut State| {
            if let Some(project) = &mut s.agent_bar.history.active.project_run { project.repair = !project.repair; }
            s.agent_bar.save();
        });
    col().gap(step::S4)
        .child(text(&brief.purpose).font(ty::MESSAGE).color(c.ink).wrap_anywhere())
        .child(details).child(checks)
        .child(el().h(1.0).fill(c.rule))
        .child(col().gap(step::S2)
            .child(text("Build plan").font(ty::BODY_MEDIUM).color(c.ink))
            .child(text("Check pins and stock, draw the circuit, route the board and review the result. No order is placed.").font(ty::BODY).color(c.ink).wrap())
            .children(who.map(|who| text(format!("{who} · {}", cost(s, project))).font(ty::LABEL).color(c.ink).wrap_anywhere())))
        .child(row().items_center().gap(step::S2).flex_wrap()
            .child(retry).child(spacer())
            .child(button(kit, "brief-edit", "Edit brief", Weight::Secondary).on_press(editor::begin))
            .child(action))
}

fn folder(s: &mut State, package: bool) {
    if rune::is_headless() || cfg!(test) { return; }
    let bar = &s.agent_bar;
    let Some((product, home)) = current(bar).and_then(|p| p.product.as_ref()).zip(bar.home.as_ref()) else { return };
    let selected = product.root(home).map(|root| root.join(if package { "package" } else { "design" }));
    if !selected.is_ok_and(|dir| dir.is_dir() && crate::project_manager::files::open_in_system(dir.as_os_str())) {
        s.agent_bar.problem = Some("This folder is unavailable. Check whether the board has moved.".into());
    }
}

fn result(s: &State, project: &Project, product: &Product) -> El {
    let c = &s.theme.c;
    let kit = &s.theme.kit;
    let board = &product.board;
    let status = audit::status(s);
    let note = match status {
        Some(Err(problem)) => Some(problem.clone()),
        None => Some("Checking the saved design…".into()),
        Some(Ok(_)) => None,
    };
    let expanded = s.agent_bar.jobs.audit.as_ref().is_some_and(|audit| audit.expanded);
    let basis = if status.is_some_and(Result::is_ok) { "" } else { "Last build · " };
    let facts = format!("{basis}{} parts · {} pins · {} per board", board.parts, board.pins, super::materials::price(board.cost_micros));
    let show = if super::tasks::inspecting(s) { "Close design" } else { "View design" };
    let mut panel = col().gap(step::S3)
        .child(text(facts).font(ty::BODY).color(c.ink).wrap())
        .child(row().gap(step::S2).items_center().flex_wrap()
            .child(button(kit, "project-open", show, Weight::Primary).on_press(|s: &mut State| open(s, None)))
            .child(button(kit, "project-files", "Board and parts list", Weight::Secondary).on_press(|s: &mut State| folder(s, false))))
        .child(el().h(1.0).fill(c.rule))
        .child(super::materials::list(s, status.and_then(|r| r.as_deref().ok()), board, project.brief.quantity))
        .children(board.findings.iter().map(|finding| {
            let row = line(s, &finding.name, finding.problem.as_deref());
            row.children(finding.warnings.iter().filter(|_| expanded).map(|warning| {
                text(warning).font(ty::LABEL).color(c.ink_muted).wrap_anywhere().selectable(true)
            }))
        }));
    if let Some(review) = &product.review {
        for item in &review.requirements {
            panel = panel.child(line(s, &item.point, (!item.met).then_some(item.evidence.as_str()))
                .children((item.met && expanded).then(|| text(&item.evidence).font(ty::LABEL).color(c.ink_muted).wrap_anywhere().selectable(true))));
        }
        for concern in &review.concerns {
            panel = panel.child(line(s, "Reviewer", Some(concern)));
        }
    } else {
        panel = panel.child(line(s, "Independent review", Some("The review is incomplete.")));
    }
    if project.brief.case {
        let (problem, label) = match &product.case {
            Some(Ok(report)) => (report.findings.first().map(String::as_str), "Inspect case"),
            Some(Err(problem)) => (Some(problem.as_str()), "Adjust in Case"),
            None => (Some("The fit check is incomplete."), "Measure in Case"),
        };
        panel = panel.child(line(s, "Case fit", problem))
            .child(row().child(button(kit, "project-case", label, Weight::Secondary).on_press(super::case)));
    }
    let warnings = board.findings.iter().map(|finding| finding.warnings.len()).sum::<usize>();
    if warnings > 0 || product.review.is_some() {
        let label = if expanded { "Hide evidence".into() } else if warnings > 0 { format!("Show evidence and {warnings} warnings") } else { "Show evidence".into() };
        panel = panel.child(row().child(button(kit, "project-evidence", &label, Weight::Secondary).on_press(|s: &mut State| {
            if let Some(audit) = &mut s.agent_bar.jobs.audit { audit.expanded = !audit.expanded; }
        })));
    }
    if let Some(note) = note {
        panel = panel.child(text(note).font(ty::BODY_MEDIUM).color(if status.is_none() { c.ink_muted } else { c.error }).wrap_anywhere());
    }
    if let Some(summary) = &product.package && board.passes() && status.is_some_and(Result::is_ok) {
        panel = panel.child(text(summary).font(ty::BODY).color(c.ink).wrap())
            .child(row().gap(step::S2).flex_wrap()
                .child(button(kit, "project-package", "Show package", Weight::Secondary).on_press(|s: &mut State| folder(s, true)))
                .child(button(kit, "project-order", "Open order page", Weight::Primary).help("Open JLCPCB in your browser. You choose what to upload.")
                    .on_press(audit::order)));
    }
    panel
}

pub(in crate::shell::agentbar) fn card(s: &State) -> Option<El> {
    let c = &s.theme.c;
    let project = current(&s.agent_bar)?;
    if s.agent_bar.busy() { return None; }
    let board = if let Some(product) = &project.product {
        result(s, project, product)
    } else if s.engine.is_none() {
        approval(s, project)
    } else {
        return None;
    };
    Some(col().min_w(0.0).max_w(580.0).gap(step::S3).padding(step::S4)
        .key("project-brief").role("region").label("Board brief")
        .radius(radius::PANEL).border(1.0, c.edge)
        .child(text(&project.brief.title).font(ty::HEADING).color(c.ink).wrap_anywhere())
        .child(board)
        .children(project.earlier.iter().enumerate().rev().filter(|_| s.engine.is_none()).map(|(index, version)| {
            let label = format!("Earlier board · {}", version.brief.title);
            row().child(button(&s.theme.kit, format!("previous-board-{index}"), &label, Weight::Secondary)
                .on_press(move |s: &mut State| open(s, Some(index))))
        })))
}
