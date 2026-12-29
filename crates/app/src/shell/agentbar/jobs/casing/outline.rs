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
    let [width, depth, height] = plan.outside();
    let [x0, y0, x1, y1] = plan.outline.bounds;
    let wall = plan.shell.wall;
    let margin = wall + plan.shell.gap;
    let scale = (176.0 / width).min(105.0 / depth).min(84.0 / height);
    let px = |mm: f64| (mm * scale) as f32;
    let rect = |x, y, w, h| el().size(px(w), px(h)).absolute(px(x), px(y));
    let shell = marks::bot(5).mix(c.ink, 0.25);
    let board = marks::bot(0).mix(c.ink, 0.2);
    let mut top = el().size(px(width), px(depth)).fill(shell)
        .child(rect(wall, wall, width - 2.0 * wall, depth - 2.0 * wall).fill(c.well))
        .child(rect(margin, margin, x1 - x0, y1 - y0).fill(board.alpha(0.13)).border(1.0, board));
    for [x, y, bore] in &plan.holes {
        let r = bore / 2.0;
        top = top.child(rect(margin + x - x0 - r, margin + y1 - y - r, *bore, *bore)
            .radius(px(r)).fill(c.well).border(1.0, board));
    }
    for o in &plan.openings {
        let long = o.size[0];
        let half = long / 2.0;
        let opening = match o.edge {
            Edge::MaxX => rect(width - wall, margin + y1 - o.at[0] - half, wall, long),
            Edge::MinX => rect(0.0, margin + y1 - o.at[0] - half, wall, long),
            Edge::MaxY => rect(margin + o.at[0] - x0 - half, 0.0, long, wall),
            Edge::MinY => rect(margin + o.at[0] - x0 - half, depth - wall, long, wall),
            Edge::Top => continue,
        };
        top = top.child(opening.fill(c.well));
    }
    let floor = plan.shell.floor;
    let seat = height - floor - plan.shell.standoff;
    let side = el().size(px(width), px(height)).fill(shell)
        .child(rect(wall, floor, width - 2.0 * wall, height - 2.0 * floor).fill(c.well))
        .child(rect(0.0, floor, width, 0.0).h(1.0).fill(c.well))
        .child(rect(margin, seat - plan.thickness, x1 - x0, plan.thickness).fill(board));
    let view = |shape: El, description: String| col().items_center().gap(step::S2)
        .child(row().h(108.0).items_center().child(shape.a11y_hidden()))
        .child(text(description).font(ty::LABEL).color(c.ink));
    row().key("case-outline").radius(radius::BUTTON).fill(c.well).padding(step::S3)
        .gap(step::S5).justify_center().flex_wrap().items_center()
        .child(view(top, format!("{} × {} mm outside", mm(width), mm(depth))))
        .child(view(side, format!("{} mm high with lid", mm(height))))
}
