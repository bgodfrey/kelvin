use rune::{Cursor, El, col, row, spacer, text};

use super::super::chrome::{self, Cut, Weight, cut};
use super::super::{List, State, View, groups, parts, tools};
use super::{Action, Selection, plain, switch};
use crate::theme::{radius, space, step, text as ty};

fn entered(s: &State) -> Option<(&str, usize)> {
    if !matches!(s.ui.view, View::Board | View::Footprint) { return None }
    let id = s.tools.select.entered?;
    let group = groups::board_group(tools::board::host(s)?.board, id)?;
    Some((if group.name.is_empty() { "(none)" } else { &group.name }, group.members.len()))
}

pub(in crate::shell) fn breadcrumb(s: &State) -> Option<El> {
    let (name, count) = entered(s)?;
    let c = &s.theme.c;
    let root = if s.ui.view == View::Footprint { "Footprint" } else { "Board" };
    let path = row().items_center().min_w(0.0).shrink().gap(space::ROW_PAD)
        .child(text(format!("{root} /")).font(ty::LABEL).color(c.ink_muted))
        .child(plain(name, c.ink).min_w(0.0).shrink())
        .child(text(format!("· {count} {}", if count == 1 { "item" } else { "items" })).font(ty::FIGURE).color(c.ink_muted));
    let done = chrome::button(&s.theme.kit, "leave-group", "Done", Weight::Secondary)
        .help("Leave the group").on_press_tx(|s: &mut State, tx| {
            if s.commit_edit(tx) { s.run(Action::GroupLeave) }
        });
    Some(parts::header_bar(c, path, done).key("group-path").fill(c.panel))
}

pub(super) fn group(s: &State) -> Option<El> {
    let (name, count) = entered(s)?;
    let c = &s.theme.c;
    let field = |label: &'static str, value: &str| {
        parts::field_row(text(label).font(ty::LABEL).color(c.ink_muted).w(super::NAME_WIDTH), plain(value, c.ink).shrink(), false)
            .gap(space::ROW_PAD).min_h(space::ROW_H)
    };
    Some(col().px(space::DIALOG_PAD).py(step::S2)
        .child(parts::section_heading(c, "Group"))
        .child(field("Name", name))
        .child(field("Members", &count.to_string())))
}

pub(super) fn list(s: &State, sel: &Selection) -> Option<El> {
    if sel.members.is_empty() { return None }
    let c = &s.theme.c;
    let rows = sel.members.iter().map(|member| {
        let id = member.id;
        let detail = if member.value.is_empty() { member.kind.clone() } else { format!("{} · {}", member.kind, member.value) };
        let reference = cut(text(&member.reference).font(ty::MONO).color(c.ink), &member.reference, Cut::Tail);
        row().key(format!("member-{id}")).h(space::ROW_H).items_center().gap(step::S2H).px(space::ROW_PAD)
            .radius(radius::ROW).cursor(Cursor::Pointer).press(c.pressed).focusable(true)
            .role("button").label(format!("Select {} · {detail}", member.reference))
            .child(reference.min_w(0.0).shrink())
            .child(plain(&detail, c.ink_muted).min_w(0.0).shrink())
            .on_press_tx(move |s: &mut State, tx| {
                if s.commit_edit(tx) && s.selected.contains(&id) { s.set_selection([id].into()) }
            })
    });
    let id = List::SelectionMembers;
    let more = (sel.remaining != 0).then(|| text(format!("and {} more", sel.remaining)).font(ty::LABEL).color(c.ink).px(space::ROW_PAD));
    let mixed = sel.groups.iter().flat_map(|g| &g.props).filter(|p| p.value == super::PropValue::Mixed).count();
    let summary: String = match (sel.groups.is_empty(), mixed) {
        (true, _) => "No shared properties".into(),
        (_, 0) => "Shared properties".into(),
        (_, n) => format!("Shared properties · {n} mixed"),
    };
    Some(col().child(chrome::glide(id, chrome::hovered(s, id), space::ROW_H, sel.members.len(), rows, c))
        .children(more).child(parts::section_heading(c, summary).px(space::ROW_PAD).py(step::S2)))
}

pub(crate) fn empty_fields(s: &State) -> El {
    let on = s.ui.show_empty_fields;
    let c = &s.theme.c;
    row().key("show-empty-fields").h(space::ROW_H).items_center().px(space::ROW_PAD)
        .role("switch").label("Show empty fields").checked(on).focusable(true)
        .radius(radius::ROW).hover(c.hover).press(c.pressed).cursor(Cursor::Pointer)
        .child(text("Show empty fields").font(ty::LABEL).color(c.ink)).child(spacer()).child(switch(Some(on), c))
        .on_press_tx(|s: &mut State, tx| {
            let committed = if s.ui.view == View::Symbol { s.commit_symbol_field() } else { s.commit_edit(tx) };
            if committed { s.ui.show_empty_fields = !s.ui.show_empty_fields }
        })
}
