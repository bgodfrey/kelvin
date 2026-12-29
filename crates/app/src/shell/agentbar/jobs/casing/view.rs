use rune::{El, auto_grow, col, edit_access, row, spacer, text, text_input};

use super::{Bot, Draft, State, View, build, case, display, install, load, measure, stale, state, tasks};
use super::outline::{drawing, mm};
use crate::shell::chrome::{Weight, button};
use crate::theme::{radius, step, text as ty};

fn active(s: &State) -> bool {
    s.engine.is_some() && s.agent_bar.history.active.bot == Bot::Case
}

pub(in crate::shell::agentbar) fn has_result(s: &State) -> bool {
    let task = case(s);
    active(s) && (task.pending.is_some() || task.error.is_some() || task.draft.is_some() || task.checked.is_some())
}

pub(in crate::shell::agentbar) fn actions(s: &State) -> Option<El> {
    if !active(s) || case(s).pending.is_some() { return None; }
    let kit = &s.theme.kit;
    let label = if case(s).original.is_some() { "Measure again" } else { "Measure board" };
    Some(row().gap(step::S2).flex_wrap()
        .child(button(kit, "case-measure", label, Weight::Secondary).on_press(measure))
        .child(button(kit, "case-load", "Check a STEP file…", Weight::Secondary)
            .help("Choose an enclosure with the same origin and orientation as the board").on_press_tx(load)))
}

fn draft(s: &State, draft: &Draft, old: bool) -> El {
    let c = &s.theme.c;
    let kit = &s.theme.kit;
    let m = &draft.measurements;
    let Some(size) = &m.board else {
        return text("This case needs one closed board outline. You can still check an existing STEP file.").font(ty::BODY).color(c.ink).wrap();
    };
    let size = format!("{} × {} × {} mm · {} mounting holes", mm(size.width), mm(size.depth), mm(size.thickness), m.holes.len());
    let plan = draft.plan();
    let height = if m.below == 0.0 {
        format!("The tallest part stands {} mm above the board.", mm(m.above))
    } else {
        format!("Parts extend {} mm above and {} mm below the board.", mm(m.above), mm(m.below))
    };
    let mut panel = col().min_w(0.0).gap(step::S3)
        .child(col().gap(step::S1)
            .child(text("Two-piece case").font(ty::HEADING).color(c.ink))
            .child(text(size).font(ty::BODY).color(c.ink).wrap_anywhere()))
        .children(plan.as_ref().ok().map(|p| drawing(s, p)))
        .child(text(height).font(ty::BODY).color(c.ink).wrap_anywhere());
    if !m.missing_models.is_empty() {
        return panel.child(text(format!("Add 3D models for {} before building.", m.missing_models.join(", ")))
            .font(ty::BODY_MEDIUM).color(c.error).wrap_anywhere());
    }
    let sizes = ["Wall", "Gap at edges", "Lid clearance"];
    let row = row().items_center().flex_wrap().gap(step::S2).children(sizes.into_iter().enumerate().map(|(index, label)| {
        let value = &draft.sizes[index];
        let field = text_input(value, ty::BODY).color(c.ink).key(format!("case-size-{index}")).label(format!("{label}, millimetres"))
            .caret(c.ink, c.accent_wash).on_edit(edit_access(move |s: &mut State| &mut state(s).draft.as_mut().expect("visible case fields").sizes[index]));
        col().min_w(90.0).grow(1.0).gap(step::S1)
            .child(text(label).font(ty::LABEL).color(c.ink_muted))
            .child(rune::row().items_center().padding(step::S2).radius(radius::BUTTON)
                .border(1.0, if value.focused { c.ink_muted } else { c.edge })
                .child(auto_grow(field,1,1).grow(1.0)).child(text("mm").font(ty::LABEL).color(c.ink_muted)))
    }));
    panel = panel.child(row);
    if !m.candidates.is_empty() {
        panel = panel.child(text("Which parts need an opening?").font(ty::BODY_MEDIUM).color(c.ink))
            .child(rune::row().gap(step::S2).flex_wrap().children(m.candidates.iter().enumerate().map(|(i, part)| {
                use kelvin_ax::enclosure::Edge;
                let edge = match part.edge { Edge::MinX => "left", Edge::MaxX => "right", Edge::MinY => "front", Edge::MaxY => "back", Edge::Top => "top" };
                let label = format!("{} · {edge}",part.reference);
                let selected = draft.cutouts.contains(&i);
                button(kit, format!("case-port-{i}"), &label, if selected { Weight::Primary } else { Weight::Secondary })
                    .on_press(move |s: &mut State| {
                        if let Some(draft) = &mut state(s).draft {
                            if selected { draft.cutouts.retain(|n| *n != i); } else { draft.cutouts.push(i); }
                        }
                    })
            })));
    }
    if old { return panel; }
    if let Err(problem) = plan {
        return panel.child(text(problem).font(ty::LABEL).color(c.error).wrap_anywhere());
    }
    if draft.installed {
        panel.child(rune::row().child(button(kit, "case-build", "Build case", Weight::Primary).on_press(build)))
    } else {
        panel.child(text("The first build needs a one-time download of text-to-cad and its Python tools.").font(ty::LABEL).color(c.ink_muted).wrap())
            .child(rune::row().child(button(kit, "case-install", "Download case tools", Weight::Primary).on_press(install)))
    }
}

