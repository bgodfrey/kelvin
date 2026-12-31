use rune::{Color, Cursor, El, GrowthSpec, Key, KeyEvent, Tx, col, el, icon, row, spacer, text};

use super::edit::{CheckPick, pick, pick_now};
use super::measure::measure_of;
use super::run::{Checker, Row, Section, without_severity};
use super::{row_key, severity_mark};
use super::super::chrome::{Cut, cut, scrolled};
use super::super::model::{Place, Severity, Violation, length};
use super::super::{SCH_IU_NM, State, icons};
use crate::theme::{Colors, motion, radius, space, step, text as ty};

const FINDING_H: f32 = 48.0;
const GROUP_H: f32 = 26.0;
const CAUSE_H: f32 = space::ROW_H + step::S1;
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
        Some(Row::Group { .. } | Row::Cause(_)) => true,
        Some(Row::Marker(id)) => s.doc.violations.iter().find(|held| held.id == *id).is_some_and(|held| held.rule == v.rule),
        _ => false,
    }
}

fn group_row(key: String, title: String, count: u32, first: Option<u32>, width: f32, c: &Colors, single: bool) -> El {
    let base = row().key(key)
        .h(GROUP_H)
        .px(space::ROW_PAD)
        .gap(step::S2H)
        .items_end()
        .pb(step::HALF)
        .role("heading")
        .label(format!("{title}, {count}"))
        .child(cut(text(&title).font(if first.is_none() { ty::BODY_STRONG } else { ty::LABEL }).color(if first.is_none() { c.ink } else { c.ink_muted }), &title, Cut::Tail).shrink())
        .child(spacer())
        .children((!single).then(|| text(count.to_string()).font(ty::FIGURE).color(c.ink)));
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
    let link = s.checks.library.expanded_item(id);
    let (title, second) = if let Some(item) = link {
        (objects, item.to_owned())
    } else if let Some((title, detail)) = super::fit::row(&v.message) {
        (title.to_owned(), detail.to_owned())
    } else if let Some(cliff) = super::price_cliffs::row_texts(v) {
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
    let line = row().key(row_key(id));
    (if link.is_some() { line } else { line.help(&v.message) })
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
        .child(el().w(MARK_CELL).center().children(link.is_none().then(|| severity_mark(v.severity, c))))
        .child(
            col().grow(1.0).shrink().min_w(0.0)
                .child(cut(text(&title).font(if selected { ty::BODY_MEDIUM } else { ty::BODY }).color(title_color), &title, Cut::Tail))
                .child(cut(text(&second).font(ty::LABEL).color(c.ink_muted), &second, if link.is_some() { Cut::Middle } else { Cut::Tail })),
        )
        .children(commented.then(|| icon(&icons::ANNOTATE, 12.0).color(c.ink_muted).a11y_hidden()))
        .children(trailing.map(|actual| text(actual).font(ty::FIGURE).color(c.ink_muted)))
}

fn cause_key(s: &State, part: &str, index: usize) -> String {
    format!("checks-{part}-{}-{}", s.checks.library.title(index), s.checks.library.nickname(index))
}

fn cause_row(s: &State, index: usize, c: &Colors, single: bool) -> El {
    let selected = s.ui.selected_violation.is_none() && s.checks.library.selected() == Some(index);
    let name = s.checks.library.nickname(index).to_owned();
    let count = s.checks.library.causes[index].ids.len();
    row().key(cause_key(s, "cause", index))
        .h(CAUSE_H)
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
        .label(format!("{}, {name}, {count} findings", s.checks.library.title(index)))
        .on_press_tx(move |s: &mut State, tx| {
            if tx.by_keys() {
                tx.instant();
            }
            go(s, tx, Stop::Cause(index));
        })
        .children((!single).then(|| el().w(MARK_CELL).center().child(severity_mark(s.checks.library.severity(index), c))))
        .child(col().grow(1.0).shrink().min_w(0.0).child(cut(text(&name).font(if selected { ty::BODY_MEDIUM } else { ty::BODY }).color(c.ink), &name, Cut::Tail)))
        .child(text(count.to_string()).font(ty::FIGURE).color(c.ink))
}

fn list_row(s: &State, i: usize, width: f32, single: bool) -> El {
    let c = &s.theme.c;
    match s.checks.rows[i] {
        Row::Marker(id) => match s.doc.violations.iter().find(|v| v.id == id) {
            Some(v) => finding_row(s, i, v, width, c),
            None => el().h(FINDING_H),
        },
        Row::Group { first, count } => {
            let title = s.doc.violations.iter().find(|v| v.id == first).map(|v| v.rule.clone()).unwrap_or_default();
            group_row(format!("checks-group-{first}"), title, count, Some(first), width, c, false)
        }
        Row::Page { section, count } => group_row(format!("checks-page-{section:?}"), section.full_title().to_owned(), count, None, width, c, false),
        Row::CauseHeading { first, count } => group_row(cause_key(s, "heading", first), s.checks.library.title(first), count, None, width, c, single),
        Row::Cause(index) => cause_row(s, index, c, single),
        Row::Ignored(index) => ignored_row(s, index, c),
    }
}

fn list_key(s: &State, i: usize) -> String {
    match s.checks.rows[i] {
        Row::Marker(id) => row_key(id),
        Row::Group { first, .. } => format!("checks-group-{first}"),
        Row::Page { section, .. } => format!("checks-page-{section:?}"),
        Row::CauseHeading { first, .. } => cause_key(s, "heading", first),
        Row::Cause(index) => cause_key(s, "cause", index),
        Row::Ignored(index) => format!("checks-ignored-{index}"),
    }
}

#[derive(Clone, Copy)]
enum Stop {
    Marker(u32),
    Cause(usize),
}

fn stops(s: &State) -> Vec<Stop> {
    s.checks.rows.iter().filter_map(|row| match row {
        Row::Marker(id) => Some(Stop::Marker(*id)),
        Row::Cause(index) => Some(Stop::Cause(*index)),
        _ => None,
    }).collect()
}

fn go(s: &mut State, tx: &mut Tx, stop: Stop) {
    match stop {
        Stop::Marker(id) => travel(s, tx, id),
        Stop::Cause(index) => {
            super::library::select(s, index);
            tx.scroll_into_view_in(LIST_KEY, cause_key(s, "cause", index));
            tx.focus(LIST_KEY, tx.focus_visible());
        }
    }
}

fn travel(s: &mut State, tx: &mut Tx, id: u32) {
    s.ui.by_key = true;
    s.travel_to_violation(id);
    s.ui.by_key = false;
    tx.scroll_into_view_in(LIST_KEY, row_key(id));
    tx.focus(LIST_KEY, tx.focus_visible());
}

pub(super) fn back(s: &mut State, tx: &mut Tx) {
    if s.checks.library.cancel_preview() {
        tx.focus(LIST_KEY, tx.by_keys());
    } else {
        focus_canvas(s, tx);
    }
}

fn focus_canvas(s: &State, tx: &mut Tx) {
    if let Some(canvas) = super::super::canvas_key(s) {
        tx.focus(canvas, tx.focus_visible());
    }
}

fn list_keys(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if ev.key == Key::Escape {
        back(s, tx);
        return true;
    }
    let stops = stops(s);
    if stops.is_empty() {
        return false;
    }
    let cause = s.checks.library.selected();
    let current = stops.iter().position(|stop| match *stop {
        Stop::Marker(id) => s.ui.selected_violation == Some(id),
        Stop::Cause(index) => s.ui.selected_violation.is_none() && cause == Some(index),
    });
    let here = stops[current.unwrap_or(0)];
    match (&ev.key, here) {
        (Key::Down, _) => go(s, tx, stops[current.map_or(0, |index| (index + 1).min(stops.len() - 1))]),
        (Key::Up, _) => go(s, tx, stops[current.map_or(stops.len() - 1, |index| index.saturating_sub(1))]),
        (Key::Home, _) => go(s, tx, stops[0]),
        (Key::End, _) => go(s, tx, stops[stops.len() - 1]),
        (Key::Right | Key::Left, Stop::Cause(index)) => {
            super::library::select(s, index);
            super::library::expand(s, ev.key == Key::Right);
        }
        (Key::Enter, Stop::Cause(index)) => {
            super::library::select(s, index);
            super::library::review(s, tx);
        }
        (Key::Enter, Stop::Marker(id)) if ev.mods.shift => {
            s.ui.by_key = true;
            s.zoom_to_violation(id);
            s.ui.by_key = false;
            tx.scroll_into_view_in(LIST_KEY, row_key(id));
        }
        (Key::Enter, Stop::Marker(id)) => {
            if current.is_none() {
                travel(s, tx, id);
            }
            focus_canvas(s, tx);
        }
        (Key::Text(words), Stop::Marker(id)) if words == " " => {
            if s.checks.subject(id).is_some_and(|subject| subject.excluded) {
                pick_now(s, CheckPick::RemoveExclusion(id));
            } else {
                pick(s, &CheckPick::Comment(id), tx);
            }
        }
        (Key::Delete, Stop::Marker(id)) => {
            pick_now(s, CheckPick::Delete(id));
            tx.focus(LIST_KEY, tx.focus_visible());
        }
        _ => return false,
    }
    true
}

impl State {
    pub(super) fn update_check_rows(&mut self) {
        let violations = &self.doc.violations;
        let checks = &self.checks;
        let listed_rows = |ids: &[u32]| checks.library.rows(ids, violations);
        self.checks.rows = match (checks.shown, checks.page()) {
            (_, Section::Ignored) => (0..checks.ignored().len()).map(Row::Ignored).collect(),
            (Checker::Design, Section::Violations) => {
                let sections = checks.sections();
                let mut rows = Vec::new();
                for section in [Section::Violations, Section::Unconnected] {
                    let ids = sections.iter().find(|(held, _)| *held == section).map_or_else(Vec::new, |(_, ids)| ids.clone());
                    if !ids.is_empty() {
                        rows.push(Row::Page { section, count: ids.len() as u32 });
                        rows.extend(listed_rows(&ids));
                    }
                }
                if rows.len() > 1 && super::library::only_causes(&rows[1..]) {
                    rows.remove(0);
                }
                rows
            }
            _ => listed_rows(&checks.page_ids()),
        };
    }
}

pub(super) fn list(s: &State, width: f32) -> El {
    let count = s.checks.rows.len();
    let mut panel = col().key(LIST_KEY).min_h(0.0).min_w(0.0);
    let compact = super::library::compact(s);
    let single = compact && s.checks.rows.iter().skip(1).all(|r| matches!(r, Row::Cause(_)));
    if compact {
        let height: f32 = s.checks.rows.iter().map(|r| if matches!(r, Row::Cause(_)) { CAUSE_H } else { GROUP_H }).sum();
        panel = panel.h(height + step::S1).shrink();
    } else {
        panel = panel.grow(1.0);
    }
    let rows = col().key("violations").growth(GrowthSpec::default()).virtual_rows(count, FINDING_H, |s: &State, i| list_key(s, i).into(), move |s: &State, i| list_row(s, i, width, single));
    scrolled(
        panel
            .px(step::S1)
            .pb(step::S1)
            .role("listbox")
            .label("Findings")
            .focusable(true)
            .on_key(list_keys),
    )
    .child(rows)
}
