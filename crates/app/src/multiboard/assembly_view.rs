// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) kicad/multiboard/mb_asm_frame.cpp: the 3D view of the assembly and the
// panel with its boards, mates and findings.

use rune::{El, col, el, row, text};
use rune_kit::{Checkbox, SegmentedControl};

use super::assembly::{AssemblyPage, Chosen};
use super::form::{self, Commit};
use super::scene::{self, Aim};
use super::view::{SIDE_W, STRIP_H, button, fact, pick_row};
use super::open_window;
use crate::shell::State;
use crate::shell::chrome::{Cut, group_label, scrolled};
use crate::theme::{Colors, plot, radius, space, stroke, text as ty};

const AIMS: [(&str, &str, Aim); 4] = [("iso", "Isometric", Aim::Isometric), ("top", "Top", Aim::Top), ("front", "Front", Aim::Front), ("right", "Right", Aim::Right)];
const BOARD_FIELDS: [(&str, &str); 6] = [("Position X", "mm"), ("Position Y", "mm"), ("Position Z", "mm"), ("Turn about X", "\u{b0}"), ("Turn about Y", "\u{b0}"), ("Turn about Z", "\u{b0}")];
const MATE_FIELDS: [(&str, &str); 4] = [("Distance", "mm"), ("Offset X", "mm"), ("Offset Y", "mm"), ("Turn", "\u{b0}")];

const MOST_HITS: usize = 40;

pub(super) fn summary(page: &AssemblyPage) -> String {
    let Some(model) = page.model() else { return String::new() };
    let counted = |count: usize, one: &str, many: &str| format!("{count} {}", if count == 1 { one } else { many });
    let mut parts = vec![counted(model.instances.len(), "board", "boards"), counted(model.mates.len(), "mate", "mates"), counted(page.collisions.len(), "collision", "collisions")];
    if !page.pins.is_empty() {
        parts.push(format!("{} of {} pins meet", page.pins.iter().filter(|pin| pin.aligned).count(), page.pins.len()));
    }
    parts.join(" \u{b7} ")
}

fn numbers<const N: usize>(s: &mut State, names: [(&str, &str); N]) -> Option<[f64; N]> {
    let form = &mut open_window(s).form;
    let mut values = [0.0; N];
    for (index, (name, _)) in names.iter().enumerate() {
        match form.number(index, name) {
            Ok(value) => values[index] = value,
            Err(problem) => {
                form.problem = Some(problem);
                return None;
            }
        }
    }
    Some(values)
}

fn commit_board(s: &mut State) {
    let Some([x, y, z, turn_x, turn_y, turn_z]) = numbers(s, BOARD_FIELDS) else { return };
    let Some(Chosen::Board(id)) = s.assembly().chosen.clone() else { return };
    s.assembly_edit(|assembly| {
        if let Some(instance) = assembly.instances.iter_mut().find(|instance| instance.id == id) {
            (instance.transform.translation_mm, instance.transform.rotation_deg) = ([x, y, z], [turn_x, turn_y, turn_z]);
        }
    });
}

fn commit_mate(s: &mut State) {
    let Some([standoff, x, y, turn]) = numbers(s, MATE_FIELDS) else { return };
    let Some(Chosen::Mate(id)) = s.assembly().chosen.clone() else { return };
    s.assembly_change_mate(&id, |mate| (mate.standoff_mm, mate.offset_mm, mate.rotate_deg) = (standoff, [x, y], turn));
}

fn fields<const N: usize>(s: &State, names: [(&'static str, &'static str); N], commit: Commit) -> Vec<El> {
    let mut rows: Vec<El> = names.iter().enumerate().map(|(index, (name, unit))| form::labelled(s, index, name, unit, commit)).collect();
    rows.push(form::apply(s, 0..N, commit));
    rows
}