pub(in crate::shell::agentbar) fn card(s: &State) -> Option<El> {
    if !active(s) { return None; }
    let c = &s.theme.c;
    let kit = &s.theme.kit;
    let task = case(s);
    if let Some(pending) = &task.pending {
        return Some(text(pending.title).font(ty::BODY).color(c.ink_muted).role("status"));
    }
    if !has_result(s) { return actions(s); }
    let old = stale(s);
    let mut panel = col().min_w(0.0).max_w(580.0).padding(step::S4).gap(step::S3)
        .key("case-summary").radius(radius::PANEL).border(1.0,c.edge)
        .children(task.error.as_ref().map(|problem| text(problem).font(ty::BODY).color(c.error).wrap_anywhere()))
        .children(old.as_ref().map(|note| text(note).font(ty::BODY_MEDIUM).color(c.error).wrap_anywhere()));
    if let Some(plan) = &task.draft {
        panel = panel.child(draft(s, plan, old.is_some()));
    }
    if let Some(result) = &task.checked {
        let name = if result.output.is_some() { "Base and lid" } else { "Case fit" };
        panel = panel.child(text(name).font(ty::HEADING).color(c.ink));
        if result.findings.is_empty() && old.is_none() {
            panel = panel.child(text("No part intersections found. Check plug access and print tolerances before printing.").font(ty::BODY).color(c.ink).wrap());
        }
        let shown = task.shown && tasks::inspecting(s) && s.ui.view == View::Board3d;
        let label = if shown { "Hide case" } else { "View in 3D" };
        let open = task.open_lid;
        let lid = (shown && result.models.len() == 2).then(|| {
            button(kit, "case-lid", if open { "Replace lid" } else { "Remove lid" }, Weight::Secondary)
                .on_press(move |s: &mut State| super::show(s, !open))
        });
        panel = panel.children(result.findings.iter().map(|finding| text(finding).font(ty::BODY).color(c.ink).wrap_anywhere().selectable(true)))
            .child(row().items_center().gap(step::S2).flex_wrap()
                .child(button(kit, "case-show", label, Weight::Primary).on_press(display))
                .children(lid)
                .children(result.output.clone().map(|dir| button(kit, "case-files", "STEP and STL files", Weight::Secondary)
                    .on_press(move |s: &mut State| {
                        if !cfg!(test) && !rune::is_headless() && !crate::project_manager::files::open_in_system(dir.as_os_str()) {
                            state(s).error = Some("Could not open the case folder.".into());
                        }
                    }))).child(spacer()));
    }
    let panel = panel.children(actions(s));
    if s.agent_bar.history.active.turns.is_empty() {
        Some(col().min_w(0.0).grow(1.0).justify_center().items_center().child(panel.w_full()))
    } else {
        Some(panel)
    }
}
