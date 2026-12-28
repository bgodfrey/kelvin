use kelvin_engine::{geom::V2, kiid::Kiid};
use rune::{El, Key, KeyEvent, TextEdit, Tx, col, edit_access, row, spacer, text, text_input};
use serde_json::json;

use super::super::{Active, board, canvas, editor, screen};
use crate::shell::chrome::{Cut, Weight, button, button_if, surface};
use crate::shell::model::{Units, field_length, length_nm};
use crate::shell::{State, View, canvas_key, frame};
use crate::theme::{radius, space, step, text as ty};

const INPUT: &str = "distance-value";
const AXES: [(&str, &str); 3] = [("direct", "Distance"), ("x", "Horizontal"), ("y", "Vertical")];

pub(super) struct Pair {
    engine: u64,
    revision: u64,
    ids: [Kiid; 2],
    names: [String; 2],
    distances: [i64; 3],
    held: [bool; 3],
    axis: usize,
    units: Units,
    input: Option<TextEdit>,
}

impl Pair {
    pub(super) fn capture(s: &State, a: V2, b: V2) -> Option<Self> {
        if s.ui.view != View::Board || a == b { return None; }
        let engine = s.engine.as_ref()?;
        let design = engine.design();
        let (first, fixed) = design.distance_anchor_at(board::mirror(s, a)).ok()?;
        let (second, moving) = design.distance_anchor_at(board::mirror(s, b)).ok()?;
        if first == second { return None; }
        let x = (i64::from(a.x) - i64::from(b.x)).abs();
        let y = (i64::from(a.y) - i64::from(b.y)).abs();
        let held = AXES.map(|(axis, _)| design.held_distance(first, second, axis).is_some());
        Some(Self {
            engine: s.engine_nonce, revision: engine.revision(), ids: [first, second], names: [fixed, moving], held,
            distances: [(x as f64).hypot(y as f64).round() as i64, x, y],
            axis: held.iter().position(|v| *v).unwrap_or(0), units: s.doc.cursor.units, input: None,
        })
    }

    pub(super) fn current(&self, s: &State) -> bool {
        s.ui.view == View::Board && s.engine_nonce == self.engine && s.engine.as_ref().is_some_and(|e| e.revision() == self.revision)
    }

    fn value(&self) -> Option<i32> {
        let raw = self.input.as_ref()?.text.trim();
        if raw.is_empty() { return None; }
        i32::try_from(length_nm(raw, self.units)?).ok().filter(|n| *n >= 0)
    }
}

fn active(s: &mut State) -> Option<&mut Pair> {
    let Some(Active::Measure(m)) = s.tools.active.as_mut() else { return None };
    m.pair.as_mut()
}

fn begin(s: &mut State, tx: &mut Tx, axis: usize) {
    let units = s.doc.cursor.units;
    let Some(pair) = active(s) else { return };
    pair.axis = axis;
    pair.units = units;
    let mut edit = TextEdit::new(&field_length(pair.distances[axis], units));
    edit.set_selection(0, edit.text.len());
    pair.input = Some(edit);
    tx.focus_when_shown(INPUT, true);
}

fn close(s: &mut State, tx: &mut Tx) {
    if let Some(pair) = active(s) { pair.input = None; }
    if let Some(canvas) = canvas_key(s) { tx.focus(canvas, tx.focus_visible()); }
}

fn commit(s: &mut State, tx: &mut Tx, release: bool) {
    let Some(Active::Measure(m)) = s.tools.active.as_ref() else { return };
    let Some(pair) = m.pair.as_ref().filter(|p| p.current(s)) else { return };
    let [a, b] = pair.ids;
    let mut args = json!({"first": a, "second": b, "axis": AXES[pair.axis].0});
    let command = if release {
        "board.release_distance"
    } else {
        let Some(value) = pair.value() else { return };
        args["distance"] = json!(value);
        "board.set_distance"
    };
    close(s, tx);
    if let Some(Active::Measure(m)) = s.tools.active.as_mut() { m.cancel(); }
    s.run_command(command, args);
}

fn key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    match ev.key {
        Key::Enter => commit(s, tx, false),
        Key::Escape => close(s, tx),
        _ => return false,
    }
    true
}

