use rune::{Color, Cursor, El, GrowthSpec, Key, KeyEvent, Tx, col, el, icon, row, spacer, text};

use super::edit::{CheckPick, pick, pick_now};
use super::measure::measure_of;
use super::run::{Row, without_severity};
use super::{row_key, severity_mark};
use super::super::chrome::{Cut, cut, scrolled};
use super::super::model::{Place, Severity, Violation, length};
use super::super::{SCH_IU_NM, State, icons};
use crate::theme::{Colors, motion, radius, space, step, text as ty};

const FINDING_H: f32 = 48.0;
const GROUP_H: f32 = 26.0;
const MARK_CELL: f32 = 16.0;
const LIST_KEY: &str = "checks-list";

fn short_item(item: &str) -> String {
    if let Some(symbol) = item.strip_prefix("Symbol ") {
        let reference = symbol.split_whitespace().next().unwrap_or_default();
        if let Some((_, pin)) = symbol.split_once('[')
            && let Some((name, _)) = pin.split_once(',')
            && !name.is_empty() {
            return format!("{reference} · {name}");
        }
        return reference.to_owned();
    }
    if let Some(track) = item.strip_prefix("Track ") {
        return track.to_owned();
    }
    if let Some(rest) = item.strip_prefix("Footprint ") {
        return rest.split_whitespace().next().unwrap_or_default().to_owned();
    }
    if let Some((_, tail)) = item.rsplit_once(" of ") {
        return tail.split_whitespace().next().unwrap_or_default().to_owned();
    }
    item.split_whitespace().take(2).collect::<Vec<_>>().join(" ")
}

fn item_label(s: &State, v: &Violation, index: usize) -> String {
    let id = v.ids.get(index);
    let component = id.and_then(|id| s.doc.components.iter().find(|c| c.symbols.iter().any(|r| r.id == *id))).map(|c| c.reference.clone());
    let footprint = || {
        let (id, (_, board)) = (id?, s.engine.as_ref()?.design().board.as_ref()?);
        board.footprints.iter().find(|fp| fp.uuid == *id || fp.pads.iter().any(|pad| pad.uuid == *id)).map(|fp| fp.reference().to_owned())
    };
    match component.or_else(footprint) {
        Some(reference) if !reference.contains(' ') => reference,
        _ => v.items.get(index).map_or_else(String::new, |item| short_item(item)),
    }
}

pub(super) fn subtitle(s: &State, v: &Violation) -> String {
    let mut labels: Vec<String> = (0..v.items.len().min(2)).map(|index| item_label(s, v, index)).filter(|label| !label.is_empty()).collect();
    labels.dedup();
    labels.join(" \u{b7} ")
}

pub(super) fn location(s: &State, v: &Violation) -> String {
    let scale = match v.place {
        Place::Sheet(_) => i64::from(SCH_IU_NM),
        Place::Board { .. } => 1,
    };
    let (x, unit) = length(i64::from(v.at.x) * scale, s.doc.cursor.units);
    let (y, _) = length(i64::from(v.at.y) * scale, s.doc.cursor.units);
    format!("{x}, {y} {unit}")
}

fn grouped_with_previous(s: &State, index: usize, v: &Violation) -> bool {
    match index.checked_sub(1).and_then(|previous| s.checks.rows.get(previous)) {
        Some(Row::Group { .. }) => true,
        Some(Row::Marker(id)) => s.doc.violations.iter().find(|held| held.id == *id).is_some_and(|held| held.rule == v.rule),
        _ => false,
    }
}

fn group_row(key: String, title: String, count: u32, first: Option<u32>, width: f32, c: &Colors) -> El {
    let base = row().key(key)
        .h(GROUP_H)
        .px(space::ROW_PAD)
        .gap(step::S2H)
        .items_end()
        .pb(step::HALF)
        .role("heading")
        .label(format!("{title}, {count}"))
        .child(cut(text(&title).font(ty::LABEL).color(c.ink_muted), &title, Cut::Tail).shrink())
        .child(spacer())
        .child(text(count.to_string()).font(ty::FIGURE).color(c.ink));
    match first {
        Some(id) => base
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut State| super::edit::pick_group(s, id, count))
            .on_secondary_press_local(move |s: &mut State, at, _| {
                super::edit::pick_group(s, id, count);
                super::edit::marker_menu(s, id, super::edit::row_rect(at, width));
            }),
        None => base,
    }
}

