use kelvin_ax::enclosure::{Edge, Plan};
use rune::{El, col, el, row, text};

use super::State;
use crate::shell::model::{Units, field_length};
use crate::theme::{marks, radius, step, text as ty};

pub(super) fn mm(v: f64) -> String {
    field_length((v * 1e6).round() as i64, Units::Mm)
}

pub(super) fn drawing(s: &State, plan: &Plan) -> El {
    let c = &s.theme.c;
    let d = &plan.board;
    let margin = plan.wall + plan.clearance;
    let width = d.width + 2.0 * margin;
    let depth = d.depth + 2.0 * margin;
    let height = 2.0 * plan.wall + plan.standoff + d.thickness + plan.above + plan.headroom;
    let scale = (176.0 / width).min(105.0 / depth).min(84.0 / height);
    let px = |mm: f64| (mm * scale) as f32;
    let rect = |x, y, w, h| el().size(px(w), px(h)).absolute(px(x), px(y));
    let shell = marks::bot(5).mix(c.ink, 0.25);
    let board = marks::bot(0).mix(c.ink, 0.2);
    let wall = plan.wall;
    let mut top = el().size(px(width), px(depth)).fill(shell)
        .child(rect(wall, wall, width - 2.0 * wall, depth - 2.0 * wall).fill(c.well))
        .child(rect(margin, margin, d.width, d.depth).fill(board.alpha(0.13)).border(1.0, board));
    let [cx, cy] = d.center;
    for h in &plan.holes {
        let r = plan.bore / 2.0;
        top = top.child(rect(width / 2.0 + h.x - cx - r, depth / 2.0 + cy - h.y - r, plan.bore, plan.bore)
            .radius(px(r)).fill(c.well).border(1.0, board));
    }
    for o in &plan.openings {
        let half = o.width / 2.0;
        let opening = match o.edge {
            Edge::MaxX | Edge::MinX => {
                let x = if o.edge == Edge::MaxX { width - wall } else { 0.0 };
                rect(x, depth / 2.0 + cy - o.along - half, wall, o.width)
            }
            Edge::MaxY | Edge::MinY => {
                let y = if o.edge == Edge::MaxY { 0.0 } else { depth - wall };
                rect(width / 2.0 + o.along - cx - half, y, o.width, wall)
            }
        };
        top = top.child(opening.fill(c.well));
    }
    let seat = height - wall - plan.standoff;
    let side = el().size(px(width), px(height)).fill(shell)
        .child(rect(wall, wall, width - 2.0 * wall, height - 2.0 * wall).fill(c.well))
        .child(rect(0.0, wall, width, 0.0).h(1.0).fill(c.well))
        .child(rect(margin, seat - d.thickness, d.width, d.thickness).fill(board));
    let view = |shape: El, description: String| col().items_center().gap(step::S2)
        .child(row().h(108.0).items_center().child(shape.a11y_hidden()))
        .child(text(description).font(ty::LABEL).color(c.ink));
    row().key("case-outline").radius(radius::BUTTON).fill(c.well).padding(step::S3)
        .gap(step::S5).justify_center().flex_wrap().items_center()
        .child(view(top, format!("{} × {} mm outside", mm(width), mm(depth))))
        .child(view(side, format!("{} mm high with lid", mm(height))))
}