fn board_details(s: &State, page: &AssemblyPage, id: &str, c: &Colors) -> Option<El> {
    let instance = page.model()?.instance(id)?;
    let own = id.to_owned();
    let fixed = Checkbox::new(instance.fixed).label("Fixed in place").on_toggle(move |s: &mut State| {
        s.assembly_edit(|assembly| assembly.instances.iter_mut().filter(|instance| instance.id == own).for_each(|instance| instance.fixed = !instance.fixed));
    }).build(&s.theme.kit).key("mb-fixed");
    let place = match page.placed_by(id) {
        Some(mate) => {
            let [x, y, z] = instance.transform.translation_mm.map(form::shown);
            let [turn_x, turn_y, turn_z] = instance.transform.rotation_deg.map(form::shown);
            vec![fact(c, "Placed by", mate.id.clone()), fact(c, "Position", format!("{x}, {y}, {z} mm")), fact(c, "Turn", format!("{turn_x}, {turn_y}, {turn_z}\u{b0}"))]
        }
        None => fields(s, BOARD_FIELDS, commit_board),
    };
    Some(
        col().child(group_label(c, "Board"))
            .child(fact(c, "Name", instance.id.clone()))
            .child(fact(c, "File", instance.pcb_path.clone()))
            .children(place)
            .child(row().px(space::ROW_PAD).py(space::STRIP_PAD).child(fixed))
            .child(row().px(space::ROW_PAD).py(space::STRIP_PAD).child(button(s, "remove-instance", "Remove", true, |s, _| s.assembly_delete_selected()))),
    )
}

fn mate_details(s: &State, page: &AssemblyPage, c: &Colors) -> Option<El> {
    let mate = page.chosen_mate()?;
    let (kind_of, flip_of) = (mate.id.clone(), mate.id.clone());
    let kind = SegmentedControl::new(&["Stacked", "Right angle"], Some(usize::from(mate.sideways)))
        .label("Type")
        .width(Some(SIDE_W - 2.0 * space::ROW_PAD))
        .on_pick(move |s: &mut State, index, _| s.assembly_change_mate(&kind_of, |mate| mate.sideways = index == 1))
        .build(&s.theme.kit)
        .key("mb-mate-kind");
    let flip = Checkbox::new(mate.flip).label("Face to face").on_toggle(move |s: &mut State| s.assembly_change_mate(&flip_of, |mate| mate.flip = !mate.flip)).build(&s.theme.kit).key("mb-flip");
    Some(
        col().child(group_label(c, "Mate"))
            .child(fact(c, "Holds", format!("{} {}", mate.from_instance, mate.from_connector)))
            .child(fact(c, "Places", format!("{} {}", mate.to_instance, mate.to_connector)))
            .child(row().px(space::ROW_PAD).py(space::STRIP_PAD).child(kind))
            .children(fields(s, MATE_FIELDS, commit_mate))
            .children((!mate.sideways).then(|| row().px(space::ROW_PAD).py(space::STRIP_PAD).child(flip)))
            .child(row().px(space::ROW_PAD).py(space::STRIP_PAD).gap(space::BUTTON_GAP).child(button(s, "line-up", "Line up pins", page.idle(), |s, _| s.assembly_line_up_chosen()).help("Turns the board so that the most pins meet")).child(button(s, "remove-mate", "Remove", true, |s, _| s.assembly_delete_selected()))),
    )
}

fn findings(page: &AssemblyPage, c: &Colors) -> Vec<El> {
    let line = |words: String, color: rune::Color| row().min_h(space::FIELD_H).px(space::ROW_PAD).child(text(words).font(ty::LABEL).color(color).wrap().min_w(0.0).grow(1.0));
    let mut rows: Vec<El> = page.problems.iter().map(|problem| line(problem.clone(), c.error)).collect();
    rows.extend(page.collisions.iter().take(MOST_HITS).map(|hit| {
        let boxed = if hit.from_box { ", taken as a box: no 3D model" } else { "" };
        line(format!("{} {} runs {:.2} mm into {} {}{boxed}", hit.first.0, hit.first.1, -hit.clearance_mm, hit.second.0, hit.second.1), c.error)
    }));
    if page.collisions.len() > MOST_HITS {
        rows.push(line(format!("and {} more collisions", page.collisions.len() - MOST_HITS), c.error));
    }
    let mates: Vec<&str> = page.model().map(|model| model.mates.iter().map(|mate| mate.id.as_str()).collect()).unwrap_or_default();
    rows.extend(mates.into_iter().filter_map(|id| {
        let own: Vec<_> = page.pins.iter().filter(|pin| pin.mate_id == id).collect();
        let off = own.iter().filter(|pin| !pin.aligned).count();
        let worst = own.iter().map(|pin| pin.lateral_error_mm).fold(0.0, f64::max);
        if own.is_empty() {
            return None;
        }
        Some(if off == 0 { line(format!("{id}: all {} pins meet", own.len()), c.ink_muted) } else { line(format!("{id}: {off} of {} pins miss each other, by up to {worst:.2} mm", own.len()), c.error) })
    }));
    if rows.is_empty() && page.busy().is_none() {
        rows.push(line("Nothing collides.".to_owned(), c.ink_muted));
    }
    rows
}