fn ignored_row(s: &State, index: usize, c: &Colors) -> El {
    let title = s.checks.ignored().get(index).map(|text| text.trim_start_matches([' ', '\u{2022}']).to_owned()).unwrap_or_default();
    row().key(format!("checks-ignored-{index}"))
        .h(space::ROW_H)
        .px(space::ROW_PAD)
        .gap(step::S2H)
        .items_center()
        .radius(radius::ROW)
        .hover(c.hover).press(c.pressed)
        .role("option")
        .label(&title)
        .on_secondary_press(move |s: &mut State, at, _| super::edit::ignored_menu(s, index, [at.x, at.y]))
        .help("Right-click to change the severity of this test")
        .child(el().size(step::S2H, step::S2H).center().child(el().size(6.0, 1.5).radius(radius::FULL).fill(c.ink_muted)))
        .child(cut(text(&title).font(ty::LABEL).color(c.ink_muted), &title, Cut::Tail).shrink())
}

fn finding_row(s: &State, index: usize, v: &Violation, width: f32, c: &Colors) -> El {
    let id = v.id;
    let selected = s.ui.selected_violation == Some(id) || s.checks.picked.contains(&id);
    let under_group = grouped_with_previous(s, index, v);
    let objects = subtitle(s, v);
    let measure = measure_of(&v.message);
    let detail = measure.as_ref().map_or_else(|| without_severity(&v.message).to_owned(), |m| format!("{} of {} {}", m.actual, m.limit, m.bound.word()));
    let (title, second) = if let Some(cliff) = super::price_cliffs::row_texts(v) {
        cliff
    } else if under_group && !objects.is_empty() {
        (objects, if detail == v.rule { location(s, v) } else { detail })
    } else {
        (v.rule.clone(), if objects.is_empty() { location(s, v) } else { objects })
    };
    let excluded = v.severity == Severity::Exclusion;
    let commented = s.checks.node(id).and_then(|node| node.comment.as_ref()).is_some();
    let severity = match v.severity {
        Severity::Error => "error",
        Severity::Warning => "warning",
        Severity::Exclusion => "excluded",
    };
    let trailing = (!under_group).then(|| measure.map(|m| m.actual)).flatten();
    let title_color = if excluded { c.ink_muted } else { c.ink };
    row().key(row_key(id))
        .h(FINDING_H)
        .px(space::ROW_PAD)
        .gap(step::S2H)
        .items_center()
        .radius(radius::ROW)
        .fill(if selected { c.active } else { Color::TRANSPARENT })
        .hover(c.hover)
        .press(c.pressed)
        .motion(motion::FAST)
        .cursor(Cursor::Pointer)
        .role("option")
        .checked(selected)
        .label(format!("{severity}, {title}: {second}"))
        .help(&v.message)
        .children(super::super::tour::Cue::Finding(id).mark(s))
        .on_press_tx(move |s: &mut State, tx| {
            let mods = tx.mods();
            s.ui.by_key = tx.by_keys();
            super::edit::press_row(s, id, mods.cmd, mods.shift);
            s.ui.by_key = false;
        })
        .on_double_press_tx(move |s: &mut State, tx| {
            if tx.by_keys() {
                tx.instant();
            }
            if let Some(canvas) = super::super::canvas_key(s) {
                tx.focus(canvas, tx.focus_visible());
            }
        })
        .on_secondary_press_local(move |s: &mut State, at, _| super::edit::marker_menu(s, id, super::edit::row_rect(at, width)))
        .child(el().w(MARK_CELL).center().child(severity_mark(v.severity, c)))
        .child(
            col().grow(1.0).shrink().min_w(0.0)
                .child(cut(text(&title).font(if selected { ty::BODY_MEDIUM } else { ty::BODY }).color(title_color), &title, Cut::Tail))
                .child(cut(text(&second).font(ty::LABEL).color(c.ink_muted), &second, Cut::Tail)),
        )
        .children(commented.then(|| icon(&icons::ANNOTATE, 12.0).color(c.ink_muted).a11y_hidden()))
        .children(trailing.map(|actual| text(actual).font(ty::FIGURE).color(c.ink_muted)))
}

