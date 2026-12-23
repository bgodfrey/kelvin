use rune::{Cursor, El, row, text};

use super::Simulator;
use super::view::{CursorLine, cursor_rows};
use crate::shell::State;
use crate::theme::{Colors, motion, radius, text as ty};

pub(super) const READOUT_H: f32 = 28.0;

#[derive(Debug, PartialEq)]
pub(super) struct Segment {
    pub label: String,
    pub parts: Vec<String>,
}

pub(super) fn segments(lines: &[CursorLine]) -> Vec<Segment> {
    let mut segments: Vec<Segment> = Vec::new();
    for line in lines {
        if line.label.starts_with(' ') {
            if let Some(segment) = segments.last_mut() {
                segment.parts.push(format!("{} {}", line.label.trim(), line.value));
            }
        } else {
            segments.push(Segment { label: line.label.clone(), parts: vec![line.value.clone()] });
        }
    }
    segments
}

pub(super) fn summary(segments: &[Segment]) -> String {
    segments.iter().map(|segment| format!("{} {}", segment.label, segment.parts.join(", "))).collect::<Vec<_>>().join("; ")
}

pub(super) fn strip(simulator: &Simulator, c: &Colors) -> El {
    let base = row().key("sim-readout").h(READOUT_H).w_full().min_w(0.0).px(12.0).gap(16.0).items_center().scroll_x().scroll_edge_fade(24.0);
    let Some(run) = simulator.run.as_ref() else { return base };
    let lines = cursor_rows(run, &simulator.cursors, &simulator.cursor_signals, &simulator.cursor_formats);
    let found = segments(&lines);
    if found.is_empty() {
        let next = simulator.cursor + 1;
        return base.role("status").label(format!("No cursor is placed. Click or drag the plot to place cursor {next}.")).child(text(format!("Click or drag the plot to place cursor {next}")).font(ty::LABEL).color(c.ink_muted));
    }
    let active = format!("Cursor {}", simulator.cursor + 1);
    let words = summary(&found);
    let copy = words.clone();
    base.role("button")
        .label(format!("{words}. Press to copy"))
        .focusable(true)
        .help("Copy the cursor values")
        .cursor(Cursor::Pointer)
        .hover(c.hover)
        .press(c.pressed)
        .radius(radius::ROW)
        .motion(motion::FAST)
        .on_press_tx(move |_: &mut State, tx| tx.copy(copy.clone()))
        .children(found.into_iter().map(|segment| {
            let strong = segment.label == active;
            let mut one = row().gap(8.0).items_center();
            one = one.child(text(segment.label).font(if strong { ty::LABEL_STRONG } else { ty::LABEL }).color(if strong { c.ink } else { c.ink_muted }));
            one.children(segment.parts.into_iter().map(|part| text(part).font(ty::FIGURE).color(c.ink)))
        }))
}