fn side(s: &State, page: &AssemblyPage, h: f32) -> El {
    let c = &s.theme.c;
    let Some(model) = page.model() else { return col() };
    let boards = model.instances.iter().map(|instance| {
        let own = Chosen::Board(instance.id.clone());
        let about = if instance.fixed { "fixed" } else { page.placed_by(&instance.id).map_or("free", |mate| mate.id.as_str()) };
        pick_row(c, format!("mb-pick-instance-{}", instance.id), page.chosen.as_ref() == Some(&own), &instance.id, about, move |s, _| s.assembly().chosen = Some(own.clone()))
    });
    let mates = model.mates.iter().map(|mate| {
        let own = Chosen::Mate(mate.id.clone());
        let ends = format!("{} {} \u{2192} {} {}", mate.from_instance, mate.from_connector, mate.to_instance, mate.to_connector);
        pick_row(c, format!("mb-pick-mate-{}", mate.id), page.chosen.as_ref() == Some(&own), &mate.id, &ends, move |s, _| s.assembly().chosen = Some(own.clone()))
    });
    let details = match &page.chosen {
        Some(Chosen::Board(id)) => board_details(s, page, id, c),
        Some(Chosen::Mate(_)) => mate_details(s, page, c),
        None => None,
    };
    let rows = scrolled(col().key("mb-assembly-side").h(h - STRIP_H).min_h(0.0))
        .child(group_label(c, "Boards"))
        .children(boards)
        .child(group_label(c, "Mates"))
        .children(mates)
        .children(details)
        .child(group_label(c, "Fit"))
        .children(findings(page, c));
    col().w(SIDE_W)
        .h(h)
        .border_sides([0.0, 0.0, 0.0, 0.5], c.rule)
        .child(row().h(STRIP_H).px(space::ROW_PAD).gap(space::BUTTON_GAP).items_center()
            .child(button(s, "add-instance", "Add board\u{2026}", page.idle(), |s, tx| s.assembly_choose_board(tx)))
            .child(button(s, "add-mate", "Mate\u{2026}", page.idle() && model.instances.len() > 1, |s, _| s.assembly_ask_mate())))
        .child(rows)
}

pub(super) fn view(s: &State, page: &AssemblyPage, [w, h]: [f32; 2]) -> El {
    let c = &s.theme.c;
    let main_w = (w - SIDE_W).max(0.0);
    let aims = AIMS.iter().map(|(key, label, aim)| button(s, key, label, page.stage.scene.is_some(), move |s, _| s.assembly().stage.look(*aim)));
    let strip = row().h(STRIP_H).px(space::EDGE).gap(space::BUTTON_GAP).items_center()
        .children(aims)
        .child(rune::spacer())
        .child(button(s, "check-fit", "Check again", page.busy().is_none(), |s, _| s.assembly_solve()))
        .child(button(s, "export-step", "Export STEP\u{2026}", page.idle() && page.model().is_some_and(|model| !model.instances.is_empty()), |s, tx| s.assembly_choose_export(tx)));
    let room = [main_w, (h - STRIP_H).max(0.0)];
    let labels = page.model().map(|model| page.stage.labels(model)).unwrap_or_default().into_iter().enumerate().map(|(index, (name, [x, y]))| {
        row().pin(Some(x - 80.0), Some(y - 11.0), None, None).w(160.0).justify_center().child(
            row().h(22.0).px(space::ROW_PAD).gap(space::STRIP_PAD).items_center().radius(radius::KEYCAP).fill(c.panel.alpha(0.86)).border(stroke::HAIRLINE, c.edge)
                .child(el().size(8.0, 8.0).radius(radius::FULL).fill(plot::trace(index)))
                .child(Cut::Middle.text(name).font(ty::MICRO).color(c.ink).max_w(120.0)),
        )
    });
    let content = if page.stage.scene.is_some() {
        el().size(room[0], room[1]).clip_rounded(0.0).child(scene::slot()).child(el().pin(Some(0.0), Some(0.0), None, None).size(room[0], room[1]).inert().children(labels))
    } else {
        let empty = page.model().is_some_and(|model| model.instances.is_empty());
        let words = if empty { "Add the first board of the assembly." } else { page.busy().unwrap_or("The boards could not be drawn.") };
        col().size(room[0], room[1]).center().fill(c.ground).child(text(words).font(ty::LABEL).color(c.ink_muted))
    };
    row().w_full().h(h).child(col().w(main_w).child(strip).child(content)).child(side(s, page, h))
}
