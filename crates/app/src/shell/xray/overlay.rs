use kelvin_engine::pcb::layer::PcbLayerId;
use rune::{Cursor, El, col, el, row, text};

use super::super::{BOARD, State, View};
use super::paint::ramp_at;
use super::picture::{Unit, rounded};
use super::numbers::{WARM_C, percent_of, too_little};
use super::results::{TIE, filter_of, piece_place, share_of_loss};
use super::solve::{Base, basis_amps, drop_of, pieces_of};
use super::supply::Candidate;
use super::tags::{Want, place};
use crate::theme::{radius, space, step, text as ty};

const TAG_W: f32 = 240.0;
const LETTER_W: f32 = 6.8;
const MARK: f32 = 18.0;
const READ_LIFT: f32 = 34.0;
const MOST_TAGS: usize = 6;
const NEARLY_ALL: f64 = 0.95;
const MARKS_APART_IU: f64 = 4e6;
const OTHERS_APART_IU: f64 = 2e6;
const MOST_OTHERS: usize = 2;

fn apart(a: [i32; 2], b: [i32; 2]) -> f64 {
    (f64::from(a[0]) - f64::from(b[0])).hypot(f64::from(a[1]) - f64::from(b[1]))
}

fn total_of(base: &Base, index: usize) -> f64 {
    let Some(route) = base.report.paths.get(index) else { return 0.0 };
    if base.report.measured { drop_of(&base.report, route) * 1e3 } else { route.ohms }
}

fn on_screen(s: &State, at: [f64; 2]) -> Option<[f32; 2]> {
    let canvas = &s.canvases[BOARD];
    let viewport = canvas.viewport();
    let [x, y] = canvas.screen_at(at);
    (x >= 0.0 && y >= 0.0 && x <= viewport[0] && y <= viewport[1] - f64::from(crate::shell::frame::ABOVE_PALETTE)).then_some([x as f32, y as f32])
}

struct Tag {
    key: String,
    label: String,
    at: [f32; 2],
    below: bool,
    choose: Option<usize>,
}

fn mark(s: &State, key: &str, label: String, at: [i32; 2], below: bool) -> Option<Tag> {
    on_screen(s, at.map(f64::from)).map(|at| Tag { key: key.to_string(), label, at, below, choose: None })
}

fn choice(s: &State, index: usize, candidate: &Candidate, chosen: bool) -> Option<Tag> {
    let label = format!("{} \u{b7} {}", candidate.part, super::panel::net_said(s, &candidate.net));
    mark(s, &format!("xray-source-{index}"), label, candidate.at, !chosen && index % 2 == 1).map(|tag| Tag { choose: Some(index), ..tag })
}

fn drawn(s: &State, tags: Vec<Tag>) -> Vec<El> {
    let c = &s.theme.c;
    let viewport = s.canvases[BOARD].viewport();
    let room = [viewport[0] as f32, viewport[1] as f32 - crate::shell::frame::ABOVE_PALETTE];
    let wants: Vec<Want> = tags.iter().map(|tag| Want { at: tag.at, size: [tag.label.chars().count() as f32 * LETTER_W + 2.0 * step::S2, space::FIELD_H], below: tag.below }).collect();
    let areas = place(&wants, MARK, step::S1, room);
    let mut out: Vec<El> = tags
        .iter()
        .map(|tag| el().key(format!("{}-ring", tag.key)).pin(Some(tag.at[0] - MARK / 2.0), Some(tag.at[1] - MARK / 2.0), None, None).size(MARK, MARK).radius(MARK / 2.0).border(step::HALF, c.ink))
        .collect();
    for (tag, area) in tags.into_iter().zip(areas) {
        let body = row().h(space::FIELD_H).px(step::S2).items_center().radius(radius::TIP).fill(c.ink).child(text(tag.label.clone()).font(ty::FIGURE).color(c.ground));
        let middle = (area[0] + area[2]) / 2.0;
        let holder = row().key(tag.key).pin(Some(middle - TAG_W / 2.0), Some(area[1]), None, None).w(TAG_W).justify_center().label(tag.label).child(body);
        out.push(match tag.choose {
            Some(index) => holder.cursor(Cursor::Pointer).on_press(move |s: &mut State| s.choose_supply(index)),
            None => holder,
        });
    }
    out
}

fn readout(s: &State) -> Option<El> {
    let point = s.ui.pointer?.map(f64::from);
    let picture = s.xray.shown()?;
    let canvas = &s.canvases[BOARD];
    let at = canvas.world_at(point);
    let (value, patch) = picture.value_at(at, PcbLayerId(s.doc.active_layer.0.into()))?;
    let c = &s.theme.c;
    let net = super::panel::short_net(&patch.net);
    let layer = super::panel::layer_said(s, &patch.layer_name);
    let said = match (picture.unit, s.xray.measured()) {
        (Unit::Celsius, _) => format!("{} on {layer}", picture.unit.say(value)),
        (_, true) => format!("{} lost, {net} on {layer}", picture.unit.say(value)),
        (_, false) => format!("{} lost at {}, {net} on {layer}", picture.unit.say(value), super::panel::current(basis_amps(s.xray.route()?))),
    };
    let swatch = ramp_at(&s.theme.c.appearance.ramp(), picture.share(patch, value));
    let body = row()
        .h(space::FIELD_H)
        .px(step::S2)
        .gap(step::S1H)
        .items_center()
        .radius(radius::TIP)
        .fill(c.ink)
        .child(el().size(step::S2, step::S2).radius(radius::MARK).fill(swatch))
        .child(text(said.clone()).font(ty::FIGURE).color(c.ground));
    let [x, y] = point.map(|v| v as f32);
    let left = (x - TAG_W / 2.0).clamp(0.0, (canvas.viewport()[0] as f32 - TAG_W).max(0.0));
    Some(col().key("xray-readout").pin(Some(left), Some((y - READ_LIFT).max(0.0)), None, None).w(TAG_W).items_center().label(said).child(body))
}