pub(in crate::shell::tools) fn view(s: &State) -> Option<El> {
    let Some(Active::Measure(m)) = &s.tools.active else { return None };
    let pair = m.pair.as_ref()?;
    let [a, b] = [m.origin, m.end].map(|p| screen(s, p));
    let (x, y) = ((a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5);
    let [ox, oy] = frame::canvas_origin(s, editor(s).canvas());
    if !pair.current(s) { return None; }
    let [w, h] = canvas(s).viewport().map(|n| n as f32);
    let c = &s.theme.c;
    let kit = &s.theme.kit;
    let bottom = h - frame::ABOVE_PALETTE;
    let axis = pair.axis;
    let locked = pair.held[axis];
    let width = 316.0_f32.min((w - 16.0).max(100.0));
    let left = ox + (x - width / 2.0).clamp(8.0, (w - width - 8.0).max(8.0));
    let Some(input) = &pair.input else {
        if x < 0.0 || x > w || y < 0.0 || y > h { return None; }
        let d = field_length(pair.distances[axis], s.doc.cursor.units);
        let label = format!("{} {d} {}", if locked { "Locked at" } else { "Lock" }, s.doc.cursor.units.short_name());
        let top = if y > 52.0 { y - 46.0 } else { y + 16.0 };
        let button = button(kit, "distance-open", &label, Weight::Primary).on_press_tx(move |s: &mut State, tx| begin(s, tx, axis))
            .help(format!("Keep {} fixed and move {}", pair.names[0], pair.names[1]));
        return Some(row().w(width).justify_center().pin(Some(left), Some(oy + top), None, None).child(button));
    };
    let top = oy + if y + 166.0 < bottom { y + 20.0 } else { (y - 166.0).clamp(4.0, (bottom - 154.0).max(4.0)) };
    let name = format!("Fix {} and move {}", pair.names[0], pair.names[1]);
    let axes = row().items_center().gap(step::S1).flex_wrap().children(AXES.iter().enumerate().map(|(i, (key, title))| {
        button(kit, format!("distance-{key}"), title, if i == axis { Weight::Primary } else { Weight::Secondary })
            .on_press_tx(move |s: &mut State, tx| begin(s, tx, i))
    }));
    let bad = pair.value().is_none();
    let field = text_input(input, ty::BODY).key(INPUT).label(format!("{} in {}", AXES[axis].1, pair.units.short_name()))
        .color(c.ink).invalid(bad).min_w(0.0).grow(1.0).single_line()
        .caret(c.accent, c.accent_wash).on_input_key(key)
        .on_edit(edit_access(|s: &mut State| match s.tools.active.as_mut() {
            Some(Active::Measure(m)) => m.pair.as_mut().and_then(|p| p.input.as_mut()).unwrap_or(&mut s.palette.spare),
            _ => &mut s.palette.spare,
        }));
    Some(surface(c).key("distance-editor").pin(Some(left), Some(top), None, None).w(width).padding(step::S3)
        .role("group").label("Lock a distance")
        .child(col().gap(step::S2)
            .child(Cut::Tail.text(name.clone()).font(ty::BODY_MEDIUM).color(c.ink).help(name))
            .child(axes)
            .child(row().gap(step::S2).items_center()
                .child(row().min_w(0.0).grow(1.0).h(space::FIELD_H).px(step::S2).items_center().radius(radius::ROW)
                    .border(1.0, if bad { c.error } else { c.edge }).focus_within_ring(1.0, -1.0, c.accent)
                    .child(field).child(text(pair.units.short_name()).font(ty::LABEL).color(c.ink_muted)))
                .children(locked.then(|| button(kit, "distance-release", "Release", Weight::Secondary)
                    .on_press_tx(|s: &mut State, tx| commit(s, tx, true))))
                .child(button_if(kit, "distance-apply", if locked { "Update" } else { "Lock" }, Weight::Primary, !bad)
                    .on_press_tx(|s: &mut State, tx| commit(s, tx, false))))
            .child(row().items_center().child(spacer()).child(button(kit,"distance-close","Cancel", Weight::Secondary).on_press_tx(close)))))
}
