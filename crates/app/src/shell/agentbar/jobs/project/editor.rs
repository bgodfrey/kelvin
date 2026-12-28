use kelvin_ax::project_run::Brief;
use rune::{El, TextEdit, auto_grow, col, edit_access, row, spacer, text, text_input};

use super::{State, current};
use crate::shell::chrome::{Weight, button, scrolled};
use crate::theme::{radius, step, text as ty};

pub(in crate::shell::agentbar::jobs) struct Edit {
    id: u64,
    fields: [TextEdit; 9],
    case: bool,
    problem: Option<String>,
}

pub(super) fn begin(s: &mut State) {
    let Some(project) = current(&s.agent_bar) else { return };
    let brief = &project.brief;
    let id = s.agent_bar.history.active.id;
    let fields = [brief.title.clone(), brief.purpose.clone(), brief.power.clone(), brief.connectors.clone(),
        brief.size_mm[0].to_string(), brief.size_mm[1].to_string(), brief.quantity.to_string(),
        brief.usd_per_board.to_string(), brief.requirements.join("\n")];
    s.agent_bar.jobs.edit = Some(Edit { id, fields: fields.map(|text| TextEdit::new(&text)), case: brief.case, problem: None });
}

fn editing(s: &mut State) -> &mut Edit {
    s.agent_bar.jobs.edit.as_mut().expect("editing the visible brief")
}

fn read(edit: &Edit) -> Result<Brief, String> {
    let field = |index: usize| edit.fields[index].text.trim();
    let amount = |index| field(index).parse::<f64>().map_err(|_| "Use numbers for the dimensions and budget.".to_owned());
    let brief = Brief {
        title: field(0).to_owned(), purpose: field(1).to_owned(), power: field(2).to_owned(), connectors: field(3).to_owned(),
        size_mm: [amount(4)?, amount(5)?], quantity: field(6).parse().map_err(|_| "Use a whole number for the quantity.")?,
        usd_per_board: amount(7)?, case: edit.case,
        requirements: field(8).lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_owned).collect(),
    };
    brief.validate()?;
    Ok(brief)
}

fn save(s: &mut State) {
    match read(editing(s)) {
        Err(error) => editing(s).problem = Some(error),
        Ok(brief) => {
            let chat = &mut s.agent_bar.history.active;
            if let Some(old) = &mut chat.project_run { old.revise(brief); }
            s.agent_bar.jobs.edit = None;
            s.agent_bar.save();
        }
    }
}

pub(in crate::shell::agentbar) fn view(s: &State) -> Option<El> {
    let c = &s.theme.c;
    let kit = &s.theme.kit;
    let edit = s.agent_bar.jobs.edit.as_ref().filter(|e| e.id == s.agent_bar.history.active.id)?;
    let field = |i: usize, title: &'static str, lines| {
        let value = &edit.fields[i];
        let input = text_input(value, ty::BODY).color(c.ink).key(format!("brief-field-{i}")).label(title)
            .caret(c.ink, c.accent_wash).on_edit(edit_access(move |s: &mut State| &mut editing(s).fields[i]));
        col().gap(step::S1).min_w(0.0).grow(1.0)
            .child(text(title).font(ty::LABEL_STRONG).color(c.ink))
            .child(col().padding(step::S2).radius(radius::BUTTON).fill(c.raised)
                .border(1.0, if value.focused { c.ink_muted } else { c.edge }).child(auto_grow(input, 1, lines)))
    };
    let pair = |a, b| row().items_center().gap(step::S3).child(a).child(b);
    let fields = col().w_full().max_w(600.0).min_w(0.0).gap(step::S4).padding(step::S5)
        .child(text("Edit brief").font(ty::HEADING).color(c.ink))
        .child(field(0, "Board name", 1)).child(field(1, "Purpose", 4))
        .child(pair(field(4, "Width (mm)", 1), field(5, "Height (mm)", 1)))
        .child(field(2, "Power", 3)).child(field(3, "Connectors and placement", 3))
        .child(pair(field(6, "Quantity", 1), field(7, "Parts per board (USD)", 1)))
        .child(field(8, "Requirements, one per line", 10))
        .child(row().gap(step::S2).items_center()
            .child(text("Printable case").font(ty::BODY_MEDIUM).color(c.ink)).child(spacer())
            .child(button(kit, "brief-case", if edit.case { "Included" } else { "Off" }, Weight::Secondary)
                .on_press(|s: &mut State| { let e = editing(s); e.case = !e.case; })));
    let actions = col().w_full().max_w(600.0).gap(step::S2).padding(step::S5)
        .children(edit.problem.as_ref().map(|why| text(why).font(ty::LABEL).color(c.error).wrap_anywhere()))
        .child(row().gap(step::S2).child(spacer())
            .child(button(kit, "brief-cancel", "Cancel", Weight::Secondary)
                .on_press(|s: &mut State| s.agent_bar.jobs.edit = None))
            .child(button(kit, "brief-save", "Save brief", Weight::Primary).on_press(save)));
    Some(col().key("brief-editor").min_h(0.0).min_w(0.0).grow(1.0).items_center()
        .child(scrolled(col().key("brief-scroll").w_full().min_h(0.0).grow(1.0).items_center()).child(fields))
        .child(actions))
}