fn list_row(s: &State, i: usize, width: f32) -> El {
    let c = &s.theme.c;
    match s.checks.rows[i] {
        Row::Marker(id) => match s.doc.violations.iter().find(|v| v.id == id) {
            Some(v) => finding_row(s, i, v, width, c),
            None => el().h(FINDING_H),
        },
        Row::Group { first, count } => {
            let title = s.doc.violations.iter().find(|v| v.id == first).map(|v| v.rule.clone()).unwrap_or_default();
            group_row(format!("checks-group-{first}"), title, count, Some(first), width, c)
        }
        Row::Page { section, count } => group_row(format!("checks-page-{section:?}"), section.full_title().to_owned(), count, None, width, c),
        Row::Ignored(index) => ignored_row(s, index, c),
    }
}

fn list_key(s: &State, i: usize) -> String {
    match s.checks.rows[i] {
        Row::Marker(id) => row_key(id),
        Row::Group { first, .. } => format!("checks-group-{first}"),
        Row::Page { section, .. } => format!("checks-page-{section:?}"),
        Row::Ignored(index) => format!("checks-ignored-{index}"),
    }
}

pub(super) fn marker_ids(s: &State) -> Vec<u32> {
    s.checks.rows.iter().filter_map(|row| match row { Row::Marker(id) => Some(*id), _ => None }).collect()
}

fn travel(s: &mut State, tx: &mut Tx, id: u32) {
    s.ui.by_key = true;
    s.travel_to_violation(id);
    s.ui.by_key = false;
    tx.scroll_into_view_in(LIST_KEY, row_key(id));
    tx.focus(LIST_KEY, tx.focus_visible());
}

pub(super) fn focus_canvas(s: &State, tx: &mut Tx) {
    if let Some(canvas) = super::super::canvas_key(s) {
        tx.focus(canvas, tx.focus_visible());
    }
}

fn list_keys(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if ev.key == Key::Escape {
        focus_canvas(s, tx);
        return true;
    }
    let markers = marker_ids(s);
    if markers.is_empty() {
        return false;
    }
    let current = s.ui.selected_violation.and_then(|id| markers.iter().position(|held| *held == id));
    let at = |index: usize| markers[index];
    match ev.key {
        Key::Down => {
            let next = current.map_or(0, |index| (index + 1).min(markers.len() - 1));
            travel(s, tx, at(next));
            true
        }
        Key::Up => {
            let next = current.map_or(markers.len() - 1, |index| index.saturating_sub(1));
            travel(s, tx, at(next));
            true
        }
        Key::Home => {
            travel(s, tx, at(0));
            true
        }
        Key::End => {
            travel(s, tx, at(markers.len() - 1));
            true
        }
        Key::Enter if ev.mods.shift => {
            let id = at(current.unwrap_or(0));
            s.ui.by_key = true;
            s.zoom_to_violation(id);
            s.ui.by_key = false;
            tx.scroll_into_view_in(LIST_KEY, row_key(id));
            true
        }
        Key::Enter => {
            let id = at(current.unwrap_or(0));
            if current.is_none() {
                travel(s, tx, id);
            }
            focus_canvas(s, tx);
            true
        }
        Key::Text(ref text) if text == " " => {
            let id = at(current.unwrap_or(0));
            if s.checks.subject(id).is_some_and(|subject| subject.excluded) {
                pick_now(s, CheckPick::RemoveExclusion(id));
            } else {
                pick(s, &CheckPick::Comment(id), tx);
            }
            true
        }
        Key::Delete => {
            let id = at(current.unwrap_or(0));
            pick_now(s, CheckPick::Delete(id));
            tx.focus(LIST_KEY, tx.focus_visible());
            true
        }
        _ => false,
    }
}

pub(super) fn list(s: &State, width: f32) -> El {
    let count = s.checks.rows.len();
    let rows = col().key("violations").growth(GrowthSpec::default()).virtual_rows(count, FINDING_H, |s: &State, i| list_key(s, i).into(), move |s: &State, i| list_row(s, i, width));
    scrolled(
        col().key(LIST_KEY)
            .grow(1.0).min_h(0.0).min_w(0.0)
            .px(step::S1)
            .pb(step::S1)
            .role("listbox")
            .label("Findings")
            .focusable(true)
            .on_key(list_keys),
    )
    .child(rows)
}