pub(in crate::shell) fn overlay(s: &State) -> Vec<El> {
    if !s.xray_open() || s.ui.view != View::Board || s.xray.stale {
        return Vec::new();
    }
    let mut out = Vec::new();
    if let Some(asking) = &s.xray.asking {
        for (index, candidate) in asking.candidates.iter().enumerate() {
            let chosen = asking.chosen == Some(index);
            if chosen || (!candidate.socket && index < MOST_TAGS) {
                out.extend(choice(s, index, candidate, chosen));
            }
        }
        return drawn(s, out);
    }
    let Some(base) = s.xray.base.as_ref() else { return Vec::new() };
    if s.xray.heat {
        if let Some(hot) = base.hot.first().filter(|hot| hot.celsius >= WARM_C) {
            let at = [(hot.bounds[0] + hot.bounds[2]) / 2, (hot.bounds[1] + hot.bounds[3]) / 2];
            out.extend(mark(s, "xray-warmest", format!("{}: {} \u{b0}C", hot.part, rounded(hot.celsius, 0)), at, false));
        }
    } else if let Some(route) = s.xray.route() {
        if let Some(at) = s.supply_place() {
            out.extend(mark(s, "xray-supply", "Supply".to_string(), at, false));
        }
        let short = |at: &usize| base.report.measured && too_little(drop_of(&base.report, &base.report.paths[*at]), base.volts_of(&base.report.paths[*at].net));
        let mut named: Vec<&str> = Vec::new();
        let others: Vec<usize> = (0..base.report.paths.len()).filter(|at| *at != s.xray.selected).filter(short).filter(|&at| {
            let part = base.report.paths[at].part.as_str();
            let new = !named.contains(&part);
            named.push(part);
            new
        }).take(MOST_OTHERS).collect();
        let on_net = |part: &str, net: &str| format!("{part} {}", super::panel::short_net(net));
        if let Some(at) = s.chip_place() {
            let twice = others.iter().any(|&other| base.report.paths[other].part == route.part);
            out.extend(mark(s, "xray-chip", if twice { on_net(&route.part, &route.net) } else { route.part.clone() }, at, false));
        }
        for at in others {
            let other = &base.report.paths[at];
            let Some(place) = base.report.pins.iter().find(|pin| other.pins.contains(&pin.pin)).map(|pin| pin.at) else { continue };
            if s.chip_place().is_none_or(|chip| apart(chip, place) > OTHERS_APART_IU) {
                let percent = rounded(percent_of(drop_of(&base.report, other), base.volts_of(&other.net)), 1);
                let who = if other.part == route.part { on_net(&other.part, &other.net) } else { other.part.clone() };
                out.extend(mark(s, &format!("xray-other-{at}"), format!("{who}: {percent} % less"), place, true));
            }
        }
        let fine = base.report.measured && !(0..base.report.paths.len()).any(|at| short(&at));
        let pieces = pieces_of(base, s.xray.selected);
        let tied = pieces.get(1).zip(pieces.first()).filter(|(next, piece)| next.part.is_some() && next.amount >= piece.amount * TIE).map(|(next, _)| next);
        for (key, piece) in pieces.first().filter(|piece| !(fine && filter_of(route, piece).is_some())).map(|piece| ("xray-piece", piece)).into_iter().chain(tied.map(|piece| ("xray-tied", piece))) {
            let at = match (&piece.part, piece.ends) {
                (Some(part), _) if *part != route.part => s.part_bounds(part).map(|[left, top, right, bottom]| [(left + right) / 2, (top + bottom) / 2]),
                (None, Some([from, _])) if piece.amount < total_of(base, s.xray.selected) * NEARLY_ALL && [s.supply_place(), s.chip_place()].into_iter().flatten().all(|end| apart(end, from) > MARKS_APART_IU) => Some(from),
                _ => None,
            };
            if let Some(at) = at {
                let lost = if base.report.measured { format!("{} lost", Unit::Millivolts.say(piece.amount)) } else { share_of_loss(route, piece) };
                let said = match &piece.part {
                    Some(part) if filter_of(route, piece).is_some() => format!("{part}, a filter: {lost} {}", if base.report.measured { "here" } else { "is here" }),
                    Some(_) => format!("{}: {lost} {}", piece_place(s, piece), if base.report.measured { "here" } else { "is here" }),
                    None => format!("{lost} {}", if base.report.measured { "from here" } else { "starts here" }),
                };
                out.extend(mark(s, key, said, at, key == "xray-piece"));
            }
        }
    }
    let mut drawn = drawn(s, out);
    drawn.extend(readout(s));
    drawn
}
