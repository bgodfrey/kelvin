use super::local::{Local, LocalPad, Rect};
use super::mesh::{at_height, circle, rect, shift, triangulate, Builder, Frame, V2f};
use super::palette;

struct TwoRows<'a> {
    pads: Vec<&'a LocalPad>,
    frame: Frame,
    across: f32,
    along: f32,
    first_side: f32,
}

impl TwoRows<'_> {
    fn to_local(&self, [px, py]: V2f) -> V2f {
        let [dx, dy] = [px - self.frame.origin[0], py - self.frame.origin[1]];
        [dx * self.frame.x[0] + dy * self.frame.x[1], dx * self.frame.y[0] + dy * self.frame.y[1]]
    }
}

fn two_rows(local: &Local) -> Option<TwoRows<'_>> {
    let pads: Vec<&LocalPad> = local.electrical().filter(|pad| pad.through_hole && !pad.number.is_empty()).collect();
    if pads.len() < 4 {
        return None;
    }
    let span = Rect::around(pads.iter().map(|pad| pad.at))?;
    let [centre_x, centre_y] = span.center();
    let vertical = span.height() >= span.width() || pads.len() >= 12 && span.height() > span.width() * 0.8;
    let (across, along) = if vertical { (span.width(), span.height()) } else { (span.height(), span.width()) };
    let [first_x, first_y] = local.pin_one()?.at;
    let axis: V2f = if vertical { [0.0, if first_y <= centre_y { 1.0 } else { -1.0 }] } else { [if first_x <= centre_x { 1.0 } else { -1.0 }, 0.0] };
    let side: V2f = [-axis[1], axis[0]];
    let first_side = if (first_x - centre_x) * side[0] + (first_y - centre_y) * side[1] >= 0.0 { 1.0 } else { -1.0 };
    let frame = Frame { origin: [centre_x, centre_y, 0.0], x: at_height(axis, 0.0), y: at_height(side, 0.0), z: [0.0, 0.0, 1.0] };
    Some(TwoRows { pads, frame, across, along, first_side })
}

const PLATE: [f32; 2] = [1.3, 4.0];
const RAIL: f32 = 2.54;

pub fn dip_socket(builder: &mut Builder, local: &Local) -> Option<()> {
    let rows = two_rows(local)?;
    let frame = &rows.frame;
    let length = rows.along + 2.54;
    let half = rows.across / 2.0;
    for side in [-1.0f32, 1.0] {
        builder.body(palette::PLASTIC_BLACK, frame, [0.0, side * half], [length, RAIL - 0.004], PLATE, 0.2, 0.15);
    }
    let inner = half - RAIL / 2.0 + 0.05;
    if inner > 0.3 {
        let end = length / 2.0;
        for (from, to) in [(-end, -end + 1.1), (-0.55, 0.55), (end - 1.1, end)] {
            let notched = from == -end;
            let top = if notched { PLATE[1] - 0.9 } else { PLATE[1] - 0.01 };
            builder.boxed(palette::PLASTIC_BLACK, frame, [from, -inner, PLATE[0] + 0.01], [to, inner, top]);
        }
    }
    for pad in &rows.pads {
        let [at_x, at_y] = rows.to_local(pad.at);
        let barrel = Frame { origin: frame.point([at_x, at_y, 0.0]), ..*frame };
        builder.revolve(palette::GOLD, &barrel, &[[0.0, 0.02], [0.7, 0.02], [0.7, 0.45], [0.55, 0.6], [0.55, PLATE[0] + 0.02]], 16);
        builder.revolve(palette::TIN, &barrel, &[[0.72, PLATE[1] - 0.05], [0.72, PLATE[1] + 0.05], [0.64, PLATE[1] + 0.06], [0.0, PLATE[1] + 0.06]], 18);
        builder.flat(palette::CAVITY, &barrel, &triangulate(&circle(0.42, 18)), PLATE[1] + 0.075);
        builder.revolve(palette::TIN, &barrel, &[[0.0, local.legs_reach()], [0.18, local.legs_reach() + 0.3], [0.25, local.legs_reach() + 0.5], [0.25, 0.05]], 10);
    }
    Some(())
}

const ZIF_BEFORE: f32 = 8.5;
const ZIF_AFTER: f32 = 3.0;
const ZIF_MARGIN: f32 = 2.8;
const ZIF_TOP: f32 = 7.3;

pub fn zif_socket(builder: &mut Builder, local: &Local) -> Option<()> {
    builder.estimate();
    let rows = two_rows(local)?;
    let frame = &rows.frame;
    let (start, end) = (-rows.along / 2.0 - ZIF_BEFORE, rows.along / 2.0 + ZIF_AFTER);
    let length = end - start;
    let middle = (start + end) / 2.0;
    let width = rows.across + 2.0 * ZIF_MARGIN;
    builder.body(palette::ZIF_GREEN, frame, [middle, 0.0], [length, width], [0.2, ZIF_TOP], 0.8, 0.35);
    for pad in local.electrical().filter(|pad| pad.through_hole && pad.number.is_empty()) {
        let [at_x, at_y] = rows.to_local(pad.at);
        let reach = (at_y.abs() + 3.3 - width / 2.0).max(1.0);
        let centre = at_y.signum() * (width / 2.0 + reach / 2.0 - 0.4);
        builder.body(palette::ZIF_GREEN, frame, [at_x, centre], [5.0, reach + 0.8], [0.21, 2.3], 1.8, 0.2);
    }
    let channel = (rows.across / 2.0 - 2.9).max(0.0);
    if channel > 0.6 {
        let groove = triangulate(&rect(-rows.along / 2.0 - 1.0, -channel, rows.along / 2.0 + 1.0, channel));
        builder.flat(palette::ZIF_GROOVE, frame, &groove, ZIF_TOP + 0.006);
    }
    for pad in &rows.pads {
        let [at_x, at_y] = rows.to_local(pad.at);
        let inward = -at_y.signum();
        let slot = shift(&rect(-0.45, -1.35, 0.45, 1.35), [at_x, at_y + inward * 0.5]);
        builder.flat(palette::CAVITY, frame, &triangulate(&slot), ZIF_TOP + 0.008);
        let blade = shift(&rect(-0.2, -1.1, 0.2, 0.35), [at_x, at_y + inward * 0.5]);
        builder.flat(palette::TIN, frame, &triangulate(&blade), ZIF_TOP + 0.012);
        builder.boxed(palette::TIN, frame, [at_x - 0.15, at_y - 0.5, local.legs_reach()], [at_x + 0.15, at_y + 0.5, 0.25]);
    }
    let side = rows.first_side;
    let root = -rows.along / 2.0;
    let edge = side * (width / 2.0 - 0.3);
    let reach = side * (rows.across / 2.0 + 7.1);
    let hinge = [
        frame.point([root, edge, 5.0]),
        frame.point([root - 0.4, edge + side * 2.6, 5.0]),
        frame.point([root - 1.6, reach - side * 0.7, 5.0]),
        frame.point([root - 3.4, reach, 5.0]),
        frame.point([start - 6.0, reach, 5.0]),
    ];
    builder.tube(palette::STEEL, &hinge, 0.85, 12);
    let knob = Frame { origin: frame.point([start - 16.5, reach, 5.0]), x: frame.y, y: [0.0, 0.0, 1.0], z: frame.x };
    builder.revolve(palette::ZIF_GREEN, &knob, &[[0.0, 0.0], [1.7, 0.0], [2.25, 0.7], [2.25, 10.4], [1.4, 11.0], [0.0, 11.0]], 20);
    Some(())
}
