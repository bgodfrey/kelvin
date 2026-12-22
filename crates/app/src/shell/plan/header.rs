// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) pcbnew/backplane/plan_view_item.cpp (drawHeader,
// drawOverlayTag): the band over the plan view, and the tag over the board view that shows a plan.

use kelvin_engine::pcb::plan::{Status, describe_layer, layer_chip};

use super::draw::{Scene, copper_named};
use super::items::{shortened, status_color};
use super::paint::{BAND, HEADER_DIM, HEADER_TEXT, PROBLEM, Paint, VERIFIED, WAITING, WHITE, ink, width_of};

const HEIGHT: f32 = 92.0;
const BIG: f32 = 14.0;
const SMALL: f32 = 11.0;
const BAR: f32 = 90.0;
const MOST_PROBLEMS: usize = 2;
const LONGEST: usize = 64;
const TAG: &str = "Routing plan shown (view only): Ctrl+Shift+R to edit it in plan view";

pub fn header(scene: &Scene, paint: &mut Paint) {
    let Some((_, board)) = scene.s.engine.as_ref().and_then(|engine| engine.design().board.as_ref()) else { return };
    let (x, y) = (16.0, 22.0);
    let plan = scene.plan;
    let power = plan.layers.iter().any(|layer| layer.layer == scene.layer && layer.role == "power");
    let layer = copper_named(scene.s, &scene.layer);
    let chip = format!("{} \u{b7} {}", layer.map_or_else(|| scene.layer.clone(), |layer| layer_chip(board, layer)), if power { "PWR" } else { "SIG" });
    paint.block([0.0, 0.0], [scene.size()[0], HEIGHT], ink(BAND, 1.0));
    paint.text(&chip, [x, y], BIG, ink(HEADER_TEXT, 1.0), true);
    if let Some(layer) = layer {
        paint.text(&describe_layer(board, layer, Some(plan)), [x, y + 22.0], SMALL, ink(HEADER_DIM, 1.0), false);
    }

    if let Some(count) = scene.look.progress.layers.get(&scene.layer).filter(|count| count.all > 0) {
        let top = y + 38.0;
        paint.block([x, top], [x + BAR, top + 5.0], ink(WHITE, 0.15));
        let done = BAR * count.done as f32 / count.all as f32;
        paint.block([x, top], [x + done, top + 5.0], ink(if count.done == count.all { VERIFIED } else { WAITING }, 1.0));
        let words = format!("{} of {} corridor{} routed", count.done, count.all, if count.all == 1 { "" } else { "s" });
        paint.text(&words, [x + BAR + 8.0, top + 2.5], SMALL, ink(HEADER_DIM, 1.0), false);
    }

    let problems: Vec<&str> = scene.look.audit.warnings.iter().filter(|warning| warning.layer == scene.layer || warning.layer.is_empty()).map(|warning| warning.text.as_str()).collect();
    if !problems.is_empty() {
        let left = scene.size()[0] * 0.45;
        let more = if problems.len() > 4 { ", the first 4" } else { "" };
        let words = format!("{} problem{}{more}:", problems.len(), if problems.len() == 1 { "" } else { "s" });
        paint.text(&words, [left, 14.0], SMALL, ink(PROBLEM, 1.0), true);
        for (index, problem) in problems.iter().take(2 * MOST_PROBLEMS).enumerate() {
            paint.text(&shortened(problem, LONGEST), [left, 30.0 + index as f32 * 16.0], SMALL, ink(PROBLEM, 1.0), false);
        }
    }

    let of_corridors = plan.corridors.iter().filter(|item| item.layer == scene.layer).map(|item| item.status);
    let statuses: Vec<Status> = of_corridors.chain(plan.planes.iter().filter(|item| item.layer == scene.layer).map(|item| item.status)).collect();
    let approved = statuses.iter().filter(|status| !matches!(status, Status::Proposed | Status::Rejected)).count();
    if statuses.is_empty() {
        return;
    }
    let of_layer = plan.layers.iter().find(|layer| layer.layer == scene.layer).map_or(Status::Proposed, |layer| layer.status);
    let status = if of_layer == Status::Proposed && approved == statuses.len() { Status::Approved } else { of_layer };
    let words = if approved > 0 && approved < statuses.len() { format!("{approved} of {} approved", statuses.len()) } else { status.name().to_owned() };
    paint.text(&words, [x + width_of(&chip, BIG, true) + 18.0, y], SMALL, ink(status_color(status), 1.0), true);
}

pub fn tag(paint: &mut Paint) {
    let (low, high) = ([8.0, 10.0], [width_of(TAG, SMALL, false) + 26.0, 30.0]);
    paint.block(low, high, ink([0.0; 3], 0.8));
    paint.frame(low, high, 1.0, ink(HEADER_DIM, 1.0));
    paint.text(TAG, [16.0, 20.0], SMALL, ink(HEADER_TEXT, 1.0), false);
}
