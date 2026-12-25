use rune::{Cursor, El, Key, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, TextInput};

use super::edit::{CheckPick, pick_now};
use super::list::location;
use super::measure::measure_of;
use super::run::without_severity;
use super::severity_mark;
use super::super::chrome::{Cut, cut};
use super::super::model::{Place, Severity, Violation};
use super::super::State;
use crate::theme::{Colors, motion, radius, space, step, stroke, text as ty};

fn comment_field(s: &State, v: &Violation, k: &Kit) -> Option<El> {
    let edit = super::edit::comment_of(s, v.id)?;
    let keep = if edit.excluded { "Save comment" } else { "Exclude with comment" };
    let field = TextInput::new(&edit.edit)
        .placeholder("Exclusion comment")
        .label("Exclusion comment")
        .width(None)
        .on_edit(|s: &mut State| &mut s.checks.comment.as_mut().expect("the comment shows while it is in edit").edit)
        .on_submit(|s: &mut State, _| super::edit::commit_comment(s))
        .on_key(|s: &mut State, ev: &rune::KeyEvent, _| {
            let cancel = ev.key == Key::Escape && s.checks.comment.is_some();
            if cancel {
                s.checks.comment = None;
            }
            cancel
        })
        .build(k)
        .key(super::edit::COMMENT_FIELD);
    let keep = Button::new(keep).control_size(ControlSize::Regular).on_press(|s: &mut State| super::edit::commit_comment(s)).build(k).key("checks-comment-keep");
    let cancel = Button::new("Cancel").variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).on_press(|s: &mut State| s.checks.comment = None).build(k).key("checks-comment-cancel");
    Some(col().gap(step::S1H).child(field).child(row().gap(step::S1).child(keep).child(cancel)))
}

fn marker_actions(s: &State, v: &Violation, k: &Kit) -> El {
    let id = v.id;
    let excluded = v.severity == Severity::Exclusion;
    let button = |key: &str, label: &str, pick: CheckPick| {
        Button::new(label).variant(ButtonVariant::Ghost).control_size(ControlSize::Regular).on_press(move |s: &mut State| pick_now(s, pick.clone())).build(k).key(key)
    };
    let first = if excluded { button("checks-include", "Remove exclusion", CheckPick::RemoveExclusion(id)) } else { button("checks-exclude", "Exclude", CheckPick::Exclude(id)) };
    let commented = s.checks.node(id).and_then(|node| node.comment.as_ref()).is_some();
    let inspect = s.checks.subject(id).and_then(|subject| super::inspect::kind_of(s.checks.shown, subject.code));
    let copied = copy_text(s, v);
    let copy = Button::new("Copy")
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Regular)
        .help("Copy this finding as text")
        .on_press_tx(move |_: &mut State, tx| {
            tx.copy(&copied);
        })
        .build(k)
        .key("checks-copy");
    row().flex_wrap()
        .gap(step::HALF)
        .child(first)
        .child(button("checks-comment", if commented { "Edit comment" } else { "Add comment" }, CheckPick::Comment(id)))
        .children(inspect.map(|kind| button("checks-inspect", kind, CheckPick::Inspect(id))))
        .child(copy)
        .child(Button::new("Delete marker").variant(ButtonVariant::Danger).control_size(ControlSize::Regular).on_press(move |s: &mut State| pick_now(s, CheckPick::Delete(id))).build(k).key("checks-delete"))
}

fn copy_text(s: &State, v: &Violation) -> String {
    let mut lines = vec![format!("{}: {}", v.rule, without_severity(&v.message))];
    lines.extend(v.items.iter().map(|item| format!("  {item}")));
    lines.push(format!("  at {}", location(s, v)));
    lines.join("\n")
}

fn heading(v: &Violation, c: &Colors) -> El {
    row().gap(step::S2).items_start()
        .child(el().h(20.0).center().child(severity_mark(v.severity, c)))
        .child(text(&v.rule).font(ty::BODY_STRONG).color(c.ink).wrap().shrink().min_w(0.0))
}

fn measurement(actual: &str, limit: &str, bound: &str, c: &Colors) -> El {
    row().key("checks-measure").gap(step::S3).items_center()
        .label(format!("Actual {actual}, {bound} {limit}"))
        .child(text(actual).font(ty::BODY_STRONG).color(c.ink))
        .child(el().w(stroke::HAIRLINE).h(16.0).fill(c.rule))
        .child(text(format!("{limit} {bound}")).font(ty::LABEL).color(c.ink_muted))
}

fn objects(v: &Violation, c: &Colors) -> El {
    let rows = v.items.iter().zip(v.ids.iter()).enumerate().map(|(i, (item, item_id))| {
        let item_id = *item_id;
        row().key(format!("checks-item-{i}"))
            .h(space::ROW_H)
            .px(space::ROW_PAD)
            .items_center()
            .radius(radius::ROW)
            .hover(c.hover).press(c.pressed)
            .cursor(Cursor::Pointer)
            .motion(motion::FAST)
            .role("button")
            .label(format!("Select {item}"))
            .help("Select this item and bring it into view")
            .focusable(true)
            .on_press_tx(move |s: &mut State, tx| {
                s.set_selection(std::iter::once(item_id).collect());
                s.ui.by_key = tx.by_keys();
                s.focus_on_selection();
                s.ui.by_key = false;
            })
            .child(cut(text(item).font(ty::LABEL).color(c.ink), item, Cut::Tail).shrink())
    });
    col().key("checks-objects").gap(step::HALF).children(rows)
}

fn place_line(s: &State, v: &Violation, k: &Kit, c: &Colors) -> El {
    let id = v.id;
    let sheet = match &v.place {
        Place::Sheet(path) => s.sheets.as_ref().and_then(|sheets| sheets.entries.iter().find(|entry| entry.path == *path)).map(|entry| &entry.name),
        Place::Board { .. } => None,
    };
    let at = match &sheet {
        Some(name) => format!("{name} \u{b7} {}", location(s, v)),
        None => location(s, v),
    };
    let zoom = Button::new("Zoom to issue")
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Regular)
        .help("Zoom to the issue. Shift+Enter in the list does the same.")
        .on_press_tx(move |s: &mut State, tx| {
            s.ui.by_key = tx.by_keys();
            s.zoom_to_violation(id);
            s.ui.by_key = false;
        })
        .build(k)
        .key("checks-zoom");
    row().gap(step::S2).items_center()
        .child(col().grow(1.0).shrink().min_w(0.0)
            .child(text("Location").font(ty::LABEL).color(c.ink_muted))
            .child(cut(text(&at).font(ty::FIGURE).color(c.ink), &at, Cut::Tail)))
        .child(zoom)
}

pub(super) fn finding(s: &State, v: &Violation, k: &Kit, c: &Colors) -> El {
    let comment = s.checks.node(v.id).and_then(|node| node.comment.clone());
    let editing = comment_field(s, v, k);
    let measure = measure_of(&v.message);
    let message = without_severity(&v.message).trim();
    col().key("violation-detail")
        .gap(step::S3)
        .child(heading(v, c))
        .children((!message.is_empty() && message != v.rule.trim()).then(|| text(message).font(ty::LABEL).color(c.ink_muted).wrap()))
        .children(measure.map(|m| measurement(&m.actual, &m.limit, m.bound.word(), c)))
        .children((!v.items.is_empty()).then(|| objects(v, c)))
        .child(place_line(s, v, k, c))
        .children(if editing.is_none() { comment.map(|comment| text(comment).font(ty::LABEL).color(c.ink_muted).wrap()) } else { None })
        .children(editing)
        .child(marker_actions(s, v, k))
}
